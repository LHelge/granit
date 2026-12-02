//! Syntax highlighting of fenced code blocks on slides, on the server.
//!
//! A block whose language syntect's default syntaxes know (by name or file
//! extension, ignoring case: `rust`, `rs`, `python`, `js`, `sh`, …) is
//! parsed with them and written as `<span>`s with a small, fixed set of
//! token classes ([`Token`]), never syntect's scope names, so a template has
//! a stable contract. Text no token covers is left bare. The scopes map to
//! tokens by [`classify`]: a comment or string anywhere in the scope stack
//! wins (so the quotes of a string are the string's), otherwise the
//! innermost scope with a rule decides.
//!
//! The syntax set is loaded once, on the first highlighted block, and each
//! syntax compiles its regexes on first use (syntect's pure-Rust
//! `fancy-regex` backend).

use std::sync::LazyLock;

use syntect::easy::ScopeRegionIterator;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

use super::render::escape_html;

/// A code block longer than this many bytes is shown plain: a slide shows a
/// screenful, and a huge paste must not hold up a live update.
const MAX_HIGHLIGHT_BYTES: usize = 32 * 1024;

/// The token classes of highlighted code, the `class` of its `<span>`s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    /// Comments, their markers included.
    Comment,
    /// Keywords and storage words (`fn`, `let`, `pub`, `def`, `i32`, …).
    Keyword,
    /// String and character literals, quotes included.
    String,
    /// Numeric literals.
    Number,
    /// Function names, defined or called.
    Function,
    /// Type, class and trait names.
    Type,
    /// Other constants: `true`, `None`, `self`, escapes, named constants.
    Constant,
    /// Punctuation and operators.
    Punctuation,
}

impl Token {
    /// Every token, in the order the docs list them.
    #[cfg(test)]
    const ALL: [Token; 8] = [
        Token::Comment,
        Token::Keyword,
        Token::String,
        Token::Number,
        Token::Function,
        Token::Type,
        Token::Constant,
        Token::Punctuation,
    ];

    /// The CSS class of the token's spans.
    fn class(self) -> &'static str {
        match self {
            Token::Comment => "tok-comment",
            Token::Keyword => "tok-keyword",
            Token::String => "tok-string",
            Token::Number => "tok-number",
            Token::Function => "tok-function",
            Token::Type => "tok-type",
            Token::Constant => "tok-constant",
            Token::Punctuation => "tok-punctuation",
        }
    }
}

/// Scope prefixes and their tokens, most specific first. Comments and
/// strings are found separately (see [`classify`]).
const RULES: &[(&str, Token)] = &[
    ("keyword.operator.word", Token::Keyword),
    ("keyword.operator", Token::Punctuation),
    ("keyword", Token::Keyword),
    ("storage", Token::Keyword),
    ("entity.name.function", Token::Function),
    ("support.function", Token::Function),
    ("variable.function", Token::Function),
    ("entity.name.type", Token::Type),
    ("entity.name.class", Token::Type),
    ("entity.name.struct", Token::Type),
    ("entity.name.enum", Token::Type),
    ("entity.name.union", Token::Type),
    ("entity.name.trait", Token::Type),
    ("entity.name.interface", Token::Type),
    ("entity.other.inherited-class", Token::Type),
    ("support.type", Token::Type),
    ("support.class", Token::Type),
    ("constant.numeric", Token::Number),
    ("constant", Token::Constant),
    ("support.constant", Token::Constant),
    ("variable.language", Token::Constant),
    ("punctuation", Token::Punctuation),
];

/// syntect's default syntaxes (for lines with their endings).
static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

/// The parsed rules, and the comment and string prefixes.
struct Rules {
    comment: Scope,
    string: Scope,
    rules: Vec<(Scope, Token)>,
}

