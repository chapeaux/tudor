use crate::authz::WacEngine;
use crate::blob::BlobStore;
use crate::notify::NotificationBroker;
use crate::sparql::SparqlClient;
use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{Method, Request},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
};
use std::sync::Arc;

use super::{container, linkset, resource};

enum HandlerError {
    Container(container::ContainerError),
    Resource(resource::ResourceError),
    Linkset(linkset::LinksetError),
}

impl IntoResponse for HandlerError {
    fn into_response(self) -> Response<Body> {
        match self {
            HandlerError::Container(e) => e.into_response(),
            HandlerError::Resource(e) => e.into_response(),
            HandlerError::Linkset(e) => e.into_response(),
        }
    }
}

pub struct StorageState {
    pub sparql: Arc<dyn SparqlClient>,
    pub blob_store: Arc<dyn BlobStore>,
    #[allow(dead_code)]
    pub wac_engine: Arc<WacEngine>,
    pub tudor_base_url: String,
    pub notification_broker: Arc<NotificationBroker>,
}

pub fn storage_router(state: Arc<StorageState>) -> Router {
    Router::new()
        .route("/{owner}/", get(handle_get_root))
        .route("/{owner}/", post(handle_post_root))
        .route("/{owner}/", delete(handle_delete_root))
        .route("/{owner}/{*path}", get(handle_get))
        .route("/{owner}/{*path}", post(handle_post))
        .route("/{owner}/{*path}", put(handle_put))
        .route("/{owner}/{*path}", patch(handle_patch))
        .route("/{owner}/{*path}", delete(handle_delete))
        .with_state(state)
}

async fn handle_get_root(
    State(state): State<Arc<StorageState>>,
    Path(owner): Path<String>,
    request: Request<axum::body::Body>,
) -> Result<Response, HandlerError> {
    let path = "/".to_string();

    if request.method() == Method::HEAD {
        container::head_container(state, owner, path)
            .await
            .map_err(HandlerError::Container)
    } else {
        container::get_container(state, owner, path)
            .await
            .map_err(HandlerError::Container)
    }
}

async fn handle_post_root(
    State(state): State<Arc<StorageState>>,
    Path(owner): Path<String>,
    request: Request<axum::body::Body>,
) -> Result<Response, HandlerError> {
    let path = "/".to_string();
    container::post_container(state, owner, path, request)
        .await
        .map_err(HandlerError::Container)
}

async fn handle_delete_root(
    State(state): State<Arc<StorageState>>,
    Path(owner): Path<String>,
    request: Request<axum::body::Body>,
) -> Result<Response, HandlerError> {
    let path = "/".to_string();
    container::delete_container(state, owner, path, request)
        .await
        .map_err(HandlerError::Container)
}

async fn handle_get(
    State(state): State<Arc<StorageState>>,
    Path((owner, path)): Path<(String, String)>,
    request: Request<axum::body::Body>,
) -> Result<Response, HandlerError> {
    let path = format!("/{}", path);

    if path.ends_with(".linkset") {
        linkset::get_linkset(state, owner, path)
            .await
            .map_err(HandlerError::Linkset)
    } else if is_container(&path) {
        if request.method() == Method::HEAD {
            container::head_container(state, owner, path)
                .await
                .map_err(HandlerError::Container)
        } else {
            container::get_container(state, owner, path)
                .await
                .map_err(HandlerError::Container)
        }
    } else {
        let resource_state = Arc::new(resource::ResourceState {
            sparql: state.sparql.clone(),
            blob_store: state.blob_store.clone(),
            tudor_base_url: state.tudor_base_url.clone(),
            notification_broker: state.notification_broker.clone(),
        });
        resource::get_resource(State(resource_state), owner, path, request)
            .await
            .map_err(HandlerError::Resource)
    }
}

async fn handle_post(
    State(state): State<Arc<StorageState>>,
    Path((owner, path)): Path<(String, String)>,
    request: Request<axum::body::Body>,
) -> Result<Response, HandlerError> {
    let path = format!("/{}", path);

    if is_container(&path) {
        container::post_container(state, owner, path, request)
            .await
            .map_err(HandlerError::Container)
    } else {
        Err(HandlerError::Container(
            container::ContainerError::BadRequest("POST only allowed on containers".to_string()),
        ))
    }
}

async fn handle_put(
    State(state): State<Arc<StorageState>>,
    Path((owner, path)): Path<(String, String)>,
    request: Request<axum::body::Body>,
) -> Result<Response, HandlerError> {
    let path = format!("/{}", path);

    if is_container(&path) {
        Err(HandlerError::Container(
            container::ContainerError::BadRequest("PUT not allowed on containers".to_string()),
        ))
    } else {
        let resource_state = Arc::new(resource::ResourceState {
            sparql: state.sparql.clone(),
            blob_store: state.blob_store.clone(),
            tudor_base_url: state.tudor_base_url.clone(),
            notification_broker: state.notification_broker.clone(),
        });
        resource::put_resource(State(resource_state), owner, path, request)
            .await
            .map_err(HandlerError::Resource)
    }
}

async fn handle_patch(
    State(state): State<Arc<StorageState>>,
    Path((owner, path)): Path<(String, String)>,
    request: Request<axum::body::Body>,
) -> Result<Response, HandlerError> {
    let path = format!("/{}", path);

    if is_container(&path) {
        Err(HandlerError::Container(
            container::ContainerError::BadRequest("PATCH not allowed on containers".to_string()),
        ))
    } else {
        let resource_state = Arc::new(resource::ResourceState {
            sparql: state.sparql.clone(),
            blob_store: state.blob_store.clone(),
            tudor_base_url: state.tudor_base_url.clone(),
            notification_broker: state.notification_broker.clone(),
        });
        resource::patch_resource(State(resource_state), owner, path, request)
            .await
            .map_err(HandlerError::Resource)
    }
}

async fn handle_delete(
    State(state): State<Arc<StorageState>>,
    Path((owner, path)): Path<(String, String)>,
    request: Request<axum::body::Body>,
) -> Result<Response, HandlerError> {
    let path = format!("/{}", path);

    if is_container(&path) {
        container::delete_container(state, owner, path, request)
            .await
            .map_err(HandlerError::Container)
    } else {
        let resource_state = Arc::new(resource::ResourceState {
            sparql: state.sparql.clone(),
            blob_store: state.blob_store.clone(),
            tudor_base_url: state.tudor_base_url.clone(),
            notification_broker: state.notification_broker.clone(),
        });
        resource::delete_resource(State(resource_state), owner, path)
            .await
            .map_err(HandlerError::Resource)
    }
}

fn is_container(path: &str) -> bool {
    path.ends_with('/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_container() {
        assert!(is_container("/"));
        assert!(is_container("/subdir/"));
        assert!(!is_container("/file.txt"));
    }
}
