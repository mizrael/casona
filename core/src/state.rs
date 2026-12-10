use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use crate::model::{DEVICE_CHANGED, Device, Entity, Event, MAX_DEPTH, STATE_CHANGED, new_event};

#[derive(Debug)]
pub enum Update {
    UpsertDevice {
        device: Device,
        entities: Vec<Entity>,
    },
    RemoveDevice {
        id: String,
    },
    SetState {
        entity: String,
        state: Value,
        available: bool,
        cause: Option<String>,
        depth: u32,
    },
    Fire(Event),
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub revision: u64,
    pub devices: BTreeMap<String, Device>,
    pub entities: BTreeMap<String, Entity>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    pub revision: u64,
    pub event: Event,
}

impl Envelope {
    pub fn is_state(&self) -> bool {
        self.event.kind == STATE_CHANGED || self.event.kind == DEVICE_CHANGED
    }

    pub fn entity(&self) -> Option<&str> {
        self.event.data.get("entity").and_then(Value::as_str)
    }

    pub fn device(&self) -> Option<&str> {
        self.event
            .data
            .get("device")
            .and_then(Value::as_str)
            .or_else(|| self.entity().and_then(|e| e.split_once('.')).map(|(d, _)| d))
    }
}

pub type Subscriber = mpsc::Sender<Arc<Envelope>>;

#[derive(Clone)]
pub struct Hub {
    updates: mpsc::Sender<Update>,
    snapshot: Arc<RwLock<Snapshot>>,
    live: broadcast::Sender<Arc<Envelope>>,
}

impl Hub {
    pub fn spawn(internal: Vec<Subscriber>) -> Hub {
        let (updates, rx) = mpsc::channel(1024);
        let snapshot = Arc::new(RwLock::new(Snapshot::default()));
        let (live, _) = broadcast::channel(1024);
        tokio::spawn(run(rx, snapshot.clone(), internal, live.clone()));
        Hub {
            updates,
            snapshot,
            live,
        }
    }

    pub async fn send(&self, update: Update) -> anyhow::Result<()> {
        self.updates
            .send(update)
            .await
            .map_err(|_| anyhow::anyhow!("state task stopped"))
    }

    pub fn read<T>(&self, f: impl FnOnce(&Snapshot) -> T) -> T {
        f(&self.snapshot.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn subscribe(&self) -> (broadcast::Receiver<Arc<Envelope>>, Snapshot) {
        let rx = self.live.subscribe();
        (rx, self.read(Clone::clone))
    }
}

async fn run(
    mut rx: mpsc::Receiver<Update>,
    snapshot: Arc<RwLock<Snapshot>>,
    mut internal: Vec<Subscriber>,
    live: broadcast::Sender<Arc<Envelope>>,
) {
    while let Some(update) = rx.recv().await {
        let envelopes = {
            let mut state = snapshot.write().unwrap_or_else(|e| e.into_inner());
            apply(&mut state, update)
        };
        for envelope in envelopes {
            let envelope = Arc::new(envelope);
            let mut closed = Vec::new();
            for (i, subscriber) in internal.iter().enumerate() {
                if subscriber.send(envelope.clone()).await.is_err() {
                    closed.push(i);
                }
            }
            for i in closed.into_iter().rev() {
                tracing::warn!("internal subscriber stopped");
                internal.remove(i);
            }
            let _ = live.send(envelope);
        }
    }
}

fn entity_view(entity: &Entity) -> Value {
    json!({ "state": entity.state, "available": entity.available })
}

fn state_changed(
    entity_id: &str,
    plugin: &str,
    old: Option<&Entity>,
    new: Option<&Entity>,
    cause: Option<String>,
    depth: u32,
) -> Event {
    new_event(
        STATE_CHANGED,
        format!("plugin:{plugin}"),
        json!({
            "entity": entity_id,
            "old": old.map(entity_view),
            "new": new.map(entity_view),
        }),
        cause,
        depth,
    )
}

pub fn apply(state: &mut Snapshot, update: Update) -> Vec<Envelope> {
    let events = match update {
        Update::UpsertDevice { device, entities } => upsert_device(state, device, entities),
        Update::RemoveDevice { id } => remove_device(state, &id),
        Update::SetState {
            entity,
            state: value,
            available,
            cause,
            depth,
        } => set_state(state, &entity, value, available, cause, depth),
        Update::Fire(event) => {
            if event.depth > MAX_DEPTH {
                tracing::warn!(kind = %event.kind, depth = event.depth, "event chain too deep, dropped");
                return Vec::new();
            }
            return vec![Envelope {
                revision: state.revision,
                event,
            }];
        }
    };
    if events.is_empty() {
        return Vec::new();
    }
    state.revision += 1;
    events
        .into_iter()
        .map(|event| Envelope {
            revision: state.revision,
            event,
        })
        .collect()
}

fn upsert_device(state: &mut Snapshot, device: Device, entities: Vec<Entity>) -> Vec<Event> {
    let plugin = device.plugin.clone();
    let mut events = Vec::new();
    let old_device = state.devices.insert(device.id.clone(), device.clone());
    if old_device.as_ref() != Some(&device) {
        events.push(new_event(
            DEVICE_CHANGED,
            format!("plugin:{plugin}"),
            json!({ "device": device.id, "old": old_device, "new": device }),
            None,
            0,
        ));
    }
    let prefix = format!("{}.", device.id);
    let stale: Vec<String> = state
        .entities
        .keys()
        .filter(|id| id.starts_with(&prefix) && !entities.iter().any(|e| &e.id == *id))
        .cloned()
        .collect();
    for id in stale {
        let old = state.entities.remove(&id);
        events.push(state_changed(&id, &plugin, old.as_ref(), None, None, 0));
    }
    for entity in entities {
        let old = state.entities.insert(entity.id.clone(), entity.clone());
        if old.as_ref() != Some(&entity) {
            events.push(state_changed(&entity.id, &plugin, old.as_ref(), Some(&entity), None, 0));
        }
    }
    events
}

fn remove_device(state: &mut Snapshot, id: &str) -> Vec<Event> {
    let Some(device) = state.devices.remove(id) else {
        return Vec::new();
    };
    let prefix = format!("{id}.");
    let ids: Vec<String> = state
        .entities
        .keys()
        .filter(|e| e.starts_with(&prefix))
        .cloned()
        .collect();
    let mut events: Vec<Event> = ids
        .iter()
        .map(|e| {
            let old = state.entities.remove(e);
            state_changed(e, &device.plugin, old.as_ref(), None, None, 0)
        })
        .collect();
    events.push(new_event(
        DEVICE_CHANGED,
        format!("plugin:{}", device.plugin),
        json!({ "device": id, "old": device, "new": null }),
        None,
        0,
    ));
    events
}

fn set_state(
    state: &mut Snapshot,
    id: &str,
    value: Value,
    available: bool,
    cause: Option<String>,
    depth: u32,
) -> Vec<Event> {
    let Some(entity) = state.entities.get_mut(id) else {
        tracing::warn!(entity = id, "state for unknown entity ignored");
        return Vec::new();
    };
    if entity.state == value && entity.available == available {
        return Vec::new();
    }
    let old = entity.clone();
    entity.state = value;
    entity.available = available;
    let new = entity.clone();
    let plugin = state
        .devices
        .get(&new.device)
        .map(|d| d.plugin.clone())
        .unwrap_or_default();
    vec![state_changed(id, &plugin, Some(&old), Some(&new), cause, depth)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, device_id, entity_id};

    fn device(key: &str) -> (Device, Entity) {
        let id = device_id("entry", key);
        let device = Device {
            id: id.clone(),
            plugin: "test".into(),
            entry: "entry".into(),
            key: key.into(),
            name: key.into(),
            room: None,
            model: None,
            manufacturer: None,
            available: true,
        };
        let entity = Entity {
            id: entity_id(&id, "temperature"),
            device: id,
            key: "temperature".into(),
            kind: Kind::Sensor,
            name: "Temperature".into(),
            state: json!(20),
            unit: Some("°C".into()),
            available: true,
        };
        (device, entity)
    }

    #[test]
    fn revisions_increase_only_on_change() {
        let mut s = Snapshot::default();
        let (d, e) = device("a");
        let out = apply(
            &mut s,
            Update::UpsertDevice {
                device: d.clone(),
                entities: vec![e.clone()],
            },
        );
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|x| x.revision == 1));

        let set = |v| Update::SetState {
            entity: e.id.clone(),
            state: v,
            available: true,
            cause: None,
            depth: 0,
        };
        assert!(apply(&mut s, set(json!(20))).is_empty());
        let out = apply(&mut s, set(json!(21)));
        assert_eq!(out[0].revision, 2);
        assert_eq!(out[0].event.data["old"]["state"], json!(20));
        assert_eq!(out[0].event.data["new"]["state"], json!(21));
        assert_eq!(out[0].entity(), Some(e.id.as_str()));
        assert_eq!(out[0].device(), Some(d.id.as_str()));
        assert_eq!(out[0].event.source, "plugin:test");
    }

