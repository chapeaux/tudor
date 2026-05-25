use axum::{
    extract::{Path, State},
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
};
use chrono::Utc;
use futures::stream::StreamExt;
use serde::{Deserialize, Serialize};
use std::{convert::Infallible, sync::Arc};
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tracing::debug;

const EVENT_BUFFER_SIZE: usize = 256;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResourceEvent {
    pub event_type: EventType,
    pub resource_uri: String,
    pub container_uri: String,
    pub timestamp: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum EventType {
    Created,
    Updated,
    Deleted,
}

impl EventType {
    fn as_str(&self) -> &str {
        match self {
            EventType::Created => "Created",
            EventType::Updated => "Updated",
            EventType::Deleted => "Deleted",
        }
    }
}

#[derive(Clone)]
pub struct NotificationBroker {
    sender: broadcast::Sender<ResourceEvent>,
}

impl NotificationBroker {
    pub fn new() -> Self {
        let (sender, _) = broadcast::channel(EVENT_BUFFER_SIZE);
        Self { sender }
    }

    pub fn publish(&self, event: ResourceEvent) {
        debug!(
            "Publishing {} event for {} in {}",
            event.event_type.as_str(),
            event.resource_uri,
            event.container_uri
        );
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ResourceEvent> {
        self.sender.subscribe()
    }
}

impl Default for NotificationBroker {
    fn default() -> Self {
        Self::new()
    }
}

pub struct EventsState {
    pub broker: Arc<NotificationBroker>,
    pub tudor_base_url: String,
}

pub async fn subscribe_events(
    State(state): State<Arc<EventsState>>,
    Path(params): Path<String>,
) -> Response {
    let (owner, path) = parse_path(&params);
    let container_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);

    debug!("SSE subscription for container: {}", container_uri);

    let receiver = state.broker.subscribe();
    let stream = BroadcastStream::new(receiver);

    let filtered_stream = stream.filter_map(move |result| {
        let container_uri = container_uri.clone();
        async move {
            match result {
                Ok(event) => {
                    if event.container_uri.starts_with(&container_uri) {
                        let event_name = event.event_type.as_str();
                        let data = serde_json::json!({
                            "uri": event.resource_uri,
                            "container": event.container_uri,
                            "modified": event.timestamp,
                        });

                        match Event::default().event(event_name).json_data(data) {
                            Ok(evt) => Some(Ok::<_, Infallible>(evt)),
                            Err(_) => None,
                        }
                    } else {
                        None
                    }
                }
                Err(_) => None,
            }
        }
    });

    Sse::new(filtered_stream).into_response()
}

fn parse_path(params: &str) -> (String, String) {
    if let Some(slash_pos) = params.find('/') {
        let owner = params[..slash_pos].to_string();
        let path = params[slash_pos..].to_string();
        (owner, path)
    } else {
        (params.to_string(), "/".to_string())
    }
}

pub fn create_event(
    event_type: EventType,
    resource_uri: String,
    container_uri: String,
) -> ResourceEvent {
    ResourceEvent {
        event_type,
        resource_uri,
        container_uri,
        timestamp: Utc::now().to_rfc3339(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_path() {
        let (owner, path) = parse_path("alice/");
        assert_eq!(owner, "alice");
        assert_eq!(path, "/");

        let (owner, path) = parse_path("alice/subdir/");
        assert_eq!(owner, "alice");
        assert_eq!(path, "/subdir/");

        let (owner, path) = parse_path("alice");
        assert_eq!(owner, "alice");
        assert_eq!(path, "/");
    }

    #[test]
    fn test_event_type_as_str() {
        assert_eq!(EventType::Created.as_str(), "Created");
        assert_eq!(EventType::Updated.as_str(), "Updated");
        assert_eq!(EventType::Deleted.as_str(), "Deleted");
    }

    #[test]
    fn test_create_event() {
        let event = create_event(
            EventType::Created,
            "/alice/file.txt".to_string(),
            "/alice/".to_string(),
        );

        assert_eq!(event.resource_uri, "/alice/file.txt");
        assert_eq!(event.container_uri, "/alice/");
        assert!(!event.timestamp.is_empty());
    }

    #[tokio::test]
    async fn test_broker_publish_subscribe() {
        let broker = NotificationBroker::new();
        let mut receiver = broker.subscribe();

        let event = create_event(
            EventType::Created,
            "/alice/file.txt".to_string(),
            "/alice/".to_string(),
        );

        broker.publish(event.clone());

        let received = receiver.recv().await.unwrap();
        assert_eq!(received.resource_uri, event.resource_uri);
        assert_eq!(received.container_uri, event.container_uri);
    }

    #[tokio::test]
    async fn test_broker_multiple_subscribers() {
        let broker = NotificationBroker::new();
        let mut receiver1 = broker.subscribe();
        let mut receiver2 = broker.subscribe();

        let event = create_event(
            EventType::Updated,
            "/alice/file.txt".to_string(),
            "/alice/".to_string(),
        );

        broker.publish(event.clone());

        let received1 = receiver1.recv().await.unwrap();
        let received2 = receiver2.recv().await.unwrap();

        assert_eq!(received1.resource_uri, event.resource_uri);
        assert_eq!(received2.resource_uri, event.resource_uri);
    }
}
