use thiserror::Error;

#[derive(Debug, Error)]
#[allow(dead_code)]
pub enum AuthError {
    #[error("OIDC discovery failed: {0}")]
    DiscoveryFailed(String),

    #[error("JWKS fetch failed: {0}")]
    JwksFetchFailed(String),

    #[error("Invalid ID token: {0}")]
    InvalidIdToken(String),

    #[error("Token expired")]
    TokenExpired,

    #[error("Invalid issuer: {0}")]
    InvalidIssuer(String),

    #[error("Key not found in JWKS: {0}")]
    KeyNotFound(String),

    #[error("Invalid signature")]
    InvalidSignature,

    #[error("Missing required claim: {0}")]
    MissingClaim(String),

    #[error("Invalid token format: {0}")]
    InvalidTokenFormat(String),

    #[error("JWT signing failed: {0}")]
    SigningFailed(String),

    #[error("Invalid private key: {0}")]
    InvalidPrivateKey(String),

    #[error("Missing Authorization header")]
    MissingAuthHeader,

    #[error("Invalid Authorization header format")]
    InvalidAuthHeader,

    #[error("Unauthorized")]
    Unauthorized,
}
