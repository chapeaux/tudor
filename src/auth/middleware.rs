use crate::auth::error::AuthError;
use crate::auth::jwt::AccessTokenClaims;
use axum::{
    extract::FromRequestParts,
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use std::sync::Arc;
use tracing::debug;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct AuthUser {
    pub sub: String,
    pub username: String,
    pub storage_uri: String,
}

#[allow(dead_code)]
pub struct AuthState {
    pub decoding_key: DecodingKey,
    pub tudor_base_url: String,
}

#[allow(dead_code)]
impl AuthState {
    pub fn new(private_key_pem: &str, tudor_base_url: String) -> Result<Self, AuthError> {
        let public_key_pem = derive_public_key_pem(private_key_pem)?;
        let decoding_key = DecodingKey::from_ec_pem(public_key_pem.as_bytes()).map_err(|e| {
            AuthError::InvalidPrivateKey(format!("Failed to parse public key: {}", e))
        })?;

        Ok(Self {
            decoding_key,
            tudor_base_url,
        })
    }
}

fn derive_public_key_pem(private_key_pem: &str) -> Result<String, AuthError> {
    use p256::SecretKey;
    use p256::pkcs8::{DecodePrivateKey, EncodePublicKey};

    let secret_key = SecretKey::from_pkcs8_pem(private_key_pem)
        .map_err(|e| AuthError::InvalidPrivateKey(format!("Failed to parse private key: {}", e)))?;

    let public_key = secret_key.public_key();
    let pem = public_key
        .to_public_key_pem(Default::default())
        .map_err(|e| AuthError::InvalidPrivateKey(format!("Failed to encode public key: {}", e)))?;

    Ok(pem)
}

impl<S> FromRequestParts<S> for AuthUser
where
    S: Send + Sync,
    Arc<AuthState>: FromRequestParts<S, Rejection = std::convert::Infallible>,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth_state = Arc::<AuthState>::from_request_parts(parts, state)
            .await
            .expect("AuthState not found in app state");

        let auth_header = parts
            .headers
            .get("authorization")
            .ok_or_else(|| {
                debug!("Missing Authorization header");
                (StatusCode::UNAUTHORIZED, "Missing Authorization header").into_response()
            })?
            .to_str()
            .map_err(|_| {
                debug!("Invalid Authorization header encoding");
                (StatusCode::UNAUTHORIZED, "Invalid Authorization header").into_response()
            })?;

        if !auth_header.starts_with("Bearer ") {
            debug!("Authorization header does not start with 'Bearer '");
            return Err((StatusCode::UNAUTHORIZED, "Invalid Authorization header").into_response());
        }

        let token = &auth_header[7..];

        let mut validation = Validation::new(Algorithm::ES256);
        validation.set_issuer(&[&auth_state.tudor_base_url]);
        validation.leeway = 60;

        let token_data = decode::<AccessTokenClaims>(token, &auth_state.decoding_key, &validation)
            .map_err(|e| {
                debug!("Token validation failed: {}", e);
                (StatusCode::UNAUTHORIZED, "Invalid or expired token").into_response()
            })?;

        let claims = token_data.claims;

        let sub_uri = claims.sub.clone();
        let storage_uri = claims.aud.clone();

        let username = extract_username_from_cid(&sub_uri, &auth_state.tudor_base_url)
            .unwrap_or_else(|| "unknown".to_string());

        debug!(
            "User authenticated: sub={}, storage_uri={}",
            sub_uri, storage_uri
        );

        Ok(AuthUser {
            sub: sub_uri,
            username,
            storage_uri,
        })
    }
}

#[allow(dead_code)]
fn extract_username_from_cid(cid_uri: &str, base_url: &str) -> Option<String> {
    let id_prefix = format!("{}/id/", base_url);
    if cid_uri.starts_with(&id_prefix) {
        let uuid_part = &cid_uri[id_prefix.len()..];
        Some(uuid_part.to_string())
    } else {
        None
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let status = match self {
            AuthError::MissingAuthHeader
            | AuthError::InvalidAuthHeader
            | AuthError::Unauthorized => StatusCode::UNAUTHORIZED,
            AuthError::TokenExpired | AuthError::InvalidSignature => StatusCode::UNAUTHORIZED,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };

        (status, self.to_string()).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_username_from_cid() {
        let base_url = "https://tudor.example.com";
        let cid_uri = "https://tudor.example.com/id/2e861637-72ae-4686-8320-bae8325cbc9f";

        let username = extract_username_from_cid(cid_uri, base_url);
        assert_eq!(
            username,
            Some("2e861637-72ae-4686-8320-bae8325cbc9f".to_string())
        );
    }

    #[test]
    fn test_extract_username_from_invalid_cid() {
        let base_url = "https://tudor.example.com";
        let cid_uri = "https://other.example.com/id/2e861637-72ae-4686-8320-bae8325cbc9f";

        let username = extract_username_from_cid(cid_uri, base_url);
        assert_eq!(username, None);
    }
}
