mod catalog;
mod nav;
mod ops;

use axum::Router;
use axum::routing::get;
use tower_http::compression::CompressionLayer;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;

use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(catalog::catalog))
        .route("/next", get(nav::next))
        .route("/prev", get(nav::prev))
        .route("/random", get(nav::random))
        .route("/healthz", get(ops::healthz))
        .route("/members.json", get(ops::members_json))
        .nest_service("/static", ServeDir::new("static"))
        .layer(TraceLayer::new_for_http())
        .layer(CompressionLayer::new())
        .with_state(state)
}
