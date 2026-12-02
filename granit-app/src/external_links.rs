//! The one guard for links handed to the operating system's opener.
//!
//! The editor, the chat and the release-notes dialog open links found in
//! text, and none trusts the target: a note's links are cave content, a
//! reply's are written by the model and the notes come from the release
//! manifest, so a `file:` URL or an app's custom scheme must not reach the
//! opener. Only web and mail addresses pass. The same check decides whether
//! a selection is a URL for "Insert link", so what the editor links as a URL
//! and what it opens cannot drift apart.

use gpui::App;
use log::warn;

/// The schemes that may be opened, lowercase.
const SCHEMES: [&str; 3] = ["http://", "https://", "mailto:"];

/// Whether `url` is a web or mail address the opener may receive: an
/// `http:`, `https:` or `mailto:` scheme (any case) with something after
/// it, and no whitespace or control characters.
pub fn is_external_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let allowed = SCHEMES
        .iter()
        .any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len());
    allowed && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Open `url` in the system browser or mail client when
/// [`is_external_url`] allows it; anything else is refused silently (a
/// log line, nothing on screen).
pub fn open(url: &str, cx: &mut App) {
    if is_external_url(url) {
        cx.open_url(url);
    } else {
        warn!("Not opening the link {url}");
    }
}

#[cfg(test)]
mod tests {
    use super::is_external_url;

    #[test]
    fn web_and_mail_urls_in_any_case_are_external() {
        assert!(is_external_url("https://example.com"));
        assert!(is_external_url("HTTP://example.com"));
        assert!(is_external_url("HTTPS://example.com"));
        assert!(is_external_url("mailto:a@b.c"));
    }

    #[test]
    fn other_schemes_and_malformed_urls_are_refused() {
        assert!(!is_external_url("file:///etc/passwd"));
        assert!(!is_external_url("FILE:///etc/passwd"));
        assert!(!is_external_url("javascript:alert(1)"));
        assert!(!is_external_url("vscode://open?file=x"));
        assert!(!is_external_url(" https://x"));
        assert!(!is_external_url("https://a b"));
        assert!(!is_external_url("https://"));
        assert!(!is_external_url("Volvo"));
    }
}
