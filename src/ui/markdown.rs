//! Markdown → block model → GTK widgets, for the memo detail view.
//!
//! Memos content is Markdown. Rather than pull in a WebView, we parse the
//! Markdown with `pulldown-cmark` into a small [`Block`] model whose inline
//! content is pre-rendered to **Pango markup** (headings, paragraphs, quotes
//! and list items become styled labels; code blocks stay verbatim in a
//! monospace frame). The parse + inline-to-Pango step is pure and lives in
//! [`parse`] / [`blocks`] so it can be unit-tested without a display; only
//! [`render`] touches GTK.
//!
//! We deliberately keep the surface small: headings, emphasis, strong, inline
//! code, links, bullet/ordered lists, block quotes and fenced/indented code
//! blocks. Tables, images and raw HTML fall back to their plain text — safe and
//! legible, never a crash.

use adw::prelude::*;
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// One rendered block of a Markdown document. Inline runs are already escaped
/// Pango markup; code is verbatim text (escaped by the label at display time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// A heading, level 1–6, with inline Pango markup.
    Heading { level: u8, markup: String },
    /// A paragraph of inline Pango markup.
    Paragraph(String),
    /// A list item: `depth` is the nesting level (0 = top), `marker` is the
    /// bullet or `1.` ordinal, and `markup` is the inline content.
    ListItem {
        depth: u8,
        marker: String,
        markup: String,
    },
    /// A block quote line of inline Pango markup.
    Quote(String),
    /// A verbatim code block (fenced or indented). Not Pango markup.
    Code(String),
}

/// Whether a link URL is safe to expose as a clickable anchor. A clicked link
/// in a `GtkLabel` is handed to `gtk_show_uri`, which dispatches to the desktop
/// URI handler; we only allow web/mail schemes and scheme-relative or in-page
/// links, so a memo can't smuggle a `file://` or custom-scheme link one click
/// away from launching a local handler.
fn is_safe_url(url: &str) -> bool {
    match url.split_once(':') {
        // A scheme is present: allow only these.
        Some((scheme, _)) if !scheme.contains('/') => {
            matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "mailto")
        }
        // No scheme (relative, "//host", "#anchor", "/path"): harmless.
        _ => true,
    }
}

/// Escape a plain string for inclusion in Pango markup.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Accumulates inline events into a Pango markup string. Shared by every block
/// that carries inline content (headings, paragraphs, quotes, list items).
#[derive(Default)]
struct Inline {
    markup: String,
    /// True while inside a link whose anchor we actually opened (safe scheme).
    linked: bool,
}

impl Inline {
    fn is_empty(&self) -> bool {
        self.markup.trim().is_empty()
    }

    fn take(&mut self) -> String {
        std::mem::take(&mut self.markup)
    }

    fn push_tag(&mut self, tag: &Tag) {
        match tag {
            Tag::Emphasis => self.markup.push_str("<i>"),
            Tag::Strong => self.markup.push_str("<b>"),
            Tag::Strikethrough => self.markup.push_str("<s>"),
            // Only emit an anchor for schemes safe to hand to the desktop opener
            // (a clicked GtkLabel link goes to gtk_show_uri). Others render as
            // plain text — `self.linked` records whether we opened an anchor so
            // the matching close is only emitted when we did.
            Tag::Link { dest_url, .. } if is_safe_url(dest_url) => {
                self.linked = true;
                self.markup
                    .push_str(&format!("<a href=\"{}\">", escape(dest_url)));
            }
            Tag::Link { .. } => self.linked = false,
            _ => {}
        }
    }

    fn pop_tag(&mut self, tag: &TagEnd) {
        match tag {
            TagEnd::Emphasis => self.markup.push_str("</i>"),
            TagEnd::Strong => self.markup.push_str("</b>"),
            TagEnd::Strikethrough => self.markup.push_str("</s>"),
            // Only close an anchor we actually opened (safe scheme).
            TagEnd::Link if self.linked => {
                self.markup.push_str("</a>");
                self.linked = false;
            }
            _ => {}
        }
    }

