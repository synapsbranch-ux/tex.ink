//! One compile: sync the project's files, run `latexmk` in the sandbox,
//! upload what it produced.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;
use texink_contracts::worker::{Engine, Job, JobResult, Outcome, Presigned, Produced};
use tokio_util::sync::CancellationToken;

use crate::sandbox::{Lease, Sandbox};
use crate::workspace::{ProjectCache, request, safe_path};

/// Largest output uploaded.
const MAX_OUTPUT_BYTES: u64 = 512 << 20;

static PAGES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Output written on .*? \((\d+) pages?").unwrap_or_else(|e| panic!("{e}"))
});

pub struct Builder<'a> {
    pub sandbox: &'a Sandbox,
    pub http: &'a reqwest::Client,
    pub cache_dir: &'a Path,
}

impl Builder<'_> {
    pub async fn run(&self, job: &Job, cancel: &CancellationToken) -> JobResult {
        let started = Instant::now();
        let mut result = JobResult {
            job_id: job.job_id,
            outcome: Outcome::Error,
            duration_ms: 0,
            produced: Produced::default(),
            pages: None,
            fetched: 0,
            detail: None,
        };
        match self.build(job, cancel, &mut result).await {
            Ok(outcome) => result.outcome = outcome,
            Err(detail) => {
                result.outcome = Outcome::Error;
                result.detail = Some(detail);
            }
        }
        result.duration_ms = started.elapsed().as_millis() as u64;
        result
    }

    async fn build(
        &self,
        job: &Job,
        cancel: &CancellationToken,
        result: &mut JobResult,
    ) -> Result<Outcome, String> {
        let cache = ProjectCache::new(self.cache_dir, job.project_id);
        if job.clean {
            cache.clear().map_err(|e| e.to_string())?;
        }
        result.fetched = cache
            .sync(self.http, &job.files)
            .await
            .map_err(|e| e.to_string())?;
        let main = safe_path(&job.main_file).map_err(|e| e.to_string())?;
        let project = cache.files();
        let main_path = project.join(&main);
        if !main_path.is_file() {
            return Err(format!(
                "main document {} is not in the project",
                job.main_file
            ));
        }
        let workdir = main_path.parent().unwrap_or(&project).to_path_buf();
        let stem = main
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("main document has no name")?
            .to_owned();
        let outputs = Outputs::new(&workdir, &stem);
        // Never report a PDF from an earlier build as this one's.
        outputs.remove_all();
        let lease = self
            .sandbox
            .prepare(self.cache_dir, &project)
            .map_err(|e| e.to_string())?;
        let outcome = self
            .compile(job, cancel, &lease, &main, &workdir, &outputs)
            .await;
        if let Err(error) = self.sandbox.release(lease) {
            tracing::warn!(%error, project = %job.project_id, "could not reclaim the project directory");
        }
        let outcome = outcome?;

        // The log is useful whatever happened; the PDF only on success.
        result.produced.log = self.upload(&outputs.log, &job.outputs.log).await?;
        result.produced.blg = self.upload(&outputs.blg, &job.outputs.blg).await?;
        if outcome == Outcome::Success {
            result.produced.pdf = self.upload(&outputs.pdf, &job.outputs.pdf).await?;
            result.produced.synctex = self.upload(&outputs.synctex, &job.outputs.synctex).await?;
            result.pages = std::fs::read(&outputs.log).ok().and_then(|log| {
                let log = String::from_utf8_lossy(&log);
                PAGES
                    .captures_iter(&log)
                    .last()
                    .and_then(|caps| caps[1].parse().ok())
            });
        }
        Ok(outcome)
    }

    /// Uploads `path` if it exists. Returns its size.
    /// Runs latexmk for a prepared project until it ends, times out or is
    /// stopped.
    async fn compile(
        &self,
        job: &Job,
        cancel: &CancellationToken,
        lease: &Lease,
        main: &Path,
        workdir: &Path,
        outputs: &Outputs,
    ) -> Result<Outcome, String> {
        let file_name = main
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("main document has no name")?
            .to_owned();
        let mut command = self
            .sandbox
            .command(
                lease,
                workdir,
                "latexmk",
                &latexmk_args(job.engine, &file_name),
                &tex_env(),
            )
            .map_err(|e| format!("could not prepare the sandbox: {e}"))?;
        command.stdout(std::process::Stdio::null());
        command.stderr(std::process::Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| format!("could not start latexmk: {e}"))?;
        let pid = child.id();
        let limit = Duration::from_secs(job.timeout_secs.max(1));
        let outcome = tokio::select! {
            status = child.wait() => match status {
                Ok(_) if outputs.pdf.is_file() => Outcome::Success,
                Ok(_) => Outcome::Failure,
                Err(e) => return Err(e.to_string()),
            },
            () = tokio::time::sleep(limit) => {
                kill_group(pid).await;
                let _ = child.start_kill();
                let _ = child.wait().await;
                Outcome::Timeout
            },
            () = cancel.cancelled() => {
                kill_group(pid).await;
                let _ = child.start_kill();
                let _ = child.wait().await;
                Outcome::Stopped
            },
        };
        Ok(outcome)
    }

    async fn upload(&self, path: &Path, target: &Presigned) -> Result<Option<u64>, String> {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return Ok(None);
        };
        if !meta.is_file() {
            return Ok(None);
        }
        if meta.len() > MAX_OUTPUT_BYTES {
            return Err(format!(
                "{} is larger than {} MiB",
                path.display(),
                MAX_OUTPUT_BYTES >> 20
            ));
        }
        let data = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
        let size = data.len() as u64;
        let response = request(self.http.put(&target.url), target)
            .body(data)
            .send()
            .await
            .map_err(|e| format!("upload failed: {e}"))?;
        if !response.status().is_success() {
            return Err(format!("upload failed: HTTP {}", response.status()));
        }
        Ok(Some(size))
    }
}

