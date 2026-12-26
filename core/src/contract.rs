use std::collections::BTreeMap;

use schemars::{JsonSchema, Schema, schema_for};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::model::Kind;

pub(crate) const MAX_TEXT: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: String,
    pub setup: Value,
    #[serde(default)]
    pub events: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<Ui>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuth>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>", length(min = 1, max = 64))]
    pub author: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>", length(min = 1, max = 64))]
    pub license: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>", length(max = 256))]
    pub homepage: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>", length(max = 22000))]
    pub logo: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OAuth {
    pub portal: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ui {
    pub element: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupRequest {
    pub id: String,
    pub expires: i64,
    pub data: Value,
    pub context: Value,
    pub callback: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartRequest {
    pub id: String,
    pub expires: i64,
    pub entry: String,
    pub data: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StopRequest {
    pub id: String,
    pub expires: i64,
    pub entry: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommandRequest {
    pub id: String,
    pub expires: i64,
    pub entry: String,
    pub device: String,
    pub entity: String,
    pub name: String,
    pub data: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntryUpdateRequest {
    pub id: String,
    pub expires: i64,
    pub entry: String,
    pub data: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Ok,
    Error {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<Reason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(length(min = 1, max = 31), regex(pattern = r"^[A-Za-z0-9_.-]+$"))]
        code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<serde_json::Map<String, Value>>")]
        details: Option<Value>,
    },
    Form {
        schema: Value,
        context: Value,
    },
    Redirect {
        url: String,
        context: Value,
    },
    Done {
        title: String,
        data: Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DevicesMessage {
    pub entry: String,
    #[serde(default)]
    pub request: Option<String>,
    pub devices: Vec<DeviceInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceInfo {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub secrets: Option<Value>,
    pub entities: Vec<EntityInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntityInfo {
    pub key: String,
    pub kind: Kind,
    pub name: String,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    #[schemars(length(min = 1, max = 4), extend("uniqueItems" = true))]
    pub modes: Option<Vec<ThermostatMode>>,
    #[serde(default)]
    #[schemars(length(max = 8), extend("uniqueItems" = true))]
    pub sources: Option<Vec<String>>,
    #[serde(default)]
    pub risky: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateMessage {
    pub entry: String,
    pub device: String,
    pub entity: String,
    pub state: Value,
    pub available: bool,
    #[serde(default)]
    pub request: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventMessage {
    pub entry: String,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub entity: Option<String>,
    pub name: String,
    #[serde(default)]
    pub data: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NormalStop,
    Crash,
    ConnectionLost,
    WrongCredentials,
    RateLimited,
    Unsupported,
    Timeout,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LogMessage {
    pub level: LogLevel,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[schemars(length(min = 1, max = 256))]
    pub message: String,
    #[serde(default)]
    pub reason: Option<Reason>,
    #[serde(default)]
    #[schemars(length(min = 1, max = 31), regex(pattern = r"^[A-Za-z0-9_.-]+$"))]
    pub code: Option<String>,
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Map<String, Value>>")]
    pub details: Option<Value>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    #[default]
    Admin,
    All,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum NotifyTitle {
    Text(#[schemars(length(min = 1, max = 100))] String),
    Languages(Languages),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Languages {
    #[schemars(length(min = 1, max = 100))]
    pub en: String,
    #[serde(default)]
    #[schemars(length(min = 1, max = 100))]
    pub it: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum NotifyMessage {
    Clear(NotifyClear),
    Post(NotifyPost),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotifyClear {
    #[schemars(length(min = 1, max = 64), regex(pattern = r"^[A-Za-z0-9_.-]+$"))]
    pub key: String,
    #[schemars(extend("const" = true))]
    pub clear: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotifyPost {
    #[schemars(length(min = 1, max = 64), regex(pattern = r"^[A-Za-z0-9_.-]+$"))]
    pub key: String,
    pub level: LogLevel,
    pub title: NotifyTitle,
    #[serde(default)]
    pub audience: Audience,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThermostatMode {
    Off,
    Heat,
    Cool,
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThermostatState {
    pub current: Option<f64>,
    #[serde(default)]
    pub heat_setpoint: Option<f64>,
    #[serde(default)]
    pub cool_setpoint: Option<f64>,
    pub mode: ThermostatMode,
    pub unit: String,
}

pub fn valid_modes(kind: Kind, modes: Option<&[ThermostatMode]>) -> bool {
    let Some(modes) = modes else {
        return true;
    };
    kind == Kind::Thermostat
        && (1..=4).contains(&modes.len())
        && modes.iter().enumerate().all(|(i, m)| !modes[..i].contains(m))
}

pub fn valid_sources(kind: Kind, sources: Option<&[String]>) -> bool {
    let Some(sources) = sources else {
        return kind != Kind::MediaPlayer;
    };
    kind == Kind::MediaPlayer
        && sources.len() <= 8
        && sources
            .iter()
            .enumerate()
            .all(|(i, s)| !s.trim().is_empty() && s.len() <= MAX_TEXT && !sources[..i].contains(s))
}

pub fn check_source(sources: &[String], data: &Value) -> Result<(), String> {
    if sources.is_empty() || data["source"].as_str().is_some_and(|s| !sources.iter().any(|v| v == s)) {
        return Err("station not available".into());
    }
    Ok(())
}

pub fn check_supported(modes: Option<&[ThermostatMode]>, name: &str, data: &Value) -> Result<(), String> {
    let Some(modes) = modes else {
        return Ok(());
    };
    let supports = |mode: ThermostatMode| modes.contains(&mode);
    match name {
        "set_mode" => match SetMode::deserialize(data) {
            Ok(SetMode { mode }) if !supports(mode) => Err("this thermostat doesn't support that mode".into()),
            _ => Ok(()),
        },
        "set_setpoints" => match SetSetpoints::deserialize(data) {
            Ok(SetSetpoints { cool: Some(_), .. })
                if !supports(ThermostatMode::Cool) && !supports(ThermostatMode::Auto) =>
            {
                Err("this thermostat doesn't cool".into())
            }
            Ok(SetSetpoints { heat: Some(_), .. })
                if !supports(ThermostatMode::Heat) && !supports(ThermostatMode::Auto) =>
            {
                Err("this thermostat doesn't heat".into())
            }
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoData {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSetpoints {
    #[serde(default)]
    pub heat: Option<f64>,
    #[serde(default)]
    pub cool: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetMode {
    pub mode: ThermostatMode,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimmerState {
    pub on: bool,
    #[schemars(range(min = 1, max = 100))]
    pub brightness: u8,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetBrightness {
    #[schemars(range(min = 1, max = 100))]
    pub brightness: u8,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Playback {
    Playing,
    Idle,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaPlayerState {
    pub status: Playback,
    #[schemars(range(max = 100))]
    pub volume: u8,
    pub source: Option<String>,
    pub title: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Play {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(length(min = 1))]
    pub source: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetVolume {
    #[schemars(range(max = 100))]
    pub volume: u8,
}

impl Reply {
    pub fn error(message: impl Into<String>) -> Reply {
        Reply::Error {
            message: message.into(),
            reason: None,
            code: None,
            details: None,
        }
    }
}

fn fits<T: DeserializeOwned>(value: &Value) -> bool {
    T::deserialize(value).is_ok()
}

pub fn valid_state(kind: Kind, state: &Value) -> bool {
    match kind {
        Kind::Sensor => fits::<Option<f64>>(state),
        Kind::Binary | Kind::Switch => fits::<Option<bool>>(state),
        Kind::Dimmer => {
            state.is_null()
                || state.is_object() && DimmerState::deserialize(state).is_ok_and(|s| (1..=100).contains(&s.brightness))
        }
        Kind::Thermostat => state.is_null() || fits::<ThermostatState>(state),
        Kind::MediaPlayer => {
            state.is_null() || state.is_object() && MediaPlayerState::deserialize(state).is_ok_and(|s| s.volume <= 100)
        }
        Kind::Camera | Kind::Button => state.is_null(),
    }
}

pub fn check_command(kind: Kind, name: &str, data: &Value) -> Result<(), String> {
    let ok = match (kind, name) {
        (Kind::MediaPlayer | Kind::Dimmer, _) if !data.is_object() => false,
        (Kind::Switch | Kind::Dimmer, "turn_on" | "turn_off") | (Kind::Button, "press") => fits::<NoData>(data),
        (Kind::Dimmer, "set_brightness") => {
            SetBrightness::deserialize(data).is_ok_and(|s| (1..=100).contains(&s.brightness))
        }
        (Kind::Thermostat, "set_setpoints") => fits::<SetSetpoints>(data),
        (Kind::Thermostat, "set_mode") => fits::<SetMode>(data),
        (Kind::MediaPlayer, "play") => {
            Play::deserialize(data).is_ok_and(|p| data.get("source").is_none() || !p.source.trim().is_empty())
        }
        (Kind::MediaPlayer, "stop") => fits::<NoData>(data),
        (Kind::MediaPlayer, "set_volume") => SetVolume::deserialize(data).is_ok_and(|v| v.volume <= 100),
        _ => return Err(format!("unknown command {name}")),
    };
    if ok {
        Ok(())
    } else {
        Err(format!("invalid data for {name}"))
    }
}

fn kinds() -> Value {
    let mut out = serde_json::Map::new();
    let mut add = |kind: Kind, state: Schema, commands: Vec<(&str, Schema)>| {
        let commands: serde_json::Map<String, Value> = commands
            .into_iter()
            .map(|(n, s)| (n.to_owned(), s.to_value()))
            .collect();
        out.insert(
            serde_json::to_value(kind).unwrap().as_str().unwrap().to_owned(),
            json!({ "state": state, "commands": commands }),
        );
    };
    add(Kind::Sensor, schema_for!(Option<f64>), vec![]);
    add(Kind::Binary, schema_for!(Option<bool>), vec![]);
    add(
        Kind::Switch,
        schema_for!(Option<bool>),
        vec![("turn_on", schema_for!(NoData)), ("turn_off", schema_for!(NoData))],
    );
    add(
        Kind::Dimmer,
        schema_for!(Option<DimmerState>),
        vec![
            ("turn_on", schema_for!(NoData)),
            ("turn_off", schema_for!(NoData)),
            ("set_brightness", schema_for!(SetBrightness)),
        ],
    );
    add(
        Kind::Thermostat,
        schema_for!(Option<ThermostatState>),
        vec![
            ("set_setpoints", schema_for!(SetSetpoints)),
            ("set_mode", schema_for!(SetMode)),
        ],
    );
    add(Kind::Camera, schema_for!(()), vec![]);
    add(Kind::Button, schema_for!(()), vec![("press", schema_for!(NoData))]);
    add(
        Kind::MediaPlayer,
        schema_for!(Option<MediaPlayerState>),
        vec![
            ("play", schema_for!(Play)),
            ("stop", schema_for!(NoData)),
            ("set_volume", schema_for!(SetVolume)),
        ],
    );
    Value::Object(out)
}

pub fn schemas() -> Vec<(&'static str, Value)> {
    vec![
        ("manifest", schema_for!(Manifest).to_value()),
        ("setup-request", schema_for!(SetupRequest).to_value()),
        ("start-request", schema_for!(StartRequest).to_value()),
        ("stop-request", schema_for!(StopRequest).to_value()),
        ("command-request", schema_for!(CommandRequest).to_value()),
        ("entry-update-request", schema_for!(EntryUpdateRequest).to_value()),
        ("reply", schema_for!(Reply).to_value()),
        ("devices", schema_for!(DevicesMessage).to_value()),
        ("state", schema_for!(StateMessage).to_value()),
        ("event", schema_for!(EventMessage).to_value()),
        ("log", schema_for!(LogMessage).to_value()),
        ("notify", schema_for!(NotifyMessage).to_value()),
        ("kinds", kinds()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_schemas_are_current() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/contract");
        let update = std::env::var_os("UPDATE_SCHEMAS").is_some();
        if update {
            std::fs::create_dir_all(&dir).unwrap();
        }
        for (name, schema) in schemas() {
            let path = dir.join(format!("{name}.json"));
            let text = serde_json::to_string_pretty(&schema).unwrap() + "\n";
            if update {
                std::fs::write(&path, text).unwrap();
            } else {
                let current = std::fs::read_to_string(&path).unwrap_or_default();
                assert_eq!(
                    current,
                    text,
                    "{} is stale; run UPDATE_SCHEMAS=1 cargo test contract",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn kind_states_and_commands() {
        assert!(valid_state(Kind::Sensor, &json!(21.5)));
        assert!(valid_state(Kind::Sensor, &Value::Null));
        assert!(!valid_state(Kind::Sensor, &json!("hot")));
        assert!(valid_state(Kind::Switch, &json!(true)));
        assert!(!valid_state(Kind::Button, &json!(1)));
        assert!(valid_state(
            Kind::Thermostat,
            &json!({"current": 20.0, "heat_setpoint": 21.0, "mode": "heat", "unit": "°C"})
        ));
        assert!(!valid_state(
            Kind::Thermostat,
            &json!({"current": 20.0, "mode": "dry", "unit": "°C"})
        ));

        assert!(check_command(Kind::Switch, "turn_on", &json!({})).is_ok());
        assert!(check_command(Kind::Switch, "turn_on", &json!({"x": 1})).is_err());
        assert!(check_command(Kind::Switch, "press", &json!({})).is_err());
        assert!(check_command(Kind::Thermostat, "set_setpoints", &json!({"heat": 20})).is_ok());
        assert!(check_command(Kind::Sensor, "turn_on", &json!({})).is_err());
    }

    #[test]
    fn dimmer_power_is_separate_from_brightness() {
        let kind = Kind::Dimmer;
        for level in [json!(1), json!(100), json!(0), json!(101), json!(1.5), json!(true)] {
            let valid = level.as_u64().is_some_and(|n| (1..=100).contains(&n));
            assert_eq!(valid_state(kind, &json!({"on":false,"brightness":level})), valid);
            assert_eq!(
                check_command(kind, "set_brightness", &json!({"brightness":level})).is_ok(),
                valid
            );
        }
        assert!(!valid_state(kind, &json!([true, 40])));
        assert!(check_command(kind, "turn_on", &json!({})).is_ok());
        assert!(check_command(kind, "turn_off", &json!({"brightness": 0})).is_err());
        assert!(check_command(kind, "set_brightness", &json!([40])).is_err());
        assert!(check_command(Kind::Switch, "set_brightness", &json!({"brightness": 50})).is_err());
    }

    #[test]
    fn only_players_declare_saved_stations() {
        let player = Kind::MediaPlayer;
        assert!(valid_sources(player, Some(&[])));
        assert!(!valid_sources(player, None));
        assert!(!valid_sources(Kind::Switch, Some(&[])));
        let mut stations: Vec<_> = (0..8).map(|i| i.to_string()).collect();
        assert!(valid_sources(player, Some(&stations)));
        assert!(check_source(&stations, &json!({})).is_ok());
        assert!(check_source(&stations, &json!({"source":"0"})).is_ok());
        stations.push("8".into());
        assert!(!valid_sources(player, Some(&stations)));
        assert!(!valid_sources(player, Some(&["Jazz".into(), "Jazz".into()])));
        assert!(!valid_sources(player, Some(&[" ".into()])));
        assert!(!valid_sources(player, Some(&["é".repeat(129)])));
    }

    #[test]
    fn radio_commands_and_state_use_integer_percentages() {
        let player = Kind::MediaPlayer;
        for volume in [json!(0), json!(100), json!(-1), json!(101), json!(1.5), json!("20")] {
            let valid = volume.as_u64().is_some_and(|v| v <= 100);
            assert_eq!(valid_state(player, &json!({"status":"playing","volume":volume})), valid);
            assert_eq!(
                check_command(player, "set_volume", &json!({"volume":volume})).is_ok(),
                valid
            );
        }
        assert!(!valid_state(player, &json!({"status":"paused","volume":10})));
        assert!(!valid_state(player, &json!(["playing", 10, null, null])));
        assert!(check_command(player, "play", &json!(["Jazz"])).is_err());
        assert!(check_command(player, "stop", &json!([])).is_err());
        assert!(check_command(player, "set_volume", &json!([40])).is_err());
        assert!(check_command(player, "play", &json!({})).is_ok());
        assert!(check_command(player, "play", &json!({"source":"Jazz"})).is_ok());
        assert!(check_command(player, "play", &json!({"source":null})).is_err());
        assert!(check_command(player, "play", &json!({"url":"not a station"})).is_err());
        assert!(check_command(player, "stop", &json!({"source":"Jazz"})).is_err());
    }

    #[test]
    fn thermostat_modes_are_optional_bounded_and_enforced() {
        use ThermostatMode::*;
        assert!(valid_modes(Kind::Thermostat, None));
        assert!(valid_modes(Kind::Thermostat, Some(&[Off, Heat])));
        assert!(!valid_modes(Kind::Thermostat, Some(&[])));
        assert!(!valid_modes(Kind::Thermostat, Some(&[Heat, Heat])));
        assert!(!valid_modes(Kind::Sensor, Some(&[Heat])));

        let heat_only = Some(&[Off, Heat][..]);
        assert!(check_supported(heat_only, "set_mode", &json!({"mode": "off"})).is_ok());
        assert!(check_supported(heat_only, "set_mode", &json!({"mode": "cool"})).is_err());
        assert!(check_supported(heat_only, "set_mode", &json!({"mode": "auto"})).is_err());
        assert!(check_supported(heat_only, "set_setpoints", &json!({"heat": 22})).is_ok());
        assert!(check_supported(heat_only, "set_setpoints", &json!({"cool": 24})).is_err());
        assert!(check_supported(Some(&[Off, Auto]), "set_setpoints", &json!({"cool": 24})).is_ok());
        assert!(check_supported(None, "set_mode", &json!({"mode": "cool"})).is_ok());
    }

    #[test]
    fn replies_round_trip() {
        let r: Reply = serde_json::from_value(json!({"type": "error", "message": "nope"})).unwrap();
        assert_eq!(r, Reply::error("nope"));
        let r: Reply = serde_json::from_value(
            json!({"type": "error", "message": "nope", "reason": "unsupported", "code": "mode", "details": {"a": 1}}),
        )
        .unwrap();
        assert!(matches!(
            r,
            Reply::Error {
                reason: Some(Reason::Unsupported),
                ..
            }
        ));
        assert_eq!(serde_json::to_value(Reply::Ok).unwrap(), json!({"type": "ok"}));
    }
}