    #[test]
    fn upsert_drops_missing_entities_and_remove_clears_device() {
        let mut s = Snapshot::default();
        let (d, e) = device("a");
        apply(
            &mut s,
            Update::UpsertDevice {
                device: d.clone(),
                entities: vec![e.clone()],
            },
        );
        let out = apply(
            &mut s,
            Update::UpsertDevice {
                device: d.clone(),
                entities: vec![],
            },
        );
        assert_eq!(out.len(), 1);
        assert!(out[0].event.data["new"].is_null());
        assert!(s.entities.is_empty());

        apply(
            &mut s,
            Update::UpsertDevice {
                device: d.clone(),
                entities: vec![e],
            },
        );
        let out = apply(&mut s, Update::RemoveDevice { id: d.id.clone() });
        assert_eq!(out.len(), 2);
        assert!(s.devices.is_empty() && s.entities.is_empty());
    }

    #[test]
    fn discrete_events_keep_revision_and_deep_chains_drop() {
        let mut s = Snapshot {
            revision: 7,
            ..Default::default()
        };
        let ok = new_event("user.x", "user:1".into(), json!({}), None, MAX_DEPTH);
        assert_eq!(apply(&mut s, Update::Fire(ok))[0].revision, 7);
        let deep = new_event("user.x", "user:1".into(), json!({}), None, MAX_DEPTH + 1);
        assert!(apply(&mut s, Update::Fire(deep)).is_empty());
        assert_eq!(s.revision, 7);
    }

    #[tokio::test]
    async fn internal_subscribers_see_every_event_in_order() {
        let (tx, mut rx) = mpsc::channel(1);
        let hub = Hub::spawn(vec![tx]);
        let (d, e) = device("a");
        hub.send(Update::UpsertDevice {
            device: d,
            entities: vec![e.clone()],
        })
        .await
        .unwrap();
        for v in 21..25 {
            hub.send(Update::SetState {
                entity: e.id.clone(),
                state: json!(v),
                available: true,
                cause: None,
                depth: 0,
            })
            .await
            .unwrap();
        }
        let mut revisions = Vec::new();
        for _ in 0..6 {
            revisions.push(rx.recv().await.unwrap().revision);
        }
        assert_eq!(revisions, vec![1, 1, 2, 3, 4, 5]);
        assert_eq!(hub.read(|s| s.revision), 5);
    }
}
