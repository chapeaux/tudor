use crate::auth::{AuthState, JwtSigner, OidcProvider, cid, token_exchange, well_known};
use crate::authz::{Provisioner, WacEngine};
use crate::blob::BlobStore;
use crate::config::Config;
use crate::notify::{EventsState, NotificationBroker, subscribe_events};
use crate::sparql::SparqlClient;
use crate::storage::{StorageState, storage_router};
use axum::{
    Router,
    routing::{get, post},
};
use std::sync::Arc;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;

pub struct AppState {
    pub config: Config,
    pub oidc_provider: Arc<OidcProvider>,
    pub jwt_signer: Arc<JwtSigner>,
    #[allow(dead_code)]
    pub auth_state: Arc<AuthState>,
    pub provisioner: Arc<Provisioner>,
    pub wac_engine: Arc<WacEngine>,
    pub blob_store: Arc<dyn BlobStore>,
    pub sparql: Arc<dyn SparqlClient>,
    pub notification_broker: Arc<NotificationBroker>,
}

async fn health() -> &'static str {
    "ok"
}

pub fn build_app(app_state: Arc<AppState>) -> Router {
    let token_exchange_state = Arc::new(token_exchange::TokenExchangeState {
        oidc_provider: app_state.oidc_provider.clone(),
        jwt_signer: app_state.jwt_signer.clone(),
        tudor_base_url: app_state.config.base_url.clone(),
        provisioner: app_state.provisioner.clone(),
    });

    let well_known_state = Arc::new(
        well_known::WellKnownState::new(
            app_state.config.base_url.clone(),
            &app_state.config.lws_jwt_private_key,
        )
        .expect("Failed to create WellKnownState"),
    );

    let cid_state = Arc::new(cid::CidState {
        tudor_base_url: app_state.config.base_url.clone(),
        oidc_issuer: app_state.config.lws_oidc_issuer.clone(),
        sparql: app_state.sparql.clone(),
    });

    let storage_state = Arc::new(StorageState {
        sparql: app_state.sparql.clone(),
        blob_store: app_state.blob_store.clone(),
        wac_engine: app_state.wac_engine.clone(),
        tudor_base_url: app_state.config.base_url.clone(),
        notification_broker: app_state.notification_broker.clone(),
    });

    let events_state = Arc::new(EventsState {
        broker: app_state.notification_broker.clone(),
        tudor_base_url: app_state.config.base_url.clone(),
    });

    Router::new()
        .route("/health", get(health))
        .route("/token", post(token_exchange::token_exchange))
        .with_state(token_exchange_state)
        .route(
            "/.well-known/lws-configuration",
            get(well_known::lws_configuration),
        )
        .with_state(well_known_state.clone())
        .route("/jwks", get(well_known::jwks))
        .with_state(well_known_state)
        .route("/id/{uuid}", get(cid::get_cid))
        .with_state(cid_state)
        .route("/events/{owner}/{*path}", get(subscribe_events))
        .with_state(events_state)
        .merge(storage_router(storage_state))
        .layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods(Any)
                .allow_headers(Any)
                .expose_headers(Any),
        )
        .layer(TraceLayer::new_for_http())
}
