use std::collections::HashMap;

use serde_json::{Number, json};

use super::VoiceAction;
use crate::{
    auth::Lang,
    contract::ThermostatMode,
    model::{Entity, Kind},
    state::Snapshot,
};

pub(super) fn resolve(
    text: &str,
    language: Option<Lang>,
    snapshot: &Snapshot,
    rooms: &HashMap<i64, String>,
) -> Option<(Lang, Vec<VoiceAction>)> {
    for lang in [Lang::En, Lang::It] {
        if language.is_some_and(|fixed| fixed != lang) {
            continue;
        }
        let text = normalize(text, lang);
        let words: Vec<_> = text.split_whitespace().collect();
        let Some((intent, target)) = parse(&words, lang) else {
            continue;
        };
        let entities = targets(&intent, &target, lang, snapshot, rooms)?;
        let actions = entities
            .into_iter()
            .map(|e| intent.action(e, lang))
            .collect::<Option<_>>()?;
        return Some((lang, actions));
    }
    None
}

fn normalize(text: &str, lang: Lang) -> String {
    let folded: String = text
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ä' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            '’' => '\'',
            _ => c,
        })
        .collect();
    use Lang::{En, It};
    let volume = folded.split_whitespace().next() == Some("volume");
    folded
        .split_whitespace()
        .filter_map(|word| match (lang, word) {
            (En, "a") if volume => Some(word),
            (En, "the" | "a" | "an") | (It, "il" | "la" | "lo" | "i" | "gli" | "le" | "un" | "una") => None,
            (_, "zero") => Some("0"),
            (En, "one") | (It, "uno") => Some("1"),
            (En, "two") | (It, "due") => Some("2"),
            (En, "three") | (It, "tre") => Some("3"),
            (En, "four") | (It, "quattro") => Some("4"),
            (En, "five") | (It, "cinque") => Some("5"),
            (En, "six") | (It, "sei") => Some("6"),
            (En, "seven") | (It, "sette") => Some("7"),
            (En, "eight") | (It, "otto") => Some("8"),
            (En, "nine") | (It, "nove") => Some("9"),
            (En, "ten") | (It, "dieci") => Some("10"),
            (It, _) => Some(
                word.strip_prefix("l'")
                    .or_else(|| word.strip_prefix("un'"))
                    .unwrap_or(word),
            ),
            _ => Some(word),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

enum Intent {
    Power(bool),
    Brightness(u8),
    Playback(bool, String),
    Volume(u8),
    Setpoint(Number),
    Press,
}

fn parse(words: &[&str], lang: Lang) -> Option<(Intent, String)> {
    use Lang::{En, It};

    if words.iter().any(|w| matches!(*w, "and" | "then" | "e" | "poi" | "&")) {
        return None;
    }
    let (intent, target) = match (lang, words) {
        (En, ["turn" | "switch", power @ ("on" | "off"), target @ ..])
        | (En, ["turn", target @ .., power @ ("on" | "off")])
        | (It, [power @ ("accendi" | "spegni"), target @ ..]) => {
            (Intent::Power(matches!(*power, "on" | "accendi")), target)
        }
        (En, [verb @ ("play" | "stop"), rest @ ..]) | (It, [verb @ ("metti" | "ferma"), rest @ ..]) => {
            let mut parts = rest.split(|w| *w == "in");
            let source = parts.next()?.join(" ");
            let target = parts.next();
            if target.is_some_and(|t| t.is_empty()) || parts.next().is_some() {
                return None;
            }
            let play = matches!(*verb, "play" | "metti");
            return Some((Intent::Playback(play, source), target.unwrap_or_default().join(" ")));
        }
        (En, ["set", "volume", rest @ ..] | ["volume", rest @ ..]) | (It, ["volume", rest @ ..]) => {
            let value = match (lang, rest) {
                (_, [value]) | (En, ["to", value]) | (It, ["a", value]) => value,
                _ => return None,
            };
            let volume = value.parse::<u8>().ok().filter(|v| *v <= 10)?;
            return Some((Intent::Volume(volume * 10), String::new()));
        }
        (En, ["set", target @ .., "to", value, "percent" | "%"])
        | (It, ["imposta", target @ .., "a" | "al", value, "per", "cento"])
        | (It, ["imposta", target @ .., "a" | "al", value, "%"]) => (brightness(value)?, target),
        (En, ["set", target @ .., "to", value]) | (It, ["imposta", target @ .., "a" | "al", value])
            if value.ends_with('%') =>
        {
            (brightness(value.strip_suffix('%')?)?, target)
        }
        (En, ["set", target @ .., "to", value] | ["set", target @ .., "to", value, "degrees"])
        | (It, ["imposta", target @ .., "a", value] | ["imposta", target @ .., "a", value, "gradi"]) => {
            if value.contains(['e', 'E']) {
                return None;
            }
            (Intent::Setpoint(value.replace(',', ".").parse().ok()?), target)
        }
        (En, ["press", target @ ..]) | (It, ["premi", target @ ..]) => (Intent::Press, target),
        _ => return None,
    };
    (!target.is_empty()).then(|| (intent, target.join(" ")))
}

fn brightness(value: &str) -> Option<Intent> {
    let level = value.parse::<u8>().ok()?;
    ((1..=100).contains(&level) && !value.starts_with('+')).then_some(Intent::Brightness(level))
}

fn kind(word: &str, lang: Lang) -> Option<Kind> {
    match (lang, word) {
        (Lang::En, "light" | "lights" | "switch" | "switches")
        | (Lang::It, "luce" | "luci" | "interruttore" | "interruttori") => Some(Kind::Switch),
        (Lang::En, "thermostat" | "thermostats") | (Lang::It, "termostato" | "termostati") => Some(Kind::Thermostat),
        (Lang::En, "button" | "buttons") | (Lang::It, "pulsante" | "pulsanti") => Some(Kind::Button),
        (_, "radio") | (Lang::En, "music") | (Lang::It, "musica") => Some(Kind::MediaPlayer),
        _ => None,
    }
}

fn targets<'a>(
    intent: &Intent,
    target: &str,
    lang: Lang,
    snapshot: &'a Snapshot,
    rooms: &HashMap<i64, String>,
) -> Option<Vec<&'a Entity>> {
    let player = target.is_empty() || kind(target, lang) == Some(Kind::MediaPlayer);
    let mut scope = None;
    for (&id, name) in rooms {
        let room = normalize(name, lang);
        if room.is_empty() || player {
            continue;
        }
        let filter = match (target.split_once(' '), target.rsplit_once(' ')) {
            (Some((word, name)), _) if name.strip_prefix("in ").unwrap_or(name) == room => kind(word, lang),
            (_, Some((name, word))) if name == room => kind(word, lang),
            _ => None,
        };
        if target != room && filter.is_none() {
            continue;
        }
        if scope.replace((id, filter)).is_some() {
            return None;
        }
    }
    let mut found = Vec::new();
    let mut named = false;
    for e in snapshot.entities.values() {
        let supported = match intent {
            Intent::Power(_) => matches!(e.kind, Kind::Switch | Kind::Dimmer | Kind::MediaPlayer),
            Intent::Brightness(_) => e.kind == Kind::Dimmer,
            Intent::Playback(..) | Intent::Volume(_) => e.kind == Kind::MediaPlayer,
            Intent::Setpoint(_) => e.kind == Kind::Thermostat,
            Intent::Press => e.kind == Kind::Button,
        };
        if !supported || snapshot.devices.get(&e.device).is_some_and(|d| !d.enabled) {
            continue;
        }
        if player {
            if e.kind == Kind::MediaPlayer {
                found.push(e);
            }
            continue;
        }
        let device = snapshot.devices.get(&e.device);
        if normalize(&e.name, lang) == target || device.is_some_and(|d| normalize(&d.name, lang) == target) {
            named = true;
            found.push(e);
        } else if let Some((id, filter)) = scope
            && device.and_then(|d| d.room) == Some(id)
            && filter.is_none_or(|k| e.kind == k || (k == Kind::Switch && e.kind == Kind::Dimmer))
        {
            found.push(e);
        }
    }
    let first = found.first()?;
    if found.len() > 1 && (named || first.kind == Kind::MediaPlayer || found.iter().any(|e| e.kind != first.kind)) {
        return None;
    }
    Some(found)
}

