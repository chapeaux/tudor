use crate::sparql::{SparqlClient, SparqlError, prefixes};
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProvisionError {
    #[error("SPARQL query failed: {0}")]
    Sparql(#[from] SparqlError),
}

pub struct Provisioner {
    sparql: Arc<dyn SparqlClient>,
    tudor_base_url: String,
}

impl Provisioner {
    pub fn new(sparql: Arc<dyn SparqlClient>, tudor_base_url: String) -> Self {
        Self {
            sparql,
            tudor_base_url,
        }
    }

    pub async fn is_provisioned(&self, sub: &str) -> Result<bool, ProvisionError> {
        let cid_uri = format!("{}/id/{}", self.tudor_base_url, sub);

        let query = format!(
            "{}\nASK {{\n  GRAPH <urn:lws:system> {{\n    <{}> a cid:ControlledIdentifierDocument\n  }}\n}}",
            prefixes(),
            cid_uri
        );

        self.sparql.ask(&query).await.map_err(ProvisionError::from)
    }

    pub async fn provision_user(
        &self,
        sub: &str,
        username: &str,
        issuer: &str,
    ) -> Result<(), ProvisionError> {
        let cid_uri = format!("{}/id/{}", self.tudor_base_url, sub);
        let root_container_uri = format!("{}/{}/", self.tudor_base_url, sub);
        let profile_container_uri = format!("{}profile/", root_container_uri);
        let data_container_uri = format!("{}data/", root_container_uri);

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let user_graph = format!("urn:lws:user:{}", sub);

        let update = format!(
            "{}\nINSERT DATA {{\n  GRAPH <urn:lws:system> {{\n    <{cid_uri}> a cid:ControlledIdentifierDocument ;\n      cid:service _:svc .\n    _:svc a lws:OpenIdProvider ;\n      cid:serviceEndpoint <{issuer}> .\n    <{root_container_uri}> a lws:StoragePod .\n  }}\n  GRAPH <{user_graph}> {{\n    <{root_container_uri}> a lws:Container ;\n      dcterms:created \"{now}\"^^xsd:dateTime ;\n      dcterms:modified \"{now}\"^^xsd:dateTime ;\n      lws:contains <{profile_container_uri}> ;\n      lws:contains <{data_container_uri}> .\n    \n    <{profile_container_uri}> a lws:Container ;\n      dcterms:created \"{now}\"^^xsd:dateTime ;\n      dcterms:modified \"{now}\"^^xsd:dateTime .\n    \n    <{data_container_uri}> a lws:Container ;\n      dcterms:created \"{now}\"^^xsd:dateTime ;\n      dcterms:modified \"{now}\"^^xsd:dateTime .\n    \n    _:rootAcl a acl:Authorization ;\n      acl:agent <{cid_uri}> ;\n      acl:accessTo <{root_container_uri}> ;\n      acl:mode acl:Read ;\n      acl:mode acl:Write ;\n      acl:mode acl:Control .\n    \n    _:profileAcl a acl:Authorization ;\n      acl:agentClass acl:AuthenticatedAgent ;\n      acl:accessTo <{profile_container_uri}> ;\n      acl:mode acl:Read .\n  }}\n}}",
            prefixes(),
            cid_uri = cid_uri,
            issuer = issuer,
            root_container_uri = root_container_uri,
            user_graph = user_graph,
            now = now,
            profile_container_uri = profile_container_uri,
            data_container_uri = data_container_uri,
        );

        self.sparql
            .update(&update)
            .await
            .map_err(ProvisionError::from)?;

        tracing::info!(
            "Provisioned user: sub={}, username={}, root={}",
            sub,
            username,
            root_container_uri
        );

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sparql::SparqlResult;
    use async_trait::async_trait;

    struct MockSparqlClient {
        provisioned: bool,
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

        async fn ask(&self, _sparql: &str) -> Result<bool, SparqlError> {
            Ok(self.provisioned)
        }
    }

    #[tokio::test]
    async fn test_is_provisioned_true() {
        let client = Arc::new(MockSparqlClient { provisioned: true });
        let provisioner = Provisioner::new(client, "https://tudor.example.com".to_string());

        let result = provisioner
            .is_provisioned("2e861637-72ae-4686-8320-bae8325cbc9f")
            .await;

        assert!(result.is_ok());
        assert!(result.unwrap());
    }

    #[tokio::test]
    async fn test_is_provisioned_false() {
        let client = Arc::new(MockSparqlClient { provisioned: false });
        let provisioner = Provisioner::new(client, "https://tudor.example.com".to_string());

        let result = provisioner.is_provisioned("new-user-uuid").await;

        assert!(result.is_ok());
        assert!(!result.unwrap());
    }

    #[tokio::test]
    async fn test_provision_user() {
        let client = Arc::new(MockSparqlClient { provisioned: false });
        let provisioner = Provisioner::new(client, "https://tudor.example.com".to_string());

        let result = provisioner
            .provision_user(
                "2e861637-72ae-4686-8320-bae8325cbc9f",
                "alice",
                "https://keycloak.example.com/realms/employees",
            )
            .await;

        assert!(result.is_ok());
    }
}
