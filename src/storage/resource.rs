use crate::blob::BlobStore;
use crate::notify::{EventType, NotificationBroker, create_event};
use crate::sparql::{SparqlClient, namespaces::prefixes};
use axum::{
    body::Body,
    extract::{Request, State},
    http::{Response, StatusCode, header},
};
use chrono::Utc;
use serde_json::Value;
use thiserror::Error;

use super::etag;
use super::headers;
use std::sync::Arc;

#[derive(Error, Debug)]
pub enum ResourceError {
    #[error("SPARQL error: {0}")]
    Sparql(#[from] crate::sparql::SparqlError),

    #[error("Blob error: {0}")]
    Blob(#[from] crate::blob::BlobError),

    #[error("Resource not found")]
    NotFound,

    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("Conflict: {0}")]
    Conflict(String),

    #[error("Precondition required")]
    PreconditionRequired,

    #[error("Precondition failed")]
    PreconditionFailed,

    #[error("Unsupported media type: {0}")]
    UnsupportedMediaType(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

impl axum::response::IntoResponse for ResourceError {
    fn into_response(self) -> Response<Body> {
        let (status, message) = match self {
            ResourceError::NotFound => (StatusCode::NOT_FOUND, self.to_string()),
            ResourceError::BadRequest(_) => (StatusCode::BAD_REQUEST, self.to_string()),
            ResourceError::Conflict(_) => (StatusCode::CONFLICT, self.to_string()),
            ResourceError::PreconditionRequired => {
                (StatusCode::PRECONDITION_REQUIRED, self.to_string())
            }
            ResourceError::PreconditionFailed => {
                (StatusCode::PRECONDITION_FAILED, self.to_string())
            }
            ResourceError::UnsupportedMediaType(_) => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, self.to_string())
            }
            ResourceError::Sparql(_) | ResourceError::Blob(_) | ResourceError::Internal(_) => {
                (StatusCode::INTERNAL_SERVER_ERROR, self.to_string())
            }
        };

        Response::builder()
            .status(status)
            .body(Body::from(message))
            .expect("Failed to build error response")
    }
}

pub struct ResourceState {
    pub sparql: Arc<dyn SparqlClient>,
    pub blob_store: Arc<dyn BlobStore>,
    pub tudor_base_url: String,
    pub notification_broker: Arc<NotificationBroker>,
}

pub async fn put_resource(
    State(state): State<Arc<ResourceState>>,
    owner: String,
    path: String,
    request: Request<Body>,
) -> Result<Response<Body>, ResourceError> {
    let resource_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let parent_path = extract_parent_path(&path);
    let parent_uri = format!("{}/{}{}", state.tudor_base_url, owner, parent_path);

    let parent_exists = container_exists(&state.sparql, &user_graph, &parent_uri).await?;
    if !parent_exists {
        return Err(ResourceError::Conflict(format!(
            "Parent container does not exist: {}",
            parent_path
        )));
    }

    let resource_exists = resource_exists_check(&state.sparql, &user_graph, &resource_uri).await?;

    if resource_exists {
        let if_match = request
            .headers()
            .get(header::IF_MATCH)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());

        if if_match.is_none() {
            return Err(ResourceError::PreconditionRequired);
        }

        if let Some(if_match_value) = &if_match {
            let current_key =
                get_resource_storage_key(&state.sparql, &user_graph, &resource_uri).await?;
            if let Some(key) = &current_key {
                let current_data = state.blob_store.get(key).await?;
                let current_etag = etag::generate_etag(&current_data);
                let normalized_if_match = if_match_value.trim_matches('"');
                if normalized_if_match != current_etag {
                    return Err(ResourceError::PreconditionFailed);
                }
            }
        }
    }

    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();

    let body_bytes = axum::body::to_bytes(request.into_body(), usize::MAX)
        .await
        .map_err(|e| ResourceError::Internal(format!("Failed to read body: {}", e)))?;

    let etag = etag::generate_etag(&body_bytes);

    let storage_key = format!(
        "{}/{}.{}",
        owner,
        uuid::Uuid::new_v4(),
        extract_extension(&path)
    );

    state
        .blob_store
        .put(&storage_key, &body_bytes, &content_type)
        .await?;

    let now = Utc::now().to_rfc3339();
    let size = body_bytes.len();

