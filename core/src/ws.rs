use axum::extract::State;
use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;

use crate::app::AppState;
use crate::auth::{self, AuthUser, Credential, Role};
use crate::error::{ApiError, ApiResult};
use crate::found::Count;
use crate::model::{Device, Entity, Event};
use crate::notifications::Counts;
use crate::state::{Envelope, Snapshot};

const REVALIDATE: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Debug, Default, Deserialize)]
pub struct Filter {
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub devices: Vec<String>,
    #[serde(default)]
    pub events: Vec<String>,
}

impl Filter {
    fn all(&self) -> bool {
        self.entities.is_empty() && self.devices.is_empty() && self.events.is_empty()
    }

    fn device(&self, id: &str) -> bool {
        self.all() || self.devices.iter().any(|d| d == id)
    }

    fn entity(&self, id: &str) -> bool {
        self.all()
            || self.entities.iter().any(|e| e == id)
            || id
                .split_once('.')
                .is_some_and(|(d, _)| self.devices.iter().any(|x| x == d))
    }

    fn matches(&self, envelope: &Envelope) -> bool {
        self.all()
            || self.events.contains(&envelope.event.kind)
            || envelope.entity().is_some_and(|e| self.entity(e))
            || (envelope.entity().is_none() && envelope.device().is_some_and(|d| self.device(d)))
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMessage {
    Subscribe(Filter),
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMessage<'a> {
    Snapshot {
        revision: u64,
        devices: Vec<&'a Device>,
        entities: Vec<&'a Entity>,
    },
    Event {
        revision: u64,
        event: &'a Event,
    },
    Gap,
    Found {
        count: usize,
        revision: u64,
    },
    Logs {
        revision: u64,
    },
    Notifications {
        count: usize,
        revision: u64,
    },
    Layout {
        revision: u64,
    },
    Error {
        message: &'a str,
    },
}

pub async fn upgrade(
    user: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    if user.via_cookie() && !auth::same_origin(&headers, &uri) {
        return Err(ApiError::Forbidden);
    }
    let epoch = state.epoch.subscribe();
    Ok(ws
        .max_message_size(64 * 1024)
        .on_upgrade(move |socket| crate::app::until_restore(epoch, session(socket, state, user))))
}

async fn send(socket: &mut WebSocket, message: &ServerMessage<'_>) -> bool {
    match serde_json::to_string(message) {
        Ok(text) => socket.send(Message::Text(Utf8Bytes::from(text))).await.is_ok(),
        Err(_) => false,
    }
}

async fn send_snapshot(socket: &mut WebSocket, snapshot: &Snapshot, filter: &Filter) -> bool {
    let message = ServerMessage::Snapshot {
        revision: snapshot.revision,
        devices: snapshot.devices.values().filter(|d| filter.device(&d.id)).collect(),
        entities: snapshot.entities.values().filter(|e| filter.entity(&e.id)).collect(),
    };
    send(socket, &message).await
}

async fn changed(found: &mut Option<tokio::sync::watch::Receiver<Count>>) -> Count {
    if let Some(rx) = found
        && rx.changed().await.is_ok()
    {
        return *rx.borrow_and_update();
    }
    std::future::pending().await
}

async fn revised(logs: &mut Option<tokio::sync::watch::Receiver<u64>>) -> u64 {
    if let Some(rx) = logs
        && rx.changed().await.is_ok()
    {
        return *rx.borrow_and_update();
    }
    std::future::pending().await
}

fn notice_count(counts: &Counts, admin: bool) -> Count {
    if admin { counts.admin } else { counts.all }
}

async fn noticed(rx: &mut tokio::sync::watch::Receiver<Counts>, admin: bool, last: Count) -> Count {
    loop {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
        let next = notice_count(&rx.borrow_and_update(), admin);
        if next != last {
            return next;
        }
    }
}

async fn session(mut socket: WebSocket, state: AppState, user: AuthUser) {
    let credential: Credential = user.credential;
    let admin = user.user.role == Role::Admin;
    let mut notices = state.notifications.counts();
    let mut notice = notice_count(&notices.borrow_and_update(), admin);
    let mut logs = (user.user.role == Role::Admin).then(|| state.logs.revision());
    let mut layout = Some(state.layout.revision());
    let mut found = match (&state.found, user.user.role) {
        (Some(f), Role::Admin) => Some(f.count()),
        _ => None,
    };
    let hub = state.hub;
    let mut revalidate = tokio::time::interval(REVALIDATE);
    revalidate.tick().await;
    let mut filter = Filter::default();
    let (mut rx, snapshot) = hub.subscribe();
    let mut floor = snapshot.revision;
    if !send_snapshot(&mut socket, &snapshot, &filter).await {
        return;
    }
    if !send(
        &mut socket,
        &ServerMessage::Notifications {
            count: notice.count,
            revision: notice.revision,
        },
    )
    .await
    {
        return;
    }
    if let Some(rx) = found.as_mut() {
        let Count { count, revision } = *rx.borrow_and_update();
        if !send(&mut socket, &ServerMessage::Found { count, revision }).await {
            return;
        }
    }
    loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<ClientMessage>(&text) {
                    Ok(ClientMessage::Subscribe(f)) => {
                        filter = f;
                        let snapshot = hub.read(Clone::clone);
                        floor = snapshot.revision;
                        if !send_snapshot(&mut socket, &snapshot, &filter).await {
                            return;
                        }
                    }
                    Err(_) => {
                        if !send(&mut socket, &ServerMessage::Error { message: "invalid message" }).await {
                            return;
                        }
                    }
                },
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            Count { count, revision } = changed(&mut found) => {
                if !send(&mut socket, &ServerMessage::Found { count, revision }).await {
                    return;
                }
            },
            next = noticed(&mut notices, admin, notice) => {
                notice = next;
                if !send(&mut socket, &ServerMessage::Notifications { count: notice.count, revision: notice.revision }).await {
                    return;
                }
            },
            revision = revised(&mut logs) => {
                if !send(&mut socket, &ServerMessage::Logs { revision }).await {
                    return;
                }
            },
            revision = revised(&mut layout) => {
                if !send(&mut socket, &ServerMessage::Layout { revision }).await {
                    return;
                }
            },
            _ = revalidate.tick() => {
                if !auth::still_valid(&state.pool, &credential).await {
                    let _ = socket.send(Message::Close(None)).await;
                    return;
                }
            },
            outgoing = rx.recv() => match outgoing {
                Ok(envelope) => {
                    if envelope.is_state() && envelope.revision <= floor {
                        continue;
                    }
                    if filter.matches(&envelope) {
                        let message = ServerMessage::Event { revision: envelope.revision, event: &envelope.event };
                        if !send(&mut socket, &message).await {
                            return;
                        }
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    let snapshot = hub.read(Clone::clone);
                    floor = snapshot.revision;
                    if !send(&mut socket, &ServerMessage::Gap).await
                        || !send_snapshot(&mut socket, &snapshot, &filter).await
                    {
                        return;
                    }
                }
                Err(RecvError::Closed) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::new_event;
    use serde_json::json;

    fn envelope(kind: &str, data: serde_json::Value) -> Envelope {
        Envelope {
            revision: 1,
            event: new_event(kind, "core".into(), data, None, 0),
        }
    }

    #[test]
    fn filter_matches_entity_device_and_type() {
        let state = envelope("state.changed", json!({"entity": "dev1.temp"}));
        let device = envelope("device.changed", json!({"device": "dev1"}));
        let user = envelope("user.ring", json!({}));

        assert!(Filter::default().matches(&state));
        let by_device = Filter {
            devices: vec!["dev1".into()],
            ..Default::default()
        };
        assert!(by_device.matches(&state) && by_device.matches(&device) && !by_device.matches(&user));
        let by_entity = Filter {
            entities: vec!["dev1.temp".into()],
            ..Default::default()
        };
        assert!(by_entity.matches(&state) && !by_entity.matches(&device));
        let by_type = Filter {
            events: vec!["user.ring".into()],
            ..Default::default()
        };
        assert!(by_type.matches(&user) && !by_type.matches(&state));
    }
}