    fn push_text(&mut self, text: &str) {
        self.markup.push_str(&escape(text));
    }

    fn push_code(&mut self, code: &str) {
        self.markup
            .push_str(&format!("<tt>{}</tt>", escape(code)));
    }

    fn push_soft_break(&mut self) {
        self.markup.push(' ');
    }

    fn push_hard_break(&mut self) {
        self.markup.push('\n');
    }
}

/// Parse Markdown into the block model. Pure: no GTK, fully unit-testable.
pub fn blocks(markdown: &str) -> Vec<Block> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(markdown, options);

    let mut out: Vec<Block> = Vec::new();
    let mut inline = Inline::default();
    // Heading level while inside a heading, else None.
    let mut heading: Option<u8> = None;
    let mut in_quote = false;
    // Nesting stack of list markers: each entry is the next ordinal for an
    // ordered list, or None for a bullet list.
    let mut lists: Vec<Option<u64>> = Vec::new();
    // Set while inside a list item whose text hasn't been emitted yet. An item's
    // text is flushed at the first of: a nested list starting, or the item
    // ending — so parents emit before their children (document order).
    let mut item_open = false;
    // Verbatim code-block accumulator.
    let mut code: Option<String> = None;

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => heading = Some(heading_level(level)),
            Event::End(TagEnd::Heading(_)) => {
                if let Some(level) = heading.take() {
                    out.push(Block::Heading {
                        level,
                        markup: inline.take(),
                    });
                }
            }
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                if item_open {
                    emit_item(&mut out, &mut inline, &mut lists);
                    item_open = false;
                } else {
                    flush_paragraph(&mut out, &mut inline, in_quote);
                }
            }
            Event::Start(Tag::BlockQuote(_)) => in_quote = true,
            Event::End(TagEnd::BlockQuote(_)) => in_quote = false,
            Event::Start(Tag::List(start)) => {
                // A nested list closes the enclosing item's own text.
                if item_open {
                    emit_item(&mut out, &mut inline, &mut lists);
                    item_open = false;
                }
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => item_open = true,
            Event::End(TagEnd::Item) => {
                if item_open {
                    emit_item(&mut out, &mut inline, &mut lists);
                    item_open = false;
                }
            }
            Event::Start(Tag::CodeBlock(_)) => code = Some(String::new()),
            Event::End(TagEnd::CodeBlock) => {
                if let Some(text) = code.take() {
                    out.push(Block::Code(text.trim_end_matches('\n').to_string()));
                }
            }
            Event::Text(text) => {
                if let Some(buf) = code.as_mut() {
                    buf.push_str(&text);
                } else {
                    inline.push_text(&text);
                }
            }
            Event::Code(code) => inline.push_code(&code),
            // Raw HTML in a memo is shown as (escaped) literal text rather than
            // interpreted — never injected into the Pango markup — so it is both
            // safe and non-lossy.
            Event::Html(html) | Event::InlineHtml(html) => inline.push_text(&html),
            Event::Start(tag) => inline.push_tag(&tag),
            Event::End(tag) => inline.pop_tag(&tag),
            Event::SoftBreak => inline.push_soft_break(),
            Event::HardBreak => inline.push_hard_break(),
            // Rules, images, tables, footnotes, math, etc.: ignored
            // structurally. Their inline text still arrives via Event::Text.
            _ => {}
        }
    }

    // Flush a trailing paragraph with no closing event (defensive).
    flush_paragraph(&mut out, &mut inline, in_quote);
    out
}

/// Emit a paragraph/quote block from the pending inline buffer, if non-empty.
fn flush_paragraph(out: &mut Vec<Block>, inline: &mut Inline, in_quote: bool) {
    if inline.is_empty() {
        inline.take();
        return;
    }
    let markup = inline.take();
    out.push(if in_quote {
        Block::Quote(markup)
    } else {
        Block::Paragraph(markup)
    });
}

