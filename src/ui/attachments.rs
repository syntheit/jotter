//! Inline image-attachment display, shared by the memo row and detail page.
//!
//! Memos returns a memo's attachments inline (`Attachment`, ≥v0.27). We show the
//! *image* ones as thumbnails; tapping one opens a full-size viewer. Blobs load
//! asynchronously off the tokio runtime (bearer-authenticated) and decode into a
//! `gdk::Texture` on the GTK thread, so the list never blocks on the network.
//!
//! Non-image attachments are intentionally not rendered here (display-first
//! scope); a future pass can add download chips for them.

use adw::prelude::*;
use gtk::glib;

use crate::api::{Attachment, Client, MemoView};
use crate::runtime;

/// Thumbnail edge length (px) for the detail-page gallery.
const THUMB_SIZE: i32 = 140;
/// Smaller thumbnail edge (px) for the compact timeline-row strip.
const ROW_THUMB_SIZE: i32 = 64;
/// Cap on thumbnails shown in a timeline row (the rest are on the detail page),
/// keeping rows compact and bounding per-row image loads.
const ROW_THUMB_MAX: usize = 4;

/// Build a gallery of a memo's image attachments, or `None` when it has none.
/// Each thumbnail loads asynchronously and opens a full-size viewer on click.
/// `parent` anchors the viewer dialog. Used by the detail page.
pub fn gallery(
    client: &Client,
    memo: &MemoView,
    parent: &impl IsA<gtk::Widget>,
) -> Option<gtk::FlowBox> {
    let mut images = memo.image_attachments().peekable();
    images.peek()?;

    let flow = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .row_spacing(6)
        .column_spacing(6)
        .max_children_per_line(4)
        .halign(gtk::Align::Start)
        .build();

    for att in images {
        flow.insert(&thumbnail(client, att, parent, THUMB_SIZE), -1);
    }
    Some(flow)
}

/// A compact horizontal strip of a memo's first few image thumbnails for a
/// timeline row, or `None` when the memo has no images. Capped at
/// [`ROW_THUMB_MAX`]; the full set is on the detail page. Tapping still opens the
/// viewer. `parent` anchors the viewer dialog.
pub fn row_strip(
    client: &Client,
    memo: &MemoView,
    parent: &impl IsA<gtk::Widget>,
) -> Option<gtk::Box> {
    let mut images = memo.image_attachments().peekable();
    images.peek()?;

    let strip = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(4)
        .halign(gtk::Align::Start)
        .build();
    for att in images.take(ROW_THUMB_MAX) {
        strip.append(&thumbnail(client, att, parent, ROW_THUMB_SIZE));
    }
    Some(strip)
}

/// A single clickable thumbnail: a fixed `size`×`size` framed `Picture` that
/// loads the attachment's thumbnail blob async and opens the full image on click.
fn thumbnail(
    client: &Client,
    att: &Attachment,
    parent: &impl IsA<gtk::Widget>,
    size: i32,
) -> gtk::Button {
    let picture = gtk::Picture::builder()
        .width_request(size)
        .height_request(size)
        .content_fit(gtk::ContentFit::Cover)
        .can_shrink(true)
        .build();
    picture.add_css_class("memo-attachment-thumb");

    // A button makes the thumbnail keyboard- and touch-activatable.
    let button = gtk::Button::builder()
        .css_classes(["flat", "memo-attachment"])
        .tooltip_text(&att.filename)
        .child(&picture)
        .build();

    // Load the (small) thumbnail blob for the tile.
    load_image(client, &client.attachment_url(att, true), &picture);

    // On click, open the full-size image in a viewer dialog.
    let client = client.clone();
    let att = att.clone();
    let parent = parent.clone().upcast::<gtk::Widget>();
    button.connect_clicked(move |_| open_viewer(&client, &att, &parent));

    button
}

/// Fetch `url`'s bytes off-thread and, on success, decode them into a texture and
/// set it on `picture`. A failed load simply leaves the placeholder — never a
/// crash. Shared by the thumbnail tiles and the full-size viewer.
fn load_image(client: &Client, url: &str, picture: &gtk::Picture) {
    let client = client.clone();
    let url = url.to_string();
    let picture = picture.clone();
    runtime::spawn(
        async move { client.fetch_bytes(&url).await },
        move |result| {
            if let Ok(bytes) = result {
                let bytes = glib::Bytes::from_owned(bytes);
                // Decoding can fail on a corrupt/unsupported blob; ignore rather
                // than crash, leaving the empty placeholder.
                if let Ok(texture) = gtk::gdk::Texture::from_bytes(&bytes) {
                    picture.set_paintable(Some(&texture));
                }
            }
        },
    );
}

/// Open a full-size viewer for `att` in an adaptive dialog: the full-resolution
/// image in a scroller, loaded async.
fn open_viewer(client: &Client, att: &Attachment, parent: &gtk::Widget) {
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .vexpand(true)
        .hexpand(true)
        .build();
    load_image(client, &client.attachment_url(att, false), &picture);

    let scroller = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .child(&picture)
        .build();

    let header = adw::HeaderBar::new();
    let toolbar = adw::ToolbarView::builder().content(&scroller).build();
    toolbar.add_top_bar(&header);

    let dialog = adw::Dialog::builder()
        .title(&att.filename)
        .content_width(720)
        .content_height(720)
        .child(&toolbar)
        .build();
    dialog.present(Some(parent));
}
