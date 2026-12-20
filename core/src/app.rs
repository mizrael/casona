use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::SqlitePool;

use crate::address::Address;
use crate::assistant::Assistant;
use crate::auth::{RateLimiter, SetupCode};
use crate::automations::Automations;
use crate::cameras::Cameras;
use crate::entries::Entries;
use crate::found::Found;
use crate::logs::Logs;
use crate::metric_history::MetricStore;
use crate::notifications::Notifications;
use crate::plugins::Plugins;
use crate::state::Hub;

#[derive(Clone)]
pub struct AppState {
    pub assistant: Arc<Assistant>,
    pub pool: SqlitePool,
    pub hub: Hub,
    pub automations: Automations,
    pub logs: Logs,
    pub notifications: Notifications,
    pub metric_store: Option<MetricStore>,
    pub login_limit: Arc<RateLimiter>,
    pub token_limit: Arc<RateLimiter>,
    pub plugins: Option<(Plugins, Entries)>,
    pub found: Option<Found>,
    pub cameras: Option<Cameras>,
    pub address: Option<Address>,
    pub flows: Arc<Mutex<HashMap<String, Flow>>>,
    pub layout: Arc<Layout>,
    pub gate: Arc<tokio::sync::RwLock<()>>,
    pub epoch: Arc<tokio::sync::watch::Sender<u64>>,
    pub setup_code: Arc<SetupCode>,
    pub backup_limit: Arc<RateLimiter>,
    pub backup_slot: Arc<tokio::sync::Semaphore>,
    pub data: Option<PathBuf>,
    pub installer: Option<Arc<crate::installer::Installer>>,
    pub updates: Option<Arc<crate::update::Updates>>,
}

pub struct Layout {
    lock: tokio::sync::Mutex<()>,
    revision: tokio::sync::watch::Sender<u64>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            lock: tokio::sync::Mutex::new(()),
            revision: tokio::sync::watch::Sender::new(0),
        }
    }
}

impl Layout {
    pub async fn lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.lock.lock().await
    }

    pub fn changed(&self) {
        self.revision.send_modify(|r| *r += 1);
    }

    pub fn revision(&self) -> tokio::sync::watch::Receiver<u64> {
        self.revision.subscribe()
    }
}

pub async fn until_restore(mut epoch: tokio::sync::watch::Receiver<u64>, task: impl Future<Output = ()>) {
    let restored = async move {
        if epoch.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        biased;
        () = restored => {}
        () = task => {}
    }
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
    pub entry: Option<String>,
    pub expires: Instant,
}

pub enum Redirect {
    Waiting(String),
    Returned(String),
}

impl AppState {
    pub fn new(pool: SqlitePool, hub: Hub, automations: Automations, logs: Logs) -> Self {
        let notifications = Notifications::spawn(pool.clone(), logs.clone(), None, tokio::sync::mpsc::channel(1).1);
        AppState {
            assistant: Arc::default(),
            pool,
            hub,
            automations,
            notifications,
            logs,
            metric_store: None,
            login_limit: Arc::new(RateLimiter::new(5, Duration::from_secs(60))),
            token_limit: Arc::new(RateLimiter::new(20, Duration::from_secs(60))),
            plugins: None,
            found: None,
            cameras: None,
            address: None,
            flows: Arc::default(),
            layout: Arc::default(),
            gate: Arc::default(),
            epoch: Arc::new(tokio::sync::watch::Sender::new(0)),
            setup_code: Arc::default(),
            backup_limit: Arc::new(RateLimiter::new(5, Duration::from_secs(60))),
            backup_slot: Arc::new(tokio::sync::Semaphore::new(1)),
            data: None,
            installer: None,
            updates: None,
        }
    }

    pub fn with_data(mut self, data: PathBuf) -> Self {
        self.data = Some(data);
        self
    }

    pub fn with_plugins(mut self, plugins: Plugins, entries: Entries) -> Self {
        self.plugins = Some((plugins, entries));
        self
    }

    pub fn with_installer(mut self, installer: crate::installer::Installer) -> Self {
        self.installer = Some(Arc::new(installer));
        self
    }

    pub fn with_notifications(mut self, notifications: Notifications) -> Self {
        self.notifications = notifications;
        self
    }

    pub fn with_found(mut self, found: Found) -> Self {
        self.found = Some(found);
        self
    }

    pub fn with_address(mut self, address: Option<Address>) -> Self {
        self.address = address;
        self
    }

    pub fn with_cameras(mut self, cameras: Option<Cameras>) -> Self {
        self.cameras = cameras;
        self
    }
}
