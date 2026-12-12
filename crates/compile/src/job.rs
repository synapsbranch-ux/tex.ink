//! Turns a claimed compile into the job a worker runs, and a worker's
//! result into what is stored.

use std::time::Duration;

use serde_json::Value;
use texink_contracts::worker::{
    Engine, Job, JobResult, ManifestFile, Outcome, OutputTargets, Presigned,
};
use texink_db::compiles::{Compile, CompileState, ManifestEntry};
use texink_latex_log::{Entry, LatexOptions};
use texink_storage::{BlobHash, OutputKind, PresignedRequest, Storage, StorageError};

/// Logs larger than this are not parsed (TeX runaway output).
const MAX_PARSED_LOG: usize = 16 * 1024 * 1024;

/// How long the presigned URLs of a job stay valid beyond its time limit.
const URL_MARGIN: Duration = Duration::from_secs(600);

#[derive(Debug, thiserror::Error)]
pub(crate) enum JobError {
    #[error("unreadable manifest: {0}")]
    Manifest(serde_json::Error),
    #[error("storage: {0}")]
    Storage(StorageError),
}

fn presigned(request: PresignedRequest) -> Presigned {
    Presigned {
        url: request.url,
        headers: request.headers,
    }
}

pub(crate) fn engine(name: &str) -> Engine {
    match name {
        "xelatex" => Engine::Xelatex,
        "lualatex" => Engine::Lualatex,
        "latex" => Engine::Latex,
        _ => Engine::Pdflatex,
    }
}

pub(crate) async fn build(storage: &Storage, compile: &Compile) -> Result<Job, JobError> {
    let entries: Vec<ManifestEntry> =
        serde_json::from_value(compile.manifest.clone()).map_err(JobError::Manifest)?;
    let timeout = Duration::from_secs(compile.timeout_secs.max(1) as u64);
    let ttl = timeout + URL_MARGIN;
    let mut files = Vec::with_capacity(entries.len());
    for entry in entries {
        let hash = BlobHash::parse(&entry.hash).map_err(JobError::Storage)?;
        let url = storage
            .presign_get(&hash, ttl)
            .await
            .map_err(JobError::Storage)?;
        files.push(ManifestFile {
            path: entry.path,
            hash: entry.hash,
            size: entry.size.max(0) as u64,
            get: Presigned {
                url,
                headers: Vec::new(),
            },
        });
    }
    let put = |kind| storage.presign_output_put(compile.id, kind, ttl);
    let outputs = OutputTargets {
        pdf: presigned(put(OutputKind::Pdf).await.map_err(JobError::Storage)?),
        synctex: presigned(put(OutputKind::Synctex).await.map_err(JobError::Storage)?),
        log: presigned(put(OutputKind::Log).await.map_err(JobError::Storage)?),
        blg: presigned(put(OutputKind::Blg).await.map_err(JobError::Storage)?),
    };
    Ok(Job {
        job_id: compile.id,
        project_id: compile.project_id,
        engine: engine(&compile.engine),
        main_file: compile.main_file.clone(),
        files,
        outputs,
        timeout_secs: timeout.as_secs(),
        clean: compile.clean,
    })
}

pub(crate) fn state_of(outcome: Outcome) -> CompileState {
    match outcome {
        Outcome::Success => CompileState::Succeeded,
        Outcome::Failure => CompileState::Failed,
        Outcome::Timeout => CompileState::TimedOut,
        Outcome::Stopped => CompileState::Stopped,
        Outcome::Error => CompileState::Errored,
    }
}

async fn read_output(storage: &Storage, compile: uuid::Uuid, kind: OutputKind) -> Option<String> {
    match storage.get_output(compile, kind).await {
        Ok(bytes) if bytes.len() <= MAX_PARSED_LOG => {
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        Ok(_) => None,
        Err(error) => {
            tracing::warn!(%error, %compile, kind = kind.name(), "could not read a compile log");
            None
        }
    }
}

/// Problems found in the uploaded logs, sorted for display.
pub(crate) async fn entries(storage: &Storage, result: &JobResult) -> Value {
    let log = match result.produced.log {
        Some(_) => read_output(storage, result.job_id, OutputKind::Log).await,
        None => None,
    };
    let blg = match result.produced.blg {
        Some(_) => read_output(storage, result.job_id, OutputKind::Blg).await,
        None => None,
    };
    let parsed = tokio::task::spawn_blocking(move || parse(log.as_deref(), blg.as_deref())).await;
    match parsed {
        Ok(entries) => serde_json::to_value(entries).unwrap_or(Value::Array(Vec::new())),
        Err(_) => Value::Array(Vec::new()),
    }
}

pub(crate) fn parse(log: Option<&str>, blg: Option<&str>) -> Vec<Entry> {
    let mut entries = Vec::new();
    if let Some(log) = log {
        // Workers raise max_print_line, so log lines are not wrapped.
        entries.extend(texink_latex_log::parse_latex_with(
            log,
            LatexOptions { wrap_width: None },
        ));
    }
    if let Some(blg) = blg {
        let head: String = blg.chars().take(400).collect();
        if head.contains("biber") || head.contains("Biber") {
            entries.extend(texink_latex_log::parse_biber(blg));
        } else {
            entries.extend(texink_latex_log::parse_bibtex(blg));
        }
    }
    texink_latex_log::sorted(entries)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn logs_are_parsed_and_merged() {
        let log = "./main.tex:3: Undefined control sequence.\nl.3 \\foo\n";
        let blg =
            "This is BibTeX, Version 0.99d\nWarning--I didn't find a database entry for \"x\"\n";
        let entries = parse(Some(log), Some(blg));
        assert!(entries.len() >= 2, "{entries:?}");
        assert_eq!(engine("xelatex"), Engine::Xelatex);
        assert_eq!(state_of(Outcome::Timeout), CompileState::TimedOut);
    }
}
