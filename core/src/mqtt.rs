use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rumqttc::v5::mqttbytes::QoS;
use rumqttc::v5::mqttbytes::v5::{Filter, Packet, PublishProperties, RetainForwardRule};
use rumqttc::v5::{AsyncClient, Event, MqttOptions};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

use crate::bucket::Bucket;
use crate::found;
use crate::metrics::Metrics;
use crate::notifications::{self, Inbound};
use crate::plugins::{Input, Outgoing, valid_plugin_id};
use crate::state::Envelope;

pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
}

pub const MAX_PACKET: u32 = 256 * 1024;

struct Budget {
    messages: Bucket,
    bytes: Bucket,
    slots: Arc<Semaphore>,
}

impl Budget {
    fn new(burst: f64, rate: f64, slots: usize) -> Self {
        Self {
            messages: Bucket::new(burst, rate),
            bytes: Bucket::new(4_194_304.0, 1_048_576.0),
            slots: Arc::new(Semaphore::new(slots)),
        }
    }

    fn admit(&mut self, now: Instant, size: usize) -> Option<OwnedSemaphorePermit> {
        if self.messages.take(now) && self.bytes.take_many(now, size) {
            self.slots.clone().try_acquire_owned().ok()
        } else {
            None
        }
    }
}

struct Ingress {
    reports: Bucket,
    notify: Bucket,
    notify_limited: bool,
    data: Budget,
    control: Budget,
    lifecycle: Budget,
    dropped: u64,
    resync: Arc<Semaphore>,
}

impl Default for Ingress {
    fn default() -> Self {
        Self {
            reports: Bucket::new(1.0, 1.0 / 15.0),
            notify: Bucket::new(notifications::BURST, notifications::PER_SECOND),
            notify_limited: false,
            data: Budget::new(4608.0, 256.0, 256),
            control: Budget::new(256.0, 64.0, 64),
            lifecycle: Budget::new(12.0, 1.0, 12),
            dropped: 0,
            resync: Arc::new(Semaphore::new(1)),
        }
    }
}

impl Ingress {
    fn admit(&mut self, suffix: &str, size: usize, capacity: usize) -> Option<OwnedSemaphorePermit> {
        let budget = match suffix {
            "manifest" | "status" => &mut self.lifecycle,
            "entry/update" => &mut self.control,
            s if s.starts_with("reply/") => &mut self.control,
            _ if capacity <= 128 => return None,
            _ => &mut self.data,
        };
        budget.admit(Instant::now(), size)
    }

    fn notify(&mut self, plugin: &str, retain: bool, payload: &[u8], tx: &mpsc::Sender<Inbound>) {
        if retain || payload.len() > notifications::MAX_PAYLOAD {
            return;
        }
        if !self.notify.take(Instant::now()) {
            if !self.notify_limited {
                self.notify_limited = tx.try_send(Inbound::Limited(plugin.to_owned())).is_ok();
            }
            return;
        }
        self.notify_limited = false;
        let _ = tx.try_send(Inbound::Message(plugin.to_owned(), payload.to_vec()));
    }

    fn invalidate(&self, plugin: &str, inputs: &mpsc::Sender<Input>) {
        let Ok(permit) = self.resync.clone().try_acquire_owned() else {
            return;
        };
        let input = Input::Overloaded(plugin.to_owned(), permit);
        if let Err(mpsc::error::TrySendError::Full(input)) = inputs.try_send(input) {
            let tx = inputs.clone();
            tokio::spawn(async move {
                let _ = tx.send(input).await;
            });
        }
    }
}

const SUBSCRIPTIONS: [&str; 7] = ["manifest", "status", "devices", "state", "event", "entry/update", "log"];

fn filters() -> Vec<Filter> {
    let mut filters: Vec<Filter> = SUBSCRIPTIONS
        .iter()
        .map(|s| Filter::new(format!("hub/plugins/+/{s}"), QoS::AtLeastOnce))
        .collect();
    let mut replies = Filter::new("hub/plugins/+/reply/+", QoS::AtLeastOnce);
    replies.nolocal = true;
    filters.push(replies);
    filters.push(Filter::new("hub/plugins/+/metrics", QoS::AtMostOnce));
    let mut notify = Filter::new("hub/plugins/+/notify", QoS::AtLeastOnce);
    notify.preserve_retain = true;
    notify.retain_forward_rule = RetainForwardRule::Never;
    filters.push(notify);
    filters.push(Filter::new(found::TOPIC, QoS::AtLeastOnce));
    filters
}

