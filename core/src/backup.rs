use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Nonce, Payload as AeadPayload};
use argon2::password_hash::phc::PasswordHash;
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;

use crate::api::dashboards::{
    MAX_DASHBOARDS, MAX_NAME as MAX_DASHBOARD_NAME, MAX_TITLE, MAX_WIDGETS, Sources, WidgetType, check_shape,
};
use crate::api::rooms::RoomIcon;
use crate::auth::{Lang, Role};
use crate::automations::MAX_AUTOMATIONS;
use crate::automations::model::{Automation, AutomationBody};
use crate::entries::{Entries, Entry};
use crate::logs::CORE_VERSION;
use crate::model::{DeviceIcon, DisplayType, Label};
use crate::mqtt::MAX_PACKET;
use crate::plugins::valid_plugin_id;

pub const MAX_FILE: usize = 5 * 1024 * 1024;
pub const FORMAT: u32 = 9;
const MAGIC: &[u8] = b"CASONA-BACKUP\n";
const MAX_HEADER: usize = 1024;
const CHECKSUM: usize = 32;
const KDF_M: u32 = 64 * 1024;
const KDF_T: u32 = 3;
const KDF_P: u32 = 1;
const MAX_NAME: usize = 64;
const MAX_ENTRY_TITLE: usize = 4096;
const MAX_ENTRY_DATA: usize = MAX_PACKET as usize - 4096;
pub const MIN_PASSPHRASE: usize = 16;
const MIN_DISTINCT: usize = 6;
const MAX_PASSPHRASE: usize = 1024;
pub const MAX_DISABLED_PLUGINS: usize = 64;

#[derive(Debug, PartialEq)]
pub enum OpenError {
    Passphrase,
    Newer(String),
    Damaged,
}

