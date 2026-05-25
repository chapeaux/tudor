use axum::http::StatusCode;
use sha2::{Digest, Sha256};

pub fn generate_etag(content: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content);
    let result = hasher.finalize();
    format!("{:x}", result)[..16].to_string()
}

#[allow(dead_code)]
pub fn check_if_match(request_etag: Option<&str>, current_etag: &str) -> Result<(), StatusCode> {
    if let Some(req_etag) = request_etag {
        let normalized_request = req_etag.trim_matches('"');
        let normalized_current = current_etag.trim_matches('"');

        if normalized_request != normalized_current {
            return Err(StatusCode::PRECONDITION_FAILED);
        }
    }
    Ok(())
}

pub fn check_if_none_match(request_etag: Option<&str>, current_etag: &str) -> bool {
    if let Some(req_etag) = request_etag {
        let normalized_request = req_etag.trim_matches('"');
        let normalized_current = current_etag.trim_matches('"');

        normalized_request == normalized_current
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_etag() {
        let data = b"hello world";
        let etag = generate_etag(data);
        assert_eq!(etag.len(), 16);

        let data2 = b"hello world";
        let etag2 = generate_etag(data2);
        assert_eq!(etag, etag2);

        let data3 = b"different";
        let etag3 = generate_etag(data3);
        assert_ne!(etag, etag3);
    }

    #[test]
    fn test_check_if_match() {
        assert!(check_if_match(None, "abc123").is_ok());
        assert!(check_if_match(Some("abc123"), "abc123").is_ok());
        assert!(check_if_match(Some("\"abc123\""), "abc123").is_ok());
        assert!(check_if_match(Some("abc123"), "\"abc123\"").is_ok());
        assert!(check_if_match(Some("\"abc123\""), "\"abc123\"").is_ok());

        let result = check_if_match(Some("abc123"), "xyz789");
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), StatusCode::PRECONDITION_FAILED);
    }

    #[test]
    fn test_check_if_none_match() {
        assert!(!check_if_none_match(None, "abc123"));
        assert!(check_if_none_match(Some("abc123"), "abc123"));
        assert!(check_if_none_match(Some("\"abc123\""), "abc123"));
        assert!(check_if_none_match(Some("abc123"), "\"abc123\""));
        assert!(check_if_none_match(Some("\"abc123\""), "\"abc123\""));
        assert!(!check_if_none_match(Some("abc123"), "xyz789"));
    }
}
