use std::sync::Arc;
use std::time::Duration;

use sqlx::SqlitePool;

use crate::auth::RateLimiter;
use crate::state::Hub;

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub hub: Hub,
    pub login_limit: Arc<RateLimiter>,
    pub token_limit: Arc<RateLimiter>,
}

impl AppState {
    pub fn new(pool: SqlitePool, hub: Hub) -> Self {
        AppState {
            pool,
            hub,
            login_limit: Arc::new(RateLimiter::new(5, Duration::from_secs(60))),
            token_limit: Arc::new(RateLimiter::new(20, Duration::from_secs(60))),
        }
    }
}
