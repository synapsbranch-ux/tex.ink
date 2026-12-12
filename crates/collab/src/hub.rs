//! The set of live rooms on this server, and the PostgreSQL listener that
//! tells them about outside edits and access changes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use sqlx::postgres::PgListener;
use texink_contracts::ProjectRole;
use texink_db::Db;
use texink_db::collab::{ACCESS_CHANNEL, AccessChange, UPDATES_CHANNEL};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::room::{Command, ConnId, Outgoing, Room, RoomOptions};

/// Commands queued for one room before senders wait.
const ROOM_QUEUE: usize = 1024;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum JoinError {
    #[error("the server is shutting down")]
    ShuttingDown,
    #[error("the live document could not be opened")]
    Unavailable,
}

struct RoomHandle {
    generation: u64,
    tx: mpsc::Sender<Command>,
}

/// Where a socket is served.
pub(crate) enum Route {
    /// By a room on this server.
    Local(ConnId, mpsc::Sender<Command>),
    /// By the server at this address, which holds the lease.
    Remote(String),
}

pub(crate) struct HubShared {
    pub(crate) db: Db,
    /// Origin written on this server's log rows, and lease owner name.
    pub(crate) origin: String,
    /// URL other servers use to reach this one.
    address: String,
    pub(crate) options: RoomOptions,
    rooms: Mutex<HashMap<Uuid, RoomHandle>>,
    generations: AtomicU64,
    conns: AtomicU64,
    closing: AtomicBool,
}

impl HubShared {
    fn rooms(&self) -> MutexGuard<'_, HashMap<Uuid, RoomHandle>> {
        // A panic while holding this lock cannot leave the map inconsistent:
        // every critical section is a single insert, remove or clone.
        self.rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Removes a room from the registry if it is still the current one.
    pub(crate) fn forget(&self, project_id: Uuid, generation: u64) {
        let mut rooms = self.rooms();
        if rooms
            .get(&project_id)
            .is_some_and(|r| r.generation == generation)
        {
            rooms.remove(&project_id);
        }
    }

    /// Gives up this server's lease on a project.
    pub(crate) async fn release(&self, project_id: Uuid) {
        if let Err(error) = self
            .db
            .collab()
            .release_lease(project_id, &self.origin)
            .await
        {
            tracing::warn!(%error, %project_id, "could not release the lease");
        }
    }
}

/// Live documents on this server.
#[derive(Clone)]
pub struct Hub {
    shared: Arc<HubShared>,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub")
            .field("origin", &self.shared.origin)
            .finish_non_exhaustive()
    }
}

impl Hub {
    /// `address` is the URL other servers use to reach this one.
    pub fn new(db: Db, options: RoomOptions, address: String) -> Self {
        Self {
            shared: Arc::new(HubShared {
                db,
                origin: format!("collab:{}", Uuid::now_v7()),
                address,
                options,
                rooms: Mutex::new(HashMap::new()),
                generations: AtomicU64::new(0),
                conns: AtomicU64::new(0),
                closing: AtomicBool::new(false),
            }),
        }
    }

    pub fn db(&self) -> &Db {
        &self.shared.db
    }

    pub fn options(&self) -> &RoomOptions {
        &self.shared.options
    }

    /// Number of loaded documents.
    pub fn documents(&self) -> usize {
        self.shared.rooms().len()
    }

    pub fn is_closing(&self) -> bool {
        self.shared.closing.load(Ordering::Acquire)
    }

    fn room(&self, project_id: Uuid) -> mpsc::Sender<Command> {
        let mut rooms = self.shared.rooms();
        if let Some(room) = rooms.get(&project_id)
            && !room.tx.is_closed()
        {
            return room.tx.clone();
        }
        let generation = self.shared.generations.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(ROOM_QUEUE);
        tokio::spawn(Room::run(
            project_id,
            generation,
            self.shared.clone(),
            tx.downgrade(),
            rx,
        ));
        rooms.insert(
            project_id,
            RoomHandle {
                generation,
                tx: tx.clone(),
            },
        );
        tx
    }

    fn existing(&self, project_id: Uuid) -> Option<mpsc::Sender<Command>> {
        self.shared.rooms().get(&project_id).map(|r| r.tx.clone())
    }

    fn all(&self) -> Vec<mpsc::Sender<Command>> {
        self.shared.rooms().values().map(|r| r.tx.clone()).collect()
    }

