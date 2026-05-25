use crate::sparql::{SparqlClient, SparqlError, prefixes};
use std::sync::Arc;
use thiserror::Error;

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    Read,
    Write,
    Append,
    Control,
}

impl AccessMode {
    #[allow(dead_code)]
    fn to_acl_uri(self) -> &'static str {
        match self {
            AccessMode::Read => "http://www.w3.org/ns/auth/acl#Read",
            AccessMode::Write => "http://www.w3.org/ns/auth/acl#Write",
            AccessMode::Append => "http://www.w3.org/ns/auth/acl#Append",
            AccessMode::Control => "http://www.w3.org/ns/auth/acl#Control",
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Error)]
pub enum WacError {
    #[error("SPARQL query failed: {0}")]
    Sparql(#[from] SparqlError),

    #[error("Invalid resource URI: {0}")]
    InvalidUri(String),
}

pub struct WacEngine {
    #[allow(dead_code)]
    sparql: Arc<dyn SparqlClient>,
}

impl WacEngine {
    pub fn new(sparql: Arc<dyn SparqlClient>) -> Self {
        Self { sparql }
    }

    #[allow(dead_code)]
    pub async fn check_access(
        &self,
        agent_cid: Option<&str>,
        resource_uri: &str,
        owner_sub: &str,
        mode: AccessMode,
    ) -> Result<bool, WacError> {
        let user_graph = format!("urn:lws:user:{}", owner_sub);

        if self
            .check_direct_access(&user_graph, agent_cid, resource_uri, mode)
            .await?
        {
            tracing::debug!(
                "WAC: direct access granted for agent={:?}, resource={}, mode={:?}",
                agent_cid,
                resource_uri,
                mode
            );
            return Ok(true);
        }

        let mut current_uri = resource_uri.to_string();
        let mut depth = 0;
        const MAX_DEPTH: u32 = 20;

        loop {
            let parent = match parent_container_uri(&current_uri) {
                Some(p) => p,
                None => {
                    tracing::debug!(
                        "WAC: no parent container for {}, access denied",
                        current_uri
                    );
                    return Ok(false);
                }
            };

            depth += 1;
            if depth > MAX_DEPTH {
                tracing::warn!(
                    "WAC: max inheritance depth {} exceeded for resource {}",
                    MAX_DEPTH,
                    resource_uri
                );
                return Ok(false);
            }

            if self
                .check_default_access(&user_graph, agent_cid, &parent, mode)
                .await?
            {
                tracing::debug!(
                    "WAC: inherited access granted from container={}, agent={:?}, resource={}, mode={:?}",
                    parent,
                    agent_cid,
                    resource_uri,
                    mode
                );
                return Ok(true);
            }

            current_uri = parent;
        }
    }

    async fn check_direct_access(
        &self,
        user_graph: &str,
        agent_cid: Option<&str>,
        resource_uri: &str,
        mode: AccessMode,
    ) -> Result<bool, WacError> {
        let agent_clause = build_agent_clause(agent_cid);
        let mode_uri = mode.to_acl_uri();

        let query = format!(
            "{}\nASK {{\n  GRAPH <{user_graph}> {{\n    ?auth a acl:Authorization ;\n      acl:accessTo <{resource_uri}> ;\n      acl:mode <{mode_uri}> .\n    {agent_clause}\n  }}\n}}",
            prefixes(),
            user_graph = user_graph,
            resource_uri = resource_uri,
            mode_uri = mode_uri,
            agent_clause = agent_clause
        );

        self.sparql.ask(&query).await.map_err(WacError::from)
    }

