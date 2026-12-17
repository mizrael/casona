use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, RwLock};

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::model::{DEVICE_CHANGED, Device, Entity, Event, Label, MAX_DEPTH, STATE_CHANGED, new_event};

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
    ReplaceEntry {
        entry: String,
        devices: Vec<(Device, Vec<Entity>)>,
    },
    EntryDown {
        entry: String,
    },
    Fire(Event),
    Label {
        device: String,
        label: Label,
    },
    RoomDeleted(i64),
    ReplaceLabels(HashMap<String, Label>),
    DisabledPlugins(HashSet<String>),
    Sync(oneshot::Sender<()>),
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub revision: u64,
    pub devices: BTreeMap<String, Device>,
    pub entities: BTreeMap<String, Entity>,
    pub labels: HashMap<String, Label>,
    pub disabled_plugins: HashSet<String>,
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
    pub metrics: Arc<crate::metrics::Metrics>,
    updates: mpsc::Sender<Update>,
    snapshot: Arc<RwLock<Snapshot>>,
    live: broadcast::Sender<Arc<Envelope>>,
}

impl Hub {
    pub fn spawn(internal: Vec<Subscriber>) -> Hub {
        Self::spawn_with(internal, Vec::new())
    }

    pub fn spawn_with(internal: Vec<Subscriber>, best_effort: Vec<Subscriber>) -> Hub {
        let (updates, rx) = mpsc::channel(1024);
        let snapshot = Arc::new(RwLock::new(Snapshot::default()));
        let (live, _) = broadcast::channel(1024);
        tokio::spawn(run(rx, snapshot.clone(), internal, best_effort, live.clone()));
        Hub {
            metrics: Arc::default(),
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

    pub async fn sync(&self) {
        let (done, rx) = oneshot::channel();
        if self.send(Update::Sync(done)).await.is_ok() {
            let _ = rx.await;
        }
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
    best_effort: Vec<Subscriber>,
    live: broadcast::Sender<Arc<Envelope>>,
) {
    let mut dropped: u64 = 0;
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
            for subscriber in &best_effort {
                if let Err(mpsc::error::TrySendError::Full(_)) = subscriber.try_send(envelope.clone()) {
                    dropped += 1;
                    if dropped.is_power_of_two() {
                        tracing::warn!(dropped, "best-effort subscriber full, events dropped");
                    }
                }
            }
            let _ = live.send(envelope);
        }
    }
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
            "old": old,
            "new": new,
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
        Update::ReplaceEntry { entry, devices } => replace_entry(state, &entry, devices),
        Update::EntryDown { entry } => entry_down(state, &entry),
        Update::Label { device, label } => set_label(state, device, label),
        Update::RoomDeleted(room) => room_deleted(state, room),
        Update::ReplaceLabels(labels) => replace_labels(state, labels),
        Update::DisabledPlugins(plugins) => disabled_plugins(state, plugins),
        Update::Sync(done) => {
            let _ = done.send(());
            return Vec::new();
        }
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

fn set_label(state: &mut Snapshot, device: String, label: Label) -> Vec<Event> {
    state.labels.insert(device.clone(), label);
    refresh_device(state, &device)
}

fn refresh_device(state: &mut Snapshot, device: &str) -> Vec<Event> {
    let Some(current) = state.devices.get(device).cloned() else {
        return Vec::new();
    };
    let prefix = format!("{device}.");
    let entities = state
        .entities
        .range(prefix.clone()..)
        .take_while(|(k, _)| k.starts_with(&prefix))
        .map(|(_, e)| e.clone())
        .collect();
    upsert_device(state, current, entities)
}

fn disabled_plugins(state: &mut Snapshot, plugins: HashSet<String>) -> Vec<Event> {
    let old = std::mem::replace(&mut state.disabled_plugins, plugins);
    let changed: Vec<String> = state
        .devices
        .values()
        .filter(|d| old.contains(&d.plugin) != state.disabled_plugins.contains(&d.plugin))
        .map(|d| d.id.clone())
        .collect();
    changed.iter().flat_map(|id| refresh_device(state, id)).collect()
}

fn replace_labels(state: &mut Snapshot, labels: HashMap<String, Label>) -> Vec<Event> {
    let old = std::mem::replace(&mut state.labels, labels);
    let changed: Vec<String> = state
        .devices
        .keys()
        .filter(|id| old.get(*id) != state.labels.get(*id))
        .cloned()
        .collect();
    let mut events = Vec::new();
    for id in changed {
        let kept = state.labels.get(&id).cloned();
        events.extend(set_label(state, id.clone(), kept.clone().unwrap_or_default()));
        if kept.is_none() {
            state.labels.remove(&id);
        }
    }
    events
}

fn room_deleted(state: &mut Snapshot, room: i64) -> Vec<Event> {
    let devices: Vec<String> = state
        .labels
        .iter_mut()
        .filter(|(_, l)| l.room == Some(room))
        .map(|(id, l)| {
            l.room = None;
            id.clone()
        })
        .collect();
    let mut events = Vec::new();
    for id in devices {
        if let Some(device) = state.devices.get_mut(&id)
            && device.room == Some(room)
        {
            let old = device.clone();
            device.room = None;
            events.push(new_event(
                DEVICE_CHANGED,
                "core".into(),
                json!({ "device": id, "old": old, "new": device }),
                None,
                0,
            ));
        }
    }
    events
}

fn upsert_device(state: &mut Snapshot, mut device: Device, mut entities: Vec<Entity>) -> Vec<Event> {
    let label = state.labels.get(&device.id);
    if let Some(label) = label {
        label.apply(&mut device);
    }
    device.enabled = label.is_none_or(|l| l.enabled) && !state.disabled_plugins.contains(&device.plugin);
    if !device.enabled {
        device.available = false;
        for e in &mut entities {
            e.available = false;
            e.state = Value::Null;
        }
    }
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
        .range(prefix.clone()..)
        .map(|(id, _)| id)
        .take_while(|id| id.starts_with(&prefix))
        .filter(|id| !entities.iter().any(|e| &e.id == *id))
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

fn replace_entry(state: &mut Snapshot, entry: &str, devices: Vec<(Device, Vec<Entity>)>) -> Vec<Event> {
    if let Some((d, _)) = devices.iter().find(|(d, _)| {
        state
            .devices
            .get(&d.id)
            .is_some_and(|old| old.entry != entry || old.plugin != d.plugin)
    }) {
        tracing::warn!(device = %d.id, entry, "device id collision, devices rejected");
        return Vec::new();
    }
    let stale: Vec<String> = state
        .devices
        .values()
        .filter(|d| d.entry == entry && !devices.iter().any(|(n, _)| n.id == d.id))
        .map(|d| d.id.clone())
        .collect();
    let mut events: Vec<Event> = stale.iter().flat_map(|id| remove_device(state, id)).collect();
    for (mut device, entities) in devices {
        let entities: Vec<Entity> = entities
            .into_iter()
            .map(|mut e| {
                if let Some(old) = state.entities.get(&e.id).filter(|old| old.kind == e.kind) {
                    e.state = old.state.clone();
                    e.available = old.available;
                }
                e
            })
            .collect();
        device.available = entities.iter().any(|e| e.available);
        events.extend(upsert_device(state, device, entities));
    }
    events
}

fn entry_down(state: &mut Snapshot, entry: &str) -> Vec<Event> {
    let ids: Vec<String> = state
        .devices
        .values()
        .filter(|d| d.entry == entry)
        .filter(|d| d.available || state.entities.values().any(|e| e.device == d.id && e.available))
        .map(|d| d.id.clone())
        .collect();
    let mut events = Vec::new();
    for id in ids {
        let mut device = state.devices[&id].clone();
        device.available = false;
        let entities: Vec<Entity> = state
            .entities
            .values()
            .filter(|e| e.device == id)
            .map(|e| Entity {
                modes: None,
                available: false,
                ..e.clone()
            })
            .collect();
        events.extend(upsert_device(state, device, entities));
    }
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
    if state.devices.get(&entity.device).is_some_and(|d| !d.enabled) {
        return Vec::new();
    }
    if entity.state == value && entity.available == available {
        return Vec::new();
    }
    let old = entity.clone();
    entity.state = value;
    entity.available = available;
    let new = entity.clone();
    let prefix = format!("{}.", new.device);
    let device_available = state
        .entities
        .range(prefix.clone()..)
        .take_while(|(k, _)| k.starts_with(&prefix))
        .any(|(_, e)| e.available);
    let Some(device) = state.devices.get_mut(&new.device) else {
        return Vec::new();
    };
    let plugin = device.plugin.clone();
    let mut events = vec![state_changed(id, &plugin, Some(&old), Some(&new), cause.clone(), depth)];
    if device.available != device_available {
        let old_device = device.clone();
        device.available = device_available;
        events.push(new_event(
            DEVICE_CHANGED,
            format!("plugin:{plugin}"),
            json!({ "device": device.id, "old": old_device, "new": device }),
            cause,
            depth,
        ));
    }
    events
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
            display_type: None,
            icon: None,
            model: None,
            manufacturer: None,
            parent: None,
            available: true,
            enabled: true,
            always_on: false,
            snapshot_minutes: None,
        };
        let entity = Entity {
            id: entity_id(&id, "temperature"),
            device: id,
            key: "temperature".into(),
            kind: Kind::Sensor,
            name: "Temperature".into(),
            state: json!(20),
            unit: Some("°C".into()),
            modes: None,
            sources: None,
            risky: false,
            available: true,
        };
        (device, entity)
    }

    #[test]
    fn turned_off_devices_hide_their_state_until_turned_on() {
        let mut s = Snapshot::default();
        let (d, e) = device("a");
        apply(
            &mut s,
            Update::UpsertDevice {
                device: d.clone(),
                entities: vec![e.clone()],
            },
        );
        let off = Label {
            enabled: false,
            ..Label::default()
        };
        apply(
            &mut s,
            Update::Label {
                device: d.id.clone(),
                label: off,
            },
        );
        assert!(!s.devices[&d.id].enabled && !s.devices[&d.id].available);
        assert_eq!(
            (s.entities[&e.id].state.clone(), s.entities[&e.id].available),
            (Value::Null, false)
        );
        let set = Update::SetState {
            entity: e.id.clone(),
            state: json!(25),
            available: true,
            cause: None,
            depth: 0,
        };
        assert!(apply(&mut s, set).is_empty());

        apply(
            &mut s,
            Update::Label {
                device: d.id.clone(),
                label: Label::default(),
            },
        );
        apply(&mut s, Update::DisabledPlugins(HashSet::from(["test".to_owned()])));
        assert!(!s.devices[&d.id].enabled);
        let out = apply(&mut s, Update::DisabledPlugins(HashSet::new()));
        assert!(s.devices[&d.id].enabled);
        assert_eq!(out[0].event.kind, DEVICE_CHANGED);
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
    fn deleting_a_room_clears_it_from_labels_and_devices() {
        let mut s = Snapshot::default();
        let (a, _) = device("a");
        let (b, _) = device("b");
        for d in [&a, &b] {
            apply(
                &mut s,
                Update::UpsertDevice {
                    device: d.clone(),
                    entities: vec![],
                },
            );
        }
        for (d, room) in [(&a, 1), (&b, 2)] {
            apply(
                &mut s,
                Update::Label {
                    device: d.id.clone(),
                    label: Label {
                        room: Some(room),
                        ..Label::default()
                    },
                },
            );
        }
        let out = apply(&mut s, Update::RoomDeleted(1));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].device(), Some(a.id.as_str()));
        assert_eq!(s.devices[&a.id].room, None);
        assert_eq!(s.devices[&b.id].room, Some(2));
        assert_eq!(s.labels[&a.id].room, None);
        apply(
            &mut s,
            Update::UpsertDevice {
                device: a.clone(),
                entities: vec![],
            },
        );
        assert_eq!(s.devices[&a.id].room, None);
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

    #[test]
    fn replace_entry_rejects_collisions_and_keeps_known_state() {
        let mut s = Snapshot::default();
        let (d, mut e) = device("a");
        e.available = true;
        apply(
            &mut s,
            Update::ReplaceEntry {
                entry: "entry".into(),
                devices: vec![(d.clone(), vec![e.clone()])],
            },
        );
        let fresh = Entity {
            state: Value::Null,
            modes: None,
            available: false,
            ..e.clone()
        };
        apply(
            &mut s,
            Update::ReplaceEntry {
                entry: "entry".into(),
                devices: vec![(d.clone(), vec![fresh])],
            },
        );
        assert_eq!(s.entities[&e.id], e);

        let foreign = Device {
            entry: "other".into(),
            ..d.clone()
        };
        let out = apply(
            &mut s,
            Update::ReplaceEntry {
                entry: "other".into(),
                devices: vec![(foreign, vec![])],
            },
        );
        assert!(out.is_empty());
        assert_eq!(s.devices[&d.id].entry, "entry");

        apply(&mut s, Update::EntryDown { entry: "entry".into() });
        assert!(!s.devices[&d.id].available && !s.entities[&e.id].available);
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
