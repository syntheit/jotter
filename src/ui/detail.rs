//! Memo detail page: shows the full memo content with a pin / edit / copy /
//! archive / delete action menu. Pushed onto the app's `AdwNavigationView`.
//!
//! Actions are reported back to the list via the shared [`menu::Action`]
//! callback; the list owns the client and the refresh logic, keeping this page
//! presentational. The same menu is reused on each list row (see
//! [`super::row`]).

use adw::prelude::*;
use gtk::glib::clone;

use crate::api::{Client, MemoView};

use super::menu;

/// Build a detail page for `memo`. `on_action` fires on the GTK thread when the
/// user picks an action from the header (the dedicated Edit button or the
/// overflow menu). `on_toggle_task` fires when a task-list checkbox is toggled,
/// with the task's 0-based document index and its new checked state. `client` is
/// used to load inline image attachments.
pub fn page<F, T>(
    client: &Client,
    memo: &MemoView,
    on_action: F,
    on_toggle_task: T,
) -> adw::NavigationPage
where
    F: Fn(menu::Action) + 'static,
    T: Fn(usize, bool) + 'static,
{
    let on_action = std::rc::Rc::new(on_action);

    // --- Content -------------------------------------------------------------
    // Render the Markdown to styled, selectable widgets (headings, lists, code,
    // quotes, links) — see [`super::markdown`]. Task-list checkboxes are
    // interactive: toggling one flips the source line and PATCHes the memo.
    let content = super::markdown::render(&memo.content, on_toggle_task);

    let content_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    content_box.append(&content);

    // Image attachments, shown as a tap-to-enlarge thumbnail gallery below the
    // content. The viewer dialog is anchored to this page's content box.
    if let Some(gallery) = super::attachments::gallery(client, memo, &content_box) {
        content_box.append(&gallery);
    }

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

    // A dedicated Edit button keeps the most common action one tap away; the
    // overflow menu carries the full set (pin/edit/copy/archive/delete).
    let edit_button = gtk::Button::builder()
        .icon_name("document-edit-symbolic")
        .tooltip_text("Edit")
        .build();
    edit_button.connect_clicked(clone!(
        #[strong]
        on_action,
        move |_| on_action(menu::Action::Edit)
    ));
    header.pack_end(&edit_button);

    let menu_button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text("More")
        .build();
    menu_button.set_popover(Some(&menu::popover(memo, move |action| on_action(action))));
    header.pack_end(&menu_button);

    let toolbar = adw::ToolbarView::builder().content(&scroller).build();
    toolbar.add_top_bar(&header);

    adw::NavigationPage::builder()
        .title("Memo")
        .tag("detail")
        .child(&toolbar)
        .build()
}
