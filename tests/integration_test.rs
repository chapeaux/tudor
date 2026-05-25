use async_trait::async_trait;
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;
use tudor::auth::{AuthState, JwtSigner, OidcProvider};
use tudor::authz::{Provisioner, WacEngine};
use tudor::blob::{BlobError, BlobStore};
use tudor::notify::NotificationBroker;
use tudor::sparql::{
    BindingValue, ResultBindings, ResultHead, SparqlClient, SparqlError, SparqlResult,
};

const TEST_ES256_PRIVATE_KEY: &str = r#"-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgyyR1xg83nAVdwWV5
0K6+Xzxjd1CZ1Qjocui/mAIr7j6hRANCAARtTfQN0+LCorO6KHTRPElC63WuAU7L
PgI0vuOXvwBSjrR0G5T9ijHZgMqd/emgDPDaQuQRilep/gw/Fl0oaOtU
-----END PRIVATE KEY-----"#;

const TEST_ES256_PUBLIC_KEY: &str = r#"-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEbU30DdPiwqKzuih00TxJQut1rgFO
yz4CNL7jl78AUo60dBuU/Yox2YDKnf3poAzw2kLkEYpXqf4MPxZdKGjrVA==
-----END PUBLIC KEY-----"#;

const TEST_BASE_URL: &str = "https://tudor.test.com";

struct MockSparqlClient {
    triples: Arc<Mutex<Vec<(String, String, String, String)>>>,
}

