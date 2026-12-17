use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;

use super::model::{Automation, Step, Trigger, data_matches};
use crate::contract::Reply;
use crate::model::{MAX_DEPTH, STATE_CHANGED, new_event, now_ms};
use crate::plugins::{Plugins, RequestError};
use crate::state::{Envelope, Hub, Subscriber, Update};

const RUN_BURST: f64 = 256.0;
const RUNS_PER_SEC: f64 = 128.0;

#[derive(Default)]
pub struct Index {
    pub all: HashMap<String, Arc<Automation>>,
    by_entity: HashMap<String, Vec<Arc<Automation>>>,
    by_event: HashMap<String, Vec<Arc<Automation>>>,
    by_minute: HashMap<u16, Vec<Arc<Automation>>>,
}

impl Index {
    pub fn build<'a>(automations: impl Iterator<Item = &'a Arc<Automation>>) -> Index {
        let mut index = Index::default();
        for a in automations {
            index.all.insert(a.id.clone(), a.clone());
            let list = match &a.trigger {
                Trigger::State(t) => index.by_entity.entry(t.entity.clone()).or_default(),
                Trigger::Event { kind, .. } => index.by_event.entry(kind.clone()).or_default(),
                Trigger::Time(m) => index.by_minute.entry(*m).or_default(),
            };
            list.push(a.clone());
        }
        index
    }
}

pub fn channel() -> (Subscriber, mpsc::Receiver<Arc<Envelope>>) {
    mpsc::channel(1024)
}

pub fn spawn(
    events: mpsc::Receiver<Arc<Envelope>>,
    index: watch::Receiver<Arc<Index>>,
    hub: Hub,
    plugins: Option<Plugins>,
) -> tokio::task::JoinHandle<()> {
    let dispatcher = Dispatcher {
        index: index.borrow().clone(),
        runs: HashMap::new(),
        hub,
        plugins,
        last_minute: None,
        budget: Budget::new(),
        too_deep: 0,
        over_budget: 0,
    };
    tokio::spawn(dispatcher.run(events, index))
}

struct Dispatcher {
    index: Arc<Index>,
    runs: HashMap<String, (Arc<Automation>, AbortHandle)>,
    hub: Hub,
    plugins: Option<Plugins>,
    last_minute: Option<(jiff::civil::Date, u16)>,
    budget: Budget,
    too_deep: u64,
    over_budget: u64,
}

struct Budget {
    tokens: f64,
    at: Instant,
}

impl Budget {
    fn new() -> Budget {
        Budget {
            tokens: RUN_BURST,
            at: Instant::now(),
        }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.at).as_secs_f64() * RUNS_PER_SEC).min(RUN_BURST);
        self.at = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

fn next_minute() -> tokio::time::Instant {
    let ms = now_ms().rem_euclid(60_000) as u64;
    tokio::time::Instant::now() + Duration::from_millis(60_000 - ms)
}

impl Dispatcher {
    async fn run(mut self, mut events: mpsc::Receiver<Arc<Envelope>>, mut index: watch::Receiver<Arc<Index>>) {
        let timer = tokio::time::sleep_until(next_minute());
        tokio::pin!(timer);
        loop {
            tokio::select! {
                biased;
                changed = index.changed() => match changed {
                    Ok(()) => {
                        let next = index.borrow_and_update().clone();
                        self.reload(next);
                    }
                    Err(_) => break,
                },
                envelope = events.recv() => match envelope {
                    Some(envelope) => self.envelope(&envelope),
                    None => break,
                },
                () = &mut timer, if !self.index.by_minute.is_empty() => {
                    self.tick();
                    timer.as_mut().reset(next_minute());
                }
            }
        }
        for (_, handle) in self.runs.values() {
            handle.abort();
        }
    }

    fn envelope(&mut self, envelope: &Envelope) {
        let event = &envelope.event;
        let index = self.index.clone();
        if event.kind == STATE_CHANGED {
            let Some(list) = envelope.entity().and_then(|e| index.by_entity.get(e)) else {
                return;
            };
            let (old, new) = (event.data.get("old"), event.data.get("new"));
            for a in list {
                if let Trigger::State(t) = &a.trigger
                    && t.crossed(old, new)
                {
                    self.start(a, Some(event.id.clone()), event.depth + 1);
                }
            }
        } else if let Some(list) = index.by_event.get(&event.kind) {
            for a in list {
                if let Trigger::Event { data, .. } = &a.trigger
                    && data_matches(data, &event.data)
                {
                    self.start(a, Some(event.id.clone()), event.depth + 1);
                }
            }
        }
    }

    fn tick(&mut self) {
        let now = jiff::ZonedDateTime::now();
        let minute = now.hour() as u16 * 60 + now.minute() as u16;
        let key = (now.date(), minute);
        if self.last_minute.is_some_and(|last| key <= last) {
            return;
        }
        self.last_minute = Some(key);
        let index = self.index.clone();
        for a in index.by_minute.get(&minute).into_iter().flatten() {
            self.start(a, None, 1);
        }
    }

