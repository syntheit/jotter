//! The tags view: a refreshable list of the user's tags with memo counts,
//! fetched from `GetUserStats.tag_count`. Activating a tag row invokes a
//! callback (the shell filters the timeline by it). Kept parallel to
//! [`super::list::MemoList`]: a self-contained widget owning its own load state.

use std::rc::Rc;

use adw::prelude::*;

use crate::api::{Client, Tag};
use crate::runtime;

/// A self-contained tag list widget.
#[derive(Clone)]
pub struct TagList {
    content: gtk::Box,
    inner: Rc<Inner>,
}

struct Inner {
    client: Client,
    listbox: gtk::ListBox,
    stack: gtk::Stack,
    spinner: gtk::Spinner,
    // Error banner shown persistently above the list when a load fails.
    error_banner: adw::Banner,
    // Invoked with a tag name when a tag row is activated.
    on_selected: Rc<dyn Fn(&str)>,
}

impl TagList {
    /// Build the tag list. `on_selected` fires (on the GTK thread) with a tag
    /// name when the user taps a tag.
    pub fn new<F>(client: Client, on_selected: F) -> Self
    where
        F: Fn(&str) + 'static,
    {
        let listbox = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .valign(gtk::Align::Start)
            .build();

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&listbox)
            .build();

        let empty = adw::StatusPage::builder()
            .icon_name("tag-symbolic")
            .title("No tags")
            .description("Add #tags to your memos and they'll show up here.")
            .build();

        let spinner = gtk::Spinner::builder()
            .width_request(32)
            .height_request(32)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let loading_page = adw::Bin::builder().child(&spinner).build();

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        stack.add_named(&scroller, Some("list"));
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&loading_page, Some("loading"));

        // Error banner: shown above the stack when a load fails. Hidden by
        // default; revealed on error, cleared on the next successful load.
        let error_banner = adw::Banner::builder().build();

        let overlay_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        overlay_box.append(&error_banner);
        overlay_box.append(&stack);

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&overlay_box));

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        content.append(&toasts);

        let inner = Rc::new(Inner {
            client,
            listbox,
            stack,
            spinner,
            error_banner,
            on_selected: Rc::new(on_selected),
        });

        let this = TagList { content, inner };
        this.wire_row_activation();
        this
    }

    /// The content widget to embed as a view-stack child.
    pub fn widget(&self) -> &gtk::Box {
        &self.content
    }

    /// Reload the tag list.
    pub fn refresh(&self) {
        while let Some(child) = self.inner.listbox.first_child() {
            self.inner.listbox.remove(&child);
        }
        self.inner.stack.set_visible_child_name("loading");
        self.inner.spinner.start();

        let client = self.inner.client.clone();
        let this = self.clone();
        runtime::spawn(
            async move { client.tags().await },
            move |result| {
                this.inner.spinner.stop();
                match result {
                    Ok(tags) => {
                        // Clear any previous error on success.
                        this.inner.error_banner.set_revealed(false);
                        this.populate(tags);
                    }
                    Err(err) => {
                        // Show the error persistently so it isn't auto-dismissed.
                        this.inner.error_banner.set_title(&err.to_string());
                        this.inner.error_banner.set_revealed(true);
                        // Show the empty page rather than the spinner.
                        this.inner.stack.set_visible_child_name("empty");
                    }
                }
            },
        );
    }

    fn populate(&self, tags: Vec<Tag>) {
        for tag in &tags {
            self.inner.listbox.append(&tag_row(tag));
        }
        self.inner
            .stack
            .set_visible_child_name(if tags.is_empty() { "empty" } else { "list" });
    }

    fn wire_row_activation(&self) {
        let this = self.clone();
        self.inner.listbox.connect_row_activated(move |_, row| {
            let name = row.widget_name();
            if !name.is_empty() {
                (this.inner.on_selected)(&name);
            }
        });
    }
}

/// A single tag row: `#name` with the memo count as a suffix badge. The tag
/// name is stored on the row so activation can recover it. No `go-next-symbolic`
/// chevron — this row doesn't navigate to a new page, it filters the timeline.
fn tag_row(tag: &Tag) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(format!("#{}", tag.name))
        .activatable(true)
        .build();
    row.set_widget_name(&tag.name);

    let count = gtk::Label::builder()
        .label(tag.count.to_string())
        .valign(gtk::Align::Center)
        .build();
    count.add_css_class("badge");
    row.add_suffix(&count);
    row
}
