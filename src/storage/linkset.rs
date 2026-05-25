use crate::sparql::{SparqlClient, SparqlError, namespaces::prefixes};
use axum::{
    body::Body,
    http::{Response, StatusCode},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;

use super::routes::StorageState;

#[derive(Error, Debug)]
pub enum LinksetError {
    #[error("SPARQL error: {0}")]
    Sparql(#[from] SparqlError),

    #[error("Resource not found")]
    NotFound,

    #[error("Internal error: {0}")]
    Internal(String),
}

impl axum::response::IntoResponse for LinksetError {
    fn into_response(self) -> Response<Body> {
        let (status, message) = match self {
            LinksetError::NotFound => (StatusCode::NOT_FOUND, self.to_string()),
            LinksetError::Sparql(_) | LinksetError::Internal(_) => {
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
struct LinksetResponse {
    linkset: Vec<LinksetItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LinksetItem {
    anchor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    up: Option<Vec<LinkRef>>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    type_: Option<Vec<TypeValue>>,
    #[serde(
        rename = "https://www.w3.org/ns/lws#storageDescription",
        skip_serializing_if = "Option::is_none"
    )]
    storage_description: Option<Vec<LinkRef>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LinkRef {
    href: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct TypeValue {
    value: String,
}

pub async fn get_linkset(
    state: Arc<StorageState>,
    owner: String,
    path: String,
) -> Result<Response<Body>, LinksetError> {
    let base_path = path
        .strip_suffix(".linkset")
        .ok_or_else(|| LinksetError::Internal("Path does not end with .linkset".to_string()))?;

    let resource_uri = format!("{}/{}{}", state.tudor_base_url, owner, base_path);
    let user_graph = format!("urn:lws:user:{}", owner);

    let resource_info = get_resource_info(&state.sparql, &user_graph, &resource_uri).await?;

    if resource_info.is_none() {
        return Err(LinksetError::NotFound);
    }

    let (is_container, media_type) = resource_info.unwrap();

    let anchor = format!("/{}{}", owner, base_path);

    let parent_path = extract_parent_path(&anchor);
    let up = if anchor != format!("/{}/", owner) && anchor != format!("/{}", owner) {
        Some(vec![LinkRef { href: parent_path }])
    } else {
        None
    };

    let type_value = if is_container {
        "Container".to_string()
    } else {
        media_type.unwrap_or_else(|| "application/octet-stream".to_string())
    };

    let type_ = Some(vec![TypeValue { value: type_value }]);

    let storage_description = Some(vec![LinkRef {
        href: format!("/{}/.storage", owner),
    }]);

    let linkset_item = LinksetItem {
        anchor,
        up,
        type_,
        storage_description,
    };

    let linkset_response = LinksetResponse {
        linkset: vec![linkset_item],
    };

    let body = serde_json::to_string(&linkset_response)
        .map_err(|e| LinksetError::Internal(format!("JSON serialization failed: {}", e)))?;

    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "application/linkset+json")
        .body(Body::from(body))
        .map_err(|e| LinksetError::Internal(format!("Failed to build response: {}", e)))
}

async fn get_resource_info(
    sparql: &Arc<dyn SparqlClient>,
    graph: &str,
    uri: &str,
) -> Result<Option<(bool, Option<String>)>, LinksetError> {
    let query = format!(
        r#"{}
SELECT ?type ?mediaType WHERE {{
    GRAPH <{}> {{
        <{}> a ?type .
        OPTIONAL {{ <{}> <https://www.w3.org/ns/lws#mediaType> ?mediaType }}
    }}
}}
LIMIT 1
"#,
        prefixes(),
        graph,
        uri,
        uri
    );

    let result = sparql.query(&query).await?;

    if let Some(bindings) = result.results {
        if let Some(binding) = bindings.bindings.first() {
            let type_uri = binding
                .get("type")
                .ok_or_else(|| LinksetError::Internal("Missing type binding".to_string()))?
                .value()
                .to_string();

            let is_container = type_uri == "https://www.w3.org/ns/lws#Container";

            let media_type = binding.get("mediaType").map(|v| v.value().to_string());

            return Ok(Some((is_container, media_type)));
        }
    }

    Ok(None)
}

fn extract_parent_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if let Some(last_slash) = trimmed.rfind('/') {
        if last_slash == 0 {
            "/".to_string()
        } else {
            format!("{}/", &trimmed[..last_slash])
        }
    } else {
        "/".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_parent_path() {
        assert_eq!(extract_parent_path("/alice/file.txt"), "/alice/");
        assert_eq!(
            extract_parent_path("/alice/porter/config.json"),
            "/alice/porter/"
        );
        assert_eq!(extract_parent_path("/alice/"), "/");
        assert_eq!(extract_parent_path("/file.txt"), "/");
    }
}
