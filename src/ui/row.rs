//! A single memo list row: a content preview, a date · visibility meta line,
//! and tag / status badges. Built as a plain `gtk::ListBoxRow` (an
//! `AdwActionRow` is too constrained for the multi-line + badges layout).

use gtk::prelude::*;

use crate::api::{MemoView, Visibility};

use super::models;

/// Build a list row for `memo`. The returned row carries the memo id in its
/// `widget_name` so activation handlers can recover it.
pub fn build(memo: &MemoView) -> gtk::ListBoxRow {
    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(12)
        .margin_end(12)
        .build();

    // Row 1: content preview (up to 3 lines).
    let preview = gtk::Label::builder()
        .label(models::preview(memo))
        .halign(gtk::Align::Start)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .lines(3)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    preview.add_css_class("memo-snippet");
    vbox.append(&preview);

    // Row 2: date · visibility + badges.
    let meta = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .build();

    let date = models::short_date(&memo.display_time);
    let meta_text = if date.is_empty() {
        memo.visibility.label().to_string()
    } else {
        format!("{} · {}", date, memo.visibility.label())
    };
    let date_vis = gtk::Label::builder()
        .label(meta_text)
        .halign(gtk::Align::Start)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .hexpand(true)
        .build();
    date_vis.add_css_class("dim-label");
    date_vis.add_css_class("memo-meta");
    meta.append(&date_vis);

    if memo.pinned {
        meta.append(&badge("pinned", Some("pinned")));
    }
    if memo.visibility == Visibility::Public {
        meta.append(&badge("public", Some("public")));
    }

    // Tag badges (cap to keep rows tidy; the full memo is on the detail page).
    for tag in memo.tags.iter().take(4) {
        meta.append(&badge(&format!("#{tag}"), None));
    }

    vbox.append(&meta);

    let row = gtk::ListBoxRow::builder().child(&vbox).build();
    row.set_widget_name(&memo.id);
    row
}

/// Recover the memo id stored on a row by [`build`].
pub fn row_id(row: &gtk::ListBoxRow) -> Option<String> {
    let name = row.widget_name();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn badge(text: &str, kind: Option<&str>) -> gtk::Label {
    let label = gtk::Label::builder().label(text).build();
    label.add_css_class("badge");
    if let Some(k) = kind {
        label.add_css_class(k);
    }
    label
}
