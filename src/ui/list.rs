//! The memo timeline view: a refreshable, token-paginated list. Activating a
//! row pushes the memo detail page onto the navigation view, where the user can
//! edit, pin, archive or delete. Exposes a [`MemoList`] handle the shell uses to
//! trigger refreshes and open the composer.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib::clone;

use crate::api::{Client, MemoView, State};
use crate::runtime;

use super::{compose, detail, row};

/// A self-contained memo list widget + its state.
#[derive(Clone)]
pub struct MemoList {
    /// The content widget (toast overlay wrapping the stack) — embed directly.
    content: gtk::Box,
    inner: Rc<Inner>,
}

struct Inner {
    client: Client,
    /// The app's navigation view; detail pages are pushed here.
    nav: adw::NavigationView,
    listbox: gtk::ListBox,
    stack: gtk::Stack,
    spinner: gtk::Spinner,
    toasts: adw::ToastOverlay,
    // id -> full memo, so actions can read the current model without refetch.
    memos: RefCell<HashMap<String, MemoView>>,
    // The next page token; empty means "no more pages" or "not loaded yet".
    next_token: RefCell<String>,
    // True once we've fetched the final page (no next token).
    exhausted: Cell<bool>,
    loading: Cell<bool>,
}

impl MemoList {
    /// Build the timeline. `nav` is the app navigation view used for detail
    /// pages.
    pub fn new(client: Client, nav: adw::NavigationView) -> Self {
        let listbox = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&listbox)
            .build();