    async fn check_default_access(
        &self,
        user_graph: &str,
        agent_cid: Option<&str>,
        container_uri: &str,
        mode: AccessMode,
    ) -> Result<bool, WacError> {
        let agent_clause = build_agent_clause(agent_cid);
        let mode_uri = mode.to_acl_uri();

        let query = format!(
            "{}\nASK {{\n  GRAPH <{user_graph}> {{\n    ?auth a acl:Authorization ;\n      acl:default <{container_uri}> ;\n      acl:mode <{mode_uri}> .\n    {agent_clause}\n  }}\n}}",
            prefixes(),
            user_graph = user_graph,
            container_uri = container_uri,
            mode_uri = mode_uri,
            agent_clause = agent_clause
        );

        self.sparql.ask(&query).await.map_err(WacError::from)
    }
}

#[allow(dead_code)]
fn build_agent_clause(agent_cid: Option<&str>) -> String {
    match agent_cid {
        Some(cid) => format!(
            "{{\n      ?auth acl:agent <{cid}> .\n    }} UNION {{\n      ?auth acl:agentClass acl:AuthenticatedAgent .\n    }} UNION {{\n      ?auth acl:agentClass <http://xmlns.com/foaf/0.1/Agent> .\n    }}",
            cid = cid
        ),
        None => "?auth acl:agentClass <http://xmlns.com/foaf/0.1/Agent> .".to_string(),
    }
}

#[allow(dead_code)]
fn parent_container_uri(resource_uri: &str) -> Option<String> {
    let normalized = resource_uri.strip_suffix('/').unwrap_or(resource_uri);

    let last_slash = normalized.rfind('/')?;

    let parent = &normalized[..last_slash + 1];

    if parent.ends_with("://") || parent == "/" {
        return None;
    }

    Some(parent.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sparql::SparqlResult;
    use async_trait::async_trait;
    use std::collections::HashMap;

    struct MockSparqlClient {
        ask_responses: HashMap<String, bool>,
    }

    impl MockSparqlClient {
        fn new() -> Self {
            Self {
                ask_responses: HashMap::new(),
            }
        }

        fn with_ask_response(mut self, query_fragment: &str, result: bool) -> Self {
            self.ask_responses
                .insert(query_fragment.to_string(), result);
            self
        }
    }

    #[async_trait]
    impl SparqlClient for MockSparqlClient {
        async fn query(&self, _sparql: &str) -> Result<SparqlResult, SparqlError> {
            Ok(SparqlResult {
                head: None,
                results: None,
                boolean: None,
            })
        }

        async fn update(&self, _sparql: &str) -> Result<(), SparqlError> {
            Ok(())
        }

        async fn ask(&self, sparql: &str) -> Result<bool, SparqlError> {
            for (fragment, result) in &self.ask_responses {
                if sparql.contains(fragment) {
                    return Ok(*result);
                }
            }
            Ok(false)
        }
    }

    #[test]
    fn test_parent_container_uri() {
        assert_eq!(
            parent_container_uri("https://tudor.example.com/alice/data/file.txt"),
            Some("https://tudor.example.com/alice/data/".to_string())
        );

        assert_eq!(
            parent_container_uri("https://tudor.example.com/alice/data/"),
            Some("https://tudor.example.com/alice/".to_string())
        );

        assert_eq!(
            parent_container_uri("https://tudor.example.com/alice/"),
            Some("https://tudor.example.com/".to_string())
        );

        assert_eq!(parent_container_uri("https://tudor.example.com/"), None);
    }

    #[test]
    fn test_access_mode_to_acl_uri() {
        assert_eq!(
            AccessMode::Read.to_acl_uri(),
            "http://www.w3.org/ns/auth/acl#Read"
        );
        assert_eq!(
            AccessMode::Write.to_acl_uri(),
            "http://www.w3.org/ns/auth/acl#Write"
        );
        assert_eq!(
            AccessMode::Append.to_acl_uri(),
            "http://www.w3.org/ns/auth/acl#Append"
        );
        assert_eq!(
            AccessMode::Control.to_acl_uri(),
            "http://www.w3.org/ns/auth/acl#Control"
        );
    }

    #[tokio::test]
    async fn test_direct_access_granted() {
        let client = Arc::new(MockSparqlClient::new().with_ask_response("acl:accessTo", true));

        let engine = WacEngine::new(client);

        let result = engine
            .check_access(
                Some("https://tudor.example.com/id/alice-uuid"),
                "https://tudor.example.com/alice/data/file.txt",
                "alice-uuid",
                AccessMode::Read,
            )
            .await;

        assert!(result.is_ok());
        assert!(result.unwrap());
    }

    #[tokio::test]
    async fn test_container_inheritance() {
        let client = Arc::new(MockSparqlClient::new().with_ask_response("acl:default", true));

        let engine = WacEngine::new(client);

        let result = engine
            .check_access(
                Some("https://tudor.example.com/id/alice-uuid"),
                "https://tudor.example.com/alice/data/file.txt",
                "alice-uuid",
                AccessMode::Read,
            )
            .await;

        assert!(result.is_ok());
        assert!(result.unwrap());
    }

    #[tokio::test]
    async fn test_access_denied_no_acl() {
        let client = Arc::new(MockSparqlClient::new());

        let engine = WacEngine::new(client);

        let result = engine
            .check_access(
                Some("https://tudor.example.com/id/bob-uuid"),
                "https://tudor.example.com/alice/data/file.txt",
                "alice-uuid",
                AccessMode::Write,
            )
            .await;

        assert!(result.is_ok());
        assert!(!result.unwrap());
    }

    #[tokio::test]
    async fn test_public_access() {
        let client = Arc::new(MockSparqlClient::new().with_ask_response("foaf/0.1/Agent", true));

        let engine = WacEngine::new(client);

        let result = engine
            .check_access(
                None,
                "https://tudor.example.com/alice/profile/card",
                "alice-uuid",
                AccessMode::Read,
            )
            .await;

        assert!(result.is_ok());
        assert!(result.unwrap());
    }

    #[tokio::test]
    async fn test_authenticated_agent() {
        let client =
            Arc::new(MockSparqlClient::new().with_ask_response("acl:AuthenticatedAgent", true));

        let engine = WacEngine::new(client);

        let result = engine
            .check_access(
                Some("https://tudor.example.com/id/bob-uuid"),
                "https://tudor.example.com/alice/profile/card",
                "alice-uuid",
                AccessMode::Read,
            )
            .await;

        assert!(result.is_ok());
        assert!(result.unwrap());
    }
}