    /// Adds a socket to a project's room, loading the document if this
    /// server can take the lease, or names the server that holds it.
    pub(crate) async fn join(
        &self,
        project_id: Uuid,
        user_id: Uuid,
        role: ProjectRole,
        outbox: mpsc::Sender<Outgoing>,
    ) -> Result<Route, JoinError> {
        let conn = self.shared.conns.fetch_add(1, Ordering::Relaxed);
        // A room that is unloading answers "retry"; the next attempt makes
        // a fresh one.
        for _ in 0..3 {
            if self.is_closing() {
                return Err(JoinError::ShuttingDown);
            }
            let room = match self.existing(project_id) {
                Some(room) if !room.is_closed() => room,
                _ => {
                    let lease = self
                        .shared
                        .db
                        .collab()
                        .acquire_lease(
                            project_id,
                            &self.shared.origin,
                            &self.shared.address,
                            self.shared.options.lease_ttl.as_secs_f64(),
                        )
                        .await;
                    match lease {
                        Ok(None) => self.room(project_id),
                        Ok(Some(address)) => return Ok(Route::Remote(address)),
                        Err(error) => {
                            tracing::warn!(%error, %project_id, "could not take the lease");
                            return Err(JoinError::Unavailable);
                        }
                    }
                }
            };
            let (reply, answer) = oneshot::channel();
            let command = Command::Join {
                conn,
                user_id,
                role,
                outbox: outbox.clone(),
                reply,
            };
            if room.send(command).await.is_err() {
                continue;
            }
            if answer.await == Ok(true) {
                return Ok(Route::Local(conn, room));
            }
        }
        Err(JoinError::Unavailable)
    }

    /// Sends a TexInk event to every socket on a project, if it is live
    /// here.
    pub async fn broadcast_event(&self, project_id: Uuid, event: &serde_json::Value) {
        if let Some(room) = self.existing(project_id) {
            let json: Arc<[u8]> = serde_json::to_vec(event).unwrap_or_default().into();
            let _ = room.send(Command::Event { json }).await;
        }
    }

    /// Re-checks access on open sockets after a change.
    pub fn access_changed(&self, change: AccessChange) {
        let targets = match change.project_id {
            Some(project_id) => self.existing(project_id).into_iter().collect(),
            None => self.all(),
        };
        for room in targets {
            let _ = room.try_send(Command::Recheck {
                user_id: change.user_id,
            });
        }
    }

    /// Tells a project's room that the log has new rows.
    pub fn updates_written(&self, project_id: Uuid) {
        if let Some(room) = self.existing(project_id) {
            let _ = room.try_send(Command::External);
        }
    }

    /// Listens for update and access notifications until the process
    /// stops, reconnecting with backoff. After each (re)connection every
    /// room resynchronises, since notifications may have been missed.
    pub async fn listen(self) {
        let mut backoff = Duration::from_millis(500);
        loop {
            match self.listen_once().await {
                Ok(()) => return,
                Err(error) => {
                    tracing::warn!(%error, "collab notification listener lost, reconnecting");
                }
            }
            if self.is_closing() {
                return;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    }

    async fn listen_once(&self) -> Result<(), sqlx::Error> {
        let mut listener = PgListener::connect_with(self.shared.db.pool()).await?;
        listener
            .listen_all([UPDATES_CHANNEL, ACCESS_CHANNEL])
            .await?;
        for room in self.all() {
            let _ = room.try_send(Command::External);
            let _ = room.try_send(Command::Recheck { user_id: None });
        }
        loop {
            if self.is_closing() {
                return Ok(());
            }
            let notification = listener.recv().await?;
            match notification.channel() {
                UPDATES_CHANNEL => {
                    if let Ok(project_id) = notification.payload().parse() {
                        self.updates_written(project_id);
                    }
                }
                ACCESS_CHANNEL => {
                    match serde_json::from_str::<AccessChange>(notification.payload()) {
                        Ok(change) => self.access_changed(change),
                        Err(error) => tracing::warn!(%error, "bad access notification"),
                    }
                }
                _ => {}
            }
        }
    }

    /// Closes every socket with "server restarting", saves every document
    /// and unloads it. New sockets are refused from here on.
    pub async fn shutdown(&self) {
        self.shared.closing.store(true, Ordering::Release);
        let mut waits = Vec::new();
        for room in self.all() {
            let (done, wait) = oneshot::channel();
            if room.send(Command::Shutdown { done }).await.is_ok() {
                waits.push(wait);
            }
        }
        for wait in waits {
            let _ = wait.await;
        }
    }
}