    if resource_exists {
        let old_storage_key =
            get_resource_storage_key(&state.sparql, &user_graph, &resource_uri).await?;

        if let Some(old_key) = old_storage_key {
            let _ = state.blob_store.delete(&old_key).await;
        }

        let update = format!(
            r#"{}
DELETE {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#mediaType> ?oldMediaType ;
                <https://www.w3.org/ns/lws#size> ?oldSize ;
                <https://www.w3.org/ns/lws#storageKey> ?oldStorageKey .
    }}
}}
INSERT {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#mediaType> "{}" ;
                <https://www.w3.org/ns/lws#size> "{}"^^<http://www.w3.org/2001/XMLSchema#integer> ;
                <https://www.w3.org/ns/lws#storageKey> "{}" ;
                <http://purl.org/dc/terms/modified> "{}"^^<http://www.w3.org/2001/XMLSchema#dateTime> .
    }}
}}
WHERE {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#mediaType> ?oldMediaType ;
                <https://www.w3.org/ns/lws#size> ?oldSize ;
                <https://www.w3.org/ns/lws#storageKey> ?oldStorageKey .
    }}
}}
"#,
            prefixes(),
            user_graph,
            resource_uri,
            user_graph,
            resource_uri,
            content_type,
            size,
            storage_key,
            now,
            user_graph,
            resource_uri
        );

        state.sparql.update(&update).await?;

        let event = create_event(EventType::Updated, resource_uri.clone(), parent_uri.clone());
        state.notification_broker.publish(event);

        Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::ETAG, format!("\"{}\"", etag))
            .body(Body::empty())
            .map_err(|e| ResourceError::Internal(format!("Failed to build response: {}", e)))
    } else {
        let insert = format!(
            r#"{}
INSERT DATA {{
    GRAPH <{}> {{
        <{}> a <https://www.w3.org/ns/lws#DataResource> ;
                <https://www.w3.org/ns/lws#mediaType> "{}" ;
                <https://www.w3.org/ns/lws#size> "{}"^^<http://www.w3.org/2001/XMLSchema#integer> ;
                <https://www.w3.org/ns/lws#storageKey> "{}" ;
                <http://purl.org/dc/terms/created> "{}"^^<http://www.w3.org/2001/XMLSchema#dateTime> ;
                <http://purl.org/dc/terms/modified> "{}"^^<http://www.w3.org/2001/XMLSchema#dateTime> .
        <{}> <https://www.w3.org/ns/lws#contains> <{}> .
    }}
}}
"#,
            prefixes(),
            user_graph,
            resource_uri,
            content_type,
            size,
            storage_key,
            now,
            now,
            parent_uri,
            resource_uri
        );

        state.sparql.update(&insert).await?;

        let event = create_event(EventType::Created, resource_uri.clone(), parent_uri.clone());
        state.notification_broker.publish(event);

        Response::builder()
            .status(StatusCode::CREATED)
            .header(header::ETAG, format!("\"{}\"", etag))
            .header(header::LOCATION, format!("/{}{}", owner, path))
            .body(Body::empty())
            .map_err(|e| ResourceError::Internal(format!("Failed to build response: {}", e)))
    }
}

pub async fn get_resource(
    State(state): State<Arc<ResourceState>>,
    owner: String,
    path: String,
    request: Request<Body>,
) -> Result<Response<Body>, ResourceError> {
    let resource_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let query = format!(
        r#"{}
SELECT ?mediaType ?storageKey WHERE {{
    GRAPH <{}> {{
        <{}> a <https://www.w3.org/ns/lws#DataResource> ;
                <https://www.w3.org/ns/lws#mediaType> ?mediaType ;
                <https://www.w3.org/ns/lws#storageKey> ?storageKey .
    }}
}}
"#,
        prefixes(),
        user_graph,
        resource_uri
    );

    let result = state.sparql.query(&query).await?;

    let bindings = result
        .results
        .ok_or_else(|| ResourceError::Internal("No results returned".to_string()))?
        .bindings;

    if bindings.is_empty() {
        return Err(ResourceError::NotFound);
    }

    let binding = &bindings[0];

    let media_type = binding
        .get("mediaType")
        .ok_or_else(|| ResourceError::Internal("Missing mediaType".to_string()))?
        .value()
        .to_string();

    let storage_key = binding
        .get("storageKey")
        .ok_or_else(|| ResourceError::Internal("Missing storageKey".to_string()))?
        .value()
        .to_string();

    let data = state.blob_store.get(&storage_key).await?;

    let resource_etag = etag::generate_etag(&data);

    let if_none_match = request
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok());

    if etag::check_if_none_match(if_none_match, &resource_etag) {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, format!("\"{}\"", resource_etag))
            .body(Body::empty())
            .map_err(|e| ResourceError::Internal(format!("Failed to build response: {}", e)));
    }

    let link_headers = headers::build_link_headers(&resource_uri, &state.tudor_base_url, false);

    let mut response_builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, media_type)
        .header(header::ETAG, format!("\"{}\"", resource_etag));

    for (key, value) in link_headers {
        response_builder = response_builder.header(key, value);
    }

    response_builder
        .body(Body::from(data))
        .map_err(|e| ResourceError::Internal(format!("Failed to build response: {}", e)))
}

