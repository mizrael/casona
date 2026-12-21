use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Nonce, Payload as AeadPayload};
use argon2::password_hash::phc::PasswordHash;
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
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
pub const FORMAT: u32 = 10;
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
const MAX_ISSUES: usize = 100;
const MAX_ISSUE_NAME: usize = 64;
const MAX_UNKNOWN_FIELDS: usize = 8;
const SECTIONS: [&str; 11] = [
    "users",
    "rooms",
    "devices",
    "dashboards",
    "automations",
    "entries",
    "address",
    "assistant",
    "disabled_plugins",
    "uninstalled_plugins",
    "home",
];

#[derive(Debug, PartialEq)]
pub enum OpenError {
    Passphrase,
    Newer(String),
    Damaged,
    NoAdmin,
}

impl OpenError {
    pub fn message(&self) -> String {
        match self {
            OpenError::Passphrase => "Wrong passphrase".into(),
            OpenError::Newer(made_by) => {
                format!("Made by a newer Casona (v{made_by}) · update this one (v{CORE_VERSION})")
            }
            OpenError::Damaged => "File damaged or not a Casona backup".into(),
            OpenError::NoAdmin => "No valid admin in this backup".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = BackupLevel)]
pub enum Level {
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = BackupSection)]
pub enum Section {
    File,
    Users,
    Tokens,
    Rooms,
    Devices,
    Dashboards,
    Automations,
    Connections,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = BackupReason)]
pub enum Reason {
    Newer,
    UnknownSection,
    UnknownFields,
    Missing,
    Invalid,
    Duplicate,
    TooMany,
    RoomCleared,
    WidgetsDropped,
    HomeAuto,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[schema(as = BackupIssue)]
pub struct Issue {
    pub level: Level,
    pub section: Section,
    pub reason: Reason,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    pub issues: Vec<Issue>,
    pub more: usize,
}

fn display(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(MAX_ISSUE_NAME).collect()
}

impl Report {
    pub fn add(&mut self, level: Level, section: Section, reason: Reason, name: Option<&str>) {
        if self.issues.len() >= MAX_ISSUES {
            self.more += 1;
            return;
        }
        self.issues.push(Issue {
            level,
            section,
            reason,
            name: name.map(display),
        });
    }

    pub fn warn(&mut self, section: Section, reason: Reason, name: Option<&str>) {
        self.add(Level::Warning, section, reason, name);
    }