#[expect(
    clippy::expect_used,
    reason = "the scope names are the constants above, none with more atoms than a scope holds"
)]
static PARSED_RULES: LazyLock<Rules> = LazyLock::new(|| {
    let scope = |name: &str| Scope::new(name).expect("a valid scope");
    Rules {
        comment: scope("comment"),
        string: scope("string"),
        rules: RULES
            .iter()
            .map(|(name, token)| (scope(name), *token))
            .collect(),
    }
});

/// The syntax for a fenced block's language, `None` for one syntect does
/// not know (`mermaid`, an empty tag, a typo) or plain text.
fn syntax_for(lang: &str) -> Option<&'static SyntaxReference> {
    let lang = lang.trim();
    if lang.is_empty() {
        return None;
    }
    let syntaxes = &*SYNTAXES;
    syntaxes
        .find_syntax_by_token(lang)
        .filter(|syntax| syntax.name != "Plain Text")
}

/// Whether a fenced block in `lang` is highlighted.
pub(super) fn knows(lang: &str) -> bool {
    syntax_for(lang).is_some()
}

/// The token of a run of text whose scopes are `stack` (outermost first).
fn classify(stack: &[Scope]) -> Option<Token> {
    let rules = &*PARSED_RULES;
    let mut innermost = None;
    for scope in stack.iter().rev() {
        if rules.comment.is_prefix_of(*scope) {
            return Some(Token::Comment);
        }
        if rules.string.is_prefix_of(*scope) {
            return Some(Token::String);
        }
        if innermost.is_none() {
            innermost = rules
                .rules
                .iter()
                .find(|(prefix, _)| prefix.is_prefix_of(*scope))
                .map(|(_, token)| *token);
        }
    }
    innermost
}

/// The contents of `<code>` for a block of `code` in `lang`: HTML-escaped,
/// with token spans when the language is known, else plain escaped text.
pub(super) fn highlight(lang: &str, code: &str) -> String {
    match syntax_for(lang) {
        Some(syntax) if code.len() <= MAX_HIGHLIGHT_BYTES => {
            spans(syntax, code).unwrap_or_else(|| escape_html(code))
        }
        _ => escape_html(code),
    }
}

