use std::collections::HashMap;

use rand::{Rng, RngExt};

use crate::health::HealthStatus;
use crate::member::{Member, normalize_url};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavError {
    /// No healthy members exist at all — nothing to redirect to.
    RingEmpty,
    /// The `site` query param doesn't match any known member.
    SiteNotFound,
}

fn is_healthy(status: &HashMap<String, HealthStatus>, member: &Member) -> bool {
    // Members with no recorded status yet (freshly synced, not checked once)
    // are treated as healthy so they aren't excluded from rotation for a full
    // health-check interval after joining.
    status.get(&member.key).map(|s| s.healthy).unwrap_or(true)
}

fn healthy_members<'a>(members: &'a [Member], status: &HashMap<String, HealthStatus>) -> Vec<&'a Member> {
    members.iter().filter(|m| is_healthy(status, m)).collect()
}

/// Finds the nearest healthy neighbor of `site` in `members`, walking in the
/// given direction (+1 for next, -1 for prev) from `site`'s position in the
/// full (not just healthy) ordered member list. Used both for the common case
/// (requesting site is itself healthy) and the fallback case where the
/// requesting site is currently unhealthy but should still get a sensible
/// neighbor to redirect to.
fn nearest_healthy_from<'a>(
    members: &'a [Member],
    status: &HashMap<String, HealthStatus>,
    start: usize,
    step: isize,
) -> Option<&'a Member> {
    let len = members.len() as isize;
    if len == 0 {
        return None;
    }
    let mut idx = start as isize;
    for _ in 0..len {
        idx = (idx + step).rem_euclid(len);
        let candidate = &members[idx as usize];
        if is_healthy(status, candidate) {
            return Some(candidate);
        }
    }
    None
}

fn navigate<'a>(
    members: &'a [Member],
    status: &HashMap<String, HealthStatus>,
    site: &str,
    step: isize,
) -> Result<&'a Member, NavError> {
    let healthy = healthy_members(members, status);
    if healthy.is_empty() {
        return Err(NavError::RingEmpty);
    }

    let key = normalize_url(site).map_err(|_| NavError::SiteNotFound)?;

    // Common case: the requesting site is itself in the healthy rotation —
    // step within the healthy subset so the ring order matches what the
    // catalog/other healthy members see.
    if let Some(pos) = healthy.iter().position(|m| m.key == key) {
        let next_pos = (pos as isize + step).rem_euclid(healthy.len() as isize) as usize;
        return Ok(healthy[next_pos]);
    }

    // Fallback: the site exists in the full member list but is currently
    // unhealthy itself — still give it a useful neighbor by scanning from its
    // position in the full list.
    if let Some(full_pos) = members.iter().position(|m| m.key == key) {
        return nearest_healthy_from(members, status, full_pos, step).ok_or(NavError::RingEmpty);
    }

    Err(NavError::SiteNotFound)
}

pub fn find_next<'a>(
    members: &'a [Member],
    status: &HashMap<String, HealthStatus>,
    site: &str,
) -> Result<&'a Member, NavError> {
    navigate(members, status, site, 1)
}

pub fn find_prev<'a>(
    members: &'a [Member],
    status: &HashMap<String, HealthStatus>,
    site: &str,
) -> Result<&'a Member, NavError> {
    navigate(members, status, site, -1)
}

