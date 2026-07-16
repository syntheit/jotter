//! Memo detail page: shows the full memo content with pin / archive / edit /
//! delete actions. Pushed onto the app's `AdwNavigationView`.
//!
//! Actions are reported back to the list via a single [`Action`] callback; the
//! list owns the client and the refresh logic, keeping this page presentational.

use adw::prelude::*;
use gtk::glib::clone;

use crate::api::{MemoView, State};

/// An action the user triggered on the detail page. The list handles it.
#[derive(Clone)]
pub enum Action {
    Edit,
    TogglePin,
    ToggleArchive,
    Delete,
}

/// Build a detail page for `memo`. `on_action` fires on the GTK thread when the
/// user picks an action from the header menu.
pub fn page<F>(memo: &MemoView, on_action: F) -> adw::NavigationPage
where
    F: Fn(Action) + 'static,
{
    let on_action = std::rc::Rc::new(on_action);

    // --- Content -------------------------------------------------------------
    // We show the raw Markdown in a read-only, selectable label. A full Markdown
    // renderer is out of scope (see DESIGN.md non-goals); monospace keeps the
    // structure legible.
    let content = gtk::Label::builder()
        .label(&memo.content)
        .halign(gtk::Align::Start)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .build();
    content.add_css_class("memo-content");

    let content_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    content_box.append(&content);

    // Tag chips, if any.
    if !memo.tags.is_empty() {
        let tags = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .row_spacing(4)
            .column_spacing(4)
            .max_children_per_line(20)
            .halign(gtk::Align::Start)
            .build();
        for tag in &memo.tags {
            let chip = gtk::Label::builder().label(format!("#{tag}")).build();
            chip.add_css_class("badge");
            tags.insert(&chip, -1);
        }
        content_box.append(&tags);
    }

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&content_box)
        .build();

    // --- Header + actions menu ----------------------------------------------
    let header = adw::HeaderBar::new();

    let edit_button = gtk::Button::builder()
        .icon_name("document-edit-symbolic")
        .tooltip_text("Edit")
        .build();
    header.pack_end(&edit_button);

    let menu_button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text("More")
        .build();

    // Build the action menu as buttons in a popover (so labels can be dynamic:
    // Pin/Unpin, Archive/Unarchive).
    let menu_pop = gtk::Popover::builder().build();
    let menu_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();

    let make = |label: &str, icon: &str| {
        let b = gtk::Button::builder().css_classes(["flat"]).build();
        let bx = gtk::Box::builder().spacing(8).build();
        bx.append(&gtk::Image::from_icon_name(icon));
        bx.append(&gtk::Label::new(Some(label)));
        b.set_child(Some(&bx));
        b.set_halign(gtk::Align::Fill);
        b
    };

    let pin_label = if memo.pinned { "Unpin" } else { "Pin" };
    let pin_b = make(pin_label, "view-pin-symbolic");

    let (archive_label, archive_icon) = if memo.state == State::Archived {
        ("Unarchive", "view-restore-symbolic")
    } else {
        ("Archive", "folder-download-symbolic")
    };
    let archive_b = make(archive_label, archive_icon);

    let delete_b = make("Delete", "edit-delete-symbolic");
    delete_b.add_css_class("destructive-action");

    menu_box.append(&pin_b);
    menu_box.append(&archive_b);
    menu_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    menu_box.append(&delete_b);
    menu_pop.set_child(Some(&menu_box));
    menu_button.set_popover(Some(&menu_pop));
    header.pack_end(&menu_button);

    // Wire actions. Each closes the popover, then reports the action up.
    edit_button.connect_clicked(clone!(
        #[strong] on_action,
        move |_| on_action(Action::Edit)
    ));
    pin_b.connect_clicked(clone!(
        #[strong] on_action,
        #[strong] menu_pop,
        move |_| {
            menu_pop.popdown();
            on_action(Action::TogglePin);
        }
    ));
    archive_b.connect_clicked(clone!(
        #[strong] on_action,
        #[strong] menu_pop,
        move |_| {
            menu_pop.popdown();
            on_action(Action::ToggleArchive);
        }
    ));
    delete_b.connect_clicked(clone!(
        #[strong] on_action,
        #[strong] menu_pop,
        move |_| {
            menu_pop.popdown();
            on_action(Action::Delete);
        }
    ));

    let toolbar = adw::ToolbarView::builder().content(&scroller).build();
    toolbar.add_top_bar(&header);

    adw::NavigationPage::builder()
        .title("Memo")
        .tag("detail")
        .child(&toolbar)
        .build()
}
