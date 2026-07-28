use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect};
use serde::Deserialize;

use crate::error::AppError;
use crate::ring;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct NavQuery {
    pub site: String,
}

pub async fn next(
    State(state): State<AppState>,
    Query(params): Query<NavQuery>,
) -> Result<impl IntoResponse, AppError> {
    let members = state.members.load();
    let health = state.health.read().unwrap();
    let member = ring::find_next(&members, &health, &params.site)?;
    Ok(Redirect::temporary(&member.url))
}

pub async fn prev(
    State(state): State<AppState>,
    Query(params): Query<NavQuery>,
) -> Result<impl IntoResponse, AppError> {
    let members = state.members.load();
    let health = state.health.read().unwrap();
    let member = ring::find_prev(&members, &health, &params.site)?;
    Ok(Redirect::temporary(&member.url))
}

pub async fn random(State(state): State<AppState>) -> Result<impl IntoResponse, AppError> {
    let members = state.members.load();
    let health = state.health.read().unwrap();
    let mut rng = rand::rng();
    let member = ring::pick_random(&members, &health, &mut rng)?;
    Ok(Redirect::temporary(&member.url))
}
