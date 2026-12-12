//! Fair sharing between accounts and the choice of a worker.
//!
//! Accounts (workspaces) take turns by deficit round robin: each turn adds
//! the account's plan weight to its credit, and starting a compile costs
//! [`COST`]. An account with weight 4 therefore starts four compiles for
//! every one of an account with weight 1 while both have work waiting, and
//! an account alone in the queue gets every slot.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use texink_db::compiles::Candidate;
use uuid::Uuid;

/// Credit one compile costs.
pub const COST: i64 = 4;

#[derive(Debug, Default)]
pub struct Drr {
    order: VecDeque<Uuid>,
    deficit: HashMap<Uuid, i64>,
}

impl Drr {
    /// Picks the next compile among `candidates` (oldest first). `ready`
    /// tells whether a candidate can start now; accounts with no ready
    /// candidate lose their turn and their credit, as in DRR an account
    /// whose queue is empty does.
    pub fn pick<'a>(
        &mut self,
        candidates: &'a [Candidate],
        mut ready: impl FnMut(&Candidate) -> bool,
    ) -> Option<&'a Candidate> {
        let mut first: HashMap<Uuid, &'a Candidate> = HashMap::new();
        for candidate in candidates {
            if !first.contains_key(&candidate.workspace_id) && ready(candidate) {
                first.insert(candidate.workspace_id, candidate);
            }
        }
        self.order.retain(|w| first.contains_key(w));
        self.deficit.retain(|w, _| first.contains_key(w));
        // New accounts join at the back, oldest compile first.
        let mut joining: Vec<&Candidate> = first
            .values()
            .filter(|c| !self.deficit.contains_key(&c.workspace_id))
            .copied()
            .collect();
        joining.sort_by_key(|c| (c.queued_at, c.id));
        for candidate in joining {
            self.order.push_back(candidate.workspace_id);
            self.deficit.insert(candidate.workspace_id, 0);
        }

        // Weights are at least 1, so every account reaches COST within
        // COST rounds.
        let rounds = (COST as usize + 1) * self.order.len() + 1;
        for _ in 0..rounds {
            let workspace = *self.order.front()?;
            let candidate = first.get(&workspace)?;
            let credit = self.deficit.entry(workspace).or_insert(0);
            if *credit >= COST {
                *credit -= COST;
                if *credit < COST {
                    self.order.rotate_left(1);
                }
                return Some(candidate);
            }
            *credit += i64::from(candidate.weight.max(1));
            if *credit < COST {
                self.order.rotate_left(1);
            }
        }
        None
    }
}

/// A connected worker as the scheduler sees it.
#[derive(Debug, Clone)]
pub struct WorkerView {
    pub id: Uuid,
    pub name: String,
    pub slots: u32,
    pub running: u32,
    pub draining: bool,
    /// The worker reported a warm cache for the project in question.
    pub has_cache: bool,
}

