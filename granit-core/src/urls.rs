//! URLs of the `granit://` custom URI scheme, and the path encoding the
//! presentation server's URLs share with them.
//!
//! Rendered markdown (`Markdown::render`, the clipboard export) links note
//! images through `granit://` cave URLs. Serving them was the Tauri app's
//! job; the GPUI app serves none of them (it reads note images from disk
//! itself), and this module only builds them. The presentation page does not
//! use them: the presentation server ([`crate::present`]) links its images
//! and template CSS as http URLs of its own routes.
//!
//! The one route is the first path segment `cave/<path>`: any file under the
//! cave root.
//!
//! Platforms spell custom schemes differently: macOS and Linux use
//! `granit://localhost/cave/a.png`, while WebView2 on Windows (and Android)
//! maps custom schemes to `http://granit.localhost/cave/a.png`. [`base_url`]
//! hides that difference.

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

/// Scheme name the host registers.
pub const SCHEME: &str = "granit";

/// First path segment of the route serving files from the cave root.
pub const ROUTE_CAVE: &str = "cave";

/// Origin the webview uses for scheme URLs, with a trailing slash.
pub fn base_url() -> &'static str {
    if cfg!(any(windows, target_os = "android")) {
        "http://granit.localhost/"
    } else {
        "granit://localhost/"
    }
}

/// URL serving the file at `relative` (forward-slash path under the cave root).
pub fn cave_file_url(relative: &str) -> String {
    route_url(ROUTE_CAVE, relative)
}

/// Characters percent-encoded inside a path segment: everything except the
/// RFC 3986 unreserved set.
const SEGMENT_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// One path segment, percent-encoded (everything but the unreserved set).
pub fn encode_segment(segment: &str) -> String {
    utf8_percent_encode(segment, SEGMENT_ENCODE_SET).to_string()
}

/// A forward-slash path with each segment percent-encoded and empty
/// segments dropped, joined with `/` and without a leading one.
pub fn encode_path(relative: &str) -> String {
    relative
        .split('/')
        .filter(|s| !s.is_empty())
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

/// URL of `relative` under `route`, each path segment percent-encoded.
pub fn route_url(route: &str, relative: &str) -> String {
    let mut url = String::from(base_url());
    url.push_str(route);
    let path = encode_path(relative);
    if !path.is_empty() {
        url.push('/');
        url.push_str(&path);
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cave_file_url_encodes_segments() {
        let url = cave_file_url("sub/pic ture#1.jpg");
        assert_eq!(url, format!("{}cave/sub/pic%20ture%231.jpg", base_url()));
    }

    #[test]
    fn test_route_url_drops_empty_segments() {
        assert_eq!(
            cave_file_url("/a//b.png"),
            format!("{}cave/a/b.png", base_url())
        );
    }

    #[test]
    fn test_encode_path() {
        assert_eq!(encode_path("a b/ö:c.png"), "a%20b/%C3%B6%3Ac.png");
        assert_eq!(encode_path("/x//y/"), "x/y");
        assert_eq!(encode_path(""), "");
    }
}
