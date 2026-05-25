use crate::sparql::{SparqlClient, prefixes};
use axum::{
    extract::{Path, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use serde::Serialize;
use std::sync::Arc;

#[derive(Debug, Serialize)]
#[allow(dead_code)]
struct CidDocument {
    #[serde(rename = "@context")]
    context: Vec<String>,
    id: String,
    service: Vec<CidService>,
}

#[derive(Debug, Serialize)]
#[allow(dead_code)]
struct CidService {
    #[serde(rename = "type")]
    service_type: String,
    #[serde(rename = "serviceEndpoint")]
    service_endpoint: String,
}

pub struct CidState {
    pub tudor_base_url: String,
    pub oidc_issuer: String,
    pub sparql: Arc<dyn SparqlClient>,
}

pub async fn get_cid(
    State(state): State<Arc<CidState>>,
    Path(uuid): Path<String>,
) -> impl IntoResponse {
    let cid_uri = format!("{}/id/{}", state.tudor_base_url, uuid);

    let query = format!(
        "{}\nASK {{\n  GRAPH <urn:lws:system> {{\n    <{}> a cid:ControlledIdentifierDocument\n  }}\n}}",
        prefixes(),
        cid_uri
    );

    let exists = match state.sparql.ask(&query).await {
        Ok(exists) => exists,
        Err(e) => {
            tracing::error!("Failed to query CID existence: {}", e);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to query CID document",
            )
                .into_response();
        }
    };

    if !exists {
        return (StatusCode::NOT_FOUND, "CID document not found").into_response();
    }

    let cid_doc = CidDocument {
        context: vec!["https://www.w3.org/ns/cid/v1".to_string()],
        id: cid_uri,
        service: vec![CidService {
            service_type: "https://www.w3.org/ns/lws#OpenIdProvider".to_string(),
            service_endpoint: state.oidc_issuer.clone(),
        }],
    };

    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/ld+json")],
        axum::Json(cid_doc),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cid_document_serialization() {
        let doc = CidDocument {
            context: vec!["https://www.w3.org/ns/cid/v1".to_string()],
            id: "https://tudor.example.com/id/2e861637-72ae-4686-8320-bae8325cbc9f".to_string(),
            service: vec![CidService {
                service_type: "https://www.w3.org/ns/lws#OpenIdProvider".to_string(),
                service_endpoint: "https://keycloak.example.com/realms/employees".to_string(),
            }],
        };

        let json = serde_json::to_string_pretty(&doc).unwrap();
        assert!(json.contains("@context"));
        assert!(json.contains("https://www.w3.org/ns/cid/v1"));
        assert!(json.contains("serviceEndpoint"));
    }
}