fn station<'a>(entity: &'a Entity, request: &str, lang: Lang) -> Option<&'a str> {
    let without_prefix = request
        .split_once(' ')
        .filter(|(word, _)| kind(word, lang) == Some(Kind::MediaPlayer))
        .map(|(_, rest)| rest);
    let mut matches = entity.sources.as_ref()?.iter().filter(|s| {
        let name = normalize(s, lang);
        name == request || without_prefix == Some(name.as_str())
    });
    let source = matches.next()?;
    matches.next().is_none().then_some(source.as_str())
}

impl Intent {
    fn action(&self, entity: &Entity, lang: Lang) -> Option<VoiceAction> {
        use ThermostatMode::{Auto, Cool, Heat};

        let (command, data) = match self {
            Self::Power(on) if matches!(entity.kind, Kind::Switch | Kind::Dimmer) => {
                (if *on { "turn_on" } else { "turn_off" }, json!({}))
            }
            Self::Brightness(level) => ("set_brightness", json!({"brightness": level})),
            Self::Power(on) | Self::Playback(on, _) => {
                if *on && entity.sources.as_ref()?.is_empty() {
                    return None;
                }
                let mut data = json!({});
                if let Self::Playback(_, request) = self
                    && !request.is_empty()
                    && kind(request, lang) != Some(Kind::MediaPlayer)
                {
                    let source = station(entity, request, lang)?;
                    if *on {
                        data = json!({"source": source});
                    } else if entity.state["source"].as_str() != Some(source) {
                        return None;
                    }
                }
                (if *on { "play" } else { "stop" }, data)
            }
            Self::Volume(volume) => ("set_volume", json!({"volume": volume})),
            Self::Setpoint(value) => {
                let supports = |m| {
                    entity
                        .modes
                        .as_ref()
                        .is_none_or(|modes| modes.contains(&m) || modes.contains(&Auto))
                };
                let key = match (supports(Heat), supports(Cool), entity.state["mode"].as_str()) {
                    (true, _, Some("heat")) | (true, false, None | Some("off")) => "heat",
                    (_, true, Some("cool")) | (false, true, None | Some("off")) => "cool",
                    _ => return None,
                };
                ("set_setpoints", json!({(key): value}))
            }
            Self::Press => ("press", json!({})),
        };
        Some(VoiceAction {
            entity: entity.id.clone(),
            command: command.into(),
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Device;
    use Lang::{En, It};
    use ThermostatMode::{Auto, Cool, Heat, Off};

    fn home() -> (Snapshot, HashMap<i64, String>) {
        let mut snapshot = Snapshot::default();
        for (id, kind, name) in [
            ("clock", Kind::MediaPlayer, "Audio"),
            ("wall", Kind::Thermostat, "Climate"),
            ("desk", Kind::Switch, "Lamp"),
            ("ceiling", Kind::Switch, "Spot"),
            ("bell", Kind::Button, "Avviso"),
            ("meter", Kind::Sensor, "Power"),
        ] {
            snapshot.devices.insert(
                id.into(),
                Device {
                    id: id.into(),
                    plugin: id.into(),
                    entry: id.into(),
                    key: id.into(),
                    name: format!("Kitchen {id}"),
                    room: Some(1),
                    display_type: None,
                    icon: None,
                    model: None,
                    manufacturer: None,
                    parent: None,
                    available: true,
                    enabled: true,
                    always_on: false,
                    snapshot_minutes: None,
                },
            );
            snapshot.entities.insert(
                id.into(),
                Entity {
                    id: id.into(),
                    device: id.into(),
                    key: id.into(),
                    kind,
                    name: name.into(),
                    state: json!(null),
                    unit: None,
                    modes: (kind == Kind::Thermostat).then_some(vec![Off, Heat]),
                    sources: (kind == Kind::MediaPlayer).then_some(vec!["Café 1".into(), "Radio Due".into()]),
                    risky: false,
                    available: true,
                },
            );
        }
        (snapshot, HashMap::from([(1, "Kitchen".into()), (2, "Studio".into())]))
    }

    fn action(entity: &str, command: &str, data: serde_json::Value) -> VoiceAction {
        VoiceAction {
            entity: entity.into(),
            command: command.into(),
            data,
        }
    }

    #[test]
    fn direct_phrases_follow_the_utterance_language() {
        let (s, rooms) = home();
        for (text, lang, id, command, data) in [
            ("Turn the radio on.", En, "clock", "play", json!({})),
            ("ACCENDI la radio!", It, "clock", "play", json!({})),
            ("switch off music", En, "clock", "stop", json!({})),
            ("spegni la musica", It, "clock", "stop", json!({})),
            ("turn on the kitchen desk", En, "desk", "turn_on", json!({})),
            ("turn lamp off", En, "desk", "turn_off", json!({})),
            (
                "play radio cafe one in kitchen",
                En,
                "clock",
                "play",
                json!({"source":"Café 1"}),
            ),
            ("metti la radio due", It, "clock", "play", json!({"source":"Radio Due"})),
            ("play", En, "clock", "play", json!({})),
            ("stop music", En, "clock", "stop", json!({})),
            ("ferma la musica in kitchen", It, "clock", "stop", json!({})),
            ("set volume to ten", En, "clock", "set_volume", json!({"volume":100})),
            ("volume to zero", En, "clock", "set_volume", json!({"volume":0})),
            ("volume 5", En, "clock", "set_volume", json!({"volume":50})),
            ("volume cinque", It, "clock", "set_volume", json!({"volume":50})),
            ("volume a 3", It, "clock", "set_volume", json!({"volume":30})),
            (
                "set climate to 21 degrees",
                En,
                "wall",
                "set_setpoints",
                json!({"heat":21}),
            ),
            (
                "imposta kitchen a 20,5 gradi",
                It,
                "wall",
                "set_setpoints",
                json!({"heat":20.5}),
            ),
            ("press kitchen button", En, "bell", "press", json!({})),
            ("premi l’avviso", It, "bell", "press", json!({})),
        ] {
            assert_eq!(
                resolve(text, None, &s, &rooms),
                Some((lang, vec![action(id, command, data)])),
                "{text}"
            );
        }
    }

    #[test]
    fn only_room_targets_can_group_entities_of_one_kind() {
        let (mut s, rooms) = home();
        let lights = vec![
            action("ceiling", "turn_on", json!({})),
            action("desk", "turn_on", json!({})),
        ];
        for (text, lang) in [("switch on kitchen lights", En), ("accendi le luci in kitchen", It)] {
            assert_eq!(resolve(text, None, &s, &rooms), Some((lang, lights.clone())));
        }
        assert_eq!(resolve("turn on kitchen", None, &s, &rooms), None);
        s.devices.get_mut("clock").unwrap().room = Some(2);
        assert_eq!(resolve("turn on kitchen", None, &s, &rooms), Some((En, lights)));
        s.entities.get_mut("ceiling").unwrap().name = "Làmp".into();
        assert_eq!(resolve("turn on lamp", None, &s, &rooms), None);
    }

    #[test]
    fn room_lights_require_one_kind_and_percentages_select_only_dimmers() {
        let (mut s, rooms) = home();
        s.devices.get_mut("ceiling").unwrap().display_type = Some(crate::model::DisplayType::Lamp);
        s.devices.get_mut("desk").unwrap().display_type = Some(crate::model::DisplayType::Plug);
        s.entities.get_mut("desk").unwrap().kind = Kind::Dimmer;
        assert_eq!(resolve("turn on kitchen lights", None, &s, &rooms), None);
        for (text, lang) in [
            ("set kitchen lights to 60 percent", En),
            ("imposta le luci in kitchen al 60%", It),
        ] {
            assert_eq!(
                resolve(text, None, &s, &rooms),
                Some((lang, vec![action("desk", "set_brightness", json!({"brightness":60}))]))
            );
        }
        s.devices.get_mut("ceiling").unwrap().room = Some(2);
        assert_eq!(
            resolve("accendi le luci in kitchen", None, &s, &rooms),
            Some((It, vec![action("desk", "turn_on", json!({}))]))
        );
    }

    #[test]
    fn player_and_station_must_each_be_unique_in_scope() {
        let (mut s, rooms) = home();
        s.entities.get_mut("clock").unwrap().state = json!({"source":"Café 1"});
        assert_eq!(
            resolve("stop cafe one", None, &s, &rooms),
            Some((En, vec![action("clock", "stop", json!({}))]))
        );
        assert_eq!(resolve("ferma radio due", None, &s, &rooms), None);
        let mut other = s.entities["clock"].clone();
        other.id = "other".into();
        other.device = "meter".into();
        other.sources = Some(vec!["News".into()]);
        s.devices.get_mut("meter").unwrap().room = Some(2);
        s.entities.insert(other.id.clone(), other);
        for text in [
            "play cafe one",
            "turn radio on",
            "volume a due",
            "stop",
            "metti la musica",
        ] {
            assert_eq!(resolve(text, None, &s, &rooms), None, "{text}");
        }
        assert_eq!(
            resolve("play news in studio", None, &s, &rooms),
            Some((En, vec![action("other", "play", json!({"source":"News"}))]))
        );
        s.entities.get_mut("clock").unwrap().sources = Some(vec!["Café 1".into(), "Cafe One".into()]);
        assert_eq!(resolve("play cafe one in kitchen", None, &s, &rooms), None);
        s.entities.get_mut("clock").unwrap().sources = Some(vec![]);
        assert_eq!(resolve("turn kitchen radio on", None, &s, &rooms), None);
    }

    #[test]
    fn setpoint_requires_one_supported_side() {
        let (mut s, rooms) = home();
        for (modes, mode, expected) in [
            (vec![Cool, Off], "off", Some(json!({"cool":22}))),
            (vec![Cool, Heat], "cool", Some(json!({"cool":22}))),
            (vec![Cool, Heat, Auto], "auto", None),
            (vec![Off], "off", None),
            (vec![Heat], "cool", None),
        ] {
            let wall = s.entities.get_mut("wall").unwrap();
            wall.modes = Some(modes);
            wall.state = json!({"mode":mode});
            assert_eq!(
                resolve("set climate to 22", None, &s, &rooms),
                expected.map(|data| (En, vec![action("wall", "set_setpoints", data)]))
            );
        }
    }

    #[test]
    fn refuses_incomplete_compound_unsupported_and_ambiguous_requests() {
        let (s, rooms) = home();
        for text in [
            "please turn radio on",
            "turn off",
            "turn on power",
            "turn on climate",
            "press lamp",
            "play radio in",
            "play news",
            "stop music and turn on lamp",
            "accendi la radio e premi avviso",
            "turn radio on later",
            "volume a 11",
            "volume to -1",
            "set climate to NaN",
        ] {
            assert_eq!(resolve(text, None, &s, &rooms), None, "{text}");
        }
        assert_eq!(resolve("accendi la radio", Some(En), &s, &rooms), None);
        assert_eq!(
            resolve("volume 5", Some(It), &s, &rooms),
            Some((It, vec![action("clock", "set_volume", json!({"volume":50}))]))
        );
    }
}