/// Write `code` as token spans; `None` when syntect fails on it.
fn spans(syntax: &SyntaxReference, code: &str) -> Option<String> {
    let mut out = String::with_capacity(code.len() * 2);
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    // Adjacent runs of one token share a span.
    let mut run: Option<Token> = None;
    let mut text = String::new();
    let flush = |out: &mut String, token: Option<Token>, text: &mut String| {
        if text.is_empty() {
            return;
        }
        match token {
            Some(token) => {
                out.push_str("<span class=\"");
                out.push_str(token.class());
                out.push_str("\">");
                out.push_str(&escape_html(text));
                out.push_str("</span>");
            }
            None => out.push_str(&escape_html(text)),
        }
        text.clear();
    };
    for line in LinesWithEndings::from(code) {
        let ops = state.parse_line(line, &SYNTAXES).ok()?;
        for (region, op) in ScopeRegionIterator::new(&ops, line) {
            stack.apply(op).ok()?;
            if region.is_empty() {
                continue;
            }
            let token = classify(stack.as_slice());
            if token != run {
                flush(&mut out, run, &mut text);
                run = token;
            }
            text.push_str(region);
        }
    }
    flush(&mut out, run, &mut text);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The (class, text) pairs of the spans in `html`.
    fn tokens(html: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut rest = html;
        while let Some(start) = rest.find("<span class=\"") {
            rest = &rest[start + 13..];
            let class_end = rest.find('"').unwrap();
            let class = rest[..class_end].to_string();
            rest = &rest[class_end + 2..];
            let end = rest.find("</span>").unwrap();
            out.push((class, rest[..end].to_string()));
            rest = &rest[end + 7..];
        }
        out
    }

    fn has(html: &str, class: &str, text: &str) -> bool {
        tokens(html)
            .iter()
            .any(|(c, t)| c == class && t.contains(text))
    }

    #[test]
    fn rust_code_is_split_into_documented_token_classes() {
        let html = highlight(
            "rust",
            "// say hi\nfn main() {\n    let n: u32 = 42;\n    println!(\"hi {n}\");\n    let s = String::new();\n}\n",
        );
        assert!(has(&html, "tok-comment", "// say hi"), "{html}");
        assert!(has(&html, "tok-keyword", "fn"), "{html}");
        assert!(has(&html, "tok-keyword", "let"), "{html}");
        assert!(has(&html, "tok-function", "main"), "{html}");
        assert!(has(&html, "tok-number", "42"), "{html}");
        assert!(has(&html, "tok-string", "&quot;hi"), "{html}");
        assert!(has(&html, "tok-type", "String"), "{html}");
        assert!(has(&html, "tok-punctuation", ";"), "{html}");
        // Every class used is one of the documented ones.
        let classes: Vec<&str> = Token::ALL.iter().map(|t| t.class()).collect();
        for (class, _) in tokens(&html) {
            assert!(classes.contains(&class.as_str()), "{class}");
        }
        // The text is all there, in order.
        let text: String = html
            .split('<')
            .map(|part| part.split_once('>').map_or(part, |(_, t)| t))
            .collect();
        assert!(text.starts_with("// say hi\nfn main() {"), "{text}");
    }

    #[test]
    fn every_token_is_coloured_by_its_property_in_the_components_layer() {
        let css = include_str!("presentation.css");
        let start = css
            .find("@layer granit-components {")
            .expect("components layer");
        let layer = &css[start..start + css[start..].find("\n}\n").expect("layer end")];
        for token in Token::ALL {
            let name = token.class().trim_start_matches("tok-");
            assert!(
                layer.contains(&format!(
                    ".slide .tok-{name} {{\n    color: var(--code-{name});"
                )),
                "{name}"
            );
            assert!(
                layer.contains(&format!("--code-{name}: ")),
                "{name} has a default"
            );
        }
    }

    #[test]
    fn languages_are_known_by_name_and_extension() {
        for lang in [
            "rust",
            "rs",
            "Rust",
            "python",
            "py",
            "js",
            "javascript",
            "sh",
            "bash",
            "json",
            "yaml",
            "c",
            "go",
        ] {
            assert!(knows(lang), "{lang}");
        }
        for lang in ["", " ", "mermaid", "nosuchlang", "txt", "text"] {
            assert!(!knows(lang), "{lang:?}");
        }
        let html = highlight("python", "def f(x):\n    return None  # nothing\n");
        assert!(has(&html, "tok-keyword", "def"), "{html}");
        assert!(has(&html, "tok-function", "f"), "{html}");
        assert!(has(&html, "tok-constant", "None"), "{html}");
        assert!(has(&html, "tok-comment", "# nothing"), "{html}");
    }

    #[test]
    fn unknown_language_and_too_long_blocks_are_plain() {
        assert_eq!(highlight("mermaid", "A --> B\n"), "A --&gt; B\n");
        let long = "let x = 1;\n".repeat(MAX_HIGHLIGHT_BYTES / 10);
        assert!(!highlight("rust", &long).contains("<span"));
    }

    #[test]
    fn html_inside_tokens_is_escaped() {
        let html = highlight(
            "rust",
            "// <script>alert(1)</script> & co\nlet s = \"<b>\";\nif a < b && c > d {}\n",
        );
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("<b>"), "{html}");
        assert!(
            has(
                &html,
                "tok-comment",
                "&lt;script&gt;alert(1)&lt;/script&gt; &amp; co"
            ),
            "{html}"
        );
        assert!(has(&html, "tok-string", "&quot;&lt;b&gt;&quot;"), "{html}");
        assert!(
            html.contains("&lt;") && html.contains("&amp;&amp;"),
            "{html}"
        );
        // Only our own spans are markup.
        assert_eq!(
            html.matches('<').count(),
            html.matches("<span class=\"tok-").count() + html.matches("</span>").count()
        );
    }
}
