use async_trait::async_trait;
use s3::creds::Credentials;
use s3::{Bucket, Region};

use super::{BlobError, BlobStore};

#[allow(dead_code)]
pub struct S3BlobStore {
    bucket: Box<Bucket>,
}

#[allow(dead_code)]
impl S3BlobStore {
    pub fn new(
        endpoint: String,
        bucket_name: String,
        access_key: String,
        secret_key: String,
        region: String,
    ) -> Result<Self, BlobError> {
        let credentials = Credentials::new(Some(&access_key), Some(&secret_key), None, None, None)
            .map_err(|e| BlobError::ConfigError(format!("Failed to create credentials: {}", e)))?;

        let region = Region::Custom {
            region: region.clone(),
            endpoint,
        };

        let bucket = Bucket::new(&bucket_name, region, credentials)
            .map_err(|e| BlobError::ConfigError(format!("Failed to create bucket: {}", e)))?
            .with_path_style();

        Ok(Self { bucket })
    }
}

#[async_trait]
impl BlobStore for S3BlobStore {
    async fn get(&self, key: &str) -> Result<Vec<u8>, BlobError> {
        let response = self.bucket.get_object(key).await.map_err(|e| {
            if e.to_string().contains("404") {
                BlobError::NotFound(key.to_string())
            } else {
                BlobError::S3Error(format!("Failed to get object: {}", e))
            }
        })?;

        Ok(response.bytes().to_vec())
    }

    async fn put(&self, key: &str, data: &[u8], content_type: &str) -> Result<(), BlobError> {
        self.bucket
            .put_object_with_content_type(key, data, content_type)
            .await
            .map_err(|e| BlobError::S3Error(format!("Failed to put object: {}", e)))?;

        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), BlobError> {
        self.bucket
            .delete_object(key)
            .await
            .map_err(|e| BlobError::S3Error(format!("Failed to delete object: {}", e)))?;

        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool, BlobError> {
        match self.bucket.head_object(key).await {
            Ok(_) => Ok(true),
            Err(e) => {
                if e.to_string().contains("404") {
                    Ok(false)
                } else {
                    Err(BlobError::S3Error(format!(
                        "Failed to check object existence: {}",
                        e
                    )))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_s3_blob_store_creation() {
        let result = S3BlobStore::new(
            "http://localhost:9000".to_string(),
            "test-bucket".to_string(),
            "minioadmin".to_string(),
            "minioadmin".to_string(),
            "us-east-1".to_string(),
        );

        assert!(result.is_ok());
    }

    #[test]
    fn test_s3_blob_store_creation_with_empty_credentials() {
        let result = S3BlobStore::new(
            "http://localhost:9000".to_string(),
            "test-bucket".to_string(),
            String::new(),
            String::new(),
            "us-east-1".to_string(),
        );

        assert!(result.is_ok());
    }
}
