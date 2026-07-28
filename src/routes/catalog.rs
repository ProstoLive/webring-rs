use askama::Template;
use askama_web::WebTemplate;
use axum::extract::State;

use crate::state::AppState;

struct MemberView {
    name: String,
    url: String,
    description: Option<String>,
    owner: Option<String>,
    healthy: bool,
}

#[derive(Template, WebTemplate)]
#[template(path = "catalog.html")]
pub struct CatalogTemplate {
    ring_name: String,
    members_repo_url: String,
    members: Vec<MemberView>,
}

pub async fn catalog(State(state): State<AppState>) -> CatalogTemplate {
    let members = state.members.load();
    let health = state.health.read().unwrap();

    let views = members
        .iter()
        .map(|m| MemberView {
            name: m.name.clone(),
            url: m.url.clone(),
            description: m.description.clone(),
            owner: m.owner.clone(),
            // Unchecked-yet members (no entry in the health map) are shown
            // as healthy, matching the same optimistic default used for
            // ring routing in `ring.rs`.
            healthy: health.get(&m.key).map(|s| s.healthy).unwrap_or(true),
        })
        .collect();

    CatalogTemplate {
        ring_name: state.config.ring_name.clone(),
        members_repo_url: state.config.members_repo_url.clone(),
        members: views,
    }
}
