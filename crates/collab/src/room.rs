//! A live project document. Each open project has one room: a task that
//! owns the `yrs` document and the presence states, serves every socket on
//! the project, writes edits to the update log in batches, folds the log
//! into the snapshot, and unloads itself when nobody has been connected for
//! a while.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use texink_contracts::ProjectRole;
use texink_db::{Db, DbError};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;
use yrs::sync::awareness::AwarenessUpdateEntry;
use yrs::sync::{AwarenessUpdate, Message, SyncMessage};
use yrs::updates::decoder::Decode;
use yrs::{ClientID, Doc, ReadTxn, Transact, Update};

use crate::hub::HubShared;
use crate::protocol::{self, ClientEvent, ServerEvent, close};
use crate::suggestions;
use crate::text;

pub(crate) type ConnId = u64;

/// What a room sends to a socket.
#[derive(Debug)]
pub(crate) enum Outgoing {
    Frame(Vec<u8>),
    Close(u16, &'static str),
}

pub(crate) enum Command {
    Join {
        conn: ConnId,
        user_id: Uuid,
        role: ProjectRole,
        outbox: mpsc::Sender<Outgoing>,
        reply: oneshot::Sender<bool>,
    },
    Frame {
        conn: ConnId,
        data: Vec<u8>,
    },
    Leave {
        conn: ConnId,
    },
    /// Updates from another origin may be in the log.
    External,
    /// Access changed for one user, or for everyone when `None`.
    Recheck {
        user_id: Option<Uuid>,
    },
    /// Result of a recheck: the user's current role, `None` when they lost
    /// access.
    Access {
        user_id: Uuid,
        role: Option<ProjectRole>,
    },
    /// A TexInk event for every socket, already JSON.
    Event {
        json: Arc<[u8]>,
    },
    Shutdown {
        done: oneshot::Sender<()>,
    },
}

/// Tuning for rooms. The defaults suit production; tests shorten them.
#[derive(Debug, Clone)]
pub struct RoomOptions {
    /// How often pending edits are written to the log.
    pub flush_interval: Duration,
    /// Log rows a room accumulates before folding them into the snapshot.
    pub compact_after: usize,
    /// How long a room stays loaded with nobody connected.
    pub idle_unload: Duration,
    /// How often a room checks the log for missed outside updates.
    pub resync_interval: Duration,
    /// Messages queued for one socket before it is dropped as too slow.
    pub outbox_capacity: usize,
    /// How long a live document's lease lasts without renewal. It is
    /// renewed every third of this.
    pub lease_ttl: Duration,
}

impl Default for RoomOptions {
    fn default() -> Self {
        Self {
            flush_interval: Duration::from_millis(250),
            compact_after: 256,
            idle_unload: Duration::from_secs(30),
            resync_interval: Duration::from_secs(15),
            outbox_capacity: 512,
            lease_ttl: Duration::from_secs(15),
        }
    }
}

/// Outside writes are looked for this far back, because update ids are
/// assigned before commit.
const FOREIGN_WINDOW_SECS: i32 = 30;

struct Conn {
    user_id: Uuid,
    role: ProjectRole,
    outbox: mpsc::Sender<Outgoing>,
    /// Awareness client ids this socket owns.
    clients: HashSet<u64>,
    /// Whether the socket was already told its edits are refused.
    warned: bool,
}

struct Presence {
    clock: u32,
    json: Arc<str>,
    conn: ConnId,
}

pub(crate) struct Room {
    project_id: Uuid,
    generation: u64,
    hub: Arc<HubShared>,
    me: mpsc::WeakSender<Command>,
    doc: Doc,
    conns: HashMap<ConnId, Conn>,
    presence: HashMap<u64, Presence>,
    /// Edits made here, not yet in the log.
    pending: Vec<Vec<u8>>,
    /// People whose edits are in `pending`, for the project history.
    authors: HashSet<Uuid>,
    /// Log rows already applied to `doc`.
    in_log: HashSet<i64>,
    /// Highest log id seen.
    cursor: i64,
    empty_since: Option<Instant>,
    lease_renewed: Instant,
}

impl Room {
    /// Loads the project's document and serves it until it is unloaded.
    pub(crate) async fn run(
        project_id: Uuid,
        generation: u64,
        hub: Arc<HubShared>,
        me: mpsc::WeakSender<Command>,
        mut rx: mpsc::Receiver<Command>,
    ) {
        let loaded = load(&hub.db, project_id).await;
        let (doc, ids) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                tracing::error!(%project_id, %error, "could not load the live document");
                hub.forget(project_id, generation);
                hub.release(project_id).await;
                drain(&mut rx).await;
                return;
            }
        };
        let cursor = ids.iter().copied().max().unwrap_or(0);
        let mut room = Room {
            project_id,
            generation,
            hub,
            me,
            doc,
            conns: HashMap::new(),
            presence: HashMap::new(),
            pending: Vec::new(),
            authors: HashSet::new(),
            in_log: ids.into_iter().collect(),
            cursor,
            empty_since: Some(Instant::now()),
            lease_renewed: Instant::now(),
        };
        metrics::gauge!(texink_telemetry::names::OPEN_DOCUMENTS).increment(1.0);
        room.serve(&mut rx).await;
        metrics::gauge!(texink_telemetry::names::OPEN_DOCUMENTS).decrement(1.0);
    }

    async fn serve(&mut self, rx: &mut mpsc::Receiver<Command>) {
        let options = self.hub.options.clone();
        let mut flush = tokio::time::interval(options.flush_interval);
        flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut resync = tokio::time::interval(options.resync_interval);
        resync.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let housekeeping_every = options
            .idle_unload
            .min(Duration::from_secs(1))
            .min(options.lease_ttl / 3);
        let mut housekeeping = tokio::time::interval(housekeeping_every);
        loop {
            tokio::select! {
                command = rx.recv() => {
                    let Some(command) = command else { break };
                    if let Command::Shutdown { done } = command {
                        self.close_all(close::RESTART, "server restarting");
                        self.persist_all().await;
                        self.hub.forget(self.project_id, self.generation);
                        self.hub.release(self.project_id).await;
                        let _ = done.send(());
                        drain(rx).await;
                        return;
                    }
                    self.handle(command).await;
                }
                _ = flush.tick(), if !self.pending.is_empty() => {
                    self.flush().await;
                    if self.in_log.len() >= options.compact_after {
                        self.compact().await;
                    }
                }
                _ = resync.tick() => self.pull_external().await,
                _ = housekeeping.tick() => {
                    let idle = self
                        .empty_since
                        .is_some_and(|since| since.elapsed() >= options.idle_unload);
                    if idle {
                        self.persist_all().await;
                        self.hub.forget(self.project_id, self.generation);
                        self.hub.release(self.project_id).await;
                        drain(rx).await;
                        return;
                    }
                    if !self.keep_lease().await {
                        // Another server took the document over: send
                        // everyone there.
                        tracing::warn!(project_id = %self.project_id, "lost the live document lease");
                        self.close_all(close::TRY_AGAIN, "document moved");
                        self.persist_all().await;
                        self.hub.forget(self.project_id, self.generation);
                        drain(rx).await;
                        return;
                    }
                }
            }
        }
    }

    /// Renews the lease when due. Returns false once it is lost, or once
    /// renewal has failed for long enough that another server may have
    /// taken over.
    async fn keep_lease(&mut self) -> bool {
        let ttl = self.hub.options.lease_ttl;
        if self.lease_renewed.elapsed() < ttl / 3 {
            return true;
        }
        match self
            .hub
            .db
            .collab()
            .renew_lease(self.project_id, &self.hub.origin, ttl.as_secs_f64())
            .await
        {
            Ok(true) => {
                self.lease_renewed = Instant::now();
                true
            }
            Ok(false) => false,
            Err(error) => {
                tracing::warn!(%error, project_id = %self.project_id, "could not renew the lease");
                self.lease_renewed.elapsed() < ttl * 2 / 3
            }
        }
    }

    async fn handle(&mut self, command: Command) {
        match command {
            Command::Join {
                conn,
                user_id,
                role,
                outbox,
                reply,
            } => self.join(conn, user_id, role, outbox, reply),
            Command::Frame { conn, data } => {
                let saves = self.frame(conn, &data);
                if !saves.is_empty() {
                    let ok = self.flush().await;
                    for id in saves {
                        self.send(conn, protocol::event(&ServerEvent::Saved { id, ok }));
                    }
                }
            }
            Command::Leave { conn } => {
                if let Some(frame) = self.drop_conn(conn, None) {
                    self.broadcast(None, frame);
                }
            }
            Command::External => self.pull_external().await,
            Command::Recheck { user_id } => self.recheck(user_id),
            Command::Access { user_id, role } => self.apply_access(user_id, role),
            Command::Event { json } => self.broadcast(None, protocol::raw_event(&json)),
            Command::Shutdown { .. } => {}
        }
    }

    fn join(
        &mut self,
        conn: ConnId,
        user_id: Uuid,
        role: ProjectRole,
        outbox: mpsc::Sender<Outgoing>,
        reply: oneshot::Sender<bool>,
    ) {
        let hello = protocol::event(&ServerEvent::Hello {
            user_id,
            project_id: self.project_id,
            role,
            read_only: !role.can_edit(),
        });
        let step1 = protocol::sync_step1(self.doc.transact().state_vector());
        let mut ok = outbox.try_send(Outgoing::Frame(hello)).is_ok()
            && outbox.try_send(Outgoing::Frame(step1)).is_ok();
        if ok && !self.presence.is_empty() {
            ok = outbox
                .try_send(Outgoing::Frame(protocol::awareness(self.full_awareness())))
                .is_ok();
        }
        if !ok || reply.send(true).is_err() {
            return;
        }
        self.conns.insert(
            conn,
            Conn {
                user_id,
                role,
                outbox,
                clients: HashSet::new(),
                warned: false,
            },
        );
        self.empty_since = None;
    }

    /// Handles one client frame. Returns the ids of `save` requests in it,
    /// answered once pending edits are in the log.
    fn frame(&mut self, conn: ConnId, data: &[u8]) -> Vec<u64> {
        let mut saves = Vec::new();
        if !self.conns.contains_key(&conn) {
            return saves;
        }
        let messages = match protocol::decode_frame(data) {
            Ok(messages) => messages,
            Err(error) => {
                tracing::debug!(%error, "undecodable collab frame");
                self.kick(conn, close::BAD_MESSAGE, "undecodable message");
                return saves;
            }
        };
        for message in messages {
            match message {
                Message::Sync(SyncMessage::SyncStep1(remote)) => {
                    let update = self.doc.transact().encode_state_as_update_v1(&remote);
                    self.send(conn, protocol::sync_step2(update));
                }
                Message::Sync(SyncMessage::SyncStep2(update) | SyncMessage::Update(update)) => {
                    if !self.edit(conn, update) {
                        return Vec::new();
                    }
                }
                Message::Awareness(update) => self.awareness(conn, update),
                Message::AwarenessQuery => {
                    let full = protocol::awareness(self.full_awareness());
                    self.send(conn, full);
                }
                Message::Custom(protocol::EVENT_TAG, json) => match serde_json::from_slice(&json) {
                    Ok(ClientEvent::Save { id }) => saves.push(id),
                    Ok(ClientEvent::Suggest { suggestion }) => {
                        self.suggest(conn, |doc, user| {
                            suggestions::upsert(doc, user, suggestion).map(Some)
                        });
                    }
                    Ok(ClientEvent::Unsuggest { id }) => {
                        self.suggest(conn, |doc, user| suggestions::withdraw(doc, user, id));
                    }
                    Err(_) => {}
                },
                Message::Auth(_) | Message::Custom(..) => {}
            }
        }
        saves
    }

    /// Applies a client edit. Returns false when the socket was closed.
    fn edit(&mut self, conn: ConnId, data: Vec<u8>) -> bool {
        let update = match Update::decode_v1(&data) {
            Ok(update) => update,
            Err(_) => {
                self.kick(conn, close::BAD_MESSAGE, "undecodable update");
                return false;
            }
        };
        if update.is_empty() {
            return true;
        }
        let Some(state) = self.conns.get_mut(&conn) else {
            return false;
        };
        if !state.role.can_edit() {
            // Viewers never edit; reviewers edit through suggestions.
            if !state.warned {
                state.warned = true;
                let message = if state.role.can_suggest() {
                    "reviewers cannot change the text directly"
                } else {
                    "viewers cannot change the text"
                };
                let warning = protocol::event(&ServerEvent::Error {
                    code: "forbidden",
                    message: message.into(),
                });
                self.send(conn, warning);
            }
            return true;
        }
        let applied = self.doc.transact_mut().apply_update(update);
        if let Err(error) = applied {
            tracing::debug!(%error, "collab update rejected");
            self.kick(conn, close::BAD_MESSAGE, "update could not be applied");
            return false;
        }
        let user_id = state.user_id;
        self.pending.push(data.clone());
        self.authors.insert(user_id);
        self.broadcast(Some(conn), protocol::sync_update(data));
        true
    }

    /// Runs a suggestion change for a socket's user, if their role allows
    /// suggesting, and shares the resulting update with everyone.
    fn suggest(
        &mut self,
        conn: ConnId,
        change: impl FnOnce(&yrs::Doc, Uuid) -> Result<Option<Vec<u8>>, suggestions::SuggestionError>,
    ) {
        let Some(state) = self.conns.get(&conn) else {
            return;
        };
        if !state.role.can_suggest() {
            let refusal = protocol::event(&ServerEvent::Error {
                code: "forbidden",
                message: "viewers cannot suggest changes".into(),
            });
            self.send(conn, refusal);
            return;
        }
        let user_id = state.user_id;
        match change(&self.doc, user_id) {
            Ok(Some(update)) => {
                self.authors.insert(user_id);
                self.pending.push(update.clone());
                self.broadcast(None, protocol::sync_update(update));
            }
            Ok(None) => {}
            Err(error) => {
                let refusal = protocol::event(&ServerEvent::Error {
                    code: "bad_suggestion",
                    message: error.to_string(),
                });
                self.send(conn, refusal);
            }
        }
    }

    fn awareness(&mut self, conn: ConnId, update: AwarenessUpdate) {
        let Some(state) = self.conns.get_mut(&conn) else {
            return;
        };
        let mut accepted = HashMap::new();
        for (client, entry) in update.clients {
            let key = client.get();
            if let Some(current) = self.presence.get(&key) {
                let removal = entry.clock == current.clock && &*entry.json == "null";
                if current.conn != conn || (entry.clock <= current.clock && !removal) {
                    continue;
                }
            }
            if entry.json.len() > protocol::MAX_AWARENESS_STATE_BYTES {
                continue;
            }
            if &*entry.json == "null" {
                self.presence.remove(&key);
                state.clients.remove(&key);
            } else {
                if !state.clients.contains(&key)
                    && state.clients.len() >= protocol::MAX_AWARENESS_CLIENTS
                {
                    continue;
                }
                state.clients.insert(key);
                self.presence.insert(
                    key,
                    Presence {
                        clock: entry.clock,
                        json: entry.json.clone(),
                        conn,
                    },
                );
            }
            accepted.insert(client, entry);
        }
        if !accepted.is_empty() {
            let frame = protocol::awareness(AwarenessUpdate { clients: accepted });
            self.broadcast(Some(conn), frame);
        }
    }

    fn full_awareness(&self) -> AwarenessUpdate {
        AwarenessUpdate {
            clients: self
                .presence
                .iter()
                .map(|(key, p)| {
                    (
                        ClientID::new(*key),
                        AwarenessUpdateEntry {
                            clock: p.clock,
                            json: p.json.clone(),
                        },
                    )
                })
                .collect(),
        }
    }

    fn send(&mut self, conn: ConnId, frame: Vec<u8>) {
        let failed = self
            .conns
            .get(&conn)
            .is_some_and(|c| c.outbox.try_send(Outgoing::Frame(frame)).is_err());
        if failed && let Some(frame) = self.drop_conn(conn, None) {
            self.broadcast(None, frame);
        }
    }

    /// Sends a frame to every socket but `except`. Sockets that cannot keep
    /// up are dropped, and their presence removal is sent in turn.
    fn broadcast(&mut self, except: Option<ConnId>, frame: Vec<u8>) {
        let mut queue = vec![(except, frame)];
        while let Some((except, frame)) = queue.pop() {
            let dead: Vec<ConnId> = self
                .conns
                .iter()
                .filter(|(id, _)| Some(**id) != except)
                .filter(|(_, c)| c.outbox.try_send(Outgoing::Frame(frame.clone())).is_err())
                .map(|(id, _)| *id)
                .collect();
            for id in dead {
                if let Some(removal) = self.drop_conn(id, Some((close::TOO_SLOW, "too slow"))) {
                    queue.push((None, removal));
                }
            }
        }
    }

    fn kick(&mut self, conn: ConnId, code: u16, reason: &'static str) {
        if let Some(frame) = self.drop_conn(conn, Some((code, reason))) {
            self.broadcast(None, frame);
        }
    }

    /// Removes a socket and its presence. Returns the presence removal to
    /// broadcast, if it had any.
    fn drop_conn(&mut self, conn: ConnId, close: Option<(u16, &'static str)>) -> Option<Vec<u8>> {
        let state = self.conns.remove(&conn)?;
        if let Some((code, reason)) = close {
            let _ = state.outbox.try_send(Outgoing::Close(code, reason));
        }
        if self.conns.is_empty() {
            self.empty_since = Some(Instant::now());
        }
        let mut removed = HashMap::new();
        for key in state.clients {
            if let Some(p) = self.presence.remove(&key) {
                removed.insert(
                    ClientID::new(key),
                    AwarenessUpdateEntry {
                        clock: p.clock + 1,
                        json: Arc::from("null"),
                    },
                );
            }
        }
        (!removed.is_empty()).then(|| protocol::awareness(AwarenessUpdate { clients: removed }))
    }

    fn close_all(&mut self, code: u16, reason: &'static str) {
        for (_, state) in self.conns.drain() {
            let _ = state.outbox.try_send(Outgoing::Close(code, reason));
        }
        self.presence.clear();
    }

    /// Looks up the current access of connected users off the room task
    /// and reports back with [`Command::Access`].
    fn recheck(&self, user_id: Option<Uuid>) {
        let users: HashSet<Uuid> = self
            .conns
            .values()
            .map(|c| c.user_id)
            .filter(|u| user_id.is_none_or(|target| target == *u))
            .collect();
        if users.is_empty() {
            return;
        }
        let db = self.hub.db.clone();
        let project_id = self.project_id;
        let me = self.me.clone();
        tokio::spawn(async move {
            for user_id in users {
                let role = match current_role(&db, project_id, user_id).await {
                    Ok(role) => role,
                    Err(error) => {
                        tracing::warn!(%error, %project_id, "could not recheck collab access");
                        continue;
                    }
                };
                let Some(room) = me.upgrade() else { return };
                let _ = room.send(Command::Access { user_id, role }).await;
            }
        });
    }

    fn apply_access(&mut self, user_id: Uuid, role: Option<ProjectRole>) {
        let conns: Vec<ConnId> = self
            .conns
            .iter()
            .filter(|(_, c)| c.user_id == user_id)
            .map(|(id, _)| *id)
            .collect();
        for conn in conns {
            match role {
                None => {
                    let notice = protocol::event(&ServerEvent::Error {
                        code: "forbidden",
                        message: "you no longer have access to this project".into(),
                    });
                    self.send(conn, notice);
                    self.kick(conn, close::FORBIDDEN, "access revoked");
                }
                Some(role) => {
                    let Some(state) = self.conns.get_mut(&conn) else {
                        continue;
                    };
                    if state.role != role {
                        state.role = role;
                        state.warned = false;
                        let event = protocol::event(&ServerEvent::Role {
                            role,
                            read_only: !role.can_edit(),
                        });
                        self.send(conn, event);
                    }
                }
            }
        }
    }

    /// Applies log rows written by other origins (the REST API, other
    /// servers) that this room has not seen.
    async fn pull_external(&mut self) {
        let rows = match self
            .hub
            .db
            .collab()
            .recent_foreign(
                self.project_id,
                self.cursor,
                FOREIGN_WINDOW_SECS,
                &self.hub.origin,
            )
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error, project_id = %self.project_id, "could not read outside updates");
                return;
            }
        };
        for (id, data) in rows {
            self.cursor = self.cursor.max(id);
            if !self.in_log.insert(id) {
                continue;
            }
            let applied = Update::decode_v1(&data)
                .map_err(|e| e.to_string())
                .and_then(|u| {
                    self.doc
                        .transact_mut()
                        .apply_update(u)
                        .map_err(|e| e.to_string())
                });
            match applied {
                Ok(()) => self.broadcast(None, protocol::sync_update(data)),
                Err(error) => {
                    tracing::error!(%error, id, project_id = %self.project_id, "bad update in the log");
                }
            }
        }
    }

    /// Writes pending edits to the log as one merged row.
    async fn flush(&mut self) -> bool {
        if self.pending.is_empty() {
            return true;
        }
        let rows = match yrs::merge_updates_v1(&self.pending) {
            Ok(merged) => vec![merged],
            Err(_) => self.pending.clone(),
        };
        let mut written = Vec::with_capacity(rows.len());
        for row in &rows {
            match self
                .hub
                .db
                .collab()
                .append(self.project_id, std::slice::from_ref(row), &self.hub.origin)
                .await
            {
                Ok(id) => written.push(id),
                Err(error) => {
                    tracing::error!(%error, project_id = %self.project_id, "could not save edits");
                    // Rows written so far hold a prefix of the batch; the
                    // whole batch is retried, which is harmless because
                    // updates are idempotent.
                    self.note_written(written);
                    return false;
                }
            }
        }
        self.note_written(written);
        self.pending.clear();
        let authors: Vec<Uuid> = self.authors.drain().collect();
        if let Err(error) = self
            .hub
            .db
            .history()
            .note_edit(self.project_id, &authors)
            .await
        {
            tracing::warn!(%error, project_id = %self.project_id, "could not record who edited");
        }
        true
    }

    fn note_written(&mut self, ids: Vec<i64>) {
        for id in ids {
            self.cursor = self.cursor.max(id);
            self.in_log.insert(id);
        }
    }

    /// Folds every log row this room has applied into the snapshot.
    async fn compact(&mut self) {
        if self.in_log.is_empty() {
            return;
        }
        let merged: Vec<i64> = self.in_log.iter().copied().collect();
        let state = text::encode_state(&self.doc);
        let result = self
            .hub
            .db
            .collab()
            .compact(self.project_id, &merged, move |current| {
                Some(match current {
                    Some(current) => {
                        yrs::merge_updates_v1([current, state.as_slice()]).unwrap_or(state)
                    }
                    None => state,
                })
            })
            .await;
        match result {
            Ok(_) => {
                for id in merged {
                    self.in_log.remove(&id);
                }
            }
            Err(DbError::Sqlx(sqlx::Error::Database(error)))
                if error.is_foreign_key_violation() =>
            {
                // The project was deleted.
            }
            Err(error) => {
                tracing::error!(%error, project_id = %self.project_id, "could not compact the log");
            }
        }
    }

    /// Saves everything before the room unloads.
    async fn persist_all(&mut self) {
        for attempt in 0..5u32 {
            if self.flush().await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200 * u64::from(attempt + 1))).await;
        }
        if !self.pending.is_empty() {
            tracing::error!(project_id = %self.project_id, "unsaved edits lost while unloading");
        }
        self.compact().await;
    }
}

