pub fn build_link_headers(
    resource_uri: &str,
    base_url: &str,
    is_container: bool,
) -> Vec<(String, String)> {
    let mut headers = Vec::new();

    let resource_path = resource_uri
        .strip_prefix(&format!("{}/", base_url))
        .unwrap_or(resource_uri);
    let resource_path = format!("/{}", resource_path);

    headers.push((
        "Link".to_string(),
        format!("<{}.linkset>; rel=\"linkset\"", resource_path),
    ));

    let owner = extract_owner(&resource_path);
    let root_container_path = format!("/{}/", owner);
    if resource_path != root_container_path {
        let parent_path = extract_parent_path(&resource_path);
        headers.push(("Link".to_string(), format!("<{}>; rel=\"up\"", parent_path)));
    }

    let owner = extract_owner(&resource_path);
    let storage_path = format!("/{}/.storage", owner);
    headers.push((
        "Link".to_string(),
        format!(
            "<{}>; rel=\"https://www.w3.org/ns/lws#storageDescription\"",
            storage_path
        ),
    ));

    if is_container {
        headers.push((
            "Link".to_string(),
            "<https://www.w3.org/ns/lws#Container>; rel=\"type\"".to_string(),
        ));
    } else {
        headers.push((
            "Link".to_string(),
            "<https://www.w3.org/ns/lws#DataResource>; rel=\"type\"".to_string(),
        ));
    }

    headers
}

fn extract_parent_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if let Some(last_slash) = trimmed.rfind('/') {
        if last_slash == 0 {
            "/".to_string()
        } else {
            format!("{}/", &trimmed[..last_slash])
        }
    } else {
        "/".to_string()
    }
}

fn extract_owner(path: &str) -> String {
    let path = path.trim_start_matches('/');
    if let Some(slash_pos) = path.find('/') {
        path[..slash_pos].to_string()
    } else {
        path.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_link_headers_container() {
        let headers = build_link_headers(
            "https://tudor.example.com/alice/porter/",
            "https://tudor.example.com",
            true,
        );

        assert!(
            headers
                .iter()
                .any(|(k, v)| k == "Link" && v == "</alice/porter/.linkset>; rel=\"linkset\"")
        );
        assert!(
            headers
                .iter()
                .any(|(k, v)| k == "Link" && v == "</alice/>; rel=\"up\"")
        );
        assert!(headers.iter().any(|(k, v)| k == "Link"
            && v == "</alice/.storage>; rel=\"https://www.w3.org/ns/lws#storageDescription\""));
        assert!(headers.iter().any(
            |(k, v)| k == "Link" && v == "<https://www.w3.org/ns/lws#Container>; rel=\"type\""
        ));
    }

    #[test]
    fn test_build_link_headers_resource() {
        let headers = build_link_headers(
            "https://tudor.example.com/alice/config.json",
            "https://tudor.example.com",
            false,
        );

        assert!(
            headers
                .iter()
                .any(|(k, v)| k == "Link" && v == "</alice/config.json.linkset>; rel=\"linkset\"")
        );
        assert!(
            headers
                .iter()
                .any(|(k, v)| k == "Link" && v == "</alice/>; rel=\"up\"")
        );
        assert!(headers.iter().any(|(k, v)| k == "Link"
            && v == "</alice/.storage>; rel=\"https://www.w3.org/ns/lws#storageDescription\""));
        assert!(
            headers.iter().any(|(k, v)| k == "Link"
                && v == "<https://www.w3.org/ns/lws#DataResource>; rel=\"type\"")
        );
    }

    #[test]
    fn test_build_link_headers_root() {
        let headers = build_link_headers(
            "https://tudor.example.com/alice/",
            "https://tudor.example.com",
            true,
        );

        assert!(
            !headers
                .iter()
                .any(|(k, v)| k == "Link" && v.contains("rel=\"up\""))
        );
    }

    #[test]
    fn test_extract_parent_path() {
        assert_eq!(extract_parent_path("/alice/file.txt"), "/alice/");
        assert_eq!(
            extract_parent_path("/alice/porter/config.json"),
            "/alice/porter/"
        );
        assert_eq!(extract_parent_path("/alice/"), "/");
        assert_eq!(extract_parent_path("/file.txt"), "/");
    }

    #[test]
    fn test_extract_owner() {
        assert_eq!(extract_owner("/alice/porter/"), "alice");
        assert_eq!(extract_owner("/alice/"), "alice");
        assert_eq!(extract_owner("/alice"), "alice");
        assert_eq!(extract_owner("/bob/file.txt"), "bob");
    }
}