impl OpenError {
    pub fn message(&self) -> String {
        match self {
            OpenError::Passphrase => "Wrong passphrase".into(),
            OpenError::Newer(made_by) => format!("Made by Casona v{made_by} · this is v{CORE_VERSION}"),
            OpenError::Damaged => "File damaged or not a Casona backup".into(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: u32,
    casona: String,
    created: i64,
    kdf: Kdf,
    nonce: String,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Kdf {
    alg: String,
    m: u32,
    t: u32,
    p: u32,
    salt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub users: Vec<User>,
    pub rooms: Vec<Room>,
    pub devices: Vec<DeviceLabel>,
    pub dashboards: Vec<Dashboard>,
    pub automations: Vec<StoredAutomation>,
    pub entries: Vec<StoredEntry>,
    #[serde(default)]
    pub address: Option<crate::address::Saved>,
    #[serde(default)]
    pub assistant: crate::assistant::Recognition,
    #[serde(default)]
    pub disabled_plugins: Option<Vec<String>>,
    #[serde(default)]
    pub home: Option<Home>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Home {
    pub dashboard: Option<i64>,
}

const OLD_HOME: i64 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    pub name: String,
    pub password_hash: String,
    pub role: Role,
    pub created_at: i64,
    #[serde(default)]
    pub lang: Option<Lang>,
    pub tokens: Vec<Token>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Token {
    pub name: String,
    pub hash: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub id: i64,
    pub name: String,
    pub icon: RoomIcon,
    pub position: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(deny_unknown_fields)]
pub struct DeviceLabel {
    pub id: String,
    pub name: Option<String>,
    pub room: Option<i64>,
    pub display_type: Option<DisplayType>,
    pub icon: Option<DeviceIcon>,
    #[serde(default = "on")]
    pub enabled: bool,
    #[serde(default)]
    pub always_on: bool,
    #[serde(default)]
    pub snapshot_minutes: Option<u32>,
}

fn on() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dashboard {
    pub id: i64,
    pub name: String,
    pub widgets: Vec<Widget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Widget {
    #[serde(rename = "type")]
    pub kind: WidgetType,
    pub sources: Sources,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredAutomation {
    pub id: String,
    pub body: AutomationBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredEntry {
    pub id: String,
    pub plugin: String,
    pub title: String,
    pub created_at: i64,
    pub data: Value,
}

pub struct Opened {
    pub created: i64,
    pub version: String,
    pub payload: Payload,
    pub automations: Vec<(String, AutomationBody, Arc<Automation>)>,
}

pub fn valid_passphrase(passphrase: &str) -> bool {
    passphrase.chars().count() >= MIN_PASSPHRASE
        && passphrase.len() <= MAX_PASSPHRASE
        && passphrase.chars().collect::<HashSet<_>>().len() >= MIN_DISTINCT
}

fn derive(passphrase: &str, salt: &[u8]) -> anyhow::Result<Aes256Gcm> {
    let params = Params::new(KDF_M, KDF_T, KDF_P, Some(32)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow::anyhow!("bad key"))
}

pub fn seal(payload: &Payload, passphrase: &str, created: i64) -> anyhow::Result<Vec<u8>> {
    seal_raw(&serde_json::to_vec(payload)?, passphrase, created, FORMAT)
}

fn seal_raw(plain: &[u8], passphrase: &str, created: i64, format: u32) -> anyhow::Result<Vec<u8>> {
    let salt: [u8; 16] = rand::random();
    let nonce: [u8; 12] = rand::random();
    let header = serde_json::to_vec(&Header {
        format,
        casona: CORE_VERSION.into(),
        created,
        kdf: Kdf {
            alg: "argon2id".into(),
            m: KDF_M,
            t: KDF_T,
            p: KDF_P,
            salt: STANDARD.encode(salt),
        },
        nonce: STANDARD.encode(nonce),
    })?;
    let mut out = MAGIC.to_vec();
    out.extend((header.len() as u16).to_be_bytes());
    out.extend(&header);
    let cipher = derive(passphrase, &salt)?
        .encrypt(&Nonce::<Aes256Gcm>::from(nonce), AeadPayload { msg: plain, aad: &out })
        .map_err(|_| anyhow::anyhow!("encryption failed"))?;
    out.extend(cipher);
    let sum = Sha256::digest(&out);
    out.extend(sum);
    anyhow::ensure!(out.len() <= MAX_FILE, "settings too large to export");
    Ok(out)
}

fn safe_version(v: &str) -> bool {
    (1..=32).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
}

pub fn open(file: &[u8], passphrase: &str) -> Result<Opened, OpenError> {
    let prefix = MAGIC.len() + 2;
    if file.len() > MAX_FILE || file.len() < prefix + CHECKSUM || !file.starts_with(MAGIC) {
        return Err(OpenError::Damaged);
    }
    let (body, sum) = file.split_at(file.len() - CHECKSUM);
    if Sha256::digest(body).as_slice() != sum {
        return Err(OpenError::Damaged);
    }
    let len = u16::from_be_bytes([body[MAGIC.len()], body[MAGIC.len() + 1]]) as usize;
    if len > MAX_HEADER || body.len() < prefix + len {
        return Err(OpenError::Damaged);
    }
    let (aad, cipher) = body.split_at(prefix + len);
    let raw: Value = serde_json::from_slice(&aad[prefix..]).map_err(|_| OpenError::Damaged)?;
    let format = raw.get("format").and_then(Value::as_u64).ok_or(OpenError::Damaged)?;
    if format > FORMAT as u64 {
        let made_by = raw.get("casona").and_then(Value::as_str).filter(|v| safe_version(v));
        return Err(made_by.map_or(OpenError::Damaged, |v| OpenError::Newer(v.into())));
    }
    let header: Header = serde_json::from_value(raw).map_err(|_| OpenError::Damaged)?;
    if !(1..=FORMAT).contains(&header.format)
        || !safe_version(&header.casona)
        || header.kdf.alg != "argon2id"
        || (header.kdf.m, header.kdf.t, header.kdf.p) != (KDF_M, KDF_T, KDF_P)
    {
        return Err(OpenError::Damaged);
    }
    let salt = STANDARD.decode(&header.kdf.salt).map_err(|_| OpenError::Damaged)?;
    let nonce: [u8; 12] = STANDARD
        .decode(&header.nonce)
        .ok()
        .and_then(|n| n.try_into().ok())
        .ok_or(OpenError::Damaged)?;
    if salt.len() != 16 {
        return Err(OpenError::Damaged);
    }
    let plain = derive(passphrase, &salt)
        .map_err(|_| OpenError::Damaged)?
        .decrypt(&Nonce::<Aes256Gcm>::from(nonce), AeadPayload { msg: cipher, aad })
        .map_err(|_| OpenError::Passphrase)?;
    let mut payload: Payload = serde_json::from_slice(&plain).map_err(|_| OpenError::Damaged)?;
    if header.format >= 7 && payload.disabled_plugins.is_none() {
        return Err(OpenError::Damaged);
    }
    if header.format >= 9 {
        if payload.home.is_none() {
            return Err(OpenError::Damaged);
        }
    } else if payload.home.is_some() || !payload.upgrade_home() {
        return Err(OpenError::Damaged);
    }
    let automations = payload.validate().ok_or(OpenError::Damaged)?;
    Ok(Opened {
        created: header.created,
        version: header.casona,
        payload,
        automations,
    })
}

fn name(value: &str, max: usize) -> bool {
    !value.is_empty() && value.chars().count() <= max
}

fn lower_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn usable_hash(hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    let Ok(params) = Params::try_from(&parsed) else {
        return false;
    };
    parsed.algorithm.as_str() == "argon2id"
        && parsed.version == Some(19)
        && parsed.salt.is_some()
        && parsed.hash.is_some_and(|h| h.len() == 32)
        && params.m_cost() <= KDF_M
        && params.t_cost() <= 10
        && params.p_cost() <= 4
}

fn unique<T: Eq + std::hash::Hash>(items: impl IntoIterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    items.into_iter().all(|i| seen.insert(i))
}

impl Payload {
    pub fn counts(&self) -> Counts {
        Counts {
            users: self.users.len(),
            tokens: self.users.iter().map(|u| u.tokens.len()).sum(),
            rooms: self.rooms.len(),
            dashboards: self.dashboards.len(),
            automations: self.automations.len(),
            connections: self.entries.len(),
        }
    }

    fn upgrade_home(&mut self) -> bool {
        let Some(at) = self.dashboards.iter().position(|d| d.id == OLD_HOME) else {
            return false;
        };
        let dashboard = if self.dashboards[at].widgets.is_empty() {
            self.dashboards.remove(at);
            None
        } else {
            Some(OLD_HOME)
        };
        self.home = Some(Home { dashboard });
        true
    }

    fn validate(&self) -> Option<Vec<(String, AutomationBody, Arc<Automation>)>> {
        let users_ok = self.users.iter().all(|u| {
            u.name.len() <= MAX_NAME
                && !u.name.is_empty()
                && usable_hash(&u.password_hash)
                && u.tokens
                    .iter()
                    .all(|t| name(&t.name, MAX_NAME) && lower_hex(&t.hash, 64))
        }) && unique(self.users.iter().map(|u| &u.name))
            && unique(self.users.iter().flat_map(|u| &u.tokens).map(|t| &t.hash))
            && self.users.iter().any(|u| u.role == Role::Admin);
        let rooms: HashSet<i64> = self.rooms.iter().map(|r| r.id).collect();
        let rooms_ok = self.rooms.iter().all(|r| name(&r.name, MAX_NAME))
            && rooms.len() == self.rooms.len()
            && unique(self.rooms.iter().map(|r| r.name.to_ascii_lowercase()));
        let labels_ok = self.devices.iter().all(|d| {
            lower_hex(&d.id, 16)
                && d.name.as_deref().is_none_or(|n| name(n, MAX_NAME))
                && d.room.is_none_or(|r| rooms.contains(&r))
                && d.snapshot_minutes
                    .is_none_or(|m| crate::model::SNAPSHOT_MINUTES.contains(&m))
        }) && unique(self.devices.iter().map(|d| &d.id));
        let dashboards_ok = self.dashboards.len() <= MAX_DASHBOARDS as usize
            && self
                .home
                .as_ref()
                .is_some_and(|h| h.dashboard.is_none_or(|id| self.dashboards.iter().any(|d| d.id == id)))
            && unique(self.dashboards.iter().map(|d| d.id))
            && self.dashboards.iter().all(|d| {
                name(&d.name, MAX_DASHBOARD_NAME)
                    && d.widgets.len() <= MAX_WIDGETS as usize
                    && d.widgets.iter().all(|w| {
                        check_shape(w.kind, &w.sources).is_ok() && w.title.as_deref().is_none_or(|t| name(t, MAX_TITLE))
                    })
            });
        let entries_ok = self.entries.iter().all(|e| {
            lower_hex(&e.id, 32)
                && valid_plugin_id(&e.plugin)
                && e.title.len() <= MAX_ENTRY_TITLE
                && e.data.is_object()
                && serde_json::to_vec(&e.data).is_ok_and(|d| d.len() <= MAX_ENTRY_DATA)
        }) && unique(self.entries.iter().map(|e| &e.id));
        let address_ok = self.address.as_ref().is_none_or(crate::address::Saved::valid);
        let disabled_ok = self.disabled_plugins.as_ref().is_none_or(|d| {
            d.len() <= MAX_DISABLED_PLUGINS && d.iter().all(|p| valid_plugin_id(p)) && unique(d.iter())
        });
        if !(users_ok
            && rooms_ok
            && labels_ok
            && dashboards_ok
            && entries_ok
            && address_ok
            && disabled_ok
            && self.assistant.valid())
            || self.automations.len() > MAX_AUTOMATIONS
            || !unique(self.automations.iter().map(|a| &a.id))
        {
            return None;
        }
        self.automations
            .iter()
            .map(|a| {
                a.body
                    .compile(&a.id)
                    .ok()
                    .map(|c| (a.id.clone(), a.body.clone(), Arc::new(c)))
            })
            .collect()
    }

    pub async fn read(conn: &mut SqliteConnection, entries: Option<&Entries>) -> anyhow::Result<Payload> {
        let rows: Vec<(i64, String, String, Role, i64, Option<Lang>)> =
            sqlx::query_as("SELECT id, name, password_hash, role, created_at, lang FROM users ORDER BY id")
                .fetch_all(&mut *conn)
                .await?;
        let tokens: Vec<(i64, String, String, i64)> =
            sqlx::query_as("SELECT user_id, name, hash, created_at FROM tokens ORDER BY id")
                .fetch_all(&mut *conn)
                .await?;
        let users = rows
            .into_iter()
            .map(|(id, name, password_hash, role, created_at, lang)| User {
                name,
                password_hash,
                role,
                created_at,
                lang,
                tokens: tokens
                    .iter()
                    .filter(|t| t.0 == id)
                    .map(|(_, name, hash, created_at)| Token {
                        name: name.clone(),
                        hash: hash.clone(),
                        created_at: *created_at,
                    })
                    .collect(),
            })
            .collect();
        let rooms = sqlx::query_as::<_, (i64, String, RoomIcon, i64)>(
            "SELECT id, name, icon, position FROM rooms ORDER BY position, id",
        )
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .map(|(id, name, icon, position)| Room {
            id,
            name,
            icon,
            position,
        })
        .collect();
        let devices = sqlx::query_as(
            "SELECT id, name, room, display_type, icon, enabled, always_on, snapshot_minutes FROM device_labels ORDER BY id",
        )
        .fetch_all(&mut *conn)
        .await?;
        let disabled_plugins = sqlx::query_scalar("SELECT plugin FROM disabled_plugins ORDER BY plugin")
            .fetch_all(&mut *conn)
            .await?;
        let boards: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM dashboards ORDER BY id")
            .fetch_all(&mut *conn)
            .await?;
        let widgets: Vec<(i64, WidgetType, String, Option<String>)> =
            sqlx::query_as("SELECT dashboard, type, sources, title FROM widgets ORDER BY dashboard, position, id")
                .fetch_all(&mut *conn)
                .await?;
        let home = Home {
            dashboard: sqlx::query_scalar("SELECT dashboard FROM home")
                .fetch_one(&mut *conn)
                .await?,
        };
        let mut dashboards = Vec::new();
        for (id, name) in boards {
            let widgets = widgets
                .iter()
                .filter(|w| w.0 == id)
                .map(|(_, kind, sources, title)| {
                    Ok(Widget {
                        kind: *kind,
                        sources: serde_json::from_str(sources)?,
                        title: title.clone(),
                    })
                })
                .collect::<anyhow::Result<_>>()?;
            dashboards.push(Dashboard { id, name, widgets });
        }
        let automations = sqlx::query_as::<_, (String, String)>("SELECT id, body FROM automations ORDER BY id")
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|(id, body)| {
                Ok(StoredAutomation {
                    id,
                    body: serde_json::from_str(&body)?,
                })
            })
            .collect::<anyhow::Result<_>>()?;
        let entries = match entries {
            Some(store) => store
                .read_all(conn)
                .await?
                .into_iter()
                .map(|(e, data)| StoredEntry {
                    id: e.id,
                    plugin: e.plugin,
                    title: e.title,
                    created_at: e.created_at,
                    data,
                })
                .collect(),
            None => {
                let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM entries")
                    .fetch_one(&mut *conn)
                    .await?;
                anyhow::ensure!(n == 0, "entries can't be read without the master key");
                Vec::new()
            }
        };
        Ok(Payload {
            users,
            rooms,
            devices,
            dashboards,
            automations,
            entries,
            address: None,
            assistant: crate::assistant::Recognition::read(conn).await?,
            disabled_plugins: Some(disabled_plugins),
            home: Some(home),
        })
    }

    pub async fn write(&self, conn: &mut SqliteConnection, entries: Option<&Entries>) -> anyhow::Result<()> {
        self.assistant.write(conn, false).await?;
        for table in [
            "DELETE FROM users",
            "DELETE FROM dashboards",
            "DELETE FROM device_labels",
            "DELETE FROM rooms",
            "DELETE FROM automations",
            "DELETE FROM entries",
            "DELETE FROM entry_requests",
            "DELETE FROM address",
            "DELETE FROM disabled_plugins",
        ] {
            sqlx::query(table).execute(&mut *conn).await?;
        }
        for user in &self.users {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO users (name, password_hash, role, created_at, lang) VALUES (?, ?, ?, ?, ?) RETURNING id",
            )
            .bind(&user.name)
            .bind(&user.password_hash)
            .bind(user.role)
            .bind(user.created_at)
            .bind(user.lang)
            .fetch_one(&mut *conn)
            .await?;
            for token in &user.tokens {
                sqlx::query("INSERT INTO tokens (user_id, name, hash, created_at) VALUES (?, ?, ?, ?)")
                    .bind(id)
                    .bind(&token.name)
                    .bind(&token.hash)
                    .bind(token.created_at)
                    .execute(&mut *conn)
                    .await?;
            }
        }
        for room in &self.rooms {
            sqlx::query("INSERT INTO rooms (id, name, icon, position) VALUES (?, ?, ?, ?)")
                .bind(room.id)
                .bind(&room.name)
                .bind(room.icon)
                .bind(room.position)
                .execute(&mut *conn)
                .await?;
        }
        let referenced = self
            .rooms
            .iter()
            .map(|r| r.id)
            .chain(
                self.dashboards
                    .iter()
                    .flat_map(|d| &d.widgets)
                    .filter_map(|w| w.sources.room),
            )
            .max()
            .unwrap_or(0);
        sqlx::query("UPDATE sqlite_sequence SET seq = max(seq, ?) WHERE name = 'rooms'")
            .bind(referenced)
            .execute(&mut *conn)
            .await?;
        sqlx::query("INSERT INTO sqlite_sequence (name, seq) SELECT 'rooms', ? WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'rooms')")
            .bind(referenced)
            .execute(&mut *conn)
            .await?;
        for label in &self.devices {
            sqlx::query(
                "INSERT INTO device_labels (id, name, room, display_type, icon, enabled, always_on, snapshot_minutes) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&label.id)
            .bind(&label.name)
            .bind(label.room)
            .bind(label.display_type)
            .bind(label.icon)
            .bind(label.enabled)
            .bind(label.always_on)
            .bind(label.snapshot_minutes)
            .execute(&mut *conn)
            .await?;
        }
        for plugin in self.disabled() {
            sqlx::query("INSERT INTO disabled_plugins (plugin) VALUES (?)")
                .bind(&plugin)
                .execute(&mut *conn)
                .await?;
        }
        for dashboard in &self.dashboards {
            sqlx::query("INSERT INTO dashboards (id, name) VALUES (?, ?)")
                .bind(dashboard.id)
                .bind(&dashboard.name)
                .execute(&mut *conn)
                .await?;
            for (position, widget) in dashboard.widgets.iter().enumerate() {
                sqlx::query("INSERT INTO widgets (dashboard, position, type, sources, title) VALUES (?, ?, ?, ?, ?)")
                    .bind(dashboard.id)
                    .bind(position as i64)
                    .bind(widget.kind)
                    .bind(serde_json::to_string(&widget.sources)?)
                    .bind(&widget.title)
                    .execute(&mut *conn)
                    .await?;
            }
        }
        sqlx::query("INSERT INTO home (id, dashboard) VALUES (1, ?) ON CONFLICT (id) DO UPDATE SET dashboard = excluded.dashboard")
            .bind(self.home.as_ref().and_then(|h| h.dashboard))
            .execute(&mut *conn)
            .await?;
        for automation in &self.automations {
            sqlx::query("INSERT INTO automations (id, body, updated_at) VALUES (?, ?, ?)")
                .bind(&automation.id)
                .bind(serde_json::to_string(&automation.body)?)
                .bind(crate::model::now_ms())
                .execute(&mut *conn)
                .await?;
        }
        if !self.entries.is_empty() {
            let store = entries.ok_or_else(|| anyhow::anyhow!("entries need the master key"))?;
            for e in &self.entries {
                let entry = Entry {
                    id: e.id.clone(),
                    plugin: e.plugin.clone(),
                    title: e.title.clone(),
                    created_at: e.created_at,
                };
                store.insert(conn, &entry, &e.data).await?;
            }
        }
        Ok(())
    }

    pub fn labels(&self) -> HashMap<String, Label> {
        self.devices
            .iter()
            .map(|d| {
                (
                    d.id.clone(),
                    Label {
                        name: d.name.clone(),
                        room: d.room,
                        display_type: d.display_type,
                        icon: d.icon,
                        enabled: d.enabled,
                        always_on: d.always_on,
                        snapshot_minutes: d.snapshot_minutes,
                    },
                )
            })
            .collect()
    }

    pub fn disabled(&self) -> HashSet<String> {
        self.disabled_plugins.iter().flatten().cloned().collect()
    }

    pub fn entry_list(&self) -> Vec<Entry> {
        self.entries
            .iter()
            .map(|e| Entry {
                id: e.id.clone(),
                plugin: e.plugin.clone(),
                title: e.title.clone(),
                created_at: e.created_at,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, utoipa::ToSchema)]
pub struct Counts {
    pub users: usize,
    pub tokens: usize,
    pub rooms: usize,
    pub dashboards: usize,
    pub automations: usize,
    pub connections: usize,
}

#[cfg(test)]
mod tests {
    use argon2::password_hash::PasswordHasher;
    use serde_json::json;

    use super::*;

    const PASS: &str = "copper kettle harbour lamp";

    fn hash() -> String {
        Argon2::default()
            .hash_password(b"admin-password-1")
            .unwrap()
            .to_string()
    }

    fn sample() -> Payload {
        Payload {
            users: vec![User {
                name: "admin".into(),
                password_hash: hash(),
                role: Role::Admin,
                created_at: 1,
                lang: Some(Lang::It),
                tokens: vec![Token {
                    name: "script".into(),
                    hash: "a".repeat(64),
                    created_at: 2,
                }],
            }],
            rooms: vec![Room {
                id: 3,
                name: "Kitchen".into(),
                icon: RoomIcon::Kitchen,
                position: 0,
            }],
            devices: vec![DeviceLabel {
                id: "0123456789abcdef".into(),
                name: Some("Lamp".into()),
                room: Some(3),
                display_type: Some(DisplayType::Lamp),
                icon: Some(DeviceIcon::Moon),
                enabled: false,
                always_on: true,
                snapshot_minutes: Some(60),
            }],
            dashboards: vec![Dashboard {
                id: 2,
                name: "Ground floor".into(),
                widgets: vec![Widget {
                    kind: WidgetType::Group,
                    sources: Sources {
                        room: Some(9),
                        ..Sources::default()
                    },
                    title: None,
                }],
            }],
            automations: Vec::new(),
            entries: vec![StoredEntry {
                id: "b".repeat(32),
                plugin: "mysa".into(),
                title: "Home".into(),
                created_at: 4,
                data: json!({"refresh_token": "s3cret"}),
            }],
            assistant: crate::assistant::Recognition::default(),
            disabled_plugins: Some(vec!["tapo".into()]),
            home: Some(Home { dashboard: Some(2) }),
            address: Some(crate::address::Saved {
                name: "demo".into(),
                ip: "192.168.1.20".into(),
                token: "6c3a1f2e-9b4d-4e1a-8f7c-2d5e6a7b8c9d".into(),
            }),
        }
    }

    fn resum(file: &mut Vec<u8>) {
        file.truncate(file.len() - CHECKSUM);
        let sum = Sha256::digest(&file[..]);
        file.extend(sum);
    }

    fn reheader(file: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
        let len = u16::from_be_bytes([file[MAGIC.len()], file[MAGIC.len() + 1]]) as usize;
        let start = MAGIC.len() + 2;
        let mut header: Value = serde_json::from_slice(&file[start..start + len]).unwrap();
        edit(&mut header);
        let header = serde_json::to_vec(&header).unwrap();
        let mut out = MAGIC.to_vec();
        out.extend((header.len() as u16).to_be_bytes());
        out.extend(header);
        out.extend(&file[start + len..]);
        resum(&mut out);
        out
    }

    #[test]
    fn round_trip_keeps_every_section() {
        let payload = sample();
        let file = seal(&payload, PASS, 42).unwrap();
        assert!(!String::from_utf8_lossy(&file).contains("s3cret"));
        assert!(!String::from_utf8_lossy(&file).contains("6c3a1f2e"));
        assert!(!format!("{:?}", payload.address).contains("6c3a1f2e"));
        let opened = open(&file, PASS).unwrap();
        assert_eq!(opened.payload, payload);
        assert_eq!(opened.created, 42);
        assert_eq!(opened.version, CORE_VERSION);
        assert_eq!(opened.payload.counts().tokens, 1);
    }

    #[test]
    fn wrong_passphrase_and_damage_are_told_apart() {
        let file = seal(&sample(), PASS, 0).unwrap();
        assert_eq!(
            open(&file, "copper kettle harbour lamb").err(),
            Some(OpenError::Passphrase)
        );
        let mut flipped = file.clone();
        let at = flipped.len() - CHECKSUM - 5;
        flipped[at] ^= 1;
        assert_eq!(open(&flipped, PASS).err(), Some(OpenError::Damaged));
        resum(&mut flipped);
        assert_eq!(open(&flipped, PASS).err(), Some(OpenError::Passphrase));
        let created = reheader(&file, |h| h["created"] = json!(7));
        assert_eq!(open(&created, PASS).err(), Some(OpenError::Passphrase));
        assert_eq!(open(b"not a backup", PASS).err(), Some(OpenError::Damaged));
    }

    #[test]
    fn newer_format_names_its_version_and_odd_kdf_is_damaged() {
        let file = seal(&sample(), PASS, 0).unwrap();
        let newer = reheader(&file, |h| {
            h["format"] = json!(FORMAT + 1);
            h["casona"] = json!("0.3.0");
        });
        assert_eq!(open(&newer, PASS).err(), Some(OpenError::Newer("0.3.0".into())));
        assert_eq!(
            OpenError::Newer("0.3.0".into()).message(),
            format!("Made by Casona v0.3.0 · this is v{CORE_VERSION}")
        );
        let hostile = reheader(&file, |h| {
            h["format"] = json!(FORMAT + 1);
            h["casona"] = json!("<b>x</b>");
        });
        assert_eq!(open(&hostile, PASS).err(), Some(OpenError::Damaged));
        let heavy = reheader(&file, |h| h["kdf"]["m"] = json!(4 * 1024 * 1024));
        assert_eq!(open(&heavy, PASS).err(), Some(OpenError::Damaged));
    }

    #[test]
    fn format_1_files_open_without_an_address_and_bad_addresses_are_damaged() {
        let mut raw = serde_json::to_value(sample()).unwrap();
        raw.as_object_mut().unwrap().remove("address");
        raw.as_object_mut().unwrap().remove("assistant");
        raw["users"][0].as_object_mut().unwrap().remove("lang");
        raw["devices"][0].as_object_mut().unwrap().remove("display_type");
        raw["devices"][0].as_object_mut().unwrap().remove("icon");
        raw["devices"][0].as_object_mut().unwrap().remove("enabled");
        raw["devices"][0].as_object_mut().unwrap().remove("always_on");
        raw["devices"][0].as_object_mut().unwrap().remove("snapshot_minutes");
        raw.as_object_mut().unwrap().remove("disabled_plugins");
        raw.as_object_mut().unwrap().remove("home");
        raw["dashboards"][0]["id"] = json!(1);
        let current = seal_raw(&serde_json::to_vec(&raw).unwrap(), PASS, 0, FORMAT).unwrap();
        assert_eq!(open(&current, PASS).err(), Some(OpenError::Damaged));
        let old = seal_raw(&serde_json::to_vec(&raw).unwrap(), PASS, 0, 1).unwrap();
        let opened = open(&old, PASS).unwrap().payload;
        assert!(opened.devices[0].enabled && !opened.devices[0].always_on && opened.disabled().is_empty());
        assert_eq!((opened.address, opened.users[0].lang), (None, None));
        assert_eq!(opened.assistant, crate::assistant::Recognition::default());
        assert_eq!((opened.devices[0].display_type, opened.devices[0].icon), (None, None));
        for (field, value) in [("ip", "8.8.8.8"), ("name", "Bad Name"), ("token", "nope")] {
            let mut raw = serde_json::to_value(sample()).unwrap();
            raw["address"][field] = json!(value);
            let file = seal_raw(&serde_json::to_vec(&raw).unwrap(), PASS, 0, FORMAT).unwrap();
            assert_eq!(open(&file, PASS).err(), Some(OpenError::Damaged), "{field}");
        }
    }

    #[test]
    fn older_formats_keep_a_filled_home_and_turn_an_empty_one_into_auto() {
        let older = |edit: fn(&mut Value)| {
            let mut raw = serde_json::to_value(sample()).unwrap();
            raw.as_object_mut().unwrap().remove("home");
            raw["dashboards"][0]["id"] = json!(1);
            edit(&mut raw);
            open(
                &seal_raw(&serde_json::to_vec(&raw).unwrap(), PASS, 0, FORMAT - 1).unwrap(),
                PASS,
            )
            .map(|o| o.payload)
        };
        let filled = older(|_| {}).unwrap();
        assert_eq!(
            (filled.home, filled.dashboards[0].id),
            (Some(Home { dashboard: Some(1) }), 1)
        );
        let empty = older(|raw| {
            raw["dashboards"][0]["widgets"] = json!([]);
            raw["dashboards"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id": 4, "name": "Energy", "widgets": []}));
        })
        .unwrap();
        assert_eq!(empty.home, Some(Home { dashboard: None }));
        assert_eq!(empty.dashboards.iter().map(|d| d.id).collect::<Vec<_>>(), [4]);
        assert_eq!(
            older(|raw| raw["dashboards"][0]["id"] = json!(2)).err(),
            Some(OpenError::Damaged)
        );
        assert_eq!(
            older(|raw| raw["home"] = json!({"dashboard": null})).err(),
            Some(OpenError::Damaged)
        );
    }

    #[test]
    fn oversized_files_are_refused() {
        let mut file = seal(&sample(), PASS, 0).unwrap();
        file.resize(MAX_FILE + 1, 0);
        resum(&mut file);
        assert_eq!(open(&file, PASS).err(), Some(OpenError::Damaged));
        let mut big = sample();
        big.entries[0].data = json!({"blob": "x".repeat(MAX_FILE)});
        assert!(seal(&big, PASS, 0).is_err());
    }

    #[test]
    fn invalid_payloads_are_damaged() {
        let cases: Vec<fn(&mut Payload)> = vec![
            |p| p.users[0].role = Role::User,
            |p| p.users[0].password_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA".into(),
            |p| p.users[0].password_hash = hash().replace("m=19456", "m=4194304"),
            |p| {
                let t = p.users[0].tokens[0].clone();
                p.users[0].tokens.push(t);
            },
            |p| p.home = None,
            |p| p.home = Some(Home { dashboard: Some(9) }),
            |p| p.devices[0].room = Some(99),
            |p| p.devices[0].snapshot_minutes = Some(5),
            |p| p.entries[0].plugin = "core".into(),
            |p| p.disabled_plugins = Some(vec!["core".into()]),
            |p| p.disabled_plugins = Some(vec!["tapo".into(), "tapo".into()]),
            |p| p.disabled_plugins = Some((0..65).map(|i| format!("p{i}")).collect()),
            |p| {
                p.rooms.push(Room {
                    id: 4,
                    name: "kitchen".into(),
                    icon: RoomIcon::Other,
                    position: 1,
                })
            },
        ];
        for (i, case) in cases.iter().enumerate() {
            let mut payload = sample();
            case(&mut payload);
            let file = seal(&payload, PASS, 0).unwrap();
            assert_eq!(open(&file, PASS).err(), Some(OpenError::Damaged), "case {i}");
        }
        let mut raw = serde_json::to_value(sample()).unwrap();
        raw["extra"] = json!([]);
        let file = seal_raw(&serde_json::to_vec(&raw).unwrap(), PASS, 0, FORMAT).unwrap();
        assert_eq!(open(&file, PASS).err(), Some(OpenError::Damaged));
    }

    #[test]
    fn passphrases_need_length_and_variety() {
        assert!(valid_passphrase(PASS));
        assert!(!valid_passphrase("short phrase"));
        assert!(!valid_passphrase(&"ab".repeat(20)));
    }
}
