#![allow(clippy::unwrap_used)]
//! The runner against a real database.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::json;
use sqlx::PgPool;
use texink_db::Db;
use texink_db::jobs::{JobState, NewJob};
use texink_jobs::{JobError, Runner, RunnerOptions};
use tokio_util::sync::CancellationToken;

fn options(name: &str) -> RunnerOptions {
    let mut options = RunnerOptions::new(name);
    options.base_backoff = Duration::from_millis(50);
    options.max_backoff = Duration::from_millis(200);
    options.poll = Duration::from_millis(50);
    options
}

async fn wait_for(db: &Db, id: uuid::Uuid, state: JobState) -> texink_db::jobs::Job {
    for _ in 0..200 {
        let job = db.jobs().get(id).await.unwrap().unwrap();
        if job.state == state {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("job never reached {state:?}");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn jobs_run_retry_and_die(pool: PgPool) {
    let db = Db::from_pool(pool);
    let flaky_runs = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let runner = {
        let flaky_runs = flaky_runs.clone();
        let seen = seen.clone();
        Runner::builder(db.clone(), options("r1"))
            .handle("echo", move |ctx| {
                let seen = seen.clone();
                async move {
                    seen.lock()
                        .unwrap()
                        .push(ctx.payload["n"].as_i64().unwrap());
                    Ok(())
                }
            })
            .handle("flaky", move |ctx| {
                let runs = flaky_runs.clone();
                async move {
                    runs.fetch_add(1, Ordering::SeqCst);
                    if ctx.attempt < 3 {
                        Err(JobError::retry("not yet"))
                    } else {
                        Ok(())
                    }
                }
            })
            .handle("broken", |_| async { Err(JobError::fatal("bad payload")) })
            .handle("hopeless", |_| async { Err(JobError::retry("still down")) })
            .build()
    };
    let stop = CancellationToken::new();
    let running = tokio::spawn(runner.run(stop.clone()));

    let echo = db
        .jobs()
        .enqueue(NewJob::new("echo", json!({"n": 7})))
        .await
        .unwrap()
        .unwrap();
    let flaky = db
        .jobs()
        .enqueue(NewJob::new("flaky", json!({})))
        .await
        .unwrap()
        .unwrap();
    let broken = db
        .jobs()
        .enqueue(NewJob::new("broken", json!({})))
        .await
        .unwrap()
        .unwrap();
    let mut hopeless = NewJob::new("hopeless", json!({}));
    hopeless.max_attempts = 2;
    let hopeless = db.jobs().enqueue(hopeless).await.unwrap().unwrap();

    wait_for(&db, echo, JobState::Succeeded).await;
    assert_eq!(*seen.lock().unwrap(), vec![7]);
    let flaky = wait_for(&db, flaky, JobState::Succeeded).await;
    assert_eq!(flaky.attempts, 3);
    assert_eq!(flaky_runs.load(Ordering::SeqCst), 3);
    let broken = wait_for(&db, broken, JobState::Dead).await;
    assert_eq!(broken.attempts, 1);
    assert_eq!(broken.last_error.as_deref(), Some("bad payload"));
    let hopeless = wait_for(&db, hopeless, JobState::Dead).await;
    assert_eq!(hopeless.attempts, 2);

    stop.cancel();
    running.await.unwrap();
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn unique_keys_and_delays(pool: PgPool) {
    let db = Db::from_pool(pool);
    let mut first = NewJob::new("later", json!({}));
    first.unique_key = Some("sync:project-1");
    first.run_at = Some(time::OffsetDateTime::now_utc() + time::Duration::hours(1));
    let id = db.jobs().enqueue(first).await.unwrap();
    assert!(id.is_some());
    let mut again = NewJob::new("later", json!({}));
    again.unique_key = Some("sync:project-1");
    assert!(db.jobs().enqueue(again).await.unwrap().is_none());
    // Not due yet: nothing to claim.
    let claimed = db
        .jobs()
        .claim("r", &["later".to_owned()], 10)
        .await
        .unwrap();
    assert!(claimed.is_empty());
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn a_schedule_runs_once_across_replicas(pool: PgPool) {
    let db = Db::from_pool(pool);
    let runs = Arc::new(AtomicUsize::new(0));
    let stop = CancellationToken::new();
    let mut handles = Vec::new();
    for name in ["a", "b", "c"] {
        let runs = runs.clone();
        let runner = Runner::builder(db.clone(), options(name))
            .handle("tick", move |_| {
                let runs = runs.clone();
                async move {
                    runs.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    Ok(())
                }
            })
            .every("tick-hourly", "tick", json!({}), Duration::from_secs(3600))
            .build();
        handles.push(tokio::spawn(runner.run(stop.clone())));
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    stop.cancel();
    for handle in handles {
        handle.await.unwrap();
    }
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn jobs_of_a_dead_runner_come_back(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let id = db
        .jobs()
        .enqueue(NewJob::new("orphan", json!({})))
        .await
        .unwrap()
        .unwrap();
    let claimed = db
        .jobs()
        .claim("gone", &["orphan".to_owned()], 1)
        .await
        .unwrap();
    assert_eq!(claimed.len(), 1);
    sqlx::query("UPDATE jobs SET locked_at = now() - interval '2 hours' WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(db.jobs().requeue_stale(1800).await.unwrap(), 1);
    assert_eq!(
        db.jobs().get(id).await.unwrap().unwrap().state,
        JobState::Queued
    );
}

#[test]
fn backoff_grows_and_is_capped() {
    let options = RunnerOptions::new("x");
    let first = texink_jobs::backoff(&options, 1);
    assert!(first >= Duration::from_secs(5) && first <= Duration::from_millis(6250));
    let third = texink_jobs::backoff(&options, 3);
    assert!(third >= Duration::from_secs(20));
    let late = texink_jobs::backoff(&options, 30);
    assert!(late <= Duration::from_secs(4500));
}
