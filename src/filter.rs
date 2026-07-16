//! CEL filter expressions for `GET /api/v1/memos?filter=<CEL>`.
//!
//! Memos v0.29.1 filters memos with a CEL expression (the same grammar the
//! server uses for saved Shortcuts), not ad-hoc query params. This module is the
//! single place that builds those expressions, so search and tag filtering share
//! one escaping-and-syntax path. It is pure (no GTK, no HTTP) and unit-tested.
//!
//! Supported today:
//! * full-text search — `content.contains("term")`
//! * tag filter — `tag in ["name"]`
//!
//! Predicates combine with `&&`. An empty search/tag yields no predicate (so the
//! whole filter is `None` and the list is unfiltered).

/// A memo list filter, built from an optional search term and tag. Render it to
/// a CEL string with [`MemoFilter::to_cel`]; `None` means "no filter".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoFilter {
    /// Free-text search over memo content (trimmed; empty = no search).
    pub search: String,
    /// Exact tag to match (without the leading `#`; empty = no tag filter).
    pub tag: String,
}

impl MemoFilter {
    /// True when no predicate would be produced (the list is unfiltered).
    pub fn is_empty(&self) -> bool {
        self.search.trim().is_empty() && self.tag.trim().is_empty()
    }

    /// Render to a CEL expression, or `None` when empty. Predicates are ANDed.
    pub fn to_cel(&self) -> Option<String> {
        let mut predicates: Vec<String> = Vec::new();

        let search = self.search.trim();
        if !search.is_empty() {
            predicates.push(format!("content.contains({})", cel_string(search)));
        }

        let tag = self.tag.trim();
        if !tag.is_empty() {
            predicates.push(format!("tag in [{}]", cel_string(tag)));
        }

        if predicates.is_empty() {
            None
        } else {
            Some(predicates.join(" && "))
        }
    }
}

/// Quote and escape a string as a CEL string literal (double-quoted). CEL uses
/// C-style escapes, so a backslash and a double quote must be escaped.
fn cel_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_filter_is_none() {
        assert!(MemoFilter::default().is_empty());
        assert_eq!(MemoFilter::default().to_cel(), None);
        // Whitespace-only is still empty.
        assert_eq!(
            MemoFilter {
                search: "   ".into(),
                tag: "".into(),
            }
            .to_cel(),
            None
        );
    }

    #[test]
    fn search_builds_content_contains() {
        assert_eq!(
            MemoFilter {
                search: "hello".into(),
                tag: "".into(),
            }
            .to_cel()
            .as_deref(),
            Some(r#"content.contains("hello")"#)
        );
    }

    #[test]
    fn search_is_trimmed() {
        assert_eq!(
            MemoFilter {
                search: "  hi  ".into(),
                tag: "".into(),
            }
            .to_cel()
            .as_deref(),
            Some(r#"content.contains("hi")"#)
        );
    }

    #[test]
    fn tag_builds_tag_in_list() {
        assert_eq!(
            MemoFilter {
                search: "".into(),
                tag: "work".into(),
            }
            .to_cel()
            .as_deref(),
            Some(r#"tag in ["work"]"#)
        );
    }

    #[test]
    fn search_and_tag_are_anded() {
        assert_eq!(
            MemoFilter {
                search: "notes".into(),
                tag: "work".into(),
            }
            .to_cel()
            .as_deref(),
            Some(r#"content.contains("notes") && tag in ["work"]"#)
        );
    }

    #[test]
    fn cel_string_escapes_quotes_and_backslashes() {
        // A search term with a quote or backslash must not break out of the
        // CEL string literal.
        assert_eq!(cel_string(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(cel_string("line\tend"), r#""line\tend""#);
    }

    #[test]
    fn tag_with_quote_stays_quoted() {
        // A tag name is escaped like any other CEL literal.
        assert_eq!(
            MemoFilter {
                search: "".into(),
                tag: r#"a"b"#.into(),
            }
            .to_cel()
            .as_deref(),
            Some(r#"tag in ["a\"b"]"#)
        );
    }

    #[test]
    fn injection_attempt_stays_quoted() {
        // `") || true || ("` must remain a single literal, not code.
        let f = MemoFilter {
            search: r#"") || true || ("#.into(),
            tag: "".into(),
        };
        assert_eq!(
            f.to_cel().as_deref(),
            Some(r#"content.contains("\") || true || (")"#)
        );
    }
}
