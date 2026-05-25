mod s3;

use async_trait::async_trait;
use thiserror::Error;

#[allow(unused_imports)]
pub use s3::S3BlobStore;

#[derive(Debug, Error)]
#[allow(dead_code)]
pub enum BlobError {
    #[error("Blob not found: {0}")]
    NotFound(String),
    #[error("S3 error: {0}")]
    S3Error(String),
    #[error("Invalid configuration: {0}")]
    ConfigError(String),
}

#[async_trait]
#[allow(dead_code)]
pub trait BlobStore: Send + Sync {
    async fn get(&self, key: &str) -> Result<Vec<u8>, BlobError>;
    async fn put(&self, key: &str, data: &[u8], content_type: &str) -> Result<(), BlobError>;
    async fn delete(&self, key: &str) -> Result<(), BlobError>;
    async fn exists(&self, key: &str) -> Result<bool, BlobError>;
}
