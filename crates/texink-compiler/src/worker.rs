//! The connection to the server: announce the worker, take jobs up to the
//! number of slots, report results, reconnect when the connection drops.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use texink_contracts::worker::{Job, JobResult, PROTOCOL_VERSION, ServerMessage, WorkerMessage};
use tokio::sync::{Mutex, mpsc};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::build::Builder;
use crate::sandbox::Sandbox;
use crate::workspace::{ProjectCache, cached_projects};

/// Path of the worker socket on the server.
pub const WORKER_PATH: &str = "/internal/worker";

#[derive(Clone)]
pub struct WorkerConfig {
    /// Base URL of the server, such as `https://tex.ink`.
    pub server_url: String,
    pub key: String,
    pub name: String,
    pub slots: u32,
    pub cache_dir: PathBuf,
    pub sandbox: Sandbox,
    pub http: reqwest::Client,
}

pub struct Worker {
    config: WorkerConfig,
    /// One build at a time per project cache.
    project_locks: Mutex<HashMap<Uuid, Arc<Mutex<()>>>>,
}

enum Exit {
    /// The server asked to drain, or shutdown was requested; all jobs are
    /// done.
    Done,
    /// The connection dropped.
    Lost(String),
}

impl Worker {
    pub fn new(config: WorkerConfig) -> Arc<Self> {
        Arc::new(Self {
            config,
            project_locks: Mutex::new(HashMap::new()),
        })
    }

    /// Serves the server until `shutdown` fires and running jobs finish, or
    /// the server drains this worker.
    pub async fn run(self: Arc<Self>, shutdown: CancellationToken) {
        let mut backoff = Duration::from_millis(500);
        loop {
            match self.clone().session(&shutdown).await {
                Ok(Exit::Done) => return,
                Ok(Exit::Lost(reason)) | Err(reason) => {
                    tracing::warn!(%reason, "server connection lost");
                }
            }
            if shutdown.is_cancelled() {
                return;
            }
            tokio::select! {
                () = tokio::time::sleep(backoff) => {}
                () = shutdown.cancelled() => return,
            }
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    }

    async fn session(self: Arc<Self>, shutdown: &CancellationToken) -> Result<Exit, String> {
        let base = self
            .config
            .server_url
            .trim_end_matches('/')
            .replacen("https://", "wss://", 1)
            .replacen("http://", "ws://", 1);
        let mut request = format!("{base}{WORKER_PATH}")
            .into_client_request()
            .map_err(|e| e.to_string())?;
        let auth = format!("Bearer {}", self.config.key)
            .parse()
            .map_err(|_| "the worker key is not a valid header value".to_owned())?;
        request.headers_mut().insert("authorization", auth);
        let (socket, _) = tokio_tungstenite::connect_async_with_config(request, None, true)
            .await
            .map_err(|e| e.to_string())?;
        let (mut sink, mut stream) = socket.split();
        let hello = WorkerMessage::Hello {
            protocol: PROTOCOL_VERSION,
            name: self.config.name.clone(),
            slots: self.config.slots,
            tier: self.config.sandbox.tier(),
            cached_projects: cached_projects(&self.config.cache_dir),
        };
        send(&mut sink, &hello).await?;
        tracing::info!(server = %self.config.server_url, "connected");

        let (done_tx, mut done_rx) = mpsc::channel::<JobResult>(64);
        let mut running: HashMap<Uuid, CancellationToken> = HashMap::new();
        let mut draining = false;
        let mut ping = tokio::time::interval(Duration::from_secs(20));
        let exit = loop {
            if draining && running.is_empty() {
                let _ = sink.send(Message::Close(None)).await;
                break Exit::Done;
            }
            tokio::select! {
                message = stream.next() => {
                    let text = match message {
                        Some(Ok(Message::Text(text))) => text,
                        Some(Ok(Message::Close(_))) | None => break Exit::Lost("closed by the server".into()),
                        Some(Err(e)) => break Exit::Lost(e.to_string()),
                        Some(Ok(_)) => continue,
                    };
                    let message: ServerMessage = match serde_json::from_str(&text) {
                        Ok(message) => message,
                        Err(error) => {
                            tracing::warn!(%error, "unreadable server message");
                            continue;
                        }
                    };
                    match message {
                        ServerMessage::Welcome { worker_id } => {
                            tracing::info!(%worker_id, "registered");
                        }
                        ServerMessage::Job(job) => {
                            if draining || running.len() >= self.config.slots as usize {
                                send(&mut sink, &WorkerMessage::Returned { job_id: job.job_id }).await?;
                                continue;
                            }
                            let cancel = CancellationToken::new();
                            running.insert(job.job_id, cancel.clone());
                            send(&mut sink, &WorkerMessage::Started { job_id: job.job_id }).await?;
                            tokio::spawn(self.clone().run_job(*job, cancel, done_tx.clone()));
                        }
                        ServerMessage::Stop { job_id } => {
                            if let Some(cancel) = running.get(&job_id) {
                                cancel.cancel();
                            }
                        }
                        ServerMessage::ClearCache { project_id } => {
                            let lock = self.project_lock(project_id).await;
                            let _guard = lock.lock().await;
                            let cache = ProjectCache::new(&self.config.cache_dir, project_id);
                            if let Err(error) = cache.clear() {
                                tracing::warn!(%error, %project_id, "could not clear the cache");
                            }
                        }
                        ServerMessage::Drain => draining = true,
                    }
                }
                Some(result) = done_rx.recv() => {
                    running.remove(&result.job_id);
                    send(&mut sink, &WorkerMessage::Finished(Box::new(result))).await?;
                }
                () = shutdown.cancelled(), if !draining => {
                    tracing::info!(jobs = running.len(), "shutting down after running jobs");
                    draining = true;
                }
                _ = ping.tick() => {
                    if sink.send(Message::Ping(Default::default())).await.is_err() {
                        break Exit::Lost("ping failed".into());
                    }
                }
            }
        };
        // Jobs of a lost connection are stopped; the server requeues them.
        for cancel in running.values() {
            cancel.cancel();
        }
        Ok(exit)
    }

    async fn project_lock(&self, project_id: Uuid) -> Arc<Mutex<()>> {
        self.project_locks
            .lock()
            .await
            .entry(project_id)
            .or_default()
            .clone()
    }

    async fn run_job(
        self: Arc<Self>,
        job: Job,
        cancel: CancellationToken,
        done: mpsc::Sender<JobResult>,
    ) {
        let lock = self.project_lock(job.project_id).await;
        let _guard = lock.lock().await;
        let builder = Builder {
            sandbox: &self.config.sandbox,
            http: &self.config.http,
            cache_dir: &self.config.cache_dir,
        };
        let result = builder.run(&job, &cancel).await;
        tracing::info!(
            job_id = %job.job_id,
            project_id = %job.project_id,
            outcome = ?result.outcome,
            ms = result.duration_ms,
            fetched = result.fetched,
            "compile finished"
        );
        let _ = done.send(result).await;
    }
}

async fn send<S>(sink: &mut S, message: &WorkerMessage) -> Result<(), String>
where
    S: futures_util::Sink<Message> + Unpin,
    S::Error: std::fmt::Display,
{
    let text = serde_json::to_string(message).map_err(|e| e.to_string())?;
    sink.send(Message::Text(text.into()))
        .await
        .map_err(|e| e.to_string())
}
