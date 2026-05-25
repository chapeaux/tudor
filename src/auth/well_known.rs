use axum::extract::State;
use serde::Serialize;
use std::sync::Arc;

#[derive(Debug, Serialize)]
#[allow(dead_code)]
pub struct LwsConfiguration {
    issuer: String,
    token_endpoint: String,
    jwks_uri: String,
    grant_types_supported: Vec<String>,
    subject_token_types_supported: Vec<String>,
}

#[derive(Debug, Serialize)]
#[allow(dead_code)]
pub struct JwksResponse {
    keys: Vec<JwkKey>,
}

#[derive(Debug, Clone, Serialize)]
#[allow(dead_code)]
pub struct JwkKey {
    kty: String,
    crv: String,
    x: String,
    y: String,
    #[serde(rename = "use")]
    key_use: String,
    alg: String,
}

pub struct WellKnownState {
    pub tudor_base_url: String,
    pub public_key_jwk: JwkKey,
}

pub async fn lws_configuration(
    State(state): State<Arc<WellKnownState>>,
) -> axum::Json<LwsConfiguration> {
    axum::Json(LwsConfiguration {
        issuer: state.tudor_base_url.clone(),
        token_endpoint: format!("{}/token", state.tudor_base_url),
        jwks_uri: format!("{}/jwks", state.tudor_base_url),
        grant_types_supported: vec!["urn:ietf:params:oauth:grant-type:token-exchange".to_string()],
        subject_token_types_supported: vec![
            "urn:ietf:params:oauth:token-type:id_token".to_string(),
        ],
    })
}

pub async fn jwks(State(state): State<Arc<WellKnownState>>) -> axum::Json<JwksResponse> {
    axum::Json(JwksResponse {
        keys: vec![state.public_key_jwk.clone()],
    })
}

impl WellKnownState {
    pub fn new(tudor_base_url: String, private_key_pem: &str) -> Result<Self, String> {
        let public_key_jwk = extract_public_jwk_from_private_key(private_key_pem)?;

        Ok(Self {
            tudor_base_url,
            public_key_jwk,
        })
    }
}

fn extract_public_jwk_from_private_key(private_key_pem: &str) -> Result<JwkKey, String> {
    use p256::SecretKey;
    use p256::elliptic_curve::sec1::ToEncodedPoint;
    use p256::pkcs8::DecodePrivateKey;

    let secret_key = SecretKey::from_pkcs8_pem(private_key_pem)
        .map_err(|e| format!("Failed to parse private key: {}", e))?;

    let public_key = secret_key.public_key();
    let encoded_point = public_key.to_encoded_point(false);

    let x = encoded_point
        .x()
        .ok_or_else(|| "Missing x coordinate".to_string())?;
    let y = encoded_point
        .y()
        .ok_or_else(|| "Missing y coordinate".to_string())?;

    Ok(JwkKey {
        kty: "EC".to_string(),
        crv: "P-256".to_string(),
        x: base64_url_encode(x.as_slice()),
        y: base64_url_encode(y.as_slice()),
        key_use: "sig".to_string(),
        alg: "ES256".to_string(),
    })
}

fn base64_url_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_ES256_PRIVATE_KEY: &str = r#"-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgyyR1xg83nAVdwWV5
0K6+Xzxjd1CZ1Qjocui/mAIr7j6hRANCAARtTfQN0+LCorO6KHTRPElC63WuAU7L
PgI0vuOXvwBSjrR0G5T9ijHZgMqd/emgDPDaQuQRilep/gw/Fl0oaOtU
-----END PRIVATE KEY-----"#;

    #[test]
    fn test_lws_configuration_serialization() {
        let config = LwsConfiguration {
            issuer: "https://tudor.example.com".to_string(),
            token_endpoint: "https://tudor.example.com/token".to_string(),
            jwks_uri: "https://tudor.example.com/jwks".to_string(),
            grant_types_supported: vec![
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ],
            subject_token_types_supported: vec![
                "urn:ietf:params:oauth:token-type:id_token".to_string(),
            ],
        };

        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("issuer"));
        assert!(json.contains("token_endpoint"));
        assert!(json.contains("jwks_uri"));
    }

    #[test]
    fn test_extract_public_jwk_from_private_key() {
        let jwk = extract_public_jwk_from_private_key(TEST_ES256_PRIVATE_KEY).unwrap();

        assert_eq!(jwk.kty, "EC");
        assert_eq!(jwk.crv, "P-256");
        assert_eq!(jwk.alg, "ES256");
        assert_eq!(jwk.key_use, "sig");
        assert!(!jwk.x.is_empty());
        assert!(!jwk.y.is_empty());
    }
}