pub fn pick_random<'a>(
    members: &'a [Member],
    status: &HashMap<String, HealthStatus>,
    rng: &mut impl Rng,
) -> Result<&'a Member, NavError> {
    let healthy = healthy_members(members, status);
    if healthy.is_empty() {
        return Err(NavError::RingEmpty);
    }
    let idx = rng.random_range(0..healthy.len());
    Ok(healthy[idx])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn member(name: &str, url: &str) -> Member {
        Member {
            name: name.to_string(),
            url: url.to_string(),
            description: None,
            owner: None,
            key: normalize_url(url).unwrap(),
        }
    }

    fn healthy_status() -> HealthStatus {
        HealthStatus {
            consecutive_failures: 0,
            healthy: true,
            last_checked: Instant::now(),
            last_error: None,
        }
    }

    fn unhealthy_status() -> HealthStatus {
        HealthStatus {
            consecutive_failures: 99,
            healthy: false,
            last_checked: Instant::now(),
            last_error: Some("boom".into()),
        }
    }

    fn ring4() -> Vec<Member> {
        vec![
            member("a", "https://a.example.com/"),
            member("b", "https://b.example.com/"),
            member("c", "https://c.example.com/"),
            member("d", "https://d.example.com/"),
        ]
    }

    #[test]
    fn next_and_prev_walk_forward_and_backward() {
        let members = ring4();
        let status = HashMap::new();

        let next_from_a = find_next(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(next_from_a.name, "b");

        let prev_from_a = find_prev(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(prev_from_a.name, "d");
    }

    #[test]
    fn next_wraps_from_last_to_first_and_prev_wraps_from_first_to_last() {
        let members = ring4();
        let status = HashMap::new();

        let next_from_d = find_next(&members, &status, "https://d.example.com/").unwrap();
        assert_eq!(next_from_d.name, "a");

        let prev_from_a = find_prev(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(prev_from_a.name, "d");
    }

    #[test]
    fn middle_member_gets_correct_immediate_neighbors() {
        let members = ring4();
        let status = HashMap::new();

        let next_from_b = find_next(&members, &status, "https://b.example.com/").unwrap();
        assert_eq!(next_from_b.name, "c");

        let prev_from_c = find_prev(&members, &status, "https://c.example.com/").unwrap();
        assert_eq!(prev_from_c.name, "b");
    }

    #[test]
    fn unhealthy_members_are_skipped_in_rotation() {
        let members = ring4();
        let mut status = HashMap::new();
        status.insert(members[1].key.clone(), unhealthy_status()); // "b" is unhealthy

        let next_from_a = find_next(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(next_from_a.name, "c");
    }

    #[test]
    fn single_healthy_member_self_loops() {
        let members = ring4();
        let mut status = HashMap::new();
        status.insert(members[1].key.clone(), unhealthy_status());
        status.insert(members[2].key.clone(), unhealthy_status());
        status.insert(members[3].key.clone(), unhealthy_status());
        // only "a" left healthy

        let next = find_next(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(next.name, "a");
        let prev = find_prev(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(prev.name, "a");
    }

    #[test]
    fn zero_healthy_members_returns_ring_empty() {
        let members = ring4();
        let mut status = HashMap::new();
        for m in &members {
            status.insert(m.key.clone(), unhealthy_status());
        }

        assert_eq!(
            find_next(&members, &status, "https://a.example.com/"),
            Err(NavError::RingEmpty)
        );
    }

    #[test]
    fn unknown_site_returns_site_not_found() {
        let members = ring4();
        let status = HashMap::new();

        assert_eq!(
            find_next(&members, &status, "https://unknown.example.com/"),
            Err(NavError::SiteNotFound)
        );
    }

    #[test]
    fn garbage_site_param_returns_site_not_found_not_a_crash() {
        let members = ring4();
        let status = HashMap::new();

        assert_eq!(
            find_next(&members, &status, "not a url"),
            Err(NavError::SiteNotFound)
        );
    }

    #[test]
    fn unhealthy_requester_still_gets_nearest_healthy_neighbor() {
        let members = ring4();
        let mut status = HashMap::new();
        status.insert(members[0].key.clone(), unhealthy_status()); // "a" itself is unhealthy

        // "a" is unhealthy but still known; next from "a" should skip to "b" (healthy)
        let next = find_next(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(next.name, "b");

        let prev = find_prev(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(prev.name, "d");
    }

    #[test]
    fn random_only_ever_returns_healthy_members() {
        let members = ring4();
        let mut status = HashMap::new();
        status.insert(members[1].key.clone(), unhealthy_status());
        status.insert(members[3].key.clone(), unhealthy_status());

        let mut rng = rand::rng();
        for _ in 0..100 {
            let picked = pick_random(&members, &status, &mut rng).unwrap();
            assert!(picked.name == "a" || picked.name == "c");
        }
    }

    #[test]
    fn explicit_healthy_status_entries_are_respected() {
        let members = ring4();
        let mut status = HashMap::new();
        status.insert(members[0].key.clone(), healthy_status());

        let next = find_next(&members, &status, "https://a.example.com/").unwrap();
        assert_eq!(next.name, "b");
    }
}
