use crate::auth::error::AuthError;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(dead_code)]
pub struct IdTokenClaims {
    pub sub: String,
    #[serde(default)]
    pub preferred_username: String,
    pub iss: String,
    pub aud: serde_json::Value,
    pub exp: i64,
    pub iat: i64,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct OidcConfiguration {
    jwks_uri: String,
    issuer: String,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct JwksResponse {
    keys: Vec<Jwk>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct Jwk {
    kid: String,
    kty: String,
    alg: String,
    #[serde(rename = "use")]
    key_use: Option<String>,
    n: String,
    e: String,
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct OidcProvider {
    issuer: String,
    client: reqwest::Client,
    jwks_cache: Arc<RwLock<JwksCache>>,
}

#[allow(dead_code)]
struct JwksCache {
    keys: HashMap<String, DecodingKey>,
    last_fetch: Option<std::time::Instant>,
}

#[allow(dead_code)]
const JWKS_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(600);

#[allow(dead_code)]
impl OidcProvider {
    pub fn new(issuer: String) -> Self {
        Self {
            issuer,
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("Failed to build HTTP client"),
            jwks_cache: Arc::new(RwLock::new(JwksCache {
                keys: HashMap::new(),
                last_fetch: None,
            })),
        }
    }

    pub async fn discover(&self) -> Result<String, AuthError> {
        let discovery_url = format!("{}/.well-known/openid-configuration", self.issuer);
        debug!("Fetching OIDC discovery from {}", discovery_url);

        let response = self
            .client
            .get(&discovery_url)
            .send()
            .await
            .map_err(|e| AuthError::DiscoveryFailed(format!("HTTP request failed: {}", e)))?;

        if !response.status().is_success() {
            return Err(AuthError::DiscoveryFailed(format!(
                "HTTP {} from discovery endpoint",
                response.status()
            )));
        }

        let config: OidcConfiguration = response.json().await.map_err(|e| {
            AuthError::DiscoveryFailed(format!("Failed to parse discovery response: {}", e))
        })?;

        if config.issuer != self.issuer {
            return Err(AuthError::InvalidIssuer(format!(
                "Discovery issuer mismatch: expected {}, got {}",
                self.issuer, config.issuer
            )));
        }

        info!("OIDC discovery successful: jwks_uri = {}", config.jwks_uri);
        Ok(config.jwks_uri)
    }

    pub async fn fetch_jwks(&self, jwks_uri: &str) -> Result<(), AuthError> {
        debug!("Fetching JWKS from {}", jwks_uri);

        let response = self
            .client
            .get(jwks_uri)
            .send()
            .await
            .map_err(|e| AuthError::JwksFetchFailed(format!("HTTP request failed: {}", e)))?;

        if !response.status().is_success() {
            return Err(AuthError::JwksFetchFailed(format!(
                "HTTP {} from JWKS endpoint",
                response.status()
            )));
        }

        let jwks: JwksResponse = response.json().await.map_err(|e| {
            AuthError::JwksFetchFailed(format!("Failed to parse JWKS response: {}", e))
        })?;

        let mut cache = self.jwks_cache.write().await;
        cache.keys.clear();

        for jwk in jwks.keys {
            if jwk.kty != "RSA" {
                debug!("Skipping non-RSA key: kid={}", jwk.kid);
                continue;
            }

            match DecodingKey::from_rsa_components(&jwk.n, &jwk.e) {
                Ok(key) => {
                    cache.keys.insert(jwk.kid.clone(), key);
                    debug!("Cached JWKS key: kid={}", jwk.kid);
                }
                Err(e) => {
                    warn!("Failed to parse JWK kid={}: {}", jwk.kid, e);
                }
            }
        }

        cache.last_fetch = Some(std::time::Instant::now());
        info!("JWKS cache updated: {} keys loaded", cache.keys.len());

        Ok(())
    }

    async fn ensure_jwks_cached(&self) -> Result<(), AuthError> {
        let cache = self.jwks_cache.read().await;
        let should_refresh = match cache.last_fetch {
            None => true,
            Some(last_fetch) => last_fetch.elapsed() > JWKS_CACHE_TTL,
        };
        drop(cache);

        if should_refresh {
            let jwks_uri = self.discover().await?;
            self.fetch_jwks(&jwks_uri).await?;
        }

        Ok(())
    }

    pub async fn validate_id_token(&self, token: &str) -> Result<IdTokenClaims, AuthError> {
        let header = decode_header(token).map_err(|e| {
            AuthError::InvalidTokenFormat(format!("Failed to decode header: {}", e))
        })?;

        let kid = header.kid.ok_or_else(|| {
            AuthError::InvalidTokenFormat("Missing kid in token header".to_string())
        })?;

        let alg = header.alg;
        if alg != Algorithm::RS256 {
            return Err(AuthError::InvalidTokenFormat(format!(
                "Unsupported algorithm: {:?}",
                alg
            )));
        }

        self.ensure_jwks_cached().await?;

        let decoding_key = {
            let cache = self.jwks_cache.read().await;
            cache
                .keys
                .get(&kid)
                .cloned()
                .ok_or_else(|| AuthError::KeyNotFound(kid.clone()))?
        };

        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&[&self.issuer]);
        validation.leeway = 60;
        validation.validate_aud = false;

        let token_data =
            decode::<IdTokenClaims>(token, &decoding_key, &validation).map_err(|e| {
                match e.kind() {
                    jsonwebtoken::errors::ErrorKind::ExpiredSignature => AuthError::TokenExpired,
                    jsonwebtoken::errors::ErrorKind::InvalidSignature => {
                        AuthError::InvalidSignature
                    }
                    jsonwebtoken::errors::ErrorKind::InvalidIssuer => {
                        AuthError::InvalidIssuer(format!("Token issuer does not match: {}", e))
                    }
                    _ => AuthError::InvalidIdToken(format!("Validation failed: {}", e)),
                }
            })?;

        let claims = token_data.claims;

        if claims.sub.is_empty() {
            return Err(AuthError::MissingClaim("sub".to_string()));
        }

        if claims.preferred_username.is_empty() {
            return Err(AuthError::MissingClaim("preferred_username".to_string()));
        }

        debug!(
            "ID token validated successfully: sub={}, username={}",
            claims.sub, claims.preferred_username
        );

        Ok(claims)
    }

    pub async fn refresh_jwks(&self) -> Result<(), AuthError> {
        let jwks_uri = self.discover().await?;
        self.fetch_jwks(&jwks_uri).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_id_token_claims_deserialize() {
        let json = r#"{
            "sub": "2e861637-72ae-4686-8320-bae8325cbc9f",
            "preferred_username": "alice",
            "iss": "https://keycloak.example.com/realms/employees",
            "aud": "tudor-client",
            "exp": 1716480000,
            "iat": 1716476400
        }"#;

        let claims: IdTokenClaims = serde_json::from_str(json).unwrap();
        assert_eq!(claims.sub, "2e861637-72ae-4686-8320-bae8325cbc9f");
        assert_eq!(claims.preferred_username, "alice");
        assert_eq!(claims.iss, "https://keycloak.example.com/realms/employees");
    }
}
