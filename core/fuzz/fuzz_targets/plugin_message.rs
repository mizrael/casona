#![no_main]

use casona::contract::{
    DevicesMessage, EntryUpdateRequest, EventMessage, LogMessage, Reply, StateMessage, valid_modes, valid_sources,
    valid_state,
};
use casona::model::Kind;
use libfuzzer_sys::fuzz_target;

const KINDS: [Kind; 8] = [
    Kind::Sensor,
    Kind::Binary,
    Kind::Switch,
    Kind::Dimmer,
    Kind::Thermostat,
    Kind::Camera,
    Kind::Button,
    Kind::MediaPlayer,
];

fuzz_target!(|data: &[u8]| {
    let Some((&kind, payload)) = data.split_first() else {
        return;
    };
    match kind % 7 {
        0 => {
            if let Ok(msg) = serde_json::from_slice::<DevicesMessage>(payload) {
                for e in msg.devices.iter().flat_map(|d| &d.entities) {
                    let _ = valid_modes(e.kind, e.modes.as_deref());
                    let _ = valid_sources(e.kind, e.sources.as_deref());
                }
            }
        }
        1 => {
            if let Ok(msg) = serde_json::from_slice::<StateMessage>(payload) {
                for kind in KINDS {
                    let _ = valid_state(kind, &msg.state);
                }
            }
        }
        2 => {
            if let Ok(msg) = serde_json::from_slice::<LogMessage>(payload) {
                let _ = casona::logs::clean(&msg.message);
                let _ = msg.code.as_deref().and_then(casona::details::code);
                let _ = msg.details.and_then(casona::details::sanitize);
            }
        }
        3 => {
            if let Ok(Reply::Error { code, details, .. }) = serde_json::from_slice::<Reply>(payload) {
                let _ = code.as_deref().and_then(casona::details::code);
                let _ = details.and_then(casona::details::sanitize);
            }
        }
        4 => {
            let _ = serde_json::from_slice::<EventMessage>(payload);
        }
        5 => {
            let _ = serde_json::from_slice::<EntryUpdateRequest>(payload);
        }
        _ => {
            let _ = casona::found::parse(payload);
        }
    }
});
