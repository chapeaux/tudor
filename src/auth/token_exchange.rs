use crate::auth::error::AuthError;
use crate::auth::jwt::JwtSigner;
use crate::auth::oidc::OidcProvider;
use crate::authz::Provisioner;
use axum::{
    Form,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tracing::debug;

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
pub struct TokenExchangeRequest {
    grant_type: String,
    subject_token: String,
    subject_token_type: String,
    #[serde(default)]
    resource: String,
}

#[derive(Debug, Serialize)]
#[allow(dead_code)]
pub struct TokenExchangeResponse {
    access_token: String,
    issued_token_type: String,
    token_type: String,
    expires_in: u32,
}

pub struct TokenExchangeState {
    pub oidc_provider: Arc<OidcProvider>,
    pub jwt_signer: Arc<JwtSigner>,
    pub tudor_base_url: String,
    pub provisioner: Arc<Provisioner>,
}

pub async fn token_exchange(
    State(state): State<Arc<TokenExchangeState>>,
    Form(req): Form<TokenExchangeRequest>,
) -> Result<axum::Json<TokenExchangeResponse>, Response> {
    debug!("Token exchange request: grant_type={}", req.grant_type);

    if req.grant_type != "urn:ietf:params:oauth:grant-type:token-exchange" {
        debug!("Invalid grant_type: {}", req.grant_type);
        return Err((
            StatusCode::BAD_REQUEST,
            "Invalid grant_type. Expected urn:ietf:params:oauth:grant-type:token-exchange",
        )
            .into_response());
    }

    if req.subject_token_type != "urn:ietf:params:oauth:token-type:id_token" {
        debug!("Invalid subject_token_type: {}", req.subject_token_type);
        return Err((
            StatusCode::BAD_REQUEST,
            "Invalid subject_token_type. Expected urn:ietf:params:oauth:token-type:id_token",
        )
            .into_response());
    }

    if req.subject_token.is_empty() {
        debug!("Missing subject_token");
        return Err((StatusCode::BAD_REQUEST, "Missing subject_token").into_response());
    }

    let claims = state
        .oidc_provider
        .validate_id_token(&req.subject_token)
        .await
        .map_err(|e| {
            tracing::warn!("ID token validation failed: {}", e);
            match e {
                AuthError::DiscoveryFailed(_) | AuthError::JwksFetchFailed(_) => {
                    (StatusCode::BAD_GATEWAY, "Failed to reach OIDC provider").into_response()
                }
                AuthError::SigningFailed(_) | AuthError::InvalidPrivateKey(_) => {
                    (StatusCode::INTERNAL_SERVER_ERROR, "Token validation failed").into_response()
                }
                _ => (StatusCode::UNAUTHORIZED, "Invalid or expired ID token").into_response(),
            }
        })?;

    let is_provisioned = state
        .provisioner
        .is_provisioned(&claims.sub)
        .await
        .map_err(|e| {
            debug!("Provisioning check failed: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to check provisioning status",
            )
                .into_response()
        })?;

    if !is_provisioned {
        state
            .provisioner
            .provision_user(&claims.sub, &claims.preferred_username, &claims.iss)
            .await
            .map_err(|e| {
                debug!("User provisioning failed: {}", e);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Failed to provision user storage",
                )
                    .into_response()
            })?;
    }

    let cid_uri = format!("{}/id/{}", state.tudor_base_url, claims.sub);

    let storage_uri = if req.resource.is_empty() {
        format!("{}/{}/", state.tudor_base_url, claims.sub)
    } else {
        req.resource.clone()
    };

    let client_id = match &claims.aud {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Array(arr) if !arr.is_empty() => {
            arr.first().and_then(|v| v.as_str()).map(String::from)
        }
        _ => None,
    };

    let access_token = state
        .jwt_signer
        .sign_access_token(&cid_uri, &storage_uri, client_id)
        .map_err(|e| {
            debug!("JWT signing failed: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to sign access token",
            )
                .into_response()
        })?;

    debug!(
        "Token exchange successful: sub={}, storage_uri={}",
        claims.sub, storage_uri
    );

    Ok(axum::Json(TokenExchangeResponse {
        access_token,
        issued_token_type: "urn:ietf:params:oauth:token-type:access_token".to_string(),
        token_type: "Bearer".to_string(),
        expires_in: 300,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_token_exchange_request_deserialize() {
        let form_data = "grant_type=urn:ietf:params:oauth:grant-type:token-exchange&subject_token=eyJ...&subject_token_type=urn:ietf:params:oauth:token-type:id_token&resource=https://tudor.example.com/alice/";

        let parsed: Result<TokenExchangeRequest, _> = serde_urlencoded::from_str(form_data);
        assert!(parsed.is_ok());

        let req = parsed.unwrap();
        assert_eq!(
            req.grant_type,
            "urn:ietf:params:oauth:grant-type:token-exchange"
        );
        assert_eq!(
            req.subject_token_type,
            "urn:ietf:params:oauth:token-type:id_token"
        );
        assert_eq!(req.resource, "https://tudor.example.com/alice/");
    }
}