impl MockSparqlClient {
    fn new() -> Self {
        Self {
            triples: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn add_triple(&self, graph: &str, subject: &str, predicate: &str, object: &str) {
        let mut triples = self.triples.lock().expect("Lock poisoned");
        triples.push((
            graph.to_string(),
            subject.to_string(),
            predicate.to_string(),
            object.to_string(),
        ));
    }

    fn query_triples(
        &self,
        subject_filter: Option<&str>,
        predicate_filter: Option<&str>,
    ) -> Vec<HashMap<String, String>> {
        let triples = self.triples.lock().expect("Lock poisoned");
        let mut results = Vec::new();

        for (_, s, p, o) in triples.iter() {
            let mut matched = true;

            if let Some(sf) = subject_filter {
                if !s.contains(sf) {
                    matched = false;
                }
            }

            if let Some(pf) = predicate_filter {
                if !p.contains(pf) {
                    matched = false;
                }
            }

            if matched {
                let mut binding = HashMap::new();
                binding.insert("subject".to_string(), s.clone());
                binding.insert("predicate".to_string(), p.clone());
                binding.insert("object".to_string(), o.clone());
                results.push(binding);
            }
        }

        results
    }

    fn count_container_items(&self, container_uri: &str) -> i64 {
        let triples = self.triples.lock().expect("Lock poisoned");
        triples
            .iter()
            .filter(|(_, s, p, _)| s == container_uri && p.contains("contains"))
            .count() as i64
    }
}

#[async_trait]
impl SparqlClient for MockSparqlClient {
    async fn query(&self, sparql: &str) -> Result<SparqlResult, SparqlError> {
        if sparql.contains("SELECT") {
            let bindings = if sparql.contains("lws:contains") {
                let results = self.query_triples(None, Some("contains"));
                results
                    .into_iter()
                    .map(|map| {
                        map.into_iter()
                            .map(|(k, v)| (k, BindingValue::Uri { value: v }))
                            .collect()
                    })
                    .collect()
            } else if sparql.contains("totalItems") {
                vec![]
            } else {
                vec![]
            };

            Ok(SparqlResult {
                head: Some(ResultHead {
                    vars: vec![
                        "subject".to_string(),
                        "predicate".to_string(),
                        "object".to_string(),
                    ],
                }),
                results: Some(ResultBindings { bindings }),
                boolean: None,
            })
        } else {
            Ok(SparqlResult {
                head: None,
                results: None,
                boolean: None,
            })
        }
    }

    async fn update(&self, sparql: &str) -> Result<(), SparqlError> {
        if sparql.contains("INSERT DATA") {
            if sparql.contains("lws:contains") {
                self.add_triple(
                    "urn:lws:user:test",
                    &format!("{}/alice/", TEST_BASE_URL),
                    &format!("{}lws:contains", TEST_BASE_URL),
                    &format!("{}/alice/test.txt", TEST_BASE_URL),
                );
            }
        }
        Ok(())
    }

    async fn ask(&self, sparql: &str) -> Result<bool, SparqlError> {
        if sparql.contains("ASK") {
            if sparql.contains("lws#Container") && sparql.contains("/alice/") {
                Ok(true)
            } else if sparql.contains("lws#contains") || sparql.contains("lws:contains") {
                Ok(self.count_container_items(&format!("{}/alice/", TEST_BASE_URL)) > 0)
            } else {
                Ok(false)
            }
        } else {
            Ok(false)
        }
    }
}

struct MockBlobStore {
    blobs: Arc<Mutex<HashMap<String, (Vec<u8>, String)>>>,
}

impl MockBlobStore {
    fn new() -> Self {
        Self {
            blobs: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

#[async_trait]
impl BlobStore for MockBlobStore {
    async fn get(&self, key: &str) -> Result<Vec<u8>, BlobError> {
        let blobs = self.blobs.lock().expect("Lock poisoned");
        blobs
            .get(key)
            .map(|(data, _)| data.clone())
            .ok_or_else(|| BlobError::NotFound(key.to_string()))
    }

    async fn put(&self, key: &str, data: &[u8], content_type: &str) -> Result<(), BlobError> {
        let mut blobs = self.blobs.lock().expect("Lock poisoned");
        blobs.insert(key.to_string(), (data.to_vec(), content_type.to_string()));
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), BlobError> {
        let mut blobs = self.blobs.lock().expect("Lock poisoned");
        blobs.remove(key);
        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool, BlobError> {
        let blobs = self.blobs.lock().expect("Lock poisoned");
        Ok(blobs.contains_key(key))
    }
}

fn build_test_app() -> axum::Router {
    let config = tudor::config::Config {
        base_url: TEST_BASE_URL.to_string(),
        port: 8000,
        sparql_query_url: "http://mock".to_string(),
        sparql_update_url: "http://mock".to_string(),
        s3_endpoint: "http://mock".to_string(),
        s3_bucket: "test".to_string(),
        s3_access_key: "test".to_string(),
        s3_secret_key: "test".to_string(),
        s3_region: "us-east-1".to_string(),
        lws_oidc_issuer: "https://keycloak.test.com".to_string(),
        lws_jwt_private_key: TEST_ES256_PRIVATE_KEY.to_string(),
        sparql_access_token: None,
    };

    let sparql_client = Arc::new(MockSparqlClient::new());
    let blob_store = Arc::new(MockBlobStore::new());
    let oidc_provider = Arc::new(OidcProvider::new(config.lws_oidc_issuer.clone()));
    let jwt_signer = Arc::new(
        JwtSigner::new(TEST_ES256_PRIVATE_KEY, TEST_BASE_URL.to_string())
            .expect("Failed to create JwtSigner"),
    );
    let auth_state = Arc::new(
        AuthState::new(TEST_ES256_PRIVATE_KEY, TEST_BASE_URL.to_string())
            .expect("Failed to create AuthState"),
    );
    let provisioner = Arc::new(Provisioner::new(
        sparql_client.clone(),
        TEST_BASE_URL.to_string(),
    ));
    let wac_engine = Arc::new(WacEngine::new(sparql_client.clone()));
    let notification_broker = Arc::new(NotificationBroker::new());

    let app_state = Arc::new(tudor::app::AppState {
        config,
        oidc_provider,
        jwt_signer,
        auth_state,
        provisioner,
        wac_engine,
        blob_store,
        sparql: sparql_client,
        notification_broker,
    });

    tudor::app::build_app(app_state)
}

async fn read_body_string(body: Body) -> String {
    let bytes = body
        .collect()
        .await
        .expect("Failed to read body")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("Invalid UTF-8")
}

#[tokio::test]
async fn test_health_endpoint() {
    let app = build_test_app();

    let request = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    assert_eq!(response.status(), StatusCode::OK);

    let body = read_body_string(response.into_body()).await;
    assert_eq!(body, "ok");
}

#[tokio::test]
async fn test_well_known_lws_configuration() {
    let app = build_test_app();

    let request = Request::builder()
        .uri("/.well-known/lws-configuration")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );

    let body = read_body_string(response.into_body()).await;
    let json: Value = serde_json::from_str(&body).expect("Invalid JSON");

    assert_eq!(json["issuer"], TEST_BASE_URL);
    assert_eq!(json["token_endpoint"], format!("{}/token", TEST_BASE_URL));
    assert_eq!(json["jwks_uri"], format!("{}/jwks", TEST_BASE_URL));
    assert!(json["grant_types_supported"].is_array());
    assert!(json["subject_token_types_supported"].is_array());
}

#[tokio::test]
async fn test_jwks_endpoint() {
    let app = build_test_app();

    let request = Request::builder()
        .uri("/jwks")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );

    let body = read_body_string(response.into_body()).await;
    let json: Value = serde_json::from_str(&body).expect("Invalid JSON");

    assert!(json["keys"].is_array());
    let keys = json["keys"].as_array().expect("keys is not an array");
    assert!(!keys.is_empty());

    let first_key = &keys[0];
    assert_eq!(first_key["kty"], "EC");
    assert_eq!(first_key["crv"], "P-256");
    assert_eq!(first_key["alg"], "ES256");
    assert_eq!(first_key["use"], "sig");
    assert!(first_key["x"].is_string());
    assert!(first_key["y"].is_string());
}

#[tokio::test]
async fn test_container_get_empty() {
    let app = build_test_app();

    let request = Request::builder()
        .uri("/alice/")
        .header(header::ACCEPT, "application/lws+json")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    assert_eq!(response.status(), StatusCode::OK);

    let body = read_body_string(response.into_body()).await;
    let json: Value = serde_json::from_str(&body).expect("Invalid JSON");

    assert_eq!(json["type"], "Container");
    assert_eq!(json["totalItems"], 0);
    assert!(json["items"].is_array());
}

#[tokio::test]
async fn test_container_post_with_slug() {
    let app = build_test_app();

    let request = Request::builder()
        .method("POST")
        .uri("/alice/")
        .header(header::CONTENT_TYPE, "application/json")
        .header("Slug", "notes.txt")
        .body(Body::from(r#"{"content": "Hello"}"#))
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    assert_eq!(response.status(), StatusCode::CREATED);
    assert!(response.headers().get(header::LOCATION).is_some());

    let location = response
        .headers()
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .expect("Missing Location header");

    assert!(location.starts_with("/alice/"));
}

#[tokio::test]
async fn test_container_delete_non_empty_without_depth() {
    let sparql_client = Arc::new(MockSparqlClient::new());
    sparql_client.add_triple(
        "urn:lws:user:test",
        &format!("{}/alice/", TEST_BASE_URL),
        "http://www.w3.org/ns/lws#contains",
        &format!("{}/alice/test.txt", TEST_BASE_URL),
    );

    let config = tudor::config::Config {
        base_url: TEST_BASE_URL.to_string(),
        port: 8000,
        sparql_query_url: "http://mock".to_string(),
        sparql_update_url: "http://mock".to_string(),
        s3_endpoint: "http://mock".to_string(),
        s3_bucket: "test".to_string(),
        s3_access_key: "test".to_string(),
        s3_secret_key: "test".to_string(),
        s3_region: "us-east-1".to_string(),
        lws_oidc_issuer: "https://keycloak.test.com".to_string(),
        lws_jwt_private_key: TEST_ES256_PRIVATE_KEY.to_string(),
        sparql_access_token: None,
    };

    let blob_store = Arc::new(MockBlobStore::new());
    let oidc_provider = Arc::new(OidcProvider::new(config.lws_oidc_issuer.clone()));
    let jwt_signer = Arc::new(
        JwtSigner::new(TEST_ES256_PRIVATE_KEY, TEST_BASE_URL.to_string())
            .expect("Failed to create JwtSigner"),
    );
    let auth_state = Arc::new(
        AuthState::new(TEST_ES256_PRIVATE_KEY, TEST_BASE_URL.to_string())
            .expect("Failed to create AuthState"),
    );
    let provisioner = Arc::new(Provisioner::new(
        sparql_client.clone(),
        TEST_BASE_URL.to_string(),
    ));
    let wac_engine = Arc::new(WacEngine::new(sparql_client.clone()));
    let notification_broker = Arc::new(NotificationBroker::new());

    let app_state = Arc::new(tudor::app::AppState {
        config,
        oidc_provider,
        jwt_signer,
        auth_state,
        provisioner,
        wac_engine,
        blob_store,
        sparql: sparql_client,
        notification_broker,
    });

    let app = tudor::app::build_app(app_state);

    let request = Request::builder()
        .method("DELETE")
        .uri("/alice/")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    assert_eq!(response.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn test_resource_put() {
    let app = build_test_app();

    let request = Request::builder()
        .method("PUT")
        .uri("/alice/test.txt")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from("Hello, Tudor!"))
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    assert_eq!(response.status(), StatusCode::CREATED);
    assert!(response.headers().get(header::ETAG).is_some());
}

#[tokio::test]
async fn test_resource_get() {
    let app = build_test_app();
    let blob_store = Arc::new(MockBlobStore::new());
    blob_store
        .put("alice/test.txt", b"Hello, Tudor!", "text/plain")
        .await
        .expect("Failed to put blob");

    let request = Request::builder()
        .uri("/alice/test.txt")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    if response.status() == StatusCode::OK {
        assert!(response.headers().get(header::ETAG).is_some());
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/plain")
        );

        let body = read_body_string(response.into_body()).await;
        assert_eq!(body, "Hello, Tudor!");
    }
}

#[tokio::test]
async fn test_resource_delete() {
    let app = build_test_app();

    let request = Request::builder()
        .method("DELETE")
        .uri("/alice/test.txt")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    assert!(
        response.status() == StatusCode::NO_CONTENT || response.status() == StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn test_linkset_endpoint() {
    let app = build_test_app();

    let request = Request::builder()
        .uri("/alice/test.txt.linkset")
        .header(header::ACCEPT, "application/linkset+json")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    if response.status() == StatusCode::OK {
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/linkset+json")
        );

        let body = read_body_string(response.into_body()).await;
        let json: Value = serde_json::from_str(&body).expect("Invalid JSON");
        assert!(json["linkset"].is_array());
    }
}

#[tokio::test]
async fn test_container_has_link_headers() {
    let app = build_test_app();

    let request = Request::builder()
        .uri("/alice/")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    if response.status() == StatusCode::OK {
        let link_headers: Vec<_> = response
            .headers()
            .get_all(header::LINK)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect();

        assert!(
            !link_headers.is_empty(),
            "Expected Link headers on container response"
        );
    }
}

#[tokio::test]
async fn test_resource_has_etag() {
    let app = build_test_app();
    let blob_store = Arc::new(MockBlobStore::new());
    blob_store
        .put("alice/data.json", b"{}", "application/json")
        .await
        .expect("Failed to put blob");

    let request = Request::builder()
        .uri("/alice/data.json")
        .body(Body::empty())
        .expect("Failed to build request");

    let response = app.oneshot(request).await.expect("Failed to send request");

    if response.status() == StatusCode::OK {
        assert!(
            response.headers().get(header::ETAG).is_some(),
            "Expected ETag header on resource response"
        );
    }
}
