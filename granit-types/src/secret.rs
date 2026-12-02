//! A string that must never be printed: an API key, a token or a passphrase.
//!
//! [`Secret`] serializes as the bare string it wraps, so a config file reads
//! and writes exactly as it would with a `String`. Its `Debug` prints
//! `[redacted]` and it has no `Display`, so a struct holding one can derive
//! `Debug` and a stray `{config:?}` shows no key. The value is read through
//! [`Secret::expose`], called only where the value is sent or used.

use std::fmt;

use serde::{Deserialize, Serialize};

/// An API key, token or passphrase. Never printed; read with [`Self::expose`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    /// The secret value, for the place that sends or uses it (or a settings
    /// field that shows it for editing). Never log it or put it in an error.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether there is no value: empty or only whitespace, which counts as
    /// not configured.
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl From<String> for Secret {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_value() {
        let secret = Secret::from("sk-very-secret".to_string());
        assert_eq!(format!("{secret:?}"), "[redacted]");
        assert_eq!(format!("{:?}", Some(secret)), "Some([redacted])");
    }

    #[test]
    fn serializes_as_the_bare_string() {
        let secret: Secret = serde_yml::from_str("sk-test").unwrap();
        assert_eq!(secret.expose(), "sk-test");
        assert_eq!(serde_yml::to_string(&secret).unwrap(), "sk-test");
    }

    #[test]
    fn whitespace_counts_as_empty() {
        assert!(Secret::default().is_empty());
        assert!(Secret::from("  ".to_string()).is_empty());
        assert!(!Secret::from("k".to_string()).is_empty());
    }
}
