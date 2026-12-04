//! [`Secret`]: a string that must never reach a log or an error message.

/// A secret value: the OAuth app's client secret, or a new API key's token
/// on its way to the one page that shows it. Its `Debug` prints
/// `[redacted]` and it has no `Display`, so a struct holding one can derive
/// `Debug` and be logged without it; the value is read through
/// [`Secret::expose`], at the place that sends or shows it.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(secret: String) -> Self {
        Self(secret)
    }

    /// The secret itself.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_output_hides_the_value() {
        let printed = format!("{:?}", Secret::new("s3cr3t-value".into()));
        assert!(!printed.contains("s3cr3t-value"));
        assert!(printed.contains("[redacted]"));
    }
}
