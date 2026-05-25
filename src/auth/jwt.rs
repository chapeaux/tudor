use crate::auth::error::AuthError;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::debug;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(dead_code)]
pub struct AccessTokenClaims {
    pub sub: String,
    pub aud: String,
    pub iss: String,
    pub exp: i64,
    pub iat: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jti: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct JwtSigner {
    encoding_key: EncodingKey,
    tudor_base_url: String,
    private_key_pem: String,
}

#[allow(dead_code)]
impl JwtSigner {
    pub fn new(private_key_pem: &str, tudor_base_url: String) -> Result<Self, AuthError> {
        let encoding_key = EncodingKey::from_ec_pem(private_key_pem.as_bytes()).map_err(|e| {
            AuthError::InvalidPrivateKey(format!("Failed to parse ES256 key: {}", e))
        })?;

        Ok(Self {
            encoding_key,
            tudor_base_url,
            private_key_pem: private_key_pem.to_string(),
        })
    }

    pub fn get_private_key_pem(&self) -> &str {
        &self.private_key_pem
    }

    pub fn sign_access_token(
        &self,
        cid_uri: &str,
        storage_uri: &str,
        client_id: Option<String>,
    ) -> Result<String, AuthError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("Time went backwards")
            .as_secs() as i64;

        let exp = now + 300;

        let claims = AccessTokenClaims {
            sub: cid_uri.to_string(),
            aud: storage_uri.to_string(),
            iss: self.tudor_base_url.clone(),
            exp,
            iat: now,
            jti: Some(Uuid::new_v4().to_string()),
            client_id,
        };

        let header = Header::new(Algorithm::ES256);

        let token = encode(&header, &claims, &self.encoding_key)
            .map_err(|e| AuthError::SigningFailed(format!("JWT encoding failed: {}", e)))?;

        debug!(
            "Signed access token: sub={}, aud={}, exp={}",
            claims.sub, claims.aud, claims.exp
        );

        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jsonwebtoken::{DecodingKey, Validation, decode};

    const TEST_ES256_PRIVATE_KEY: &str = r#"-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgyyR1xg83nAVdwWV5
0K6+Xzxjd1CZ1Qjocui/mAIr7j6hRANCAARtTfQN0+LCorO6KHTRPElC63WuAU7L
PgI0vuOXvwBSjrR0G5T9ijHZgMqd/emgDPDaQuQRilep/gw/Fl0oaOtU
-----END PRIVATE KEY-----"#;

    const TEST_ES256_PUBLIC_KEY: &str = r#"-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEbU30DdPiwqKzuih00TxJQut1rgFO
yz4CNL7jl78AUo60dBuU/Yox2YDKnf3poAzw2kLkEYpXqf4MPxZdKGjrVA==
-----END PUBLIC KEY-----"#;

    #[test]
    fn test_sign_and_verify_access_token() {
        let signer = JwtSigner::new(
            TEST_ES256_PRIVATE_KEY,
            "https://tudor.example.com".to_string(),
        )
        .unwrap();

        let token = signer
            .sign_access_token(
                "https://tudor.example.com/id/2e861637-72ae-4686-8320-bae8325cbc9f",
                "https://tudor.example.com/alice/",
                Some("tudor-client".to_string()),
            )
            .unwrap();

        assert!(!token.is_empty());

        let decoding_key = DecodingKey::from_ec_pem(TEST_ES256_PUBLIC_KEY.as_bytes()).unwrap();
        let mut validation = Validation::new(Algorithm::ES256);
        validation.set_issuer(&["https://tudor.example.com"]);
        validation.set_audience(&["https://tudor.example.com/alice/"]);

        let decoded = decode::<AccessTokenClaims>(&token, &decoding_key, &validation).unwrap();

        assert_eq!(
            decoded.claims.sub,
            "https://tudor.example.com/id/2e861637-72ae-4686-8320-bae8325cbc9f"
        );
        assert_eq!(decoded.claims.aud, "https://tudor.example.com/alice/");
        assert_eq!(decoded.claims.iss, "https://tudor.example.com");
        assert_eq!(decoded.claims.client_id, Some("tudor-client".to_string()));
        assert!(decoded.claims.jti.is_some());
    }

    #[test]
    fn test_invalid_private_key() {
        let result = JwtSigner::new("invalid-pem", "https://tudor.example.com".to_string());
        assert!(result.is_err());
    }
}