/// Emit the pending inline as a [`Block::ListItem`] for the innermost open
/// list, advancing the ordinal for ordered lists. `lists` must be non-empty.
fn emit_item(out: &mut Vec<Block>, inline: &mut Inline, lists: &mut [Option<u64>]) {
    let depth = lists.len().saturating_sub(1) as u8;
    let marker = match lists.last_mut() {
        Some(Some(n)) => {
            let marker = format!("{n}.");
            *n += 1;
            marker
        }
        _ => "•".to_string(),
    };
    out.push(Block::ListItem {
        depth,
        marker,
        markup: inline.take(),
    });
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Build the rendered content widget for `markdown`: a vertical box of styled
/// labels and code frames. Text is selectable; links are clickable.
pub fn render(markdown: &str) -> gtk::Box {
    let container = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();

    for block in blocks(markdown) {
        container.append(&render_block(&block));
    }
    container
}

fn render_block(block: &Block) -> gtk::Widget {
    match block {
        Block::Heading { level, markup } => {
            let label = markup_label(markup);
            label.add_css_class("memo-md-heading");
            label.add_css_class(&format!("memo-md-h{level}"));
            label.upcast()
        }
        Block::Paragraph(markup) => markup_label(markup).upcast(),
        Block::Quote(markup) => {
            let label = markup_label(markup);
            label.add_css_class("memo-md-quote");
            label.upcast()
        }
        Block::ListItem {
            depth,
            marker,
            markup,
        } => {
            let row = gtk::Box::builder().spacing(6).build();
            row.set_margin_start(i32::from(*depth) * 18);
            let bullet = gtk::Label::builder()
                .label(marker)
                .valign(gtk::Align::Start)
                .build();
            bullet.add_css_class("dim-label");
            row.append(&bullet);
            let body = markup_label(markup);
            body.set_hexpand(true);
            row.append(&body);
            row.upcast()
        }
        Block::Code(text) => {
            let label = gtk::Label::builder()
                .label(text)
                .halign(gtk::Align::Start)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .selectable(true)
                .build();
            label.add_css_class("memo-md-code");
            let frame = gtk::Frame::builder().child(&label).build();
            frame.add_css_class("memo-md-codeblock");
            frame.upcast()
        }
    }
}

/// A left-aligned, wrapping, selectable label carrying Pango markup.
fn markup_label(markup: &str) -> gtk::Label {
    gtk::Label::builder()
        .use_markup(true)
        .label(markup)
        .halign(gtk::Align::Start)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_pango_special_chars() {
        assert_eq!(escape("a & b < c > d"), "a &amp; b &lt; c &gt; d");
        assert_eq!(escape("\"'"), "&quot;&#39;");
    }

    #[test]
    fn heading_becomes_heading_block() {
        assert_eq!(
            blocks("## Title"),
            vec![Block::Heading {
                level: 2,
                markup: "Title".into(),
            }]
        );
    }

    #[test]
    fn emphasis_and_strong_map_to_pango() {
        assert_eq!(
            blocks("*a* and **b**"),
            vec![Block::Paragraph("<i>a</i> and <b>b</b>".into())]
        );
    }

    #[test]
    fn inline_code_is_escaped_monospace() {
        assert_eq!(
            blocks("use `a < b`"),
            vec![Block::Paragraph("use <tt>a &lt; b</tt>".into())]
        );
    }

    #[test]
    fn text_with_markup_chars_is_escaped() {
        assert_eq!(
            blocks("5 < 6 & 7 > 3"),
            vec![Block::Paragraph("5 &lt; 6 &amp; 7 &gt; 3".into())]
        );
    }

    #[test]
    fn link_becomes_anchor_with_escaped_href() {
        assert_eq!(
            blocks("[text](https://x/?a=1&b=2)"),
            vec![Block::Paragraph(
                "<a href=\"https://x/?a=1&amp;b=2\">text</a>".into()
            )]
        );
    }

    #[test]
    fn unsafe_link_schemes_render_as_plain_text() {
        // file:// / javascript: / custom schemes must not become clickable
        // anchors — just the (escaped) link text remains.
        assert_eq!(
            blocks("[open](file:///etc/passwd)"),
            vec![Block::Paragraph("open".into())]
        );
        assert_eq!(
            blocks("[x](javascript:alert(1))"),
            vec![Block::Paragraph("x".into())]
        );
    }

    #[test]
    fn safe_schemes_are_allowed() {
        assert!(is_safe_url("https://example.com"));
        assert!(is_safe_url("http://example.com"));
        assert!(is_safe_url("mailto:a@b.com"));
        assert!(is_safe_url("MAILTO:a@b.com"));
        assert!(is_safe_url("/relative/path"));
        assert!(is_safe_url("#anchor"));
        assert!(!is_safe_url("file:///etc/passwd"));
        assert!(!is_safe_url("javascript:alert(1)"));
    }

    #[test]
    fn raw_html_is_shown_as_escaped_text() {
        // Literal HTML in a memo is neither dropped nor interpreted.
        assert_eq!(
            blocks("a <b>x</b> c"),
            vec![Block::Paragraph("a &lt;b&gt;x&lt;/b&gt; c".into())]
        );
    }

    #[test]
    fn bullet_list_items_get_bullets() {
        assert_eq!(
            blocks("- one\n- two"),
            vec![
                Block::ListItem {
                    depth: 0,
                    marker: "•".into(),
                    markup: "one".into(),
                },
                Block::ListItem {
                    depth: 0,
                    marker: "•".into(),
                    markup: "two".into(),
                },
            ]
        );
    }

    #[test]
    fn ordered_list_numbers_advance() {
        let bs = blocks("1. a\n1. b\n1. c");
        let markers: Vec<&str> = bs
            .iter()
            .filter_map(|b| match b {
                Block::ListItem { marker, .. } => Some(marker.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(markers, vec!["1.", "2.", "3."]);
    }

    #[test]
    fn nested_list_tracks_depth() {
        let bs = blocks("- a\n  - b");
        let depths: Vec<u8> = bs
            .iter()
            .filter_map(|b| match b {
                Block::ListItem { depth, .. } => Some(*depth),
                _ => None,
            })
            .collect();
        assert_eq!(depths, vec![0, 1]);
    }

    #[test]
    fn fenced_code_block_is_verbatim() {
        assert_eq!(
            blocks("```\nlet x = 1 < 2;\n```"),
            vec![Block::Code("let x = 1 < 2;".into())]
        );
    }

    #[test]
    fn blockquote_becomes_quote_block() {
        assert_eq!(
            blocks("> quoted"),
            vec![Block::Quote("quoted".into())]
        );
    }

    #[test]
    fn loose_list_items_keep_their_own_text() {
        // Loose lists wrap item text in paragraphs; each item's text must stay
        // with its own item rather than merging.
        assert_eq!(
            blocks("- one\n\n- two"),
            vec![
                Block::ListItem {
                    depth: 0,
                    marker: "•".into(),
                    markup: "one".into(),
                },
                Block::ListItem {
                    depth: 0,
                    marker: "•".into(),
                    markup: "two".into(),
                },
            ]
        );
    }

    #[test]
    fn parent_item_text_precedes_nested_items() {
        // A parent's own text must be emitted before descending into children.
        let bs = blocks("- a\n  - b\n- c");
        assert_eq!(
            bs,
            vec![
                Block::ListItem {
                    depth: 0,
                    marker: "•".into(),
                    markup: "a".into(),
                },
                Block::ListItem {
                    depth: 1,
                    marker: "•".into(),
                    markup: "b".into(),
                },
                Block::ListItem {
                    depth: 0,
                    marker: "•".into(),
                    markup: "c".into(),
                },
            ]
        );
    }

    #[test]
    fn mixed_document_preserves_order() {
        let bs = blocks("# Head\n\ntext\n\n```\ncode\n```\n\n> quote");
        assert_eq!(
            bs,
            vec![
                Block::Heading {
                    level: 1,
                    markup: "Head".into(),
                },
                Block::Paragraph("text".into()),
                Block::Code("code".into()),
                Block::Quote("quote".into()),
            ]
        );
    }

    #[test]
    fn empty_input_yields_no_blocks() {
        assert!(blocks("").is_empty());
        assert!(blocks("   \n\n  ").is_empty());
    }
}
