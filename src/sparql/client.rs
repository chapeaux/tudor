use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use thiserror::Error;

#[derive(Error, Debug)]
#[allow(dead_code)]
#[allow(clippy::enum_variant_names)]
pub enum SparqlError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Failed to parse SPARQL response: {0}")]
    Parse(String),

    #[error("SPARQL endpoint returned error: {0}")]
    Query(String),
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct SparqlResult {
    pub head: Option<ResultHead>,
    pub results: Option<ResultBindings>,
    pub boolean: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ResultHead {
    #[serde(default)]
    pub vars: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ResultBindings {
    pub bindings: Vec<HashMap<String, BindingValue>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
#[allow(dead_code)]
pub enum BindingValue {
    Uri {
        value: String,
    },
    Literal {
        value: String,
        #[serde(rename = "xml:lang")]
        lang: Option<String>,
        datatype: Option<String>,
    },
    Bnode {
        value: String,
    },
}

#[allow(dead_code)]
impl BindingValue {
    pub fn value(&self) -> &str {
        match self {
            BindingValue::Uri { value } => value,
            BindingValue::Literal { value, .. } => value,
            BindingValue::Bnode { value } => value,
        }
    }
}

#[async_trait]
#[allow(dead_code)]
pub trait SparqlClient: Send + Sync {
    async fn query(&self, sparql: &str) -> Result<SparqlResult, SparqlError>;
    async fn update(&self, sparql: &str) -> Result<(), SparqlError>;
    async fn ask(&self, sparql: &str) -> Result<bool, SparqlError>;
}

#[allow(dead_code)]
pub struct HttpSparqlClient {
    http: Client,
    query_url: String,
    update_url: String,
    access_token: Option<String>,
}

#[allow(dead_code)]
impl HttpSparqlClient {
    pub fn new(query_url: String, update_url: String, access_token: Option<String>) -> Self {
        Self {
            http: Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("Failed to build HTTP client"),
            query_url,
            update_url,
            access_token,
        }
    }

    fn update_url_with_token(&self) -> String {
        match &self.access_token {
            Some(token) => {
                if self.update_url.contains('?') {
                    format!("{}&access-token={}", self.update_url, token)
                } else {
                    format!("{}?access-token={}", self.update_url, token)
                }
            }
            None => self.update_url.clone(),
        }
    }
}

#[async_trait]
impl SparqlClient for HttpSparqlClient {
    async fn query(&self, sparql: &str) -> Result<SparqlResult, SparqlError> {
        tracing::debug!("Executing SPARQL query: {}", sparql);

        let response = self
            .http
            .post(&self.query_url)
            .header("Content-Type", "application/sparql-query")
            .header("Accept", "application/sparql-results+json")
            .body(sparql.to_string())
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(SparqlError::Query(format!("{}: {}", status, body)));
        }

        let result: SparqlResult = response.json().await.map_err(|e| {
            SparqlError::Parse(format!("Failed to deserialize query result: {}", e))
        })?;

        Ok(result)
    }

    async fn update(&self, sparql: &str) -> Result<(), SparqlError> {
        tracing::debug!("Executing SPARQL update: {}", sparql);

        let url = self.update_url_with_token();
        let response = self
            .http
            .post(&url)
            .header("Content-Type", "application/sparql-update")
            .body(sparql.to_string())
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(SparqlError::Query(format!("{}: {}", status, body)));
        }

        Ok(())
    }

    async fn ask(&self, sparql: &str) -> Result<bool, SparqlError> {
        tracing::debug!("Executing SPARQL ASK: {}", sparql);

        let response = self
            .http
            .post(&self.query_url)
            .header("Content-Type", "application/sparql-query")
            .header("Accept", "application/sparql-results+json")
            .body(sparql.to_string())
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(SparqlError::Query(format!("{}: {}", status, body)));
        }

        let result: SparqlResult = response
            .json()
            .await
            .map_err(|e| SparqlError::Parse(format!("Failed to deserialize ASK result: {}", e)))?;

        result
            .boolean
            .ok_or_else(|| SparqlError::Parse("ASK query did not return boolean field".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_client_construction() {
        let client = HttpSparqlClient::new(
            "http://localhost:7878".to_string(),
            "http://localhost:7878".to_string(),
            None,
        );
        assert_eq!(client.query_url, "http://localhost:7878");
        assert_eq!(client.update_url, "http://localhost:7878");
    }

    #[test]
    fn test_binding_value_extraction() {
        let uri_value = BindingValue::Uri {
            value: "https://example.com/resource".to_string(),
        };
        assert_eq!(uri_value.value(), "https://example.com/resource");

        let literal_value = BindingValue::Literal {
            value: "Hello World".to_string(),
            lang: Some("en".to_string()),
            datatype: None,
        };
        assert_eq!(literal_value.value(), "Hello World");
    }
}
