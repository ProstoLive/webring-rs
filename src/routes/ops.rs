use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::Serialize;

use crate::state::AppState;

/// Liveness probe for this server itself — unrelated to member health
/// checking (see `health.rs`), which tracks *ring members'* reachability,
/// not this process's.
pub async fn healthz() -> StatusCode {
    StatusCode::OK
}

#[derive(Serialize)]
pub struct MemberJson {
    name: String,
    url: String,
    description: Option<String>,
    owner: Option<String>,
    healthy: bool,
    last_checked_secs_ago: Option<u64>,
    last_error: Option<String>,
}

pub async fn members_json(State(state): State<AppState>) -> Json<Vec<MemberJson>> {
    let members = state.members.load();
    let health = state.health.read().unwrap();

    let list = members
        .iter()
        .map(|m| {
            let status = health.get(&m.key);
            MemberJson {
                name: m.name.clone(),
                url: m.url.clone(),
                description: m.description.clone(),
                owner: m.owner.clone(),
                healthy: status.map(|s| s.healthy).unwrap_or(true),
                last_checked_secs_ago: status.map(|s| s.last_checked.elapsed().as_secs()),
                last_error: status.and_then(|s| s.last_error.clone()),
            }
        })
        .collect();

    Json(list)
}
