use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rumqttc::v5::mqttbytes::QoS;
use rumqttc::v5::mqttbytes::v5::{Filter, Packet, PublishProperties};
use rumqttc::v5::{AsyncClient, Event, MqttOptions};
use tokio::sync::mpsc;

use crate::found;
use crate::plugins::{Input, Outgoing};
use crate::state::{Envelope, Subscriber};

pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
}

pub const MAX_PACKET: u32 = 256 * 1024;

const SUBSCRIPTIONS: [&str; 7] = ["manifest", "status", "devices", "state", "event", "entry/update", "log"];

fn filters() -> Vec<Filter> {
    let mut filters: Vec<Filter> = SUBSCRIPTIONS
        .iter()
        .map(|s| Filter::new(format!("hub/plugins/+/{s}"), QoS::AtLeastOnce))
        .collect();
    let mut replies = Filter::new("hub/plugins/+/reply/+", QoS::AtLeastOnce);
    replies.nolocal = true;
    filters.push(replies);
    filters.push(Filter::new(found::TOPIC, QoS::AtLeastOnce));
    filters
}

pub fn spawn(
    config: Config,
    inputs: mpsc::Sender<Input>,
    found: mpsc::Sender<Vec<u8>>,
    mut out: mpsc::UnboundedReceiver<Outgoing>,
) -> Subscriber {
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
                    let topic = String::from_utf8_lossy(&p.topic).into_owned();
                    let _ = inputs
                        .send(Input::Message {
                            topic,
                            payload: p.payload.to_vec(),
                        })
                        .await;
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
                .publish_with_properties(o.topic, QoS::AtLeastOnce, false, o.payload, properties)
                .await
            {
                tracing::error!(error = %e, "publish failed");
            }
        }
    });

    let (events, mut rx) = mpsc::channel::<Arc<Envelope>>(1024);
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
    events
}
