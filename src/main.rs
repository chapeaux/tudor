mod app;
mod auth;
mod authz;
mod blob;
mod config;
mod notify;
mod sparql;
mod storage;

use authz::{Provisioner, WacEngine};
use blob::S3BlobStore;
use notify::NotificationBroker;
use sparql::HttpSparqlClient;

use anyhow::Result;
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "tudor=debug,tower_http=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = config::Config::from_env()?;

    let sparql_client = Arc::new(HttpSparqlClient::new(
        config.sparql_query_url.clone(),
        config.sparql_update_url.clone(),
        config.sparql_access_token.clone(),
    ));

    let blob_store = Arc::new(
        S3BlobStore::new(
            config.s3_endpoint.clone(),
            config.s3_bucket.clone(),
            config.s3_access_key.clone(),
            config.s3_secret_key.clone(),
            config.s3_region.clone(),
        )
        .expect("Failed to initialize S3 blob store"),
    );

    let oidc_provider = Arc::new(auth::OidcProvider::new(config.lws_oidc_issuer.clone()));

    let jwt_signer = Arc::new(
        auth::JwtSigner::new(&config.lws_jwt_private_key, config.base_url.clone())
            .expect("Failed to initialize JWT signer"),
    );

    let auth_state = Arc::new(
        auth::AuthState::new(&config.lws_jwt_private_key, config.base_url.clone())
            .expect("Failed to initialize auth state"),
    );

    let provisioner = Arc::new(Provisioner::new(
        sparql_client.clone(),
        config.base_url.clone(),
    ));

    let wac_engine = Arc::new(WacEngine::new(sparql_client.clone()));

    let notification_broker = Arc::new(NotificationBroker::new());

    let app_state = Arc::new(app::AppState {
        config: config.clone(),
        oidc_provider,
        jwt_signer,
        auth_state,
        provisioner,
        wac_engine,
        blob_store,
        sparql: sparql_client,
        notification_broker,
    });

    let app = app::build_app(app_state);

    let addr = format!("0.0.0.0:{}", config.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;

    tracing::info!("Starting Tudor on {}", addr);

    axum::serve(listener, app).await?;

    Ok(())
}
