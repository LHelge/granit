//! Reading a cookie from a request and writing the `Set-Cookie` values of
//! the web UI. Every cookie it sets is `HttpOnly`, `Secure` and
//! `SameSite=Lax`, and holds only URL-safe base64 values the server made.
//! Cookie names carry a `__Host-` or `__Secure-` prefix, so a sibling
//! subdomain cannot plant a cookie of the same name.

use axum::http::header::COOKIE;
use axum::http::HeaderMap;

/// The value of cookie `name` in the request's `Cookie` headers.
pub fn read(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_string())
}

/// A `Set-Cookie` value that stores `value` under `name` for `max_age_secs`.
pub fn set(name: &str, value: &str, path: &str, max_age_secs: i64) -> String {
    format!("{name}={value}; Path={path}; Max-Age={max_age_secs}; HttpOnly; Secure; SameSite=Lax")
}

/// A `Set-Cookie` value that removes cookie `name`.
pub fn remove(name: &str, path: &str) -> String {
    set(name, "", path, 0)
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn a_cookie_is_found_among_others_and_across_headers() {
        let mut headers = HeaderMap::new();
        headers.append(COOKIE, HeaderValue::from_static("a=1; theme=dark"));
        headers.append(
            COOKIE,
            HeaderValue::from_static("__Host-granit_session=abc=="),
        );
        assert_eq!(read(&headers, "theme").as_deref(), Some("dark"));
        assert_eq!(
            read(&headers, "__Host-granit_session").as_deref(),
            Some("abc==")
        );
        assert_eq!(read(&headers, "missing"), None);
    }

    #[test]
    fn a_set_cookie_is_http_only_secure_and_lax() {
        let value = set("name", "v", "/", 60);
        assert_eq!(
            value,
            "name=v; Path=/; Max-Age=60; HttpOnly; Secure; SameSite=Lax"
        );
        assert!(remove("name", "/").contains("Max-Age=0"));
    }
}
