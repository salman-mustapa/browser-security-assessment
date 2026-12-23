use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateLimitScope {
    Auth,
    Assess,
    Admin,
}

impl RateLimitScope {
    fn policy(self) -> (f64, f64) {
        // (max_burst_tokens, refill_tokens_per_second)
        match self {
            Self::Auth => (10.0, 10.0 / 60.0),    // ~10 req/min burst 10
            Self::Assess => (40.0, 40.0 / 60.0),  // ~40 req/min burst 40
            Self::Admin => (180.0, 180.0 / 60.0), // ~180 req/min burst 180
        }
    }
}

#[derive(Debug, Clone)]
struct Bucket {
    tokens: f64,
    last_refill: Instant,
}

#[derive(Debug, Clone, Default)]
pub struct RateLimiter {
    buckets: Arc<Mutex<HashMap<(RateLimitScope, String), Bucket>>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check(&self, scope: RateLimitScope, key: &str) -> bool {
        let now = Instant::now();
        let (capacity, refill_per_sec) = scope.policy();
        let mut map = self.buckets.lock().expect("rate limiter mutex poisoned");

        // Periodically prune stale entries to keep memory strictly bounded
        if map.len() > 4096 {
            let cutoff = Duration::from_secs(300);
            map.retain(|_, b| now.saturating_duration_since(b.last_refill) < cutoff);
        }

        let entry = map
            .entry((scope, key.to_string()))
            .or_insert_with(|| Bucket {
                tokens: capacity,
                last_refill: now,
            });

        let elapsed = now
            .saturating_duration_since(entry.last_refill)
            .as_secs_f64();
        entry.tokens = (entry.tokens + elapsed * refill_per_sec).min(capacity);
        entry.last_refill = now;

        if entry.tokens >= 1.0 {
            entry.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}
