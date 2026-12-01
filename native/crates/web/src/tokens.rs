//! Random tokens, their constant-time comparison, and the per-address request limiter.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use base64::Engine;
use subtle::ConstantTimeEq;

/// A fresh token: 16 random bytes, URL-safe base64 without padding.
#[must_use]
pub fn new_token() -> String {
    let mut bytes = [0u8; 16];
    // a token that could repeat would open another item or role: refuse rather than guess
    getrandom::fill(&mut bytes).expect("the system's random source");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// True when `offered` equals `wanted`, compared in constant time.
#[must_use]
pub fn same(offered: &str, wanted: &str) -> bool {
    bool::from(offered.as_bytes().ct_eq(wanted.as_bytes()))
}

/// A limiter of requests per window per address. The table forgets addresses that went quiet
/// and never grows past `keep` entries of idle ones.
pub struct Rate {
    limit: usize,
    window: Duration,
    keep: usize,
    table: HashMap<IpAddr, VecDeque<Instant>>,
}

impl Rate {
    /// Allow `limit` requests per `window` per address; once the table holds more than `keep`
    /// addresses, idle ones are forgotten.
    #[must_use]
    pub fn new(limit: usize, window: Duration, keep: usize) -> Self {
        Self {
            limit,
            window,
            keep,
            table: HashMap::new(),
        }
    }

    /// Count a request of `ip` at `now`; false when it is over the limit.
    pub fn hit(&mut self, ip: IpAddr, now: Instant) -> bool {
        let recent = self.table.entry(ip).or_default();
        recent.push_back(now);
        while recent
            .front()
            .is_some_and(|t| now.duration_since(*t) > self.window)
        {
            recent.pop_front();
        }
        let allowed = recent.len() <= self.limit;
        if self.table.len() > self.keep {
            let window = self.window;
            self.table
                .retain(|_, v| v.back().is_some_and(|t| now.duration_since(*t) <= window));
        }
        allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_22_url_safe_characters_and_never_repeats() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 22);
        assert!(
            a.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
        assert_ne!(a, b);
        assert!(same(&a, &a) && !same(&a, &b) && !same(&a, ""));
    }

    #[test]
    fn the_limiter_allows_its_burst_per_address_and_recovers_after_the_window() {
        let mut rate = Rate::new(3, Duration::from_secs(60), 256);
        let (one, two): (IpAddr, IpAddr) =
            ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        let start = Instant::now();
        assert!((0..3).all(|_| rate.hit(one, start)));
        assert!(!rate.hit(one, start));
        assert!(rate.hit(two, start));
        assert!(rate.hit(one, start + Duration::from_secs(61)));
    }

    #[test]
    fn idle_addresses_are_forgotten_past_the_keep_size() {
        let mut rate = Rate::new(1, Duration::from_secs(1), 2);
        let start = Instant::now();
        for last in 1..=3u8 {
            rate.hit(IpAddr::from([10, 0, 0, last]), start);
        }
        rate.hit(IpAddr::from([10, 0, 0, 9]), start + Duration::from_secs(5));
        assert_eq!(rate.table.len(), 1);
    }
}