    pub fn error(&mut self, section: Section, reason: Reason, name: Option<&str>) {
        self.add(Level::Error, section, reason, name);
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    format: u32,
    casona: String,
    created: i64,
    kdf: Kdf,
    nonce: String,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Kdf {
    alg: String,
    m: u32,
    t: u32,
    p: u32,
    salt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Payload {
    pub users: Vec<User>,
    pub rooms: Vec<Room>,
    pub devices: Vec<DeviceLabel>,
    pub dashboards: Vec<Dashboard>,
    pub automations: Vec<StoredAutomation>,
    pub entries: Vec<StoredEntry>,
    #[serde(default)]
    pub address: Option<crate::address::Saved>,
    #[serde(skip)]
    pub keep_address: bool,
    #[serde(default)]
    pub assistant: crate::assistant::Recognition,
    #[serde(default)]
    pub disabled_plugins: Option<Vec<String>>,
    #[serde(default)]
    pub uninstalled_plugins: Option<Vec<String>>,
    #[serde(default)]
    pub home: Option<Home>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Home {
    pub dashboard: Option<i64>,
}

const OLD_HOME: i64 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub name: String,
    pub password_hash: String,
    pub role: Role,
    pub created_at: i64,
    #[serde(default)]
    pub lang: Option<Lang>,
    #[serde(default, skip_deserializing)]
    pub tokens: Vec<Token>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Token {
    pub name: String,
    pub hash: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Room {
    pub id: i64,
    pub name: String,
    pub icon: RoomIcon,
    pub position: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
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
}

fn on() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dashboard {
    pub id: i64,
    pub name: String,
    #[serde(default, skip_deserializing)]
    pub widgets: Vec<Widget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Widget {
    #[serde(rename = "type")]
    pub kind: WidgetType,
    pub sources: Sources,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredAutomation {
    pub id: String,
    pub body: AutomationBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    pub format: u32,
    pub payload: Payload,
    pub automations: Vec<(String, AutomationBody, Arc<Automation>)>,
    pub report: Report,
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
    let newer = || {
        let made_by = raw.get("casona").and_then(Value::as_str).filter(|v| safe_version(v));
        made_by.map_or(OpenError::Damaged, |v| OpenError::Newer(v.into()))
    };
    let header: Header = match serde_json::from_value(raw.clone()) {
        Ok(header) => header,
        Err(_) if format > FORMAT as u64 => return Err(newer()),
        Err(_) => return Err(OpenError::Damaged),
    };
    if header.format == 0 || !safe_version(&header.casona) {
        return Err(OpenError::Damaged);
    }
    if header.kdf.alg != "argon2id" || (header.kdf.m, header.kdf.t, header.kdf.p) != (KDF_M, KDF_T, KDF_P) {
        return Err(if header.format > FORMAT {
            newer()
        } else {
            OpenError::Damaged
        });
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
    let mut report = Report::default();
    if header.format > FORMAT {
        report.warn(Section::File, Reason::Newer, None);
    }
    let (payload, automations) = import(&plain, header.format, &mut report)?;
    Ok(Opened {
        created: header.created,
        version: header.casona,
        format: header.format,
        payload,
        automations,
        report,
    })
}

pub fn import(plain: &[u8], format: u32, report: &mut Report) -> Result<(Payload, Compiled), OpenError> {
    let sections = serde_json::from_slice::<Fields>(plain).map_err(|_| OpenError::Damaged)?;
    Payload::salvage(sections, format, report)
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

pub type Compiled = Vec<(String, AutomationBody, Arc<Automation>)>;
type Fields<'a> = BTreeMap<String, &'a RawValue>;

fn text(raw: Option<&RawValue>) -> Option<String> {
    serde_json::from_str::<String>(raw?.get())
        .ok()
        .filter(|v| !v.is_empty())
        .map(|v| display(&v))
}

fn label(fields: &Fields, key: &str) -> Option<String> {
    text(fields.get(key).copied())
}

fn list<'a>(sections: &mut Fields<'a>, key: &str, section: Section, report: &mut Report) -> Vec<&'a RawValue> {
    let Some(raw) = sections.remove(key) else {
        report.warn(section, Reason::Missing, Some(key));
        return Vec::new();
    };
    serde_json::from_str(raw.get()).unwrap_or_else(|_| {
        report.error(section, Reason::Invalid, Some(key));
        Vec::new()
    })
}

#[derive(Default)]
struct Rows {
    known: Option<HashSet<String>>,
    unknown: BTreeSet<String>,
}

impl Rows {
    fn parse<'a, T: DeserializeOwned + Serialize>(&mut self, item: &'a RawValue) -> (Option<T>, Fields<'a>) {
        let Ok(fields) = serde_json::from_str::<Fields<'a>>(item.get()) else {
            return (None, Fields::new());
        };
        let Ok(row) = serde_json::from_str::<T>(item.get()) else {
            return (None, fields);
        };
        if self.known.is_none()
            && let Ok(Value::Object(out)) = serde_json::to_value(&row)
        {
            self.known = Some(out.into_iter().map(|(k, _)| k).collect());
        }
        if let Some(known) = &self.known {
            for key in fields.keys().filter(|k| !known.contains(*k)) {
                if self.unknown.len() < MAX_UNKNOWN_FIELDS {
                    self.unknown.insert(display(key));
                }
            }
        }
        (Some(row), fields)
    }

    fn finish(self, section: Section, report: &mut Report) {
        if !self.unknown.is_empty() {
            let names = self.unknown.into_iter().collect::<Vec<_>>().join(", ");
            report.warn(section, Reason::UnknownFields, Some(&names));
        }
    }
}

fn nested<'a>(fields: &Fields<'a>, key: &str) -> Option<Vec<&'a RawValue>> {
    match fields.get(key) {
        None => Some(Vec::new()),
        Some(raw) => serde_json::from_str(raw.get()).ok(),
    }
}

fn salvage_users(items: Vec<&RawValue>, report: &mut Report) -> Vec<User> {
    let (mut rows, mut token_rows) = (Rows::default(), Rows::default());
    let (mut names, mut hashes) = (HashSet::new(), HashSet::new());
    let mut users = Vec::new();
    for item in items {
        let (user, fields) = rows.parse::<User>(item);
        let Some(mut user) =
            user.filter(|u| !u.name.is_empty() && u.name.len() <= MAX_NAME && usable_hash(&u.password_hash))
        else {
            report.error(Section::Users, Reason::Invalid, label(&fields, "name").as_deref());
            continue;
        };
        if !names.insert(user.name.clone()) {
            report.error(Section::Users, Reason::Duplicate, Some(&user.name));
            continue;
        }
        let Some(tokens) = nested(&fields, "tokens") else {
            report.error(Section::Tokens, Reason::Invalid, Some(&user.name));
            users.push(user);
            continue;
        };
        for item in tokens {
            let (token, fields) = token_rows.parse::<Token>(item);
            let Some(token) = token.filter(|t| name(&t.name, MAX_NAME) && lower_hex(&t.hash, 64)) else {
                report.error(Section::Tokens, Reason::Invalid, label(&fields, "name").as_deref());
                continue;
            };
            if !hashes.insert(token.hash.clone()) {
                report.error(Section::Tokens, Reason::Duplicate, Some(&token.name));
                continue;
            }
            user.tokens.push(token);
        }
        users.push(user);
    }
    rows.finish(Section::Users, report);
    token_rows.finish(Section::Tokens, report);
    users
}

fn salvage_rooms(items: Vec<&RawValue>, report: &mut Report) -> Vec<Room> {
    let mut rows = Rows::default();
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    let mut rooms = Vec::new();
    for item in items {
        let (room, fields) = rows.parse::<Room>(item);
        let Some(room) = room.filter(|r| name(&r.name, MAX_NAME)) else {
            report.error(Section::Rooms, Reason::Invalid, label(&fields, "name").as_deref());
            continue;
        };
        let lower = room.name.to_ascii_lowercase();
        if ids.contains(&room.id) || names.contains(&lower) {
            report.error(Section::Rooms, Reason::Duplicate, Some(&room.name));
            continue;
        }
        ids.insert(room.id);
        names.insert(lower);
        rooms.push(room);
    }
    rows.finish(Section::Rooms, report);
    rooms
}

fn salvage_devices(items: Vec<&RawValue>, rooms: &[Room], report: &mut Report) -> Vec<DeviceLabel> {
    let rooms: HashSet<i64> = rooms.iter().map(|r| r.id).collect();
    let mut rows = Rows::default();
    let mut ids = HashSet::new();
    let mut devices = Vec::new();
    for item in items {
        let (device, fields) = rows.parse::<DeviceLabel>(item);
        let tag = label(&fields, "name").or_else(|| label(&fields, "id"));
        let Some(mut device) =
            device.filter(|d| lower_hex(&d.id, 16) && d.name.as_deref().is_none_or(|n| name(n, MAX_NAME)))
        else {
            report.error(Section::Devices, Reason::Invalid, tag.as_deref());
            continue;
        };
        if !ids.insert(device.id.clone()) {
            report.error(Section::Devices, Reason::Duplicate, tag.as_deref());
            continue;
        }
        if device.room.is_some_and(|id| !rooms.contains(&id)) {
            device.room = None;
            report.warn(Section::Devices, Reason::RoomCleared, tag.as_deref());
        }
        devices.push(device);
    }
    rows.finish(Section::Devices, report);
    devices
}

fn salvage_dashboards(items: Vec<&RawValue>, report: &mut Report) -> Vec<Dashboard> {
    let (mut rows, mut widget_rows) = (Rows::default(), Rows::default());
    let mut ids = HashSet::new();
    let mut dashboards = Vec::new();
    for item in items {
        let (dashboard, fields) = rows.parse::<Dashboard>(item);
        let Some(mut dashboard) = dashboard.filter(|d| name(&d.name, MAX_DASHBOARD_NAME)) else {
            report.error(Section::Dashboards, Reason::Invalid, label(&fields, "name").as_deref());
            continue;
        };
        if ids.contains(&dashboard.id) {
            report.error(Section::Dashboards, Reason::Duplicate, Some(&dashboard.name));
            continue;
        }
        if dashboards.len() >= MAX_DASHBOARDS as usize {
            report.error(Section::Dashboards, Reason::TooMany, Some(&dashboard.name));
            continue;
        }
        ids.insert(dashboard.id);
        let widgets = nested(&fields, "widgets");
        let mut dropped = widgets.is_none();
        for item in widgets.unwrap_or_default() {
            let widget = widget_rows.parse::<Widget>(item).0.filter(|w| {
                check_shape(w.kind, &w.sources).is_ok() && w.title.as_deref().is_none_or(|t| name(t, MAX_TITLE))
            });
            match widget {
                Some(widget) if dashboard.widgets.len() < MAX_WIDGETS as usize => dashboard.widgets.push(widget),
                _ => dropped = true,
            }
        }
        if dropped {
            report.warn(Section::Dashboards, Reason::WidgetsDropped, Some(&dashboard.name));
        }
        dashboards.push(dashboard);
    }
    rows.finish(Section::Dashboards, report);
    widget_rows.finish(Section::Dashboards, report);
    dashboards
}

fn salvage_home(raw: Option<&RawValue>, format: u32, dashboards: &mut Vec<Dashboard>, report: &mut Report) -> Home {
    const AUTO: Home = Home { dashboard: None };
    let wanted = match raw {
        Some(raw) => match serde_json::from_str::<Home>(raw.get()) {
            Ok(home) => home.dashboard,
            Err(_) => {
                report.error(Section::Settings, Reason::Invalid, Some("home"));
                return AUTO;
            }
        },
        None if format >= 9 => {
            report.warn(Section::Settings, Reason::Missing, Some("home"));
            return AUTO;
        }
        None => match dashboards.iter().position(|d| d.id == OLD_HOME) {
            Some(at) if dashboards[at].widgets.is_empty() => {
                dashboards.remove(at);
                None
            }
            Some(_) => Some(OLD_HOME),
            None => {
                report.warn(Section::Settings, Reason::HomeAuto, None);
                return AUTO;
            }
        },
    };
    if wanted.is_some_and(|id| !dashboards.iter().any(|d| d.id == id)) {
        report.warn(Section::Settings, Reason::HomeAuto, None);
        return AUTO;
    }
    Home { dashboard: wanted }
}

fn salvage_automations(items: Vec<&RawValue>, report: &mut Report) -> (Vec<StoredAutomation>, Compiled) {
    let mut rows = Rows::default();
    let mut ids = HashSet::new();
    let (mut stored, mut compiled) = (Vec::new(), Vec::new());
    for item in items {
        let (automation, fields) = rows.parse::<StoredAutomation>(item);
        let tag = label(&fields, "id");
        let Some(automation) = automation else {
            report.error(Section::Automations, Reason::Invalid, tag.as_deref());
            continue;
        };
        if ids.contains(&automation.id) {
            report.error(Section::Automations, Reason::Duplicate, tag.as_deref());
            continue;
        }
        if stored.len() >= MAX_AUTOMATIONS {
            report.error(Section::Automations, Reason::TooMany, tag.as_deref());
            continue;
        }
        let Ok(automation_compiled) = automation.body.compile(&automation.id) else {
            report.error(Section::Automations, Reason::Invalid, tag.as_deref());
            continue;
        };
        ids.insert(automation.id.clone());
        compiled.push((
            automation.id.clone(),
            automation.body.clone(),
            Arc::new(automation_compiled),
        ));
        stored.push(automation);
    }
    rows.finish(Section::Automations, report);
    (stored, compiled)
}

fn salvage_entries(items: Vec<&RawValue>, report: &mut Report) -> Vec<StoredEntry> {
    let mut rows = Rows::default();
    let mut ids = HashSet::new();
    let mut entries = Vec::new();
    for item in items {
        let (entry, fields) = rows.parse::<StoredEntry>(item);
        let tag = label(&fields, "title").or_else(|| label(&fields, "plugin"));
        let Some(entry) = entry.filter(|e| {
            lower_hex(&e.id, 32)
                && valid_plugin_id(&e.plugin)
                && e.title.len() <= MAX_ENTRY_TITLE
                && e.data.is_object()
                && serde_json::to_vec(&e.data).is_ok_and(|d| d.len() <= MAX_ENTRY_DATA)
        }) else {
            report.error(Section::Connections, Reason::Invalid, tag.as_deref());
            continue;
        };
        if !ids.insert(entry.id.clone()) {
            report.error(Section::Connections, Reason::Duplicate, tag.as_deref());
            continue;
        }
        entries.push(entry);
    }
    rows.finish(Section::Connections, report);
    entries
}

fn salvage_address(raw: Option<&RawValue>, format: u32, report: &mut Report) -> Option<Option<crate::address::Saved>> {
    let Some(raw) = raw else {
        if format < 2 {
            return Some(None);
        }
        report.warn(Section::Settings, Reason::Missing, Some("address"));
        return None;
    };
    match serde_json::from_str::<Option<crate::address::Saved>>(raw.get()) {
        Ok(address) if address.as_ref().is_none_or(crate::address::Saved::valid) => Some(address),
        _ => {
            report.error(Section::Settings, Reason::Invalid, Some("address"));
            None
        }
    }
}

fn salvage_assistant(raw: Option<&RawValue>, format: u32, report: &mut Report) -> crate::assistant::Recognition {
    let Some(raw) = raw else {
        if format >= 4 {
            report.warn(Section::Settings, Reason::Missing, Some("assistant"));
        }
        return Default::default();
    };
    match serde_json::from_str::<crate::assistant::Recognition>(raw.get()) {
        Ok(recognition) if recognition.valid() => recognition,
        _ => {
            report.error(Section::Settings, Reason::Invalid, Some("assistant"));
            Default::default()
        }
    }
}

fn salvage_plugins(
    raw: Option<&RawValue>,
    key: &str,
    since: u32,
    format: u32,
    report: &mut Report,
) -> Option<Vec<String>> {
    let items: Vec<&RawValue> = match raw {
        None if format < since => return Some(Vec::new()),
        None => {
            report.warn(Section::Settings, Reason::Missing, Some(key));
            return None;
        }
        Some(raw) => match serde_json::from_str(raw.get()) {
            Ok(items) => items,
            Err(_) => {
                report.error(Section::Settings, Reason::Invalid, Some(key));
                return None;
            }
        },
    };
    let mut plugins: Vec<String> = Vec::new();
    for item in items {
        match serde_json::from_str::<String>(item.get()) {
            Ok(plugin) if valid_plugin_id(&plugin) => {
                if plugins.contains(&plugin) {
                    continue;
                }
                if plugins.len() >= MAX_DISABLED_PLUGINS {
                    report.error(Section::Settings, Reason::TooMany, Some(&plugin));
                    continue;
                }
                plugins.push(plugin);
            }
            other => report.error(Section::Settings, Reason::Invalid, other.ok().as_deref()),
        }
    }
    Some(plugins)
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
            settings: self.devices.len()
                + self.disabled_plugins.as_ref().map_or(0, Vec::len)
                + self.uninstalled_plugins.as_ref().map_or(0, Vec::len)
                + usize::from(self.address.is_some())
                + usize::from(self.home.as_ref().is_some_and(|h| h.dashboard.is_some()))
                + usize::from(self.assistant != crate::assistant::Recognition::default()),
        }
    }

    fn salvage(mut sections: Fields, format: u32, report: &mut Report) -> Result<(Payload, Compiled), OpenError> {
        for key in sections.keys().filter(|k| !SECTIONS.contains(&k.as_str())) {
            report.warn(Section::File, Reason::UnknownSection, Some(key));
        }
        let users = salvage_users(list(&mut sections, "users", Section::Users, report), report);
        if !users.iter().any(|u| u.role == Role::Admin) {
            return Err(OpenError::NoAdmin);
        }
        let rooms = salvage_rooms(list(&mut sections, "rooms", Section::Rooms, report), report);
        let devices = salvage_devices(list(&mut sections, "devices", Section::Devices, report), &rooms, report);
        let mut dashboards = salvage_dashboards(list(&mut sections, "dashboards", Section::Dashboards, report), report);
        let home = salvage_home(sections.remove("home"), format, &mut dashboards, report);
        let (automations, compiled) =
            salvage_automations(list(&mut sections, "automations", Section::Automations, report), report);
        let entries = salvage_entries(list(&mut sections, "entries", Section::Connections, report), report);
        let address = salvage_address(sections.remove("address"), format, report);
        let payload = Payload {
            users,
            rooms,
            devices,
            dashboards,
            automations,
            entries,
            keep_address: address.is_none(),
            address: address.flatten(),
            assistant: salvage_assistant(sections.remove("assistant"), format, report),
            disabled_plugins: salvage_plugins(
                sections.remove("disabled_plugins"),
                "disabled_plugins",
                7,
                format,
                report,
            ),
            uninstalled_plugins: salvage_plugins(
                sections.remove("uninstalled_plugins"),
                "uninstalled_plugins",
                10,
                format,
                report,
            ),
            home: Some(home),
        };
        Ok((payload, compiled))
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
            "SELECT id, name, room, display_type, icon, enabled, always_on FROM device_labels ORDER BY id",
        )
        .fetch_all(&mut *conn)
        .await?;
        let disabled_plugins = sqlx::query_scalar("SELECT plugin FROM disabled_plugins ORDER BY plugin")
            .fetch_all(&mut *conn)
            .await?;
        let uninstalled_plugins = sqlx::query_scalar("SELECT plugin FROM uninstalled_plugins ORDER BY plugin")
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
            keep_address: false,
            assistant: crate::assistant::Recognition::read(conn).await?,
            disabled_plugins: Some(disabled_plugins),
            uninstalled_plugins: Some(uninstalled_plugins),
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
            "UPDATE updates SET auto = 0, tried = NULL",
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
                "INSERT INTO device_labels (id, name, room, display_type, icon, enabled, always_on) VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&label.id)
            .bind(&label.name)
            .bind(label.room)
            .bind(label.display_type)
            .bind(label.icon)
            .bind(label.enabled)
            .bind(label.always_on)
            .execute(&mut *conn)
            .await?;
        }
        if let Some(disabled) = &self.disabled_plugins {
            sqlx::query("DELETE FROM disabled_plugins").execute(&mut *conn).await?;
            for plugin in disabled {
                sqlx::query("INSERT INTO disabled_plugins (plugin) VALUES (?)")
                    .bind(plugin)
                    .execute(&mut *conn)
                    .await?;
            }
        }
        if let Some(uninstalled) = &self.uninstalled_plugins {
            sqlx::query("DELETE FROM uninstalled_plugins")
                .execute(&mut *conn)
                .await?;
            for plugin in uninstalled {
                sqlx::query("INSERT INTO uninstalled_plugins (plugin) VALUES (?)")
                    .bind(plugin)
                    .execute(&mut *conn)
                    .await?;
            }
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
                    },
                )
            })
            .collect()
    }

    pub fn disabled(&self) -> Option<HashSet<String>> {
        self.disabled_plugins.as_ref().map(|d| d.iter().cloned().collect())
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
    pub settings: usize,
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
            uninstalled_plugins: Some(vec!["resideo".into()]),
            home: Some(Home { dashboard: Some(2) }),
            keep_address: false,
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
        assert_eq!(opened.report, Report::default());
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

    fn seal_header(raw: &Value, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
        seal_bytes(&serde_json::to_vec(raw).unwrap(), edit)
    }

    fn seal_bytes(plain: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
        let (salt, nonce): ([u8; 16], [u8; 12]) = (rand::random(), rand::random());
        let mut header = json!({
            "format": FORMAT,
            "casona": CORE_VERSION,
            "created": 0,
            "kdf": {"alg": "argon2id", "m": KDF_M, "t": KDF_T, "p": KDF_P, "salt": STANDARD.encode(salt)},
            "nonce": STANDARD.encode(nonce),
        });
        edit(&mut header);
        let header = serde_json::to_vec(&header).unwrap();
        let mut out = MAGIC.to_vec();
        out.extend((header.len() as u16).to_be_bytes());
        out.extend(&header);
        let cipher = derive(PASS, &salt)
            .unwrap()
            .encrypt(&Nonce::<Aes256Gcm>::from(nonce), AeadPayload { msg: plain, aad: &out })
            .unwrap();
        out.extend(cipher);
        let sum = Sha256::digest(&out);
        out.extend(sum);
        out
    }

    fn sealed(raw: &Value, format: u32) -> Vec<u8> {
        seal_raw(&serde_json::to_vec(raw).unwrap(), PASS, 0, format).unwrap()
    }

    fn issues(opened: &Opened) -> Vec<(Level, Section, Reason, Option<&str>)> {
        opened
            .report
            .issues
            .iter()
            .map(|i| (i.level, i.section, i.reason, i.name.as_deref()))
            .collect()
    }

    use Level::{Error as E, Warning as W};

    #[test]
    fn newer_formats_open_with_a_warning_and_skip_what_they_do_not_know() {
        let expected = sample();
        let mut raw = serde_json::to_value(&expected).unwrap();
        raw["scenes"] = json!([{"id": 1}]);
        raw["rooms"][0]["floor"] = json!(2);
        raw["devices"][0]["color"] = json!("red");
        raw["devices"][0]["zone"] = json!(1);
        let file = seal_header(&raw, |h| {
            h["format"] = json!(FORMAT + 1);
            h["casona"] = json!("0.3.0");
            h["signed"] = json!(true);
        });
        let opened = open(&file, PASS).unwrap();
        assert_eq!((opened.version.as_str(), opened.format), ("0.3.0", FORMAT + 1));
        assert_eq!(opened.payload, expected);
        assert_eq!(
            issues(&opened),
            [
                (W, Section::File, Reason::Newer, None),
                (W, Section::File, Reason::UnknownSection, Some("scenes")),
                (W, Section::Rooms, Reason::UnknownFields, Some("floor")),
                (W, Section::Devices, Reason::UnknownFields, Some("color, zone")),
            ]
        );
    }

    #[test]
    fn newer_files_with_another_key_name_their_version_and_odd_kdf_is_damaged() {
        let file = seal(&sample(), PASS, 0).unwrap();
        let other_key = reheader(&file, |h| {
            h["format"] = json!(FORMAT + 1);
            h["casona"] = json!("0.3.0");
            h["kdf"]["m"] = json!(128 * 1024);
        });
        assert_eq!(open(&other_key, PASS).err(), Some(OpenError::Newer("0.3.0".into())));
        assert_eq!(
            OpenError::Newer("0.3.0".into()).message(),
            format!("Made by a newer Casona (v0.3.0) · update this one (v{CORE_VERSION})")
        );
        let other_header = reheader(&file, |h| {
            h["format"] = json!(FORMAT + 1);
            h["casona"] = json!("0.3.0");
            h.as_object_mut().unwrap().remove("nonce");
        });
        assert_eq!(open(&other_header, PASS).err(), Some(OpenError::Newer("0.3.0".into())));
        let hostile = reheader(&file, |h| {
            h["format"] = json!(FORMAT + 1);
            h["casona"] = json!("<b>x</b>");
            h["kdf"]["m"] = json!(128 * 1024);
        });
        assert_eq!(open(&hostile, PASS).err(), Some(OpenError::Damaged));
        let heavy = reheader(&file, |h| h["kdf"]["m"] = json!(4 * 1024 * 1024));
        assert_eq!(open(&heavy, PASS).err(), Some(OpenError::Damaged));
        let zero = reheader(&file, |h| h["format"] = json!(0));
        assert_eq!(open(&zero, PASS).err(), Some(OpenError::Damaged));
    }

    #[test]
    fn older_formats_open_cleanly_and_missing_sections_default_with_a_warning() {
        let mut raw = serde_json::to_value(sample()).unwrap();
        for key in [
            "address",
            "assistant",
            "disabled_plugins",
            "uninstalled_plugins",
            "home",
        ] {
            raw.as_object_mut().unwrap().remove(key);
        }
        raw["users"][0].as_object_mut().unwrap().remove("lang");
        for key in ["display_type", "icon", "enabled", "always_on"] {
            raw["devices"][0].as_object_mut().unwrap().remove(key);
        }
        raw["dashboards"][0]["id"] = json!(1);
        let old = open(&sealed(&raw, 1), PASS).unwrap();
        assert_eq!(issues(&old), []);
        let payload = &old.payload;
        assert!(
            payload.devices[0].enabled && !payload.devices[0].always_on && payload.disabled() == Some(HashSet::new())
        );
        assert_eq!((&payload.address, payload.users[0].lang), (&None, None));
        assert_eq!(payload.uninstalled_plugins, Some(Vec::new()));
        assert_eq!(payload.assistant, crate::assistant::Recognition::default());
        assert_eq!((payload.devices[0].display_type, payload.devices[0].icon), (None, None));
        assert_eq!(payload.home, Some(Home { dashboard: Some(1) }));

        let current = open(&sealed(&raw, FORMAT), PASS).unwrap();
        assert_eq!(
            issues(&current),
            [
                (W, Section::Settings, Reason::Missing, Some("home")),
                (W, Section::Settings, Reason::Missing, Some("address")),
                (W, Section::Settings, Reason::Missing, Some("assistant")),
                (W, Section::Settings, Reason::Missing, Some("disabled_plugins")),
                (W, Section::Settings, Reason::Missing, Some("uninstalled_plugins")),
            ]
        );
        assert_eq!(current.payload.uninstalled_plugins, None);
        assert_eq!(current.payload.home, Some(Home { dashboard: None }));
        assert_eq!(current.payload.disabled_plugins, None);
        assert!(current.payload.keep_address && !old.payload.keep_address);
        assert_eq!(current.payload.dashboards.len(), 1);

        for (field, value) in [("ip", "8.8.8.8"), ("name", "Bad Name"), ("token", "nope")] {
            let mut raw = serde_json::to_value(sample()).unwrap();
            raw["address"][field] = json!(value);
            let opened = open(&sealed(&raw, FORMAT), PASS).unwrap();
            assert_eq!(
                issues(&opened),
                [(E, Section::Settings, Reason::Invalid, Some("address"))]
            );
            assert_eq!(
                (opened.payload.address, opened.payload.rooms.len()),
                (None, 1),
                "{field}"
            );
        }
    }

    #[test]
    fn older_formats_keep_a_filled_home_and_turn_an_empty_one_into_auto() {
        let older = |edit: fn(&mut Value)| {
            let mut raw = serde_json::to_value(sample()).unwrap();
            raw.as_object_mut().unwrap().remove("home");
            raw["dashboards"][0]["id"] = json!(1);
            edit(&mut raw);
            open(&sealed(&raw, 8), PASS).unwrap()
        };
        let filled = older(|_| {});
        assert_eq!(
            (filled.payload.home, filled.payload.dashboards[0].id),
            (Some(Home { dashboard: Some(1) }), 1)
        );
        let empty = older(|raw| {
            raw["dashboards"][0]["widgets"] = json!([]);
            raw["dashboards"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id": 4, "name": "Energy", "widgets": []}));
        });
        assert_eq!(empty.payload.home, Some(Home { dashboard: None }));
        assert_eq!(empty.payload.dashboards.iter().map(|d| d.id).collect::<Vec<_>>(), [4]);
        assert_eq!(issues(&empty), []);
        let without = older(|raw| raw["dashboards"][0]["id"] = json!(2));
        assert_eq!(without.payload.home, Some(Home { dashboard: None }));
        assert_eq!(issues(&without), [(W, Section::Settings, Reason::HomeAuto, None)]);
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
    fn invalid_rows_are_skipped_one_by_one_and_the_rest_is_kept() {
        let mut raw = serde_json::to_value(sample()).unwrap();
        let admin = raw["users"][0].clone();
        let mut guest = admin.clone();
        guest["name"] = json!("guest");
        guest["password_hash"] = json!("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA");
        let mut copy = admin.clone();
        copy["tokens"] = json!([]);
        raw["users"].as_array_mut().unwrap().extend([guest, copy]);
        raw["users"][0]["tokens"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "again", "hash": "a".repeat(64), "created_at": 0}));
        raw["rooms"].as_array_mut().unwrap().extend([
            json!({"id": 4, "name": "kitchen", "icon": "other", "position": 1}),
            json!({"id": 5}),
        ]);
        raw["devices"][0]["room"] = json!(99);
        let mut bad = raw["devices"][0].clone();
        bad["id"] = json!("1123456789ABCDEF");
        raw["devices"].as_array_mut().unwrap().push(bad);
        raw["dashboards"][0]["widgets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type": "hologram", "sources": {}, "title": null}));
        raw["home"] = json!({"dashboard": 9});
        raw["automations"] = json!([{"id": "night-lights", "body": {"when": "never"}}]);
        raw["entries"][0]["plugin"] = json!("core");
        raw["disabled_plugins"] = json!(["tapo", "tapo", "core", 7]);
        let opened = open(&sealed(&raw, FORMAT), PASS).unwrap();
        assert_eq!(
            issues(&opened),
            [
                (E, Section::Tokens, Reason::Duplicate, Some("again")),
                (E, Section::Users, Reason::Invalid, Some("guest")),
                (E, Section::Users, Reason::Duplicate, Some("admin")),
                (E, Section::Rooms, Reason::Duplicate, Some("kitchen")),
                (E, Section::Rooms, Reason::Invalid, None),
                (W, Section::Devices, Reason::RoomCleared, Some("Lamp")),
                (E, Section::Devices, Reason::Invalid, Some("Lamp")),
                (W, Section::Dashboards, Reason::WidgetsDropped, Some("Ground floor")),
                (W, Section::Settings, Reason::HomeAuto, None),
                (E, Section::Automations, Reason::Invalid, Some("night-lights")),
                (E, Section::Connections, Reason::Invalid, Some("Home")),
                (E, Section::Settings, Reason::Invalid, Some("core")),
                (E, Section::Settings, Reason::Invalid, None),
            ]
        );
        let p = &opened.payload;
        assert_eq!(p.users.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["admin"]);
        assert_eq!(p.users[0].tokens.len(), 1);
        assert_eq!((p.rooms.len(), p.devices.len(), p.devices[0].room), (1, 1, None));
        assert_eq!(p.dashboards[0].widgets.len(), 1);
        assert_eq!(p.home, Some(Home { dashboard: None }));
        assert_eq!((p.automations.len(), p.entries.len()), (0, 0));
        assert_eq!(p.disabled_plugins, Some(vec!["tapo".into()]));
        assert_eq!(
            p.counts(),
            Counts {
                users: 1,
                tokens: 1,
                rooms: 1,
                dashboards: 1,
                automations: 0,
                connections: 0,
                settings: 4,
            }
        );
    }

    #[test]
    fn rows_with_repeated_fields_are_skipped() {
        let mut raw = serde_json::to_value(sample()).unwrap();
        let mut eve = raw["users"][0].clone();
        eve["name"] = json!("eve");
        eve["role"] = json!("user");
        eve["tokens"] = json!([]);
        raw["users"].as_array_mut().unwrap().push(eve);
        let plain = serde_json::to_string(&raw)
            .unwrap()
            .replace(r#"{"name":"eve""#, r#"{"role":"admin","name":"eve""#);
        let opened = open(&seal_bytes(plain.as_bytes(), |_| {}), PASS).unwrap();
        assert_eq!(issues(&opened), [(E, Section::Users, Reason::Invalid, Some("eve"))]);
        assert_eq!(opened.payload.users.len(), 1);
    }

    #[test]
    fn a_backup_without_a_valid_admin_is_refused() {
        let mut raw = serde_json::to_value(sample()).unwrap();
        raw["users"][0]["role"] = json!("user");
        assert_eq!(open(&sealed(&raw, FORMAT), PASS).err(), Some(OpenError::NoAdmin));
        raw["users"][0]["role"] = json!("admin");
        raw["users"][0]["password_hash"] = json!("plain");
        assert_eq!(open(&sealed(&raw, FORMAT), PASS).err(), Some(OpenError::NoAdmin));
        raw.as_object_mut().unwrap().remove("users");
        assert_eq!(open(&sealed(&raw, FORMAT), PASS).err(), Some(OpenError::NoAdmin));
        assert_eq!(OpenError::NoAdmin.message(), "No valid admin in this backup");
    }

    #[test]
    fn hostile_rows_produce_a_bounded_report() {
        let mut raw = serde_json::to_value(sample()).unwrap();
        let long = format!("\u{7}{}", "x".repeat(200));
        let rooms = raw["rooms"].as_array_mut().unwrap();
        rooms.extend((0..150).map(|i| json!({"id": 100 + i, "name": long, "icon": "other", "position": 0})));
        for i in 0..20 {
            raw["devices"][0][format!("extra{i:02}")] = json!(i);
        }
        let opened = open(&sealed(&raw, FORMAT), PASS).unwrap();
        assert_eq!((opened.report.issues.len(), opened.report.more), (MAX_ISSUES, 51));
        let name = opened.report.issues[0].name.as_deref().unwrap();
        assert_eq!(name, "x".repeat(MAX_ISSUE_NAME));
        assert_eq!(opened.payload.rooms.len(), 1);
    }

    #[test]
    fn passphrases_need_length_and_variety() {
        assert!(valid_passphrase(PASS));
        assert!(!valid_passphrase("short phrase"));
        assert!(!valid_passphrase(&"ab".repeat(20)));
    }
}
