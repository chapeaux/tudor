use crate::notify::{EventType, create_event};
use crate::sparql::{SparqlClient, SparqlError, namespaces::prefixes};
use axum::{
    body::Body,
    http::{Request, Response, StatusCode, header},
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;

use super::etag;
use super::headers;
use super::routes::StorageState;

#[derive(Error, Debug)]
pub enum ContainerError {
    #[error("SPARQL error: {0}")]
    Sparql(#[from] SparqlError),

    #[error("Container not found")]
    NotFound,

    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("Conflict: {0}")]
    Conflict(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

impl IntoResponse for ContainerError {
    fn into_response(self) -> Response<Body> {
        let (status, message) = match self {
            ContainerError::NotFound => (StatusCode::NOT_FOUND, self.to_string()),
            ContainerError::BadRequest(_) => (StatusCode::BAD_REQUEST, self.to_string()),
            ContainerError::Conflict(_) => (StatusCode::CONFLICT, self.to_string()),
            ContainerError::Sparql(_) | ContainerError::Internal(_) => {
                (StatusCode::INTERNAL_SERVER_ERROR, self.to_string())
            }
        };

        Response::builder()
            .status(status)
            .body(Body::from(message))
            .expect("Failed to build error response")
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct ContainerRepresentation {
    #[serde(rename = "@context")]
    context: String,
    id: String,
    #[serde(rename = "type")]
    type_: String,
    #[serde(rename = "totalItems")]
    total_items: usize,
    items: Vec<ContainerItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ContainerItem {
    #[serde(rename = "type")]
    type_: String,
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    modified: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "mediaType")]
    media_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
}

pub async fn get_container(
    state: Arc<StorageState>,
    owner: String,
    path: String,
) -> Result<Response<Body>, ContainerError> {
    let container_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let query = format!(
        r#"{}
SELECT ?child ?type ?modified ?mediaType ?size WHERE {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#contains> ?child .
        ?child a ?type ;
               <http://purl.org/dc/terms/modified> ?modified .
        OPTIONAL {{ ?child <https://www.w3.org/ns/lws#mediaType> ?mediaType }}
        OPTIONAL {{ ?child <https://www.w3.org/ns/lws#size> ?size }}
    }}
}}
ORDER BY ?child
"#,
        prefixes(),
        user_graph,
        container_uri
    );

    let result = state.sparql.query(&query).await?;

    let bindings = result
        .results
        .ok_or_else(|| ContainerError::Internal("No results returned".to_string()))?
        .bindings;

    if bindings.is_empty() {
        let exists = container_exists(&state.sparql, &user_graph, &container_uri).await?;
        if !exists {
            return Err(ContainerError::NotFound);
        }
    }

    let mut items = Vec::new();

    for binding in bindings {
        let child_uri = binding
            .get("child")
            .ok_or_else(|| ContainerError::Internal("Missing child binding".to_string()))?
            .value()
            .to_string();

        let type_uri = binding
            .get("type")
            .ok_or_else(|| ContainerError::Internal("Missing type binding".to_string()))?
            .value()
            .to_string();

        let type_ = if type_uri == "https://www.w3.org/ns/lws#Container" {
            "Container".to_string()
        } else if type_uri == "https://www.w3.org/ns/lws#DataResource" {
            "DataResource".to_string()
        } else {
            type_uri
        };

        let modified = binding.get("modified").map(|v| v.value().to_string());

        let media_type = binding.get("mediaType").map(|v| v.value().to_string());

        let size = binding.get("size").and_then(|v| v.value().parse().ok());

        let id = child_uri
            .strip_prefix(&format!("{}/", state.tudor_base_url))
            .unwrap_or(&child_uri)
            .to_string();
        let id = format!("/{}", id);

        items.push(ContainerItem {
            type_,
            id,
            modified,
            media_type,
            size,
        });
    }

    let id = path.clone();
    let id = format!("/{}{}", owner, id);

    let container_repr = ContainerRepresentation {
        context: "https://www.w3.org/ns/lws/v1".to_string(),
        id,
        type_: "Container".to_string(),
        total_items: items.len(),
        items,
    };

    let body = serde_json::to_string(&container_repr)
        .map_err(|e| ContainerError::Internal(format!("JSON serialization failed: {}", e)))?;

    let container_etag = etag::generate_etag(body.as_bytes());

    let link_headers = headers::build_link_headers(&container_uri, &state.tudor_base_url, true);

    let mut response_builder = Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "application/lws+json")
        .header(header::ETAG, format!("\"{}\"", container_etag));

    for (key, value) in link_headers {
        response_builder = response_builder.header(key, value);
    }

    response_builder
        .body(Body::from(body))
        .map_err(|e| ContainerError::Internal(format!("Failed to build response: {}", e)))
}

pub async fn head_container(
    state: Arc<StorageState>,
    owner: String,
    path: String,
) -> Result<Response<Body>, ContainerError> {
    let container_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let exists = container_exists(&state.sparql, &user_graph, &container_uri).await?;
    if !exists {
        return Err(ContainerError::NotFound);
    }

    let link_headers = headers::build_link_headers(&container_uri, &state.tudor_base_url, true);

    let mut response_builder = Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "application/lws+json");

    for (key, value) in link_headers {
        response_builder = response_builder.header(key, value);
    }

    response_builder
        .body(Body::empty())
        .map_err(|e| ContainerError::Internal(format!("Failed to build response: {}", e)))
}

pub async fn post_container(
    state: Arc<StorageState>,
    owner: String,
    path: String,
    request: Request<Body>,
) -> Result<Response<Body>, ContainerError> {
    let headers = request.headers();

    let slug = headers
        .get("Slug")
        .and_then(|v| v.to_str().ok())
        .map(sanitize_slug);

    let name = slug.unwrap_or_else(|| format!("{}", uuid::Uuid::new_v4()));

    let is_container = headers
        .get("Link")
        .and_then(|v| v.to_str().ok())
        .map(|link| {
            link.contains("https://www.w3.org/ns/lws#Container")
                || link.contains("lws:Container")
                || link.contains("ldp:BasicContainer")
                || link.contains("ldp:Container")
        })
        .unwrap_or(false);

    let container_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let new_path = if path == "/" {
        if is_container {
            format!("/{}/", name)
        } else {
            format!("/{}", name)
        }
    } else {
        format!(
            "{}{}",
            path.trim_end_matches('/'),
            if is_container {
                format!("/{}/", name)
            } else {
                format!("/{}", name)
            }
        )
    };

    let new_uri = format!("{}/{}{}", state.tudor_base_url, owner, new_path);

    let exists = child_exists(&state.sparql, &user_graph, &new_uri).await?;
    if exists {
        return Err(ContainerError::Conflict(format!(
            "Resource already exists: {}",
            new_path
        )));
    }

    let now: DateTime<Utc> = Utc::now();
    let timestamp = now.to_rfc3339();

    if is_container {
        let update = format!(
            r#"{}
INSERT DATA {{
    GRAPH <{}> {{
        <{}> a <https://www.w3.org/ns/lws#Container> ;
             <http://purl.org/dc/terms/created> "{}"^^<http://www.w3.org/2001/XMLSchema#dateTime> ;
             <http://purl.org/dc/terms/modified> "{}"^^<http://www.w3.org/2001/XMLSchema#dateTime> .
        <{}> <https://www.w3.org/ns/lws#contains> <{}> .
    }}
}}
"#,
            prefixes(),
            user_graph,
            new_uri,
            timestamp,
            timestamp,
            container_uri,
            new_uri
        );

        state.sparql.update(&update).await?;
    } else {
        let content_type = headers
            .get("Content-Type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();

        let body_bytes = axum::body::to_bytes(request.into_body(), usize::MAX)
            .await
            .map_err(|e| ContainerError::Internal(format!("Failed to read body: {}", e)))?;

        let storage_key = format!(
            "{}/{}.{}",
            owner,
            uuid::Uuid::new_v4(),
            new_path.rsplit('.').next().unwrap_or("bin")
        );
        let size = body_bytes.len();

        state
            .blob_store
            .put(&storage_key, &body_bytes, &content_type)
            .await
            .map_err(|e| ContainerError::Internal(format!("S3 error: {}", e)))?;

        let update = format!(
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
            new_uri,
            content_type,
            size,
            storage_key,
            timestamp,
            timestamp,
            container_uri,
            new_uri
        );

        state.sparql.update(&update).await?;
    }

    let event = create_event(EventType::Created, new_uri.clone(), container_uri.clone());
    state.notification_broker.publish(event);

    let location = format!("/{}{}", owner, new_path);

    Response::builder()
        .status(StatusCode::CREATED)
        .header("Location", location)
        .body(Body::empty())
        .map_err(|e| ContainerError::Internal(format!("Failed to build response: {}", e)))
}

pub async fn delete_container(
    state: Arc<StorageState>,
    owner: String,
    path: String,
    request: Request<Body>,
) -> Result<Response<Body>, ContainerError> {
    let container_uri = format!("{}/{}{}", state.tudor_base_url, owner, path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let exists = container_exists(&state.sparql, &user_graph, &container_uri).await?;
    if !exists {
        return Err(ContainerError::NotFound);
    }

    let is_empty = container_is_empty(&state.sparql, &user_graph, &container_uri).await?;

    let depth_infinity = request
        .headers()
        .get("Depth")
        .and_then(|v| v.to_str().ok())
        .map(|d| d == "infinity")
        .unwrap_or(false);

    if !is_empty && !depth_infinity {
        return Err(ContainerError::Conflict(
            "Container is not empty. Use Depth: infinity header to delete non-empty container"
                .to_string(),
        ));
    }

    if depth_infinity && !is_empty {
        delete_container_recursive(&state.sparql, &user_graph, &container_uri).await?;
    } else {
        delete_container_triples(&state.sparql, &user_graph, &container_uri).await?;
    }

    let parent_uri = extract_parent_uri(&container_uri);
    let event = create_event(EventType::Deleted, container_uri.clone(), parent_uri);
    state.notification_broker.publish(event);

    Response::builder()
        .status(StatusCode::NO_CONTENT)
        .body(Body::empty())
        .map_err(|e| ContainerError::Internal(format!("Failed to build response: {}", e)))
}

async fn container_exists(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<bool, ContainerError> {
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

async fn child_exists(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<bool, ContainerError> {
    let query = format!(
        r#"{}
ASK {{
    GRAPH <{}> {{
        <{}> a ?type .
    }}
}}
"#,
        prefixes(),
        graph,
        uri
    );

    Ok(sparql.ask(&query).await?)
}

async fn container_is_empty(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<bool, ContainerError> {
    let query = format!(
        r#"{}
ASK {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#contains> ?child .
    }}
}}
"#,
        prefixes(),
        graph,
        uri
    );

    let has_children = sparql.ask(&query).await?;
    Ok(!has_children)
}

async fn delete_container_triples(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<(), ContainerError> {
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
        graph,
        uri,
        graph,
        uri
    );

    Ok(sparql.update(&update).await?)
}

fn delete_container_recursive<'a>(
    sparql: &'a Arc<dyn SparqlClient>,
    graph: &'a str,
    uri: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), ContainerError>> + Send + 'a>> {
    Box::pin(async move {
        let query = format!(
            r#"{}
SELECT ?child WHERE {{
    GRAPH <{}> {{
        <{}> <https://www.w3.org/ns/lws#contains> ?child .
    }}
}}
"#,
            prefixes(),
            graph,
            uri
        );

        let result = sparql.query(&query).await?;

        if let Some(bindings) = result.results {
            for binding in bindings.bindings {
                if let Some(child) = binding.get("child") {
                    let child_uri = child.value().to_string();

                    let is_container = is_child_container(sparql, graph, &child_uri).await?;

                    if is_container {
                        delete_container_recursive(sparql, graph, &child_uri).await?;
                    } else {
                        delete_container_triples(sparql, graph, &child_uri).await?;
                    }
                }
            }
        }

        delete_container_triples(sparql, graph, uri).await?;

        Ok(())
    })
}

async fn is_child_container(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<bool, ContainerError> {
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

fn sanitize_slug(slug: &str) -> String {
    slug.chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .collect()
}

fn extract_parent_uri(uri: &str) -> String {
    let trimmed = uri.trim_end_matches('/');
    if let Some(last_slash) = trimmed.rfind('/') {
        format!("{}/", &trimmed[..last_slash + 1])
    } else {
        "/".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_slug() {
        assert_eq!(sanitize_slug("hello-world"), "hello-world");
        assert_eq!(sanitize_slug("my_file.txt"), "my_file.txt");
        assert_eq!(sanitize_slug("test@#$%file"), "testfile");
        assert_eq!(sanitize_slug("../../../etc/passwd"), "......etcpasswd");
    }
}
