use std::sync::{Arc, RwLock};

use arc_swap::ArcSwap;

use crate::config::ServerConfig;
use crate::health::HealthMap;
use crate::member::Member;

/// Shared application state, cheaply cloneable (all fields are `Arc`s or a
/// `Clone`-cheap `reqwest::Client`), handed to axum handlers via `State<AppState>`
/// and to the two background tasks at startup.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ServerConfig>,
    pub members: Arc<ArcSwap<Vec<Member>>>,
    pub health: Arc<RwLock<HealthMap>>,
}
