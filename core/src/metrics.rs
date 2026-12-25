use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::metric_history::{MetricHistory, MetricStore};

const INTERVAL: Duration = Duration::from_secs(30);
const MAX_PLUGINS: usize = 64;
const MAX_DEVICES: usize = 4096;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceSample {
    pub cpu_cores: Option<f64>,
    pub cpu_limit: Option<f64>,
    pub memory_bytes: Option<u64>,
    pub memory_limit: Option<u64>,
    pub interval_ms: u64,
    pub sent_bytes: Option<u64>,
    pub suppressed: Option<u64>,
    pub peak: Option<u32>,
}

impl ResourceSample {
    fn valid_report(&self) -> bool {
        (1..=60_000).contains(&self.interval_ms)
            && self.cpu_cores.is_none_or(|v| (0.0..=65536.0).contains(&v))
            && self.cpu_limit.is_none_or(|v| v > 0.0 && v <= 65536.0)
            && self.memory_bytes.is_none_or(|v| v < 1 << 53)
            && self.memory_limit.is_none_or(|v| v > 0 && v < 1 << 53)
            && self.sent_bytes.is_some_and(|v| v < 1 << 53)
            && self.suppressed.is_some_and(|v| v < 1 << 53)
            && self.peak.is_some_and(|v| v <= 256)
    }
}

#[derive(Clone, Copy, Default, Serialize, ToSchema)]
pub struct Activity {
    pub states: u32,
    pub events: u32,
    pub commands: u32,
}

#[derive(Serialize, ToSchema)]
pub struct DeviceActivity {
    pub id: String,
    pub counts: Option<Activity>,
}

#[derive(Serialize, ToSchema)]
pub struct ServiceMetrics {
    pub plugin: String,
    pub online: bool,
    pub age_ms: Option<u64>,
    pub sample: Option<ResourceSample>,
    pub dropped: Option<u64>,
}

#[derive(Serialize, ToSchema)]
pub struct MetricsSnapshot {
    pub history: Option<MetricHistory>,
    pub cpu_percent: Option<f64>,
    pub used_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub core: ResourceSample,
    pub age_ms: Option<u64>,
    pub services: Vec<ServiceMetrics>,
    pub devices: Vec<DeviceActivity>,
    pub truncated: bool,
}

#[derive(Default)]
struct Service {
    online: bool,
    report: Option<(Instant, ResourceSample)>,
    pending: bool,
    dropped: u64,
    last_dropped: Option<u64>,
}

struct Tracked {
    entry: String,
    current: Activity,
    last: Option<Activity>,
}

#[derive(Default)]
struct Window {
    core: ResourceSample,
    host_cpu: Option<f64>,
    host_memory: Option<(u64, u64)>,
    sampled: Option<Instant>,
    services: BTreeMap<String, Service>,
    devices: HashMap<String, Tracked>,
    truncated: bool,
}

#[derive(Default)]
pub struct Metrics(Mutex<Window>);