    fn reload(&mut self, index: Arc<Index>) {
        self.runs.retain(|id, (a, handle)| {
            let keep = !handle.is_finished() && index.all.get(id).is_some_and(|n| Arc::ptr_eq(n, a));
            if !keep {
                handle.abort();
            }
            keep
        });
        self.index = index;
    }

    fn start(&mut self, a: &Arc<Automation>, cause: Option<String>, depth: u32) {
        if depth > MAX_DEPTH {
            self.too_deep += 1;
            if self.too_deep.is_power_of_two() {
                tracing::warn!(automation = %a.id, depth, total = self.too_deep, "event chain too deep, run dropped");
            }
            return;
        }
        if self.runs.get(&a.id).is_some_and(|(_, h)| !h.is_finished()) {
            return;
        }
        if !self.budget.take() {
            self.over_budget += 1;
            if self.over_budget.is_power_of_two() {
                tracing::warn!(automation = %a.id, total = self.over_budget, "run rate limit reached, run dropped");
            }
            return;
        }
        let run = Run {
            automation: a.clone(),
            cause,
            depth,
            triggered: Instant::now(),
            hub: self.hub.clone(),
            plugins: self.plugins.clone(),
        };
        let handle = tokio::spawn(run.go()).abort_handle();
        self.runs.insert(a.id.clone(), (a.clone(), handle));
    }
}

struct Run {
    automation: Arc<Automation>,
    cause: Option<String>,
    depth: u32,
    triggered: Instant,
    hub: Hub,
    plugins: Option<Plugins>,
}

