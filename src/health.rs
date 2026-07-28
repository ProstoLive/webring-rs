use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use futures::StreamExt;

use crate::config::ServerConfig;
use crate::member::Member;

/// Concurrency cap for in-flight health-check requests during a single sweep.
const MAX_CONCURRENT_CHECKS: usize = 15;

#[derive(Debug, Clone)]
pub struct HealthStatus {
    pub consecutive_failures: u32,
    pub healthy: bool,
    pub last_checked: Instant,
    pub last_error: Option<String>,
}

pub type HealthMap = HashMap<String, HealthStatus>;

/// Pure state-machine transition, factored out of the network I/O so the
/// threshold/recovery logic is unit-testable without real requests.
///
/// - A success always immediately resets the failure counter and clears the
///   unhealthy flag (no gradual recovery).
/// - A failure increments the counter and only flips `healthy` to false once
///   `consecutive_failures` reaches `threshold` — a single bad check is a
///   silent retry, not an immediate flag.
pub fn apply_check_result(
    current: Option<&HealthStatus>,
    success: bool,
    error: Option<String>,
    threshold: u32,
    now: Instant,
) -> HealthStatus {
    if success {
        return HealthStatus {
            consecutive_failures: 0,
            healthy: true,
            last_checked: now,
            last_error: None,
        };
    }

    let consecutive_failures = current.map(|s| s.consecutive_failures).unwrap_or(0) + 1;
    HealthStatus {
        consecutive_failures,
        healthy: consecutive_failures < threshold,
        last_checked: now,
        last_error: error,
    }
}

async fn check_one(client: &reqwest::Client, url: &str, timeout: Duration) -> (bool, Option<String>) {
    match client.get(url).timeout(timeout).send().await {
        Ok(resp) if resp.status().is_success() => (true, None),
        Ok(resp) => (false, Some(format!("HTTP {}", resp.status()))),
        Err(err) => (false, Some(err.to_string())),
    }
}

/// Checks a single member and returns its (key, success, error) outcome. A
/// free async fn (rather than a closure returning an async block) avoids a
/// known rustc HRTB inference limitation that otherwise surfaces as a
/// spurious "Send is not general enough" error when used inside
/// `Stream::map` + `buffer_unordered`.
async fn check_member(client: reqwest::Client, key: String, url: String, timeout: Duration) -> (String, bool, Option<String>) {
    let (success, error) = check_one(&client, &url, timeout).await;
    (key, success, error)
}

async fn run_sweep(members: &[Member], client: &reqwest::Client, config: &ServerConfig, status: &RwLock<HealthMap>) {
    let timeout = Duration::from_secs(config.health_check_timeout_secs);

    // Collect into owned (key, url) pairs up front so the checks below don't
    // borrow from `members` at all — see `check_member` doc comment.
    let targets: Vec<(String, String)> = members.iter().map(|m| (m.key.clone(), m.url.clone())).collect();

    let results: Vec<(String, bool, Option<String>)> = futures::stream::iter(targets)
        .map(|(key, url)| check_member(client.clone(), key, url, timeout))
        .buffer_unordered(MAX_CONCURRENT_CHECKS)
        .collect()
        .await;

    let now = Instant::now();
    let mut guard = status.write().unwrap();

    // Prune entries for members no longer present, avoiding unbounded growth
    // as ring membership changes over the server's uptime.
    let current_keys: std::collections::HashSet<&str> = members.iter().map(|m| m.key.as_str()).collect();
    guard.retain(|key, _| current_keys.contains(key.as_str()));

    for (key, success, error) in results {
        let updated = apply_check_result(guard.get(&key), success, error, config.unhealthy_threshold, now);
        guard.insert(key, updated);
    }
}

/// Background task: periodically pings every current member's URL and updates
/// the shared health-status map. Runs until the process exits.
pub async fn health_task(
    config: Arc<ServerConfig>,
    members: Arc<ArcSwap<Vec<Member>>>,
    status: Arc<RwLock<HealthMap>>,
    client: reqwest::Client,
) {
    let mut interval = tokio::time::interval(Duration::from_secs(config.health_check_interval_secs));
    loop {
        interval.tick().await;
        let snapshot = members.load();
        run_sweep(&snapshot, &client, &config, &status).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(consecutive_failures: u32, healthy: bool) -> HealthStatus {
        HealthStatus {
            consecutive_failures,
            healthy,
            last_checked: Instant::now(),
            last_error: None,
        }
    }

    #[test]
    fn failures_below_threshold_stay_healthy() {
        let threshold = 3;
        let mut current = None;
        let mut s = apply_check_result(current.as_ref(), false, Some("x".into()), threshold, Instant::now());
        assert_eq!(s.consecutive_failures, 1);
        assert!(s.healthy);

        current = Some(s);
        s = apply_check_result(current.as_ref(), false, Some("x".into()), threshold, Instant::now());
        assert_eq!(s.consecutive_failures, 2);
        assert!(s.healthy, "should still be healthy below threshold");
    }

    #[test]
    fn nth_consecutive_failure_flips_unhealthy() {
        let threshold = 3;
        let current = status(2, true);
        let s = apply_check_result(Some(&current), false, Some("x".into()), threshold, Instant::now());
        assert_eq!(s.consecutive_failures, 3);
        assert!(!s.healthy);
    }

    #[test]
    fn single_success_after_failures_immediately_recovers() {
        let threshold = 3;
        let current = status(5, false);
        let s = apply_check_result(Some(&current), true, None, threshold, Instant::now());
        assert_eq!(s.consecutive_failures, 0);
        assert!(s.healthy);
    }

    #[test]
    fn unseen_member_first_failure_starts_at_one() {
        let threshold = 3;
        let s = apply_check_result(None, false, Some("timeout".into()), threshold, Instant::now());
        assert_eq!(s.consecutive_failures, 1);
        assert!(s.healthy);
    }

    #[test]
    fn threshold_of_one_flips_immediately() {
        let threshold = 1;
        let s = apply_check_result(None, false, Some("x".into()), threshold, Instant::now());
        assert_eq!(s.consecutive_failures, 1);
        assert!(!s.healthy);
    }
}
