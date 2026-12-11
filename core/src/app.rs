use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::SqlitePool;

use crate::auth::RateLimiter;
use crate::automations::Automations;
use crate::cameras::Cameras;
use crate::entries::Entries;
use crate::found::Found;
use crate::logs::Logs;
use crate::plugins::Plugins;
use crate::state::Hub;

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub hub: Hub,
    pub automations: Automations,
    pub logs: Logs,
    pub login_limit: Arc<RateLimiter>,
    pub token_limit: Arc<RateLimiter>,
    pub plugins: Option<(Plugins, Entries)>,
    pub found: Option<Found>,
    pub cameras: Option<Cameras>,
    pub flows: Arc<Mutex<HashMap<String, Flow>>>,
    pub labels: Arc<tokio::sync::Mutex<()>>,
}

pub struct Flow {
    pub plugin: String,
    pub user: i64,
    pub credential: String,
    pub redirect: Option<Redirect>,
    pub context: serde_json::Value,
    pub schema: Arc<jsonschema::Validator>,
    pub found: Option<i64>,
    pub host: Option<serde_json::Value>,
    pub expires: Instant,
}

pub enum Redirect {
    Waiting(String),
    Returned(String),
}

impl AppState {
    pub fn new(pool: SqlitePool, hub: Hub, automations: Automations, logs: Logs) -> Self {
        AppState {
            pool,
            hub,
            automations,
            logs,
            login_limit: Arc::new(RateLimiter::new(5, Duration::from_secs(60))),
            token_limit: Arc::new(RateLimiter::new(20, Duration::from_secs(60))),
            plugins: None,
            found: None,
            cameras: None,
            flows: Arc::default(),
            labels: Arc::default(),
        }
    }

    pub fn with_plugins(mut self, plugins: Plugins, entries: Entries) -> Self {
        self.plugins = Some((plugins, entries));
        self
    }

    pub fn with_found(mut self, found: Found) -> Self {
        self.found = Some(found);
        self
    }

    pub fn with_cameras(mut self, cameras: Option<Cameras>) -> Self {
        self.cameras = cameras;
        self
    }
}