struct Outputs {
    pdf: PathBuf,
    synctex: PathBuf,
    log: PathBuf,
    blg: PathBuf,
    /// latexmk's record of the last run. It says "up to date" from this
    /// record alone, even with the PDF gone, so it is removed too: every
    /// build runs the engine at least once.
    fdb: PathBuf,
}

impl Outputs {
    fn new(dir: &Path, stem: &str) -> Self {
        Self {
            pdf: dir.join(format!("{stem}.pdf")),
            synctex: dir.join(format!("{stem}.synctex.gz")),
            log: dir.join(format!("{stem}.log")),
            blg: dir.join(format!("{stem}.blg")),
            fdb: dir.join(format!("{stem}.fdb_latexmk")),
        }
    }

    fn remove_all(&self) {
        for path in [&self.pdf, &self.synctex, &self.log, &self.blg, &self.fdb] {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn latexmk_args(engine: Engine, main: &str) -> Vec<String> {
    let engine = match engine {
        Engine::Pdflatex => "-pdf",
        Engine::Xelatex => "-xelatex",
        Engine::Lualatex => "-lualatex",
        Engine::Latex => "-pdfdvi",
    };
    [
        // Project latexmkrc files are Perl: never run them.
        "-norc",
        engine,
        "-interaction=nonstopmode",
        "-file-line-error",
        "-synctex=1",
        // Keep going after errors, so the log lists all of them and a PDF
        // is produced when LaTeX can.
        "-f",
        "-latexoption=-no-shell-escape",
        main,
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

/// TeX settings for every build: no shell escape, writes only inside the
/// project, unwrapped log lines, caches in the sandbox's temporary space.
fn tex_env() -> Vec<(&'static str, String)> {
    vec![
        ("shell_escape", "f".into()),
        ("openout_any", "p".into()),
        ("openin_any", "p".into()),
        ("max_print_line", "10000".into()),
        ("error_line", "254".into()),
        ("half_error_line", "238".into()),
        ("TEXMFVAR", "/tmp/texmf-var".into()),
        ("TEXMFCONFIG", "/tmp/texmf-config".into()),
    ]
}

/// Kills a build and everything it started: its process group, and (with
/// bubblewrap) the sandbox, which dies with its parent.
async fn kill_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        let _ = tokio::process::Command::new("kill")
            .args(["-s", "KILL", "--", &format!("-{pid}")])
            .status()
            .await;
    }
}
