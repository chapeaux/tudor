#[allow(dead_code)]
pub const LWS: &str = "https://www.w3.org/ns/lws#";
#[allow(dead_code)]
pub const ACL: &str = "http://www.w3.org/ns/auth/acl#";
#[allow(dead_code)]
pub const CID: &str = "https://www.w3.org/ns/cid/v1#";
#[allow(dead_code)]
pub const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
#[allow(dead_code)]
pub const XSD: &str = "http://www.w3.org/2001/XMLSchema#";
#[allow(dead_code)]
pub const DCTERMS: &str = "http://purl.org/dc/terms/";
#[allow(dead_code)]
pub const FOAF: &str = "http://xmlns.com/foaf/0.1/";

#[allow(dead_code)]
pub fn prefixes() -> String {
    format!(
        "PREFIX lws: <{}>\n\
         PREFIX acl: <{}>\n\
         PREFIX cid: <{}>\n\
         PREFIX rdf: <{}>\n\
         PREFIX xsd: <{}>\n\
         PREFIX dcterms: <{}>\n\
         PREFIX foaf: <{}>\n",
        LWS, ACL, CID, RDF, XSD, DCTERMS, FOAF
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_prefix_block() {
        let block = prefixes();
        assert!(block.contains("PREFIX lws:"));
        assert!(block.contains("PREFIX acl:"));
        assert!(block.contains("PREFIX cid:"));
        assert!(block.ends_with('\n'));
    }
}