impl Metrics {
    pub fn start(self: &Arc<Self>, store: Option<MetricStore>) {
        let metrics = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut previous = None;
            while let Some(metrics) = metrics.upgrade() {
                match tokio::task::spawn_blocking(Reading::read).await {
                    Ok(reading) => {
                        let mut window = metrics.0.lock().unwrap();
                        window.rotate(previous.as_ref(), &reading);
                        if previous.is_some()
                            && let Some(store) = &store
                        {
                            store.record(window.history_sample());
                        }
                        previous = Some(reading);
                    }
                    Err(error) => tracing::warn!(%error, "resource sampling failed"),
                }
                drop(metrics);
                tokio::time::sleep(INTERVAL).await;
            }
        });
    }

    pub fn known(&self, plugin: &str) -> bool {
        plugin == "core" || self.0.lock().unwrap().services.contains_key(plugin)
    }

    pub fn status(&self, plugin: &str, online: bool) {
        let mut window = self.0.lock().unwrap();
        if window.services.len() >= MAX_PLUGINS && !window.services.contains_key(plugin) {
            window.truncated = true;
            return;
        }
        let service = window.services.entry(plugin.to_owned()).or_default();
        service.online = online;
        service.report = None;
    }

    pub fn disconnected(&self) {
        for service in self.0.lock().unwrap().services.values_mut() {
            service.online = false;
            service.report = None;
        }
    }

    pub fn report(&self, plugin: &str, payload: &[u8]) {
        let Ok(sample) = serde_json::from_slice::<ResourceSample>(payload) else {
            tracing::warn!(plugin, "invalid metrics report");
            return;
        };
        if !sample.valid_report() {
            tracing::warn!(plugin, "metrics outside bounds");
            return;
        }
        if let Some(service) = self.0.lock().unwrap().services.get_mut(plugin)
            && service.online
        {
            service.report = Some((Instant::now(), sample));
            service.pending = true;
        }
    }

    pub fn dropped(&self, plugin: &str) {
        if let Some(service) = self.0.lock().unwrap().services.get_mut(plugin) {
            service.dropped += 1;
        }
    }

    pub fn inventory<'a>(&self, entry: &str, devices: impl Iterator<Item = &'a str>) {
        let ids: HashSet<_> = devices.collect();
        let mut window = self.0.lock().unwrap();
        window
            .devices
            .retain(|id, d| d.entry != entry || ids.contains(id.as_str()));
        for id in ids {
            if window.devices.len() >= MAX_DEVICES {
                break;
            }
            window.devices.entry(id.to_owned()).or_insert_with(|| Tracked {
                entry: entry.to_owned(),
                current: Activity::default(),
                last: None,
            });
        }
    }

    pub fn count(&self, entry: &str, device: &str, increment: impl FnOnce(&mut Activity)) {
        if let Some(d) = self.0.lock().unwrap().devices.get_mut(device)
            && d.entry == entry
        {
            increment(&mut d.current);
        }
    }

    pub fn snapshot(&self, ids: &[&str]) -> MetricsSnapshot {
        self.0.lock().unwrap().snapshot(ids)
    }
}

impl Window {
    fn history_sample(&mut self) -> MetricsSnapshot {
        let mut snapshot = self.snapshot(&[]);
        for s in &mut snapshot.services {
            if let Some(service) = self.services.get_mut(&s.plugin)
                && !std::mem::take(&mut service.pending)
            {
                s.sample = None;
            }
        }
        snapshot.devices = self
            .devices
            .iter()
            .map(|(id, device)| DeviceActivity {
                id: id.clone(),
                counts: device.last,
            })
            .collect();
        snapshot
    }

    fn snapshot(&self, ids: &[&str]) -> MetricsSnapshot {
        let services = self
            .services
            .iter()
            .map(|(plugin, s)| {
                let age = s.report.map(|(at, _)| at.elapsed());
                ServiceMetrics {
                    plugin: plugin.clone(),
                    online: s.online,
                    age_ms: age.map(millis),
                    sample: s
                        .report
                        .filter(|(at, _)| at.elapsed() < INTERVAL * 2)
                        .map(|(_, sample)| sample),
                    dropped: s.last_dropped,
                }
            })
            .collect();
        let devices = ids
            .iter()
            .filter_map(|&id| {
                self.devices.get(id).map(|d| DeviceActivity {
                    id: id.to_owned(),
                    counts: d.last,
                })
            })
            .collect();
        MetricsSnapshot {
            history: None,
            cpu_percent: self.host_cpu,
            used_bytes: self.host_memory.map(|m| m.0),
            total_bytes: self.host_memory.map(|m| m.1),
            core: self.core,
            age_ms: self.sampled.map(|at| millis(at.elapsed())),
            services,
            devices,
            truncated: self.truncated,
        }
    }
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis() as u64
}

struct Reading {
    at: Instant,
    cpu: Option<(u64, u64)>,
    memory: Option<(u64, u64)>,
    usage: Option<u64>,
    core: ResourceSample,
}

impl Reading {
    fn read() -> Self {
        let mut data = Self {
            at: Instant::now(),
            cpu: fs::File::open("/proc/stat").ok().and_then(|file| {
                let line = BufReader::new(file).lines().next()?.ok()?;
                let mut fields = line.split_whitespace();
                if fields.next()? != "cpu" {
                    return None;
                }
                let values: Vec<u64> = fields.take(8).map(str::parse).collect::<Result<_, _>>().ok()?;
                (values.len() == 8).then(|| (values.iter().sum(), values[3] + values[4]))
            }),
            memory: fs::read_to_string("/proc/meminfo").ok().and_then(|info| {
                let total = field(&info, "MemTotal:")?;
                let used = total.checked_sub(field(&info, "MemAvailable:")?)?;
                Some((used * 1024, total * 1024))
            }),
            usage: None,
            core: ResourceSample::default(),
        };
        if fs::read_to_string("/proc/self/cgroup").is_ok_and(|v| v.trim() == "0::/") {
            let read = |name| fs::read_to_string(format!("/sys/fs/cgroup/{name}")).ok();
            let cpu_max = read("cpu.max");
            let memory_max = read("memory.max");
            if cpu_max.is_none() && memory_max.is_none() {
                return data;
            }
            data.usage = read("cpu.stat").and_then(|s| field(&s, "usage_usec"));
            data.core.cpu_limit = cpu_max.and_then(|s| {
                let mut fields = s.split_whitespace();
                let quota = fields.next()?.parse::<u64>().ok()?;
                let period = fields.next()?.parse::<u64>().ok()?;
                (period > 0).then_some(quota as f64 / period as f64)
            });
            data.core.memory_bytes = read("memory.current").and_then(|v| v.trim().parse().ok());
            data.core.memory_limit = memory_max.and_then(|v| v.trim().parse().ok());
        }
        data
    }
}

