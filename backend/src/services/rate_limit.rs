//! Limits on how often one caller may do something costly or guessable:
//! log in, register, ask for a password reset, fetch the prices again.
//!
//! Kept in memory: there is one backend process, and after a restart the
//! counts start again, which only ever lets a few more attempts through.

use actix_web::{HttpRequest, HttpResponse};
use std::{
    collections::{HashMap, VecDeque},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

pub struct RateLimit {
    max: usize,
    window: Duration,
    hits: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateLimit {
    pub fn new(max: usize, window: Duration) -> Self {
        Self {
            max,
            window,
            hits: Mutex::new(HashMap::new()),
        }
    }

    /// Counts one more attempt of `who`; false when it is over the limit
    pub fn allow(&self, who: &str) -> bool {
        self.allow_at(who, Instant::now())
    }

    fn allow_at(&self, who: &str, now: Instant) -> bool {
        let mut hits = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        // Forget whoever has been quiet for a whole window, so it cannot grow for ever
        if hits.len() > 10_000 {
            hits.retain(|_, times| {
                times
                    .back()
                    .is_some_and(|last| now.duration_since(*last) < self.window)
            });
        }
        let times = hits.entry(who.to_string()).or_default();
        while times
            .front()
            .is_some_and(|first| now.duration_since(*first) >= self.window)
        {
            times.pop_front();
        }
        if times.len() >= self.max {
            return false;
        }
        times.push_back(now);
        true
    }
}

const MINUTE: Duration = Duration::from_secs(60);

/// Password guesses from one address, and against one account from anywhere
pub static LOGIN_BY_IP: LazyLock<RateLimit> = LazyLock::new(|| RateLimit::new(20, 10 * MINUTE));
pub static LOGIN_BY_NAME: LazyLock<RateLimit> = LazyLock::new(|| RateLimit::new(10, 10 * MINUTE));
/// New accounts (each may send an email) from one address
pub static REGISTER: LazyLock<RateLimit> = LazyLock::new(|| RateLimit::new(5, 60 * MINUTE));
/// Emails with a reset link, from one address and to one mailbox
pub static FORGOT_BY_IP: LazyLock<RateLimit> = LazyLock::new(|| RateLimit::new(5, 60 * MINUTE));
pub static FORGOT_BY_EMAIL: LazyLock<RateLimit> = LazyLock::new(|| RateLimit::new(3, 60 * MINUTE));
/// Invitation codes tried by one user
pub static JOIN: LazyLock<RateLimit> = LazyLock::new(|| RateLimit::new(10, 60 * MINUTE));
/// Fetches of the price sources asked for by one user
pub static PRICE_SYNC: LazyLock<RateLimit> = LazyLock::new(|| RateLimit::new(6, 60 * MINUTE));

/// The caller's address. The backend is only reachable through Caddy, which
/// sets the forwarded address itself.
pub fn client_ip(req: &HttpRequest) -> String {
    req.connection_info()
        .realip_remote_addr()
        .unwrap_or("unknown")
        .to_string()
}

pub fn too_many() -> HttpResponse {
    HttpResponse::TooManyRequests().body("Too many attempts. Try again later.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_limit_per_caller_and_window() {
        let limit = RateLimit::new(2, Duration::from_secs(60));
        let start = Instant::now();
        assert!(limit.allow_at("a", start));
        assert!(limit.allow_at("a", start + Duration::from_secs(1)));
        assert!(!limit.allow_at("a", start + Duration::from_secs(2)));
        // Somebody else is not affected
        assert!(limit.allow_at("b", start + Duration::from_secs(2)));
        // A refused attempt does not count, and the oldest one expires
        assert!(!limit.allow_at("a", start + Duration::from_secs(59)));
        assert!(limit.allow_at("a", start + Duration::from_secs(60)));
        assert!(!limit.allow_at("a", start + Duration::from_secs(60)));
    }
}
