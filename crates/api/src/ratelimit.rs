//! In-process token buckets for burst limits. Each replica keeps its own
//! buckets; long-lived quotas (credits, storage) are counters in PostgreSQL.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use texink_contracts::{ApiError, ErrorCode};

/// A family of limits. Each has a capacity (the burst) and a refill rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bucket {
    /// Creating and revoking personal access tokens, per account.
    TokenAdmin,
    /// Requests authenticated with a personal access token, per token.
    TokenRequests,
    /// Unauthenticated routes, per client IP.
    Anonymous,
    /// Starting compiles, per account.
    Compile,
    /// AI routes, per account.
    Ai,
    /// Upload and import requests, per account.
    Upload,
    /// Chat messages, per account.
    Chat,
}

impl Bucket {
    /// (capacity, tokens added per second)
    fn params(self) -> (f64, f64) {
        match self {
            Self::TokenAdmin => (10.0, 10.0 / 60.0),
            Self::TokenRequests => (120.0, 2.0),
            Self::Anonymous => (60.0, 1.0),
            Self::Compile => (20.0, 1.0),
            Self::Ai => (30.0, 0.5),
            Self::Upload => (60.0, 1.0),
            Self::Chat => (30.0, 1.0),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::TokenAdmin => "token_admin",
            Self::TokenRequests => "token_requests",
            Self::Anonymous => "anonymous",
            Self::Compile => "compile",
            Self::Ai => "ai",
            Self::Upload => "upload",
            Self::Chat => "chat",
        }
    }
}

#[derive(Debug)]
struct State {
    tokens: f64,
    updated: Instant,
}

/// Keyed token buckets. Cheap to clone.
#[derive(Clone, Default)]
pub struct RateLimiter {
    buckets: Arc<Mutex<HashMap<(Bucket, String), State>>>,
}

const MAX_KEYS: usize = 100_000;

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes one token from `bucket` for `key`, or refuses with
    /// `rate_limited` naming the bucket.
    pub fn check(&self, bucket: Bucket, key: &str) -> Result<(), ApiError> {
        self.check_at(bucket, key, Instant::now())
    }

    fn check_at(&self, bucket: Bucket, key: &str, now: Instant) -> Result<(), ApiError> {
        let (capacity, rate) = bucket.params();
        let mut map = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if map.len() >= MAX_KEYS {
            // Drop buckets that have refilled completely: they hold no state.
            map.retain(|(b, _), s| {
                let (cap, r) = b.params();
                s.tokens + now.duration_since(s.updated).as_secs_f64() * r < cap
            });
        }
        let state = map.entry((bucket, key.to_owned())).or_insert(State {
            tokens: capacity,
            updated: now,
        });
        let elapsed = now.saturating_duration_since(state.updated).as_secs_f64();
        state.tokens = (state.tokens + elapsed * rate).min(capacity);
        state.updated = now;
        if state.tokens >= 1.0 {
            state.tokens -= 1.0;
            Ok(())
        } else {
            let wait = ((1.0 - state.tokens) / rate).ceil();
            Err(ApiError::limit(
                ErrorCode::RateLimited,
                bucket.name(),
                format!("too many requests, retry in {wait} seconds"),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn allows_the_burst_then_refills() {
        let limiter = RateLimiter::new();
        let start = Instant::now();
        for _ in 0..10 {
            limiter.check_at(Bucket::TokenAdmin, "u1", start).unwrap();
        }
        let error = limiter
            .check_at(Bucket::TokenAdmin, "u1", start)
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::RateLimited);
        // Another key is independent.
        limiter.check_at(Bucket::TokenAdmin, "u2", start).unwrap();
        // One token refills every six seconds.
        limiter
            .check_at(Bucket::TokenAdmin, "u1", start + Duration::from_secs(6))
            .unwrap();
        assert!(
            limiter
                .check_at(Bucket::TokenAdmin, "u1", start + Duration::from_secs(6))
                .is_err()
        );
    }
}