        let empty = adw::StatusPage::builder()
            .icon_name("document-edit-symbolic")
            .title("No memos")
            .description("Write one with the + button.")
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

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&stack));

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        content.append(&toasts);

        let inner = Rc::new(Inner {
            client,
            nav,
            listbox,
            stack,
            spinner,
            toasts,
            memos: RefCell::new(HashMap::new()),
            next_token: RefCell::new(String::new()),
            exhausted: Cell::new(false),
            loading: Cell::new(false),
        });

        let this = MemoList { content, inner };
        this.wire_pagination(&scroller);
        this.wire_row_activation();
        this
    }

    /// The content widget to embed as a view-stack child.
    pub fn widget(&self) -> &gtk::Box {
        &self.content
    }

    /// Reload from the first page.
    pub fn refresh(&self) {
        self.inner.next_token.borrow_mut().clear();
        self.inner.exhausted.set(false);
        self.inner.memos.borrow_mut().clear();
        while let Some(child) = self.inner.listbox.first_child() {
            self.inner.listbox.remove(&child);
        }
        self.load(true);
    }

    /// Open the composer for a new memo.
    pub fn open_compose(&self) {
        let this = self.clone();
        compose::open_new(
            &self.content,
            self.inner.client.clone(),
            clone!(
                #[strong] this,
                move |msg| {
                    super::toast(&this.inner.toasts, &msg);
                    this.refresh();
                }
            ),
        );
    }

    // --- internal ------------------------------------------------------------

    fn wire_pagination(&self, scroller: &gtk::ScrolledWindow) {
        let this = self.clone();
        let vadj = scroller.vadjustment();
        vadj.connect_value_changed(move |adj| {
            let remaining = adj.upper() - (adj.value() + adj.page_size());
            if remaining < 200.0 {
                this.load_more();
            }
        });
    }

    fn wire_row_activation(&self) {
        let this = self.clone();
        self.inner.listbox.connect_row_activated(move |_, listrow| {
            if let Some(id) = row::row_id(listrow) {
                this.open_detail(id);
            }
        });
    }

    fn load_more(&self) {
        if self.inner.loading.get() || self.inner.exhausted.get() {
            return;
        }
        // A non-empty next token means there's another page to fetch.
        if self.inner.next_token.borrow().is_empty() {
            return;
        }
        self.load(false);
    }

    /// Fetch a page. `reset` shows the full-view spinner (used for refresh);
    /// otherwise it's a background "load more" using the stored next token.
    fn load(&self, reset: bool) {
        if self.inner.loading.get() {
            return;
        }
        self.inner.loading.set(true);

        if reset {
            self.inner.stack.set_visible_child_name("loading");
            self.inner.spinner.start();
        }

        let token = self.inner.next_token.borrow().clone();
        let client = self.inner.client.clone();

        let this = self.clone();
        runtime::spawn(
            async move { client.list(State::Normal, &token).await },
            move |result| {
                this.inner.loading.set(false);
                this.inner.spinner.stop();
                match result {
                    Ok(page) => {
                        *this.inner.next_token.borrow_mut() = page.next_page_token.clone();
                        if page.next_page_token.is_empty() {
                            this.inner.exhausted.set(true);
                        }
                        this.append_page(page.memos);
                    }
                    Err(err) => {
                        super::toast(&this.inner.toasts, &err.to_string());
                        this.update_visibility();
                    }
                }
            },
        );
    }

    fn append_page(&self, memos: Vec<MemoView>) {
        for m in memos {
            let row = row::build(&m);
            self.inner.listbox.append(&row);
            self.inner.memos.borrow_mut().insert(m.id.clone(), m);
        }
        self.update_visibility();
    }

    fn update_visibility(&self) {
        let has_rows = self.inner.listbox.first_child().is_some();
        self.inner
            .stack
            .set_visible_child_name(if has_rows { "list" } else { "empty" });
    }

    /// Push the detail page for `id` onto the navigation view.
    fn open_detail(&self, id: String) {
        let Some(memo) = self.inner.memos.borrow().get(&id).cloned() else {
            return;
        };

        // Capture the concrete memo id in the action callback so actions never
        // depend on "which page is open" shared state (which the nav view can
        // pop out from under us via the back button / swipe).
        let this = self.clone();
        let page = detail::page(&memo, move |action| {
            this.handle_detail_action(&id, action);
        });
        self.inner.nav.push(&page);
    }

    /// Handle an action from a detail page for the memo `id`.
    fn handle_detail_action(&self, id: &str, action: detail::Action) {
        let Some(memo) = self.inner.memos.borrow().get(id).cloned() else {
            return;
        };

        match action {
            detail::Action::Edit => {
                let this = self.clone();
                compose::open_edit(
                    &self.content,
                    self.inner.client.clone(),
                    memo,
                    clone!(
                        #[strong] this,
                        move |msg| {
                            super::toast(&this.inner.toasts, &msg);
                            // Pop the detail page (its content is now stale) and reload.
                            this.inner.nav.pop();
                            this.refresh();
                        }
                    ),
                );
            }
            detail::Action::TogglePin => self.toggle_pin(id, !memo.pinned),
            detail::Action::ToggleArchive => {
                let target = match memo.state {
                    State::Archived => State::Normal,
                    _ => State::Archived,
                };
                self.set_state(id, target);
            }
            detail::Action::Delete => self.confirm_delete(id),
        }
    }

    fn toggle_pin(&self, id: &str, pinned: bool) {
        let client = self.inner.client.clone();
        let id = id.to_string();
        let this = self.clone();
        runtime::spawn(
            async move { client.set_pinned(&id, pinned).await },
            move |result| match result {
                Ok(_) => {
                    super::toast(&this.inner.toasts, if pinned { "Pinned" } else { "Unpinned" });
                    this.inner.nav.pop();
                    this.refresh();
                }
                Err(err) => super::toast(&this.inner.toasts, &err.to_string()),
            },
        );
    }

    fn set_state(&self, id: &str, state: State) {
        let client = self.inner.client.clone();
        let id = id.to_string();
        let this = self.clone();
        runtime::spawn(
            async move { client.set_state(&id, state).await },
            move |result| match result {
                Ok(_) => {
                    let msg = match state {
                        State::Archived => "Archived",
                        _ => "Unarchived",
                    };
                    super::toast(&this.inner.toasts, msg);
                    this.inner.nav.pop();
                    this.refresh();
                }
                Err(err) => super::toast(&this.inner.toasts, &err.to_string()),
            },
        );
    }

    fn confirm_delete(&self, id: &str) {
        let dialog = adw::AlertDialog::builder()
            .heading("Delete memo?")
            .body("This memo will be permanently deleted.")
            .build();
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("delete", "Delete");
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        let this = self.clone();
        let id = id.to_string();
        dialog.connect_response(None, move |_, response| {
            if response == "delete" {
                this.do_delete(&id);
            }
        });
        dialog.present(Some(&self.content));
    }

    fn do_delete(&self, id: &str) {
        let client = self.inner.client.clone();
        let id = id.to_string();
        let this = self.clone();
        runtime::spawn(
            async move { client.delete(&id).await },
            move |result| match result {
                Ok(()) => {
                    super::toast(&this.inner.toasts, "Memo deleted");
                    this.inner.nav.pop();
                    this.refresh();
                }
                Err(err) => super::toast(&this.inner.toasts, &err.to_string()),
            },
        );
    }
}