pub fn spawn(
    config: Config,
    inputs: mpsc::Sender<Input>,
    found: mpsc::Sender<Vec<u8>>,
    notify: mpsc::Sender<Inbound>,
    mut out: mpsc::Receiver<Outgoing>,
    mut rx: mpsc::Receiver<Arc<Envelope>>,
    metrics: Arc<Metrics>,
) {
    let mut options = MqttOptions::new(
        format!("casona-core-{}", uuid::Uuid::now_v7().simple()),
        config.host,
        config.port,
    );
    options
        .set_credentials(config.user, config.password)
        .set_keep_alive(Duration::from_secs(30))
        .set_clean_start(true)
        .set_max_packet_size(Some(MAX_PACKET))
        .set_outgoing_inflight_upper_limit(256);
    let (client, mut eventloop) = AsyncClient::new(options, 1024);
    let connected = Arc::new(AtomicBool::new(false));

    let sub_client = client.clone();
    let up = connected.clone();
    tokio::spawn(async move {
        let mut limits = HashMap::<String, Ingress>::new();
        loop {
            match eventloop.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    tracing::info!("connected to the broker");
                    up.store(true, Ordering::Relaxed);
                    let _ = inputs.send(Input::Connected).await;
                    let c = sub_client.clone();
                    tokio::spawn(async move {
                        if let Err(e) = c.subscribe_many(filters()).await {
                            tracing::error!(error = %e, "subscribe failed");
                        }
                    });
                }
                Ok(Event::Incoming(Packet::Publish(p))) if p.topic == found::TOPIC.as_bytes() => {
                    if p.payload.len() <= found::MAX_PAYLOAD {
                        let _ = found.try_send(p.payload.to_vec());
                    }
                }
                Ok(Event::Incoming(Packet::Publish(p))) => {
                    let Ok(topic) = std::str::from_utf8(&p.topic) else {
                        continue;
                    };
                    let Some((plugin, suffix)) = topic.strip_prefix("hub/plugins/").and_then(|s| s.split_once('/'))
                    else {
                        continue;
                    };
                    if !valid_plugin_id(plugin) {
                        continue;
                    }
                    let limit = limits.entry(plugin.to_owned()).or_default();
                    if suffix == "notify" {
                        limit.notify(plugin, p.retain, &p.payload, &notify);
                        continue;
                    }
                    if suffix == "metrics" {
                        if !p.retain && p.payload.len() <= 1024 && limit.reports.take(Instant::now()) {
                            metrics.report(plugin, &p.payload);
                        }
                        continue;
                    }
                    if let Some(permit) = limit.admit(suffix, p.payload.len() + topic.len(), inputs.capacity())
                        && inputs
                            .try_send(Input::Inbound {
                                topic: topic.to_owned(),
                                payload: p.payload.to_vec(),
                                permit,
                            })
                            .is_ok()
                    {
                        continue;
                    }
                    limit.dropped += 1;
                    metrics.dropped(plugin);
                    if limit.dropped.is_power_of_two() {
                        tracing::warn!(plugin, dropped = limit.dropped, "plugin input limited");
                    }
                    if matches!(suffix, "state" | "devices" | "status") {
                        limit.invalidate(plugin, &inputs);
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    if up.swap(false, Ordering::Relaxed) {
                        let _ = inputs.send(Input::Disconnected).await;
                    }
                    tracing::warn!(error = %e, "broker connection failed, retrying");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    });

    let pub_client = client.clone();
    tokio::spawn(async move {
        while let Some(o) = out.recv().await {
            let properties = PublishProperties {
                correlation_data: o.correlation.map(Into::into),
                response_topic: o.response_topic,
                message_expiry_interval: o.expiry,
                ..Default::default()
            };
            if let Err(e) = pub_client
                .publish_with_properties(o.topic, QoS::AtLeastOnce, o.retain, o.payload, properties)
                .await
            {
                tracing::error!(error = %e, "publish failed");
            }
        }
    });

    tokio::spawn(async move {
        let mut dropped: u64 = 0;
        while let Some(envelope) = rx.recv().await {
            let sent = connected.load(Ordering::Relaxed)
                && serde_json::to_vec(&envelope.event).is_ok_and(|payload| {
                    client
                        .try_publish(
                            format!("hub/events/{}", envelope.event.kind),
                            QoS::AtLeastOnce,
                            false,
                            payload,
                        )
                        .is_ok()
                });
            if !sent {
                dropped += 1;
                if dropped.is_power_of_two() {
                    tracing::warn!(dropped, "broker unavailable, dropping hub/events messages");
                }
            } else if dropped > 0 {
                tracing::warn!(
                    dropped,
                    "events not published to hub/events while the broker was unavailable"
                );
                dropped = 0;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_publisher_cannot_fill_control_or_peer_slots() {
        let mut busy = Ingress::default();
        let held: Vec<_> = (0..256).map(|_| busy.admit("state", 64, 1024).unwrap()).collect();
        assert!(busy.admit("event", 64, 768).is_none());
        assert!(busy.admit("reply/one", 64, 768).is_some());
        assert!(Ingress::default().admit("state", 64, 768).is_some());
        drop(held);
        assert!(busy.admit("event", 64, 128).is_none());
        assert!(busy.admit("state", 64, 768).is_some());
    }

    #[tokio::test]
    async fn full_queue_defers_one_resync_without_blocking_mqtt() {
        let (tx, mut rx) = mpsc::channel(1);
        assert!(tx.try_send(Input::Connected).is_ok());
        let limit = Ingress::default();
        limit.invalidate("demo", &tx);
        limit.invalidate("demo", &tx);
        assert!(matches!(rx.recv().await, Some(Input::Connected)));
        assert!(matches!(rx.recv().await, Some(Input::Overloaded(id, _)) if id == "demo"));
        assert!(rx.try_recv().is_err());
    }
}
