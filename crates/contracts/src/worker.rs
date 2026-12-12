//! Messages between the server and compile workers, as JSON text frames on
//! the worker WebSocket. The worker dials out to the server with its worker
//! key; it holds no database access and no storage keys, only the
//! presigned URLs each job carries.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Protocol version; the server refuses workers that speak another.
pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Pdflatex,
    Xelatex,
    Lualatex,
    /// `latex` then `dvipdfmx`.
    Latex,
}

/// How strongly a worker isolates compiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxTier {
    /// Process isolation by UID, rlimits and file permissions.
    Plain,
    /// Namespaces (bubblewrap) with rlimits.
    Namespaces,
    /// One gVisor sandbox per job.
    Gvisor,
}

/// A presigned request the worker sends as is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presigned {
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

/// One project file. The worker keeps files by project and fetches only
/// those whose hash changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    /// Path relative to the project root, with `/` separators.
    pub path: String,
    /// SHA-256 of the content, hex.
    pub hash: String,
    pub size: u64,
    /// Where to download the content when the worker lacks it.
    pub get: Presigned,
}

/// Where the worker uploads each output, when it is produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputTargets {
    pub pdf: Presigned,
    pub synctex: Presigned,
    pub log: Presigned,
    /// BibTeX or Biber log.
    pub blg: Presigned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub job_id: Uuid,
    pub project_id: Uuid,
    pub engine: Engine,
    /// Main document, relative to the project root.
    pub main_file: String,
    pub files: Vec<ManifestFile>,
    pub outputs: OutputTargets,
    /// Wall-clock limit from the owner's plan.
    pub timeout_secs: u64,
    /// Delete the project's cache before building.
    #[serde(default)]
    pub clean: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Answer to `hello`.
    Welcome {
        worker_id: Uuid,
    },
    Job(Box<Job>),
    /// Stop a running job; the worker reports it as `stopped`.
    Stop {
        job_id: Uuid,
    },
    /// Forget a project's cached files.
    ClearCache {
        project_id: Uuid,
    },
    /// Finish running jobs, take no new ones, then disconnect.
    Drain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// LaTeX produced a PDF (it may still report errors).
    Success,
    /// LaTeX failed without a PDF.
    Failure,
    /// The plan's time limit was reached.
    Timeout,
    Stopped,
    /// The worker could not run the job (download, disk, sandbox).
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Produced {
    pub pdf: Option<u64>,
    pub synctex: Option<u64>,
    pub log: Option<u64>,
    pub blg: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResult {
    pub job_id: Uuid,
    pub outcome: Outcome,
    pub duration_ms: u64,
    /// Sizes of the uploaded outputs.
    pub produced: Produced,
    pub pages: Option<u32>,
    /// Files fetched for this job (the rest came from the cache).
    pub fetched: u32,
    /// For `error`: what went wrong, for operators.
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerMessage {
    Hello {
        protocol: u32,
        /// Stable name chosen by the operator, such as the host name.
        name: String,
        slots: u32,
        tier: SandboxTier,
        /// Projects with a warm cache, so the scheduler can prefer this
        /// worker for them.
        cached_projects: Vec<Uuid>,
    },
    /// The job started running.
    Started {
        job_id: Uuid,
    },
    Finished(Box<JobResult>),
    /// The job was not run (draining, or the worker is full); the server
    /// queues it again.
    Returned {
        job_id: Uuid,
    },
}