impl Run {
    async fn go(self) {
        let a = &self.automation;
        if let Some(condition) = &a.condition {
            let now = jiff::ZonedDateTime::now();
            let minute = now.hour() as u16 * 60 + now.minute() as u16;
            if !self.hub.read(|s| condition.holds(&s.entities, minute)) {
                return;
            }
        }
        let source = format!("automation:{}", a.id);
        for step in &a.steps {
            match step {
                Step::Command { entity, name, data } => {
                    let Some(plugins) = &self.plugins else {
                        tracing::warn!(automation = %a.id, "plugins disabled, run stopped");
                        return;
                    };
                    tracing::debug!(
                        automation = %a.id,
                        latency_us = self.triggered.elapsed().as_micros() as u64,
                        "sending command"
                    );
                    let reply = plugins
                        .command(
                            entity.clone(),
                            name.clone(),
                            data.clone(),
                            source.clone(),
                            self.cause.clone(),
                            self.depth,
                        )
                        .await;
                    match reply {
                        Ok(Reply::Ok) => {}
                        Ok(Reply::Error { message, .. }) => {
                            tracing::warn!(automation = %a.id, entity, name, message, "command rejected, run stopped");
                            return;
                        }
                        Ok(_) => return,
                        Err(RequestError::Disabled) => {
                            tracing::debug!(automation = %a.id, entity, name, "device turned off, step skipped");
                        }
                        Err(e) => {
                            tracing::warn!(automation = %a.id, entity, name, error = ?e, "command failed, run stopped");
                            return;
                        }
                    }
                }
                Step::Event { kind, data } => {
                    let event = new_event(kind, source.clone(), data.clone(), self.cause.clone(), self.depth);
                    if self.hub.send(Update::Fire(event)).await.is_err() {
                        return;
                    }
                }
                Step::Wait(d) => tokio::time::sleep(*d).await,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automations::model::AutomationBody;
    use serde_json::{Value, json};

    fn auto(id: &str, body: Value) -> Arc<Automation> {
        Arc::new(
            serde_json::from_value::<AutomationBody>(body)
                .unwrap()
                .compile(id)
                .unwrap(),
        )
    }

    struct Fixture {
        hub: Hub,
        index: watch::Sender<Arc<Index>>,
        seen: mpsc::Receiver<Arc<Envelope>>,
    }

    fn fixture(autos: &[Arc<Automation>]) -> Fixture {
        let (tx, rx) = channel();
        let (seen_tx, seen) = mpsc::channel(4096);
        let hub = Hub::spawn(vec![tx, seen_tx]);
        let (index, index_rx) = watch::channel(Arc::new(Index::build(autos.iter())));
        spawn(rx, index_rx, hub.clone(), None);
        Fixture { hub, index, seen }
    }

    async fn fire(hub: &Hub, kind: &str, data: Value) {
        hub.send(Update::Fire(new_event(kind, "user:1".into(), data, None, 0)))
            .await
            .unwrap();
    }

    async fn next(seen: &mut mpsc::Receiver<Arc<Envelope>>, kind: &str) -> Arc<Envelope> {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let e = seen.recv().await.unwrap();
                if e.event.kind == kind {
                    return e;
                }
            }
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn event_trigger_fires_with_cause_depth_and_source() {
        let a = auto(
            "ring",
            json!({ "when": { "event": "esphome.event", "data": { "event_type": "pressed" } },
                    "do": [ { "event": "user.doorbell", "data": { "n": 1 } } ] }),
        );
        let mut f = fixture(&[a]);
        fire(&f.hub, "esphome.event", json!({ "event_type": "held" })).await;
        fire(&f.hub, "esphome.event", json!({ "event_type": "pressed" })).await;
        let trigger = next(&mut f.seen, "esphome.event").await;
        let trigger = if trigger.event.data["event_type"] == "pressed" {
            trigger
        } else {
            next(&mut f.seen, "esphome.event").await
        };
        let out = next(&mut f.seen, "user.doorbell").await;
        assert_eq!(out.event.source, "automation:ring");
        assert_eq!(out.event.cause.as_deref(), Some(trigger.event.id.as_str()));
        assert_eq!(out.event.depth, 1);
        assert_eq!(out.event.data, json!({ "n": 1 }));
        tokio::time::sleep(Duration::from_millis(50)).await;
        while let Ok(e) = f.seen.try_recv() {
            assert_ne!(e.event.kind, "user.doorbell");
        }
    }

    #[tokio::test]
    async fn dispatcher_stops_when_the_store_is_dropped() {
        let (tx, rx) = channel();
        let hub = Hub::spawn(vec![tx]);
        let (index, index_rx) = watch::channel(Arc::new(Index::default()));
        let task = spawn(rx, index_rx, hub, None);
        drop(index);
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn budget_refills_over_time() {
        let mut b = Budget::new();
        assert_eq!((0..1000).filter(|_| b.take()).count(), RUN_BURST as usize);
        b.at -= Duration::from_secs(1);
        let refilled = (0..1000).filter(|_| b.take()).count();
        assert!((RUNS_PER_SEC as usize..RUNS_PER_SEC as usize + 2).contains(&refilled));
    }

    #[tokio::test]
    async fn ping_pong_loop_stops_at_max_depth() {
        let a = auto(
            "ping",
            json!({ "when": { "event": "user.ping" }, "do": [ { "event": "user.pong" } ] }),
        );
        let b = auto(
            "pong",
            json!({ "when": { "event": "user.pong" }, "do": [ { "event": "user.ping" } ] }),
        );
        let mut f = fixture(&[a, b]);
        fire(&f.hub, "user.ping", json!({})).await;
        let mut max = 0;
        while let Ok(Some(e)) = tokio::time::timeout(Duration::from_millis(300), f.seen.recv()).await {
            max = max.max(e.event.depth);
        }
        assert_eq!(max, MAX_DEPTH);
    }

    #[tokio::test]
    async fn triggers_during_a_run_are_ignored_and_delete_aborts_it() {
        let a = auto(
            "slow",
            json!({ "when": { "event": "user.go" }, "do": [ { "wait": 0.2 }, { "event": "user.done" } ] }),
        );
        let mut f = fixture(&[a]);
        for _ in 0..3 {
            fire(&f.hub, "user.go", json!({})).await;
        }
        next(&mut f.seen, "user.done").await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        while let Ok(e) = f.seen.try_recv() {
            assert_ne!(e.event.kind, "user.done");
        }

        fire(&f.hub, "user.go", json!({})).await;
        next(&mut f.seen, "user.go").await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        f.index.send_replace(Arc::new(Index::default()));
        tokio::time::sleep(Duration::from_millis(300)).await;
        while let Ok(e) = f.seen.try_recv() {
            assert_ne!(e.event.kind, "user.done");
        }
    }

    #[tokio::test]
    async fn state_trigger_fires_on_crossing_and_checks_conditions() {
        use crate::model::{Device, Entity, Kind};
        let a = auto(
            "hot",
            json!({ "when": { "state": "d.t", "above": 21 },
                    "if": { "state": "d.t", "below": 30 },
                    "do": [ { "event": "user.hot" } ] }),
        );
        let mut f = fixture(&[a]);
        let device = Device {
            id: "d".into(),
            plugin: "p".into(),
            entry: "e".into(),
            key: "d".into(),
            name: "d".into(),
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
            id: "d.t".into(),
            device: "d".into(),
            key: "t".into(),
            kind: Kind::Sensor,
            name: "t".into(),
            state: json!(20),
            unit: None,
            modes: None,
            sources: None,
            risky: false,
            available: true,
        };
        f.hub
            .send(Update::UpsertDevice {
                device,
                entities: vec![entity],
            })
            .await
            .unwrap();
        let set = |v: Value| Update::SetState {
            entity: "d.t".into(),
            state: v,
            available: true,
            cause: None,
            depth: 0,
        };
        f.hub.send(set(json!(22))).await.unwrap();
        let out = next(&mut f.seen, "user.hot").await;
        assert_eq!(out.event.depth, 1);
        f.hub.send(set(json!(20))).await.unwrap();
        f.hub.send(set(json!(35))).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        while let Ok(e) = f.seen.try_recv() {
            assert_ne!(e.event.kind, "user.hot");
        }
    }
}