impl WorkerView {
    fn free(&self) -> bool {
        !self.draining && self.running < self.slots
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Worker(Uuid),
    /// The worker that built the project last is busy; wait for it a
    /// little rather than rebuild from scratch elsewhere.
    Wait,
    /// No worker has a free slot.
    Full,
}

/// Picks a worker for a compile of a project last built by `affinity`,
/// queued for `waited`.
pub fn choose_worker(
    workers: &[WorkerView],
    affinity: Option<&str>,
    waited: Duration,
    affinity_wait: Duration,
) -> Choice {
    let free: Vec<&WorkerView> = workers.iter().filter(|w| w.free()).collect();
    if let Some(name) = affinity {
        if let Some(warm) = free.iter().find(|w| w.name == name) {
            return Choice::Worker(warm.id);
        }
        let busy = workers.iter().any(|w| w.name == name && !w.draining);
        if busy && waited < affinity_wait && !free.is_empty() {
            return Choice::Wait;
        }
    }
    free.iter()
        .min_by(|a, b| {
            // Warm cache first, then the lowest share of slots in use.
            let load = |w: &WorkerView| u64::from(w.running) * 1000 / u64::from(w.slots.max(1));
            (!a.has_cache, load(a), &a.name).cmp(&(!b.has_cache, load(b), &b.name))
        })
        .map_or(Choice::Full, |w| Choice::Worker(w.id))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use time::OffsetDateTime;

    use super::*;

    fn candidate(workspace: Uuid, weight: i32, n: i64) -> Candidate {
        Candidate {
            id: Uuid::now_v7(),
            project_id: Uuid::now_v7(),
            workspace_id: workspace,
            weight,
            queued_at: OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(n),
            affinity: None,
        }
    }

    /// Runs `picks` rounds where each pick removes the started compile, and
    /// counts starts per account.
    fn simulate(mut queue: Vec<Candidate>, picks: usize) -> HashMap<Uuid, usize> {
        let mut drr = Drr::default();
        let mut started = HashMap::new();
        for _ in 0..picks {
            let Some(picked) = drr.pick(&queue, |_| true).cloned() else {
                break;
            };
            *started.entry(picked.workspace_id).or_insert(0) += 1;
            queue.retain(|c| c.id != picked.id);
        }
        started
    }

    #[test]
    fn shares_follow_weights() {
        let (heavy, light) = (Uuid::now_v7(), Uuid::now_v7());
        let mut queue = Vec::new();
        for n in 0..100 {
            queue.push(candidate(light, 1, n));
            queue.push(candidate(heavy, 4, 1000 + n));
        }
        let started = simulate(queue, 50);
        assert_eq!(started[&heavy], 40);
        assert_eq!(started[&light], 10);
    }

    #[test]
    fn equal_weights_alternate_despite_queue_order() {
        let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
        // A queued 30 compiles before B queued any.
        let mut queue: Vec<Candidate> = (0..30).map(|n| candidate(a, 2, n)).collect();
        queue.extend((0..30).map(|n| candidate(b, 2, 100 + n)));
        let started = simulate(queue, 20);
        assert_eq!(started[&a], 10);
        assert_eq!(started[&b], 10);
    }

    #[test]
    fn a_lone_account_gets_every_start() {
        let a = Uuid::now_v7();
        let queue: Vec<Candidate> = (0..5).map(|n| candidate(a, 1, n)).collect();
        assert_eq!(simulate(queue, 10)[&a], 5);
    }

    #[test]
    fn unready_candidates_are_skipped() {
        let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
        let blocked = candidate(a, 8, 0);
        let open = candidate(b, 1, 1);
        let queue = vec![blocked.clone(), open.clone()];
        let mut drr = Drr::default();
        let picked = drr.pick(&queue, |c| c.id != blocked.id).unwrap();
        assert_eq!(picked.id, open.id);
        assert!(drr.pick(&queue, |_| false).is_none());
    }

    fn worker(name: &str, slots: u32, running: u32) -> WorkerView {
        WorkerView {
            id: Uuid::now_v7(),
            name: name.into(),
            slots,
            running,
            draining: false,
            has_cache: false,
        }
    }

    #[test]
    fn worker_choice() {
        let wait = Duration::from_secs(3);
        let a = worker("a", 2, 1);
        let b = worker("b", 2, 0);
        let busy = worker("warm", 1, 1);
        let workers = vec![a.clone(), b.clone(), busy.clone()];
        // Least loaded without affinity.
        assert_eq!(
            choose_worker(&workers, None, Duration::ZERO, wait),
            Choice::Worker(b.id)
        );
        // Affinity wins when free.
        assert_eq!(
            choose_worker(&workers, Some("a"), Duration::ZERO, wait),
            Choice::Worker(a.id)
        );
        // A busy warm worker is waited for, then given up on.
        assert_eq!(
            choose_worker(&workers, Some("warm"), Duration::from_secs(1), wait),
            Choice::Wait
        );
        assert_eq!(
            choose_worker(&workers, Some("warm"), Duration::from_secs(5), wait),
            Choice::Worker(b.id)
        );
        // A worker that reported the project's cache beats a lighter one.
        let mut cached = a.clone();
        cached.has_cache = true;
        assert_eq!(
            choose_worker(&[cached.clone(), b.clone()], None, Duration::ZERO, wait),
            Choice::Worker(cached.id)
        );
        // Full and draining workers take nothing.
        let mut draining = b.clone();
        draining.draining = true;
        assert_eq!(
            choose_worker(&[busy, draining], None, Duration::ZERO, wait),
            Choice::Full
        );
    }
}