pub async fn patch_resource(
    State(state): State<Arc<ResourceState>>,
    owner: String,
    path: String,
    request: Request<Body>,
) -> Result<Response<Body>, ResourceError> {
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if content_type != "application/merge-patch+json" {
        return Err(ResourceError::UnsupportedMediaType(
            "Only application/merge-patch+json is supported".to_string(),
        ));
    }

    let resource_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let query = format!(
        r#"{}
SELECT ?mediaType ?storageKey WHERE {{
    GRAPH <{}> {{
        <{}> a <https://www.w3.org/ns/lws#DataResource> ;
                <https://www.w3.org/ns/lws#mediaType> ?mediaType ;
                <https://www.w3.org/ns/lws#storageKey> ?storageKey .
    }}
}}
"#,
        prefixes(),
        user_graph,
        resource_uri
    );

    let result = state.sparql.query(&query).await?;

    let bindings = result
        .results
        .ok_or_else(|| ResourceError::Internal("No results returned".to_string()))?
        .bindings;

    if bindings.is_empty() {
        return Err(ResourceError::NotFound);
    }

    let binding = &bindings[0];

    let media_type = binding
        .get("mediaType")
        .ok_or_else(|| ResourceError::Internal("Missing mediaType".to_string()))?
        .value()
        .to_string();

    let storage_key = binding
        .get("storageKey")
        .ok_or_else(|| ResourceError::Internal("Missing storageKey".to_string()))?
        .value()
        .to_string();

    let current_data = state.blob_store.get(&storage_key).await?;

    let current_json: Value = serde_json::from_slice(&current_data)
        .map_err(|e| ResourceError::BadRequest(format!("Current content is not JSON: {}", e)))?;

    let patch_bytes = axum::body::to_bytes(request.into_body(), usize::MAX)
        .await
        .map_err(|e| ResourceError::Internal(format!("Failed to read body: {}", e)))?;

    let patch: Value = serde_json::from_slice(&patch_bytes)
        .map_err(|e| ResourceError::BadRequest(format!("Invalid JSON patch: {}", e)))?;

    let merged = merge_json(current_json, patch);

    let merged_bytes = serde_json::to_vec(&merged)
        .map_err(|e| ResourceError::Internal(format!("Failed to serialize merged JSON: {}", e)))?;

    let new_storage_key = format!(
        "{}/{}.{}",
        owner,
        uuid::Uuid::new_v4(),
        extract_extension(&path)
    );

    state
        .blob_store
        .put(&new_storage_key, &merged_bytes, &media_type)
        .await?;

    let _ = state.blob_store.delete(&storage_key).await;

    let now = Utc::now().to_rfc3339();
    let size = merged_bytes.len();

    let update = format!(
        r#"{}
DELETE {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#size> ?oldSize ;
                <https://www.w3.org/ns/lws#storageKey> ?oldStorageKey .
    }}
}}
INSERT {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#size> "{}"^^<http://www.w3.org/2001/XMLSchema#integer> ;
                <https://www.w3.org/ns/lws#storageKey> "{}" ;
                <http://purl.org/dc/terms/modified> "{}"^^<http://www.w3.org/2001/XMLSchema#dateTime> .
    }}
}}
WHERE {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#size> ?oldSize ;
                <https://www.w3.org/ns/lws#storageKey> ?oldStorageKey .
    }}
}}
"#,
        prefixes(),
        user_graph,
        resource_uri,
        user_graph,
        resource_uri,
        size,
        new_storage_key,
        now,
        user_graph,
        resource_uri
    );

    state.sparql.update(&update).await?;

    let parent_uri = extract_parent_uri(&resource_uri);
    let event = create_event(EventType::Updated, resource_uri.clone(), parent_uri);
    state.notification_broker.publish(event);

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, media_type)
        .body(Body::from(merged_bytes))
        .map_err(|e| ResourceError::Internal(format!("Failed to build response: {}", e)))
}

pub async fn delete_resource(
    State(state): State<Arc<ResourceState>>,
    owner: String,
    path: String,
) -> Result<Response<Body>, ResourceError> {
    let resource_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let storage_key = get_resource_storage_key(&state.sparql, &user_graph, &resource_uri).await?;

    if storage_key.is_none() {
        return Err(ResourceError::NotFound);
    }

    if let Some(key) = storage_key {
        state.blob_store.delete(&key).await?;
    }

    let update = format!(
        r#"{}
DELETE WHERE {{
    GRAPH <{}> {{
        <{}> ?p ?o .
    }}
}} ;
DELETE WHERE {{
    GRAPH <{}> {{
        ?parent <https://www.w3.org/ns/lws#contains> <{}> .
    }}
}}
"#,
        prefixes(),
        user_graph,
        resource_uri,
        user_graph,
        resource_uri
    );

    state.sparql.update(&update).await?;

    let parent_uri = extract_parent_uri(&resource_uri);
    let event = create_event(EventType::Deleted, resource_uri.clone(), parent_uri);
    state.notification_broker.publish(event);

    Response::builder()
        .status(StatusCode::NO_CONTENT)
        .body(Body::empty())
        .map_err(|e| ResourceError::Internal(format!("Failed to build response: {}", e)))
}