fn field(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        if parts.next()? == key {
            parts.next()?.parse().ok()
        } else {
            None
        }
    })
}

impl Window {
    fn rotate(&mut self, previous: Option<&Reading>, now: &Reading) {
        self.sampled = Some(now.at);
        self.host_memory = now.memory;
        self.core = now.core;
        let Some(prev) = previous else { return };
        let elapsed = now.at.duration_since(prev.at);
        self.core.interval_ms = millis(elapsed);
        self.core.cpu_cores = now
            .usage
            .zip(prev.usage)
            .and_then(|(n, p)| n.checked_sub(p))
            .filter(|_| elapsed.as_micros() > 0)
            .map(|delta| delta as f64 / elapsed.as_micros() as f64);
        self.host_cpu = now
            .cpu
            .zip(prev.cpu)
            .and_then(|((total, idle), (old_total, old_idle))| {
                let ticks = total.checked_sub(old_total)?;
                let busy = ticks.checked_sub(idle.checked_sub(old_idle)?)?;
                (ticks > 0).then_some(100.0 * busy as f64 / ticks as f64)
            });
        for service in self.services.values_mut() {
            service.last_dropped = Some(std::mem::take(&mut service.dropped));
        }
        for device in self.devices.values_mut() {
            device.last = Some(std::mem::take(&mut device.current));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_measure_activity_not_resource_shares() {
        let metrics = Metrics::default();
        metrics.inventory("home", ["lamp"].into_iter());
        metrics.count("other", "lamp", |d| d.events += 1);
        metrics.count("home", "lamp", |d| d.states += 1);
        let start = Reading {
            at: Instant::now(),
            cpu: Some((200, 100)),
            usage: Some(100),
            memory: None,
            core: ResourceSample::default(),
        };
        let end = Reading {
            at: start.at + INTERVAL,
            cpu: Some((300, 182)),
            usage: Some(3_600_100),
            ..start
        };
        metrics.0.lock().unwrap().rotate(Some(&start), &end);
        let snapshot = metrics.snapshot(&["lamp", "missing"]);
        assert_eq!(snapshot.cpu_percent, Some(18.0));
        assert_eq!(snapshot.core.cpu_cores, Some(0.12));
        assert_eq!(snapshot.devices.len(), 1);
        let counts = snapshot.devices[0].counts.unwrap();
        assert_eq!((counts.states, counts.events), (1, 0));
        metrics.inventory("home", std::iter::empty());
        assert!(metrics.snapshot(&["lamp"]).devices.is_empty());
    }

    #[test]
    fn reports_require_online_owner_and_expire() {
        let m = Metrics::default();
        let report = br#"{"sent_bytes":0,"suppressed":2,"peak":1,"interval_ms":30000,"cpu_cores":0.0}"#;
        m.report("demo", report);
        assert!(!m.known("demo"));
        m.status("demo", true);
        m.report(
            "demo",
            br#"{"sent_bytes":0,"suppressed":2,"peak":257,"interval_ms":30000}"#,
        );
        assert!(m.snapshot(&[]).services[0].sample.is_none());
        m.report("demo", report);
        assert_eq!(m.snapshot(&[]).services[0].sample.unwrap().cpu_cores, Some(0.0));
        m.0.lock()
            .unwrap()
            .services
            .get_mut("demo")
            .unwrap()
            .report
            .as_mut()
            .unwrap()
            .0 -= INTERVAL * 2;
        assert!(m.snapshot(&[]).services[0].sample.is_none());
        m.report("demo", report);
        m.disconnected();
        m.report("demo", report);
        assert!(m.snapshot(&[]).services[0].sample.is_none());
    }
}