async fn load(db: &Db, project_id: Uuid) -> Result<(Doc, Vec<i64>), crate::CollabError> {
    let stored = db.collab().load(project_id).await?;
    let doc = text::load(
        stored.snapshot.as_deref(),
        stored.updates.iter().map(|(_, d)| d.as_slice()),
    )?;
    Ok((doc, stored.update_ids()))
}

/// A user's role on a project now, or `None` when they are not a member,
/// are banned, or the project is gone.
pub(crate) async fn current_role(
    db: &Db,
    project_id: Uuid,
    user_id: Uuid,
) -> Result<Option<ProjectRole>, DbError> {
    match db.users().by_id(user_id).await {
        Ok(user) if user.is_banned() => return Ok(None),
        Ok(_) => {}
        Err(DbError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error),
    }
    match db.projects().for_member(project_id, user_id).await {
        Ok(project) => Ok(Some(project.role.into())),
        Err(DbError::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Answers whatever is still queued after the room stopped: joins are told
/// to retry, shutdowns are acknowledged.
async fn drain(rx: &mut mpsc::Receiver<Command>) {
    rx.close();
    while let Some(command) = rx.recv().await {
        match command {
            Command::Join { reply, .. } => {
                let _ = reply.send(false);
            }
            Command::Shutdown { done } => {
                let _ = done.send(());
            }
            _ => {}
        }
    }
}
