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
    /// Ready-to-copy static HTML embed snippet, present only once the
    /// operator has set `public_base_url` in the server config — without
    /// that, there's no way to know this server's own URL to show here.
    embed_snippet: Option<String>,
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

    // Plain static links straight to our own /prev, /, /random, /next —
    // resolution happens server-side at click time (see `ring.rs`), so there
    // is nothing to compute client-side and no JS dependency at all.
    let embed_snippet = state.config.public_base_url.as_deref().map(|base| {
        let base = base.trim_end_matches('/');
        format!(
            "<a href=\"{base}/prev?site=YOUR-SITE-URL-HERE\">\u{2039} prev</a>\n\
             <a href=\"{base}/\">webring</a>\n\
             <a href=\"{base}/random\">random</a>\n\
             <a href=\"{base}/next?site=YOUR-SITE-URL-HERE\">next \u{203a}</a>"
        )
    });

    CatalogTemplate {
        ring_name: state.config.ring_name.clone(),
        members_repo_url: state.config.members_repo_url.clone(),
        members: views,
        embed_snippet,
    }
}
