use std::env;
use thiserror::Error;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct Config {
    pub base_url: String,
    pub port: u16,
    pub sparql_query_url: String,
    pub sparql_update_url: String,
    pub s3_endpoint: String,
    pub s3_bucket: String,
    pub s3_access_key: String,
    pub s3_secret_key: String,
    pub s3_region: String,
    pub lws_oidc_issuer: String,
    pub lws_jwt_private_key: String,
    pub sparql_access_token: Option<String>,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("Missing required environment variable: {0}")]
    MissingVar(String),
    #[error("Invalid port value: {0}")]
    InvalidPort(String),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let base_url = env::var("TUDOR_BASE_URL")
            .map_err(|_| ConfigError::MissingVar("TUDOR_BASE_URL".to_string()))?;

        let port = env::var("TUDOR_PORT")
            .unwrap_or_else(|_| "8000".to_string())
            .parse::<u16>()
            .map_err(|_| ConfigError::InvalidPort(env::var("TUDOR_PORT").unwrap_or_default()))?;

        let sparql_query_url = env::var("SPARQL_QUERY_URL")
            .map_err(|_| ConfigError::MissingVar("SPARQL_QUERY_URL".to_string()))?;

        let sparql_update_url = env::var("SPARQL_UPDATE_URL")
            .map_err(|_| ConfigError::MissingVar("SPARQL_UPDATE_URL".to_string()))?;

        let s3_endpoint = env::var("S3_ENDPOINT")
            .map_err(|_| ConfigError::MissingVar("S3_ENDPOINT".to_string()))?;

        let s3_bucket =
            env::var("S3_BUCKET").map_err(|_| ConfigError::MissingVar("S3_BUCKET".to_string()))?;

        let s3_access_key = env::var("S3_ACCESS_KEY")
            .map_err(|_| ConfigError::MissingVar("S3_ACCESS_KEY".to_string()))?;

        let s3_secret_key = env::var("S3_SECRET_KEY")
            .map_err(|_| ConfigError::MissingVar("S3_SECRET_KEY".to_string()))?;

        let s3_region = env::var("S3_REGION").unwrap_or_else(|_| "us-east-1".to_string());

        let lws_oidc_issuer = env::var("LWS_OIDC_ISSUER")
            .map_err(|_| ConfigError::MissingVar("LWS_OIDC_ISSUER".to_string()))?;

        let lws_jwt_private_key = env::var("LWS_JWT_PRIVATE_KEY")
            .map_err(|_| ConfigError::MissingVar("LWS_JWT_PRIVATE_KEY".to_string()))?;

        let sparql_access_token = env::var("SPARQL_ACCESS_TOKEN").ok();

        Ok(Config {
            base_url,
            port,
            sparql_query_url,
            sparql_update_url,
            s3_endpoint,
            s3_bucket,
            s3_access_key,
            s3_secret_key,
            s3_region,
            lws_oidc_issuer,
            lws_jwt_private_key,
            sparql_access_token,
        })
    }
}
