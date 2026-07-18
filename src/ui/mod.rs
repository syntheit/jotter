//! UI layer. Widgets are built in pure Rust (no `.ui` templates) — the app is
//! small enough that builder-pattern construction stays legible and keeps
//! everything type-checked in one language.

pub mod attachments;
pub mod compose;
pub mod detail;
pub mod list;
pub mod markdown;
pub mod menu;
pub mod models;
pub mod onboarding;
pub mod row;
pub mod tags;

use gtk::gdk;

/// A small stylesheet for pill-shaped tag/status badges used by list rows.
const APP_CSS: &str = "
.badge {
    padding: 1px 8px;
    border-radius: 9999px;
    font-size: 0.8em;
    background-color: alpha(@accent_bg_color, 0.18);
    color: @accent_color;
}
.badge.pinned { background-color: alpha(@warning_color, 0.20); color: @warning_color; }
.badge.public { background-color: alpha(@success_color, 0.20); color: @success_color; }
.memo-snippet { font-size: 1.0em; }
.memo-meta { font-size: 0.85em; }
/* .memo-content monospace class removed from composer; kept only in rendered
   code blocks via .memo-md-code / .memo-md-codeblock below. */
/* Tag chip buttons: flat buttons wrapping a .badge label. The min-height
   ensures the touch target reaches 44px even though the visual badge is
   smaller. */
.badge-btn {
    padding: 0;
    min-height: 44px;
    min-width: 44px;
}
.memo-md-heading { font-weight: bold; }
.memo-md-h1 { font-size: 1.5em; }
.memo-md-h2 { font-size: 1.3em; }
.memo-md-h3 { font-size: 1.15em; }
.memo-md-quote {
    padding-left: 10px;
    border-left: 3px solid alpha(@accent_bg_color, 0.5);
    font-style: italic;
    color: alpha(@window_fg_color, 0.85);
}
.memo-md-task-done {
    text-decoration: line-through;
    color: alpha(@window_fg_color, 0.55);
}
.memo-attachment { padding: 0; }
.memo-attachment-thumb {
    border-radius: 8px;
    background-color: alpha(@window_fg_color, 0.06);
}
.memo-md-code { font-family: monospace; }
.memo-md-codeblock {
    padding: 8px;
    background-color: alpha(@window_fg_color, 0.06);
}
";

/// Install the app stylesheet. Call once at application startup.
pub fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(APP_CSS);
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Show a transient toast on the given overlay. Convenience wrapper so callers
/// don't repeat the builder boilerplate.
pub fn toast(overlay: &adw::ToastOverlay, message: &str) {
    overlay.add_toast(adw::Toast::builder().title(message).timeout(3).build());
}
