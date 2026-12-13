//! Workers connected to this server and the jobs each one runs.

use std::collections::{HashMap, HashSet};

use texink_contracts::worker::ServerMessage;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::fair::WorkerView;

pub(crate) struct Connected {
    pub name: String,
    /// Sandbox tier the worker reported, for the admin console.
    pub tier: String,
    pub slots: u32,
    pub running: HashSet<Uuid>,
    /// Projects the worker had cached when it connected or built since.
    pub cached: HashSet<Uuid>,
    pub draining: bool,
    pub tx: mpsc::UnboundedSender<ServerMessage>,
}

#[derive(Default)]
pub(crate) struct Registry {
    workers: HashMap<Uuid, Connected>,
    /// Job (compile id) to the worker connection running it.
    jobs: HashMap<Uuid, Uuid>,
}

impl Registry {
    pub fn add(&mut self, id: Uuid, worker: Connected) {
        self.workers.insert(id, worker);
    }

    /// Forgets a worker and returns the jobs it was running.
    pub fn remove(&mut self, id: Uuid) -> Vec<Uuid> {
        let Some(worker) = self.workers.remove(&id) else {
            return Vec::new();
        };
        for job in &worker.running {
            self.jobs.remove(job);
        }
        worker.running.into_iter().collect()
    }

    /// Every worker as the admin console shows it: (id, name, tier, slots,
    /// running, draining).
    pub fn presence(&self) -> Vec<(Uuid, String, String, u32, u32, bool)> {
        self.workers
            .iter()
            .map(|(id, w)| {
                (
                    *id,
                    w.name.clone(),
                    w.tier.clone(),
                    w.slots,
                    w.running.len() as u32,
                    w.draining,
                )
            })
            .collect()
    }

    pub fn has_free_slot(&self) -> bool {
        self.workers
            .values()
            .any(|w| !w.draining && (w.running.len() as u32) < w.slots)
    }

    pub fn views(&self, project_id: Uuid) -> Vec<WorkerView> {
        self.workers
            .iter()
            .map(|(id, w)| WorkerView {
                id: *id,
                name: w.name.clone(),
                slots: w.slots,
                running: w.running.len() as u32,
                draining: w.draining,
                has_cache: w.cached.contains(&project_id),
            })
            .collect()
    }

    pub fn name(&self, id: Uuid) -> Option<&str> {
        self.workers.get(&id).map(|w| w.name.as_str())
    }

    /// Hands a job to a worker. `false` when the worker is gone.
    pub fn assign(&mut self, worker_id: Uuid, job_id: Uuid, message: ServerMessage) -> bool {
        let Some(worker) = self.workers.get_mut(&worker_id) else {
            return false;
        };
        if worker.tx.send(message).is_err() {
            return false;
        }
        worker.running.insert(job_id);
        self.jobs.insert(job_id, worker_id);
        true
    }

    /// Ends a job on a worker. `false` when that worker was not running it.
    pub fn release(&mut self, worker_id: Uuid, job_id: Uuid, project_id: Option<Uuid>) -> bool {
        if self.jobs.get(&job_id) != Some(&worker_id) {
            return false;
        }
        self.jobs.remove(&job_id);
        if let Some(worker) = self.workers.get_mut(&worker_id) {
            worker.running.remove(&job_id);
            if let Some(project_id) = project_id {
                worker.cached.insert(project_id);
            }
        }
        true
    }

    /// Sends a message to the worker running a job, if it is here.
    pub fn send_to_runner(&self, job_id: Uuid, message: ServerMessage) -> bool {
        self.jobs
            .get(&job_id)
            .and_then(|w| self.workers.get(w))
            .is_some_and(|w| w.tx.send(message).is_ok())
    }

    /// Jobs running on this server's workers.
    pub fn local_jobs(&self) -> Vec<Uuid> {
        self.jobs.keys().copied().collect()
    }

    /// Closes every worker connection by dropping its sender.
    pub fn clear(&mut self) -> Vec<Uuid> {
        let jobs = self.local_jobs();
        self.workers.clear();
        self.jobs.clear();
        jobs
    }
}
