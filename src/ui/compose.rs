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
use gtk::gio;
use gtk::glib::clone;

use crate::api::{Client, MemoDraft, MemoView, NewAttachment, Visibility};
use crate::runtime;

/// Pending image uploads chosen in the composer, in insertion order. Uploaded
/// (and linked to the memo) after the memo itself is created/updated on save.
type Pending = Rc<RefCell<Vec<NewAttachment>>>;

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
    // The composer editor is plain text input — no monospace class. Monospace
    // is reserved for rendered code blocks in the detail view.
    let text_view = gtk::TextView::builder()
        .buffer(&buffer)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(10)
        .bottom_margin(10)
        .left_margin(10)
        .right_margin(10)
        .monospace(false)
        .build();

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

    // --- Attachments ---------------------------------------------------------
    // Images the user picks are held here and uploaded (linked to the memo) after
    // it is saved. Editing an existing memo's *existing* attachments is out of
    // scope; this only adds new ones on top.
    let pending: Pending = Rc::new(RefCell::new(Vec::new()));
    // A vertical list of removable "chips", one per pending file. Rebuilt from
    // `pending` whenever it changes so the two never drift.
    let attach_list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();

    let attach_button = gtk::Button::builder()
        .icon_name("mail-attachment-symbolic")
        .tooltip_text("Attach image")
        .build();
    // The file picker is anchored to the composer's root window, resolved lazily
    // from `attach_list` (the widget tree is rooted by the time the button can be
    // clicked).
    attach_button.connect_clicked(clone!(
        #[strong] pending,
        #[strong] attach_list,
        #[strong] toasts,
        move |_| pick_image(&attach_list, &pending, &attach_list, &toasts)
    ));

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
    body.append(&attach_list);
    body.append(&vis_group);

    let cancel_button = gtk::Button::with_label("Cancel");
    let save_button = gtk::Button::builder()
        .label("Save")
        .css_classes(["suggested-action"])
        .build();

    let header = adw::HeaderBar::builder().show_end_title_buttons(false).build();
    header.pack_start(&cancel_button);
    header.pack_end(&save_button);
    header.pack_end(&attach_button);
    header.set_title_widget(Some(&adw::WindowTitle::new(
        if is_edit { "Edit memo" } else { "New memo" },
        "",
    )));

    let toolbar = adw::ToolbarView::builder().content(&body).build();
    toolbar.add_top_bar(&header);
    toasts.set_child(Some(&toolbar));

    // Tall content_height so the editor fills (most of) the screen. libadwaita
    // clamps this down to the available window height, and the bottom sheet's
    // area is already inset above the OSK on narrow (phone) windows, so the
    // sheet fills up to just above the keyboard without clipping. The vexpand
    // editor_scroll absorbs the height; other rows keep their natural size.
    let dialog = adw::Dialog::builder()
        .title(if is_edit { "Edit memo" } else { "New memo" })
        .content_width(520)
        .content_height(1000)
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
        #[strong] pending,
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
            // Snapshot the chosen files; they're uploaded after the memo saves.
            let uploads: Vec<NewAttachment> = pending.borrow().clone();

            *save_in_flight.borrow_mut() = true;
            save_button.set_sensitive(false);
            save_button.set_label("Saving\u{2026}");

            let client = client.clone();
            let edit_id = edit_id.clone();
            runtime::spawn(
                async move {
                    // Save the memo first, then link each uploaded file to it via
                    // CreateAttachment (which accepts the owning memo). An upload
                    // failure surfaces but leaves the saved memo intact.
                    let memo = match edit_id {
                        Some(id) => client.update(&id, draft).await,
                        None => client.create(draft).await,
                    }?;
                    for file in uploads {
                        client.create_attachment(&memo.id, file).await?;
                    }
                    Ok::<(), crate::api::ApiError>(())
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

/// Open a native file chooser for an image, read the chosen file's bytes, and
/// add it to `pending` (refreshing the preview list). Runs entirely on the GTK
/// thread — `FileDialog` and the small file read are async-callback based.
fn pick_image(
    anchor: &gtk::Box,
    pending: &Pending,
    attach_list: &gtk::Box,
    toasts: &adw::ToastOverlay,
) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Images"));
    filter.add_mime_type("image/*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);

    let dialog = gtk::FileDialog::builder()
        .title("Attach image")
        .filters(&filters)
        .modal(true)
        .build();

    let window = anchor.root().and_downcast::<gtk::Window>();
    let pending = pending.clone();
    let attach_list = attach_list.clone();
    let toasts = toasts.clone();
    dialog.open(window.as_ref(), gio::Cancellable::NONE, move |result| {
        let file = match result {
            Ok(file) => file,
            // User cancelled (or dismissed) — nothing to do, no error toast.
            Err(_) => return,
        };
        // Read the file bytes off the main loop via GIO's async loader.
        let filename = file
            .basename()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "attachment".to_string());
        file.load_bytes_async(gio::Cancellable::NONE, move |res| match res {
            Ok((bytes, _)) => {
                let mime = NewAttachment::mime_for(&filename).to_string();
                pending.borrow_mut().push(NewAttachment {
                    filename,
                    mime_type: mime,
                    bytes: bytes.to_vec(),
                });
                rebuild_attach_list(&attach_list, &pending);
            }
            Err(_) => super::toast(&toasts, "Could not read the file"),
        });
    });
}

/// Rebuild the pending-attachments preview from `pending`: one removable chip
/// per file. Kept in lockstep with `pending` so removing a chip drops the file.
fn rebuild_attach_list(attach_list: &gtk::Box, pending: &Pending) {
    while let Some(child) = attach_list.first_child() {
        attach_list.remove(&child);
    }
    for (index, file) in pending.borrow().iter().enumerate() {
        let row = gtk::Box::builder().spacing(6).build();
        row.append(&gtk::Image::from_icon_name("image-x-generic-symbolic"));
        let name = gtk::Label::builder()
            .label(&file.filename)
            .halign(gtk::Align::Start)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        row.append(&name);
        let remove = gtk::Button::builder()
            .icon_name("edit-delete-symbolic")
            .tooltip_text("Remove")
            .css_classes(["flat"])
            .width_request(44)
            .height_request(44)
            .build();
        remove.connect_clicked(clone!(
            #[strong] attach_list,
            #[strong] pending,
            move |_| {
                // Guard the index against a racing removal before rebuilding.
                if index < pending.borrow().len() {
                    pending.borrow_mut().remove(index);
                }
                rebuild_attach_list(&attach_list, &pending);
            }
        ));
        row.append(&remove);
        attach_list.append(&row);
    }
}
