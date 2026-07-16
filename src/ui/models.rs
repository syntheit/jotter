//! View-model helpers: presentation logic derived from the raw API types.
//!
//! Kept free of GTK so it can be unit-tested without a display.

use crate::api::MemoView;

/// A one-line preview for a memo row. Prefers the server-computed `snippet`;
/// falls back to the first non-empty line of the content.
pub fn preview(memo: &MemoView) -> String {
    let base = if !memo.snippet.trim().is_empty() {
        memo.snippet.clone()
    } else {
        memo.content
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .to_string()
    };
    // Collapse to a single line for the list.
    let collapsed = base.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "(empty memo)".to_string()
    } else {
        collapsed
    }
}

/// Format an RFC3339 timestamp (as returned by Memos) into a short date like
/// `2026-07-14`. We deliberately avoid a heavy date crate: Memos returns
/// `2026-07-14T09:46:23Z`, so the date is the prefix before `T`. Returns the
/// input unchanged if it doesn't look like ISO-8601, and an empty string stays
/// empty.
pub fn short_date(iso: &str) -> String {
    match iso.split_once('T') {
        Some((date, _)) if date.len() == 10 && date.as_bytes()[4] == b'-' => date.to_string(),
        _ => iso.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{MemoView, State, Visibility};

    fn memo(content: &str, snippet: &str) -> MemoView {
        MemoView {
            id: "x".into(),
            content: content.into(),
            visibility: Visibility::Private,
            tags: vec![],
            pinned: false,
            state: State::Normal,
            snippet: snippet.into(),
            attachments: vec![],
            created: String::new(),
        }
    }

    #[test]
    fn preview_prefers_snippet() {
        assert_eq!(preview(&memo("# Title\n\nbody", "snip text")), "snip text");
    }

    #[test]
    fn preview_falls_back_to_first_line() {
        assert_eq!(preview(&memo("\n\n  hello world  \nmore", "")), "hello world");
    }

    #[test]
    fn preview_handles_empty() {
        assert_eq!(preview(&memo("   \n  ", "")), "(empty memo)");
    }

    #[test]
    fn date_prefix() {
        assert_eq!(short_date("2026-07-14T09:46:23Z"), "2026-07-14");
        assert_eq!(short_date("garbage"), "garbage");
        assert_eq!(short_date(""), "");
    }
}
