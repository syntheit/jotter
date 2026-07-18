//! A single memo list row: a content preview, a date · visibility meta line,
//! tag / status badges, and a trailing overflow (⋮) action menu. Built as a
//! plain `gtk::ListBoxRow` (an `AdwActionRow` is too constrained for the
//! multi-line + badges + trailing-button layout).

use gtk::prelude::*;

use crate::api::{Client, MemoView, Visibility};

use super::{menu, models};

/// Build a list row for `memo`. The returned row carries the memo id in its
/// `widget_name` so activation handlers can recover it. `on_action` fires when
/// the user picks an entry from the row's ⋮ menu; the concrete `memo` is
/// captured per-row so the action always targets the right memo regardless of
/// later list changes. `client` loads inline image thumbnails.
/// `on_tag` fires when the user taps a tag chip, with the tag name (no `#`).
pub fn build<F, T>(client: &Client, memo: &MemoView, on_action: F, on_tag: T) -> gtk::ListBoxRow
where
    F: Fn(menu::Action) + 'static,
    T: Fn(&str) + 'static + Clone,
{
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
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
    text.append(&preview);

    // Row 2: date · visibility + badges.
    let meta = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .build();

    let date = models::short_date(&memo.created);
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

    // Tag chips: tapping filters the timeline by that tag.
    for tag in memo.tags.iter().take(4) {
        let tag_name = tag.clone();
        let cb = on_tag.clone();
        let btn = tag_chip_button(&format!("#{tag}"), move || cb(&tag_name));
        meta.append(&btn);
    }

    text.append(&meta);

    // Image-attachment thumbnails, if any, below the meta line.
    if let Some(strip) = super::attachments::row_strip(client, memo, &text) {
        text.append(&strip);
    }

    // Trailing ⋮ overflow menu, using GtkMenuButton + GtkPopoverMenu from a
    // gio::Menu model. The action group is installed on the menu_button widget
    // so action lookups are scoped to this row.
    let menu_button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text("Actions")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        // Ensure ≥44px touch target.
        .width_request(44)
        .height_request(44)
        .build();

    let model = menu::menu_model(memo);
    menu_button.set_menu_model(Some(&model));
    menu::install_actions(&menu_button, on_action);

    // The row body (text) and the trailing menu button, side by side.
    let hbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(12)
        .margin_end(12)
        .build();
    hbox.append(&text);
    hbox.append(&menu_button);

    let row = gtk::ListBoxRow::builder().child(&hbox).build();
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

/// A tappable tag chip: looks like a badge but is a flat button so it can
/// trigger filtering. Meets the ≥44px height touch-target requirement via the
/// CSS min-height on `.badge-btn`.
fn tag_chip_button(label: &str, on_tap: impl Fn() + 'static) -> gtk::Button {
    let lbl = gtk::Label::builder().label(label).build();
    lbl.add_css_class("badge");
    let btn = gtk::Button::builder()
        .child(&lbl)
        .css_classes(["flat", "badge-btn"])
        .build();
    btn.connect_clicked(move |_| on_tap());
    btn
}
