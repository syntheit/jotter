//! Compose / edit memo sheet.
//!
//! Presented as an [`adw::Dialog`], which adapts automatically: a bottom sheet
//! on narrow (phone) windows and a centred dialog on wide (desktop) ones.
//!
//! A memo is just Markdown plus a visibility. Tags are written inline as
//! `#tag` in the content and extracted server-side, so there is no separate
//! tags field. Save creates (POST) or updates (PATCH).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib::clone;

use crate::api::{Client, MemoDraft, MemoView, Visibility};
use crate::runtime;

/// Open the compose sheet for a new memo. `on_saved` runs after a successful
/// save so the caller can refresh and toast.
pub fn open_new<F>(parent: &impl IsA<gtk::Widget>, client: Client, on_saved: F)
where
    F: Fn(String) + 'static,
{
    build(parent, client, None, on_saved);
}

/// Open the sheet in edit mode for an existing memo.
pub fn open_edit<F>(
    parent: &impl IsA<gtk::Widget>,
    client: Client,
    memo: MemoView,
    on_saved: F,
) where
    F: Fn(String) + 'static,
{
    build(parent, client, Some(memo), on_saved);
}

fn build<F>(
    parent: &impl IsA<gtk::Widget>,
    client: Client,
    editing: Option<MemoView>,
    on_saved: F,
) where
    F: Fn(String) + 'static,
{
    let is_edit = editing.is_some();
    let on_saved = Rc::new(on_saved);
    let edit_id = editing.as_ref().map(|m| m.id.clone());

    let toasts = adw::ToastOverlay::new();

    // --- Content editor ------------------------------------------------------
    let buffer = gtk::TextBuffer::new(None);
    if let Some(m) = &editing {
        buffer.set_text(&m.content);
    }
    let text_view = gtk::TextView::builder()
        .buffer(&buffer)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(10)
        .bottom_margin(10)
        .left_margin(10)
        .right_margin(10)
        .monospace(true)
        .build();
    text_view.add_css_class("memo-content");

    let editor_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&text_view)
        .build();
    editor_scroll.add_css_class("card");

    // --- Visibility selector -------------------------------------------------
    let visibilities = Visibility::all();
    let vis_labels: Vec<&str> = visibilities.iter().map(|v| v.label()).collect();
    let vis_model = gtk::StringList::new(&vis_labels);
    let vis_dropdown = gtk::DropDown::builder()
        .model(&vis_model)
        .valign(gtk::Align::Center)
        .build();
    // Preselect the memo's current visibility when editing.
    if let Some(m) = &editing {
        if let Some(idx) = visibilities.iter().position(|v| *v == m.visibility) {
            vis_dropdown.set_selected(idx as u32);
        }
    }

    let vis_row = adw::ActionRow::builder().title("Visibility").build();
    vis_row.add_suffix(&vis_dropdown);
    let vis_group = adw::PreferencesGroup::new();
    vis_group.add(&vis_row);

    // --- Layout --------------------------------------------------------------
    let hint = gtk::Label::builder()
        .label("Markdown. Add tags inline with #tag.")
        .halign(gtk::Align::Start)
        .margin_start(4)
        .margin_top(4)
        .build();
    hint.add_css_class("dim-label");
    hint.add_css_class("caption");

    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(&editor_scroll);
    body.append(&hint);
    body.append(&vis_group);

    let cancel_button = gtk::Button::with_label("Cancel");
    let save_button = gtk::Button::builder()
        .label("Save")
        .css_classes(["suggested-action"])
        .build();

    let header = adw::HeaderBar::builder().show_end_title_buttons(false).build();
    header.pack_start(&cancel_button);
    header.pack_end(&save_button);
    header.set_title_widget(Some(&adw::WindowTitle::new(
        if is_edit { "Edit memo" } else { "New memo" },
        "",
    )));

    let toolbar = adw::ToolbarView::builder().content(&body).build();
    toolbar.add_top_bar(&header);
    toasts.set_child(Some(&toolbar));

    let dialog = adw::Dialog::builder()
        .title(if is_edit { "Edit memo" } else { "New memo" })
        .content_width(520)
        .content_height(560)
        .child(&toasts)
        .build();

    cancel_button.connect_clicked(clone!(
        #[strong] dialog,
        move |_| {
            dialog.close();
        }
    ));

    // --- Save wiring ---------------------------------------------------------
    let save_in_flight = Rc::new(RefCell::new(false));
    save_button.connect_clicked(clone!(
        #[strong] client,
        #[strong] dialog,
        #[strong] buffer,
        #[strong] vis_dropdown,
        #[strong] save_button,
        #[strong] toasts,
        #[strong] save_in_flight,
        #[strong] on_saved,
        move |_| {
            if *save_in_flight.borrow() {
                return;
            }
            let (start, end) = buffer.bounds();
            let content = buffer.text(&start, &end, false).trim().to_string();
            if content.is_empty() {
                super::toast(&toasts, "Write something first");
                return;
            }

            let visibility = visibilities
                .get(vis_dropdown.selected() as usize)
                .copied()
                .unwrap_or(Visibility::Private);
            let draft = MemoDraft { content, visibility };

            *save_in_flight.borrow_mut() = true;
            save_button.set_sensitive(false);
            save_button.set_label("Saving\u{2026}");

            let client = client.clone();
            let edit_id = edit_id.clone();
            runtime::spawn(
                async move {
                    match edit_id {
                        Some(id) => client.update(&id, draft).await.map(|_| ()),
                        None => client.create(draft).await.map(|_| ()),
                    }
                },
                clone!(
                    #[strong] dialog,
                    #[strong] save_button,
                    #[strong] toasts,
                    #[strong] save_in_flight,
                    #[strong] on_saved,
                    move |result| {
                        *save_in_flight.borrow_mut() = false;
                        save_button.set_sensitive(true);
                        save_button.set_label("Save");
                        match result {
                            Ok(()) => {
                                dialog.close();
                                on_saved(if is_edit {
                                    "Memo updated".into()
                                } else {
                                    "Memo saved".into()
                                });
                            }
                            Err(err) => super::toast(&toasts, &err.to_string()),
                        }
                    }
                ),
            );
        }
    ));

    dialog.present(Some(parent));
    text_view.grab_focus();
}