fn extract_parent_path(path: &str) -> String {
    if let Some(last_slash) = path.rfind('/') {
        if last_slash == 0 {
            "/".to_string()
        } else {
            format!("{}/", &path[..last_slash])
        }
    } else {
        "/".to_string()
    }
}

fn extract_parent_uri(uri: &str) -> String {
    if let Some(last_slash) = uri.rfind('/') {
        format!("{}/", &uri[..last_slash + 1])
    } else {
        "/".to_string()
    }
}

fn extract_extension(path: &str) -> String {
    if let Some(dot_pos) = path.rfind('.') {
        path[dot_pos + 1..].to_string()
    } else {
        "bin".to_string()
    }
}

async fn container_exists(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<bool, ResourceError> {
    let query = format!(
        r#"{}
ASK {{
    GRAPH <{}> {{
        <{}> a <https://www.w3.org/ns/lws#Container> .
    }}
}}
"#,
        prefixes(),
        graph,
        uri
    );

    Ok(sparql.ask(&query).await?)
}

async fn resource_exists_check(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<bool, ResourceError> {
    let query = format!(
        r#"{}
ASK {{
    GRAPH <{}> {{
        <{}> a <https://www.w3.org/ns/lws#DataResource> .
    }}
}}
"#,
        prefixes(),
        graph,
        uri
    );

    Ok(sparql.ask(&query).await?)
}

async fn get_resource_storage_key(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<Option<String>, ResourceError> {
    let query = format!(
        r#"{}
SELECT ?storageKey WHERE {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#storageKey> ?storageKey .
    }}
}}
"#,
        prefixes(),
        graph,
        uri
    );

    let result = sparql.query(&query).await?;

    if let Some(bindings) = result.results {
        if let Some(binding) = bindings.bindings.first() {
            if let Some(key) = binding.get("storageKey") {
                return Ok(Some(key.value().to_string()));
            }
        }
    }

    Ok(None)
}

fn merge_json(mut base: Value, patch: Value) -> Value {
    if !patch.is_object() {
        return patch;
    }

    if !base.is_object() {
        base = Value::Object(serde_json::Map::new());
    }

    let base_obj = base.as_object_mut().unwrap();
    let patch_obj = patch.as_object().unwrap();

    for (key, value) in patch_obj {
        if value.is_null() {
            base_obj.remove(key);
        } else if value.is_object() && base_obj.get(key).is_some_and(|v| v.is_object()) {
            let merged = merge_json(base_obj[key].clone(), value.clone());
            base_obj.insert(key.clone(), merged);
        } else {
            base_obj.insert(key.clone(), value.clone());
        }
    }

    base
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_parent_path() {
        assert_eq!(extract_parent_path("/file.txt"), "/");
        assert_eq!(extract_parent_path("/subdir/file.txt"), "/subdir/");
        assert_eq!(extract_parent_path("/a/b/c/file.txt"), "/a/b/c/");
    }

    #[test]
    fn test_extract_extension() {
        assert_eq!(extract_extension("/file.txt"), "txt");
        assert_eq!(extract_extension("/file.json"), "json");
        assert_eq!(extract_extension("/noext"), "bin");
        assert_eq!(extract_extension("/path.to/file"), "to/file");
    }

    #[test]
    fn test_generate_etag() {
        let data = b"hello world";
        let etag = etag::generate_etag(data);
        assert_eq!(etag.len(), 16);
    }

    #[test]
    fn test_merge_json() {
        let base: Value = serde_json::json!({
            "a": 1,
            "b": {
                "c": 2,
                "d": 3
            }
        });

        let patch: Value = serde_json::json!({
            "b": {
                "c": 99
            },
            "e": 4
        });

        let result = merge_json(base, patch);

        assert_eq!(result["a"], 1);
        assert_eq!(result["b"]["c"], 99);
        assert_eq!(result["b"]["d"], 3);
        assert_eq!(result["e"], 4);
    }

    #[test]
    fn test_merge_json_null_removes_key() {
        let base: Value = serde_json::json!({
            "a": 1,
            "b": 2
        });

        let patch: Value = serde_json::json!({
            "a": null
        });

        let result = merge_json(base, patch);

        assert!(!result.as_object().unwrap().contains_key("a"));
        assert_eq!(result["b"], 2);
    }
}
