use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::contract::ThermostatMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Sensor,
    Binary,
    Switch,
    Dimmer,
    Thermostat,
    Camera,
    Button,
    MediaPlayer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case", type_name = "TEXT")]
pub enum DisplayType {
    Lamp,
    Plug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case", type_name = "TEXT")]
pub enum DeviceIcon {
    Bulb,
    Plug,
    Moon,
    Sun,
    Desk,
    Star,
    Leaf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Device {
    pub id: String,
    pub plugin: String,
    pub entry: String,
    pub key: String,
    pub name: String,
    pub room: Option<i64>,
    pub display_type: Option<DisplayType>,
    pub icon: Option<DeviceIcon>,
    pub model: Option<String>,
    pub manufacturer: Option<String>,
    pub parent: Option<String>,
    pub available: bool,
    pub enabled: bool,
    pub always_on: bool,
    pub snapshot_minutes: Option<u32>,
}

pub const SNAPSHOT_MINUTES: [u32; 3] = [15, 60, 180];

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Label {
    pub name: Option<String>,
    pub room: Option<i64>,
    pub display_type: Option<DisplayType>,
    pub icon: Option<DeviceIcon>,
    pub enabled: bool,
    pub always_on: bool,
    pub snapshot_minutes: Option<u32>,
}

impl Default for Label {
    fn default() -> Self {
        Label {
            name: None,
            room: None,
            display_type: None,
            icon: None,
            enabled: true,
            always_on: false,
            snapshot_minutes: None,
        }
    }
}

impl Label {
    pub fn apply(&self, device: &mut Device) {
        if let Some(name) = &self.name {
            device.name.clone_from(name);
        }
        device.room = self.room;
        device.display_type = self.display_type;
        device.icon = self.icon;
        device.enabled = self.enabled;
        device.always_on = self.always_on;
        device.snapshot_minutes = self.snapshot_minutes;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Entity {
    pub id: String,
    pub device: String,
    pub key: String,
    pub kind: Kind,
    pub name: String,
    #[schema(value_type = Value)]
    pub state: Value,
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<Vec<ThermostatMode>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub risky: bool,
    pub available: bool,
}

impl Entity {
    pub fn check_command(&self, name: &str, data: &Value) -> Result<(), String> {
        crate::contract::check_command(self.kind, name, data)?;
        crate::contract::check_supported(self.modes.as_deref(), name, data)?;
        if name == "set_brightness" && self.state["on"] != true {
            return Err("the light is off".into());
        }
        if name == "play" {
            crate::contract::check_source(self.sources.as_deref().unwrap_or_default(), data)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Event {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub source: String,
    pub time: i64,
    #[schema(value_type = Object)]
    pub data: Value,
    pub cause: Option<String>,
    pub depth: u32,
}

pub const STATE_CHANGED: &str = "state.changed";
pub const DEVICE_CHANGED: &str = "device.changed";
pub const MAX_DEPTH: u32 = 10;

pub fn device_id(entry: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(entry.as_bytes());
    hasher.update([0]);
    hasher.update(key.as_bytes());
    hex(&hasher.finalize()[..8])
}

pub fn entity_id(device: &str, key: &str) -> String {
    format!("{device}.{key}")
}

pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn valid_user_event_type(kind: &str) -> bool {
    kind.strip_prefix("user.").is_some_and(valid_key)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

pub fn new_event(kind: &str, source: String, data: Value, cause: Option<String>, depth: u32) -> Event {
    Event {
        id: uuid::Uuid::now_v7().to_string(),
        kind: kind.to_owned(),
        source,
        time: now_ms(),
        data,
        cause,
        depth,
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_id_is_stable_and_separates_entry_from_key() {
        assert_eq!(device_id("a", "b"), device_id("a", "b"));
        assert_ne!(device_id("ab", "c"), device_id("a", "bc"));
        assert_eq!(device_id("a", "b").len(), 16);
    }

    #[test]
    fn keys_and_user_event_types() {
        assert!(valid_key("temperature_2"));
        assert!(!valid_key("Temp"));
        assert!(!valid_key("a.b"));
        assert!(valid_user_event_type("user.doorbell"));
        assert!(!valid_user_event_type("tapo.motion"));
        assert!(!valid_user_event_type("user."));
    }
}
