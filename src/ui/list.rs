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
use crate::filter::MemoFilter;
use crate::runtime;

use super::{compose, detail, menu, row};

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
    empty: adw::StatusPage,
    toasts: adw::ToastOverlay,
    search_bar: gtk::SearchBar,
    // Shows the active tag filter with a button to clear it.
    tag_banner: adw::Banner,
    // Shows network / server errors persistently above the list.
    error_banner: adw::Banner,
    // Which memos the list is showing: NORMAL (active) or ARCHIVED.
    state: Cell<State>,
    // Active search / tag filter, rendered to a CEL `filter` on each request.
    filter: RefCell<MemoFilter>,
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

        // Search bar above the list, hidden until toggled from the header.
        let search_entry = gtk::SearchEntry::builder()
            .placeholder_text("Search memos")
            .hexpand(true)
            .build();
        let search_bar = gtk::SearchBar::builder()
            .child(&search_entry)
            .build();

        // Banner showing the active tag filter; hidden until a tag is set.
        let tag_banner = adw::Banner::builder().button_label("Clear").build();

        // Error banner: shown persistently above the list when a load fails,
        // dismissed automatically on the next successful load.
        let error_banner = adw::Banner::builder().build();

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        content.append(&search_bar);
        content.append(&tag_banner);
        content.append(&error_banner);
        content.append(&toasts);
        // Type-ahead: typing anywhere in the list reveals the search bar.
        search_bar.set_key_capture_widget(Some(&content));

        let inner = Rc::new(Inner {
            client,
            nav,
            listbox,
            stack,
            spinner,
            empty,
            toasts,
            search_bar,
            tag_banner,
            error_banner,
            state: Cell::new(State::Normal),
            filter: RefCell::new(MemoFilter::default()),
            memos: RefCell::new(HashMap::new()),
            next_token: RefCell::new(String::new()),
            exhausted: Cell::new(false),
            loading: Cell::new(false),
        });

        let this = MemoList { content, inner };
        this.wire_pagination(&scroller);
        this.wire_row_activation();
        this.wire_search(&search_entry);
        this.wire_tag_banner();
        this
    }

    /// The content widget to embed as a view-stack child.
    pub fn widget(&self) -> &gtk::Box {
        &self.content
    }

    /// The embedded search bar, exposed so the shell can bind a header toggle
    /// to its `search-mode-enabled` property.
    pub fn search_bar(&self) -> &gtk::SearchBar {
        &self.inner.search_bar
    }

    /// The state (active / archived) the list is currently showing.
    pub fn state(&self) -> State {
        self.inner.state.get()
    }

    /// Switch between active and archived memos, then reload. A no-op when
    /// already showing `state`.
    pub fn set_state(&self, state: State) {
        if self.inner.state.get() == state {
            return;
        }
        self.inner.state.set(state);
        self.update_empty_text();
        self.refresh();
    }

    /// Set the free-text search term and reload. A no-op when unchanged, so
    /// repeated `changed` signals with the same text don't refetch.
    pub fn set_search(&self, term: &str) {
        {
            let mut filter = self.inner.filter.borrow_mut();
            if filter.search == term {
                return;
            }
            filter.search = term.to_string();
        }
        self.update_empty_text();
        self.refresh();
    }

    /// Filter the timeline by `tag` (the tag name without `#`); an empty string
    /// clears the tag filter. Reveals a banner naming the active tag. A no-op
    /// when unchanged.
    pub fn set_tag(&self, tag: &str) {
        {
            let mut filter = self.inner.filter.borrow_mut();
            if filter.tag == tag {
                return;
            }
            filter.tag = tag.to_string();
        }
        if tag.is_empty() {
            self.inner.tag_banner.set_revealed(false);
        } else {
            self.inner.tag_banner.set_title(&format!("Filtered by #{tag}"));
            self.inner.tag_banner.set_revealed(true);
        }
        self.update_empty_text();
        self.refresh();
    }

    /// Point the empty-state page at the right message for the current view.
    fn update_empty_text(&self) {
        // An active search/tag filter turns "no memos" into "no results".
        if !self.inner.filter.borrow().is_empty() {
            self.inner
                .empty
                .set_icon_name(Some("edit-find-symbolic"));
            self.inner.empty.set_title("No results");
            self.inner
                .empty
                .set_description(Some("No memos match the current filter."));
            return;
        }
        match self.inner.state.get() {
            State::Archived => {
                self.inner.empty.set_icon_name(Some("user-trash-symbolic"));
                self.inner.empty.set_title("No archived memos");
                self.inner
                    .empty
                    .set_description(Some("Archived memos will show up here."));
            }
            _ => {
                self.inner
                    .empty
                    .set_icon_name(Some("document-edit-symbolic"));
                self.inner.empty.set_title("No memos");
                self.inner
                    .empty
                    .set_description(Some("Write one with the + button."));
            }
        }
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

    fn wire_search(&self, entry: &gtk::SearchEntry) {
        // `search-changed` already debounces keystrokes (~150ms), so we can
        // refresh on each emission; `set_search` no-ops when the term is
        // unchanged. Hiding the bar clears the entry, which reloads unfiltered.
        let this = self.clone();
        entry.connect_search_changed(move |entry| {
            this.set_search(entry.text().trim());
        });
    }

    fn wire_tag_banner(&self) {
        // The banner's "Clear" button drops the tag filter.
        let this = self.clone();
        self.inner
            .tag_banner
            .connect_button_clicked(move |_| this.set_tag(""));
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
        let state = self.inner.state.get();
        let cel = self.inner.filter.borrow().to_cel();

        let this = self.clone();
        runtime::spawn(
            async move { client.list(state, cel.as_deref(), &token).await },
            move |result| {
                this.inner.loading.set(false);
                this.inner.spinner.stop();
                match result {
                    Ok(page) => {
                        // Clear any previous load error on success.
                        this.inner.error_banner.set_revealed(false);
                        *this.inner.next_token.borrow_mut() = page.next_page_token.clone();
                        if page.next_page_token.is_empty() {
                            this.inner.exhausted.set(true);
                        }
                        this.append_page(page.memos);
                    }
                    Err(err) => {
                        // Show the error persistently in the banner so it isn't
                        // auto-dismissed while the user reads it (esp. behind OSK).
                        this.inner.error_banner.set_title(&err.to_string());
                        this.inner.error_banner.set_revealed(true);
                        this.update_visibility();
                    }
                }
            },
        );
    }

    fn append_page(&self, memos: Vec<MemoView>) {
        for m in memos {
            // Capture the concrete memo id in the row's menu callback so each
            // action targets *this* memo, never stale shared state — the same
            // pitfall guarded against in `open_detail`.
            let this = self.clone();
            let id = m.id.clone();
            let tag_this = self.clone();
            let row = row::build(
                &self.inner.client,
                &m,
                move |action| {
                    this.handle_action(&id, action, false);
                },
                move |tag| {
                    tag_this.set_tag(tag);
                },
            );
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

        // Capture the concrete memo id in the callbacks so they never depend on
        // "which page is open" shared state (which the nav view can pop out from
        // under us via the back button / swipe).
        let this = self.clone();
        let action_id = id.clone();
        let toggle_id = id.clone();
        let toggle_this = self.clone();
        let tag_this = self.clone();
        let page = detail::page(
            &self.inner.client,
            &memo,
            move |action| this.handle_action(&action_id, action, true),
            move |index, checked| toggle_this.toggle_task(&toggle_id, index, checked),
            move |tag| tag_this.set_tag(tag),
        );
        self.inner.nav.push(&page);
    }

    /// Flip the memo's `index`-th task-list checkbox to `checked`, PATCH the new
    /// content, and refresh. On success the stored model is updated so a later
    /// re-open of the detail page reflects the change; on failure the detail page
    /// is rebuilt to revert the optimistic checkbox toggle.
    fn toggle_task(&self, id: &str, index: usize, checked: bool) {
        let Some(memo) = self.inner.memos.borrow().get(id).cloned() else {
            return;
        };
        let Some(content) = super::markdown::toggle_task_line(&memo.content, index, checked) else {
            return;
        };
        // No-op if the flip changed nothing (e.g. already in the target state).
        if content == memo.content {
            return;
        }

        let client = self.inner.client.clone();
        let id = id.to_string();
        let this = self.clone();
        runtime::spawn(
            async move { client.set_content(&id, content).await },
            move |result| match result {
                Ok(updated) => {
                    this.inner
                        .memos
                        .borrow_mut()
                        .insert(updated.id.clone(), updated);
                    this.refresh();
                }
                Err(err) => {
                    super::toast(&this.inner.toasts, &err.to_string());
                    // Rebuild the detail page so its checkboxes match the server
                    // (the optimistic toggle didn't stick).
                    this.inner.nav.pop();
                    this.open_detail(memo.id.clone());
                }
            },
        );
    }

    /// Handle a menu action for the memo `id`, from either a list row
    /// (`from_detail = false`) or an open detail page (`from_detail = true`).
    /// When the action came from the detail page the detail view is popped on
    /// success, since its content is now stale; row actions just refresh.
    fn handle_action(&self, id: &str, action: menu::Action, from_detail: bool) {
        let Some(memo) = self.inner.memos.borrow().get(id).cloned() else {
            return;
        };

        match action {
            menu::Action::Edit => {
                let this = self.clone();
                compose::open_edit(
                    &self.content,
                    self.inner.client.clone(),
                    memo,
                    clone!(
                        #[strong] this,
                        move |msg| {
                            super::toast(&this.inner.toasts, &msg);
                            // The edited memo is now stale; pop the detail page
                            // (if it's the open one) and reload.
                            if from_detail {
                                this.inner.nav.pop();
                            }
                            this.refresh();
                        }
                    ),
                );
            }
            menu::Action::TogglePin => self.toggle_pin(id, !memo.pinned, from_detail),
            menu::Action::Copy => self.copy_content(&memo),
            menu::Action::ToggleArchive => {
                let target = match memo.state {
                    State::Archived => State::Normal,
                    _ => State::Archived,
                };
                self.apply_state(id, target, memo.state, from_detail);
            }
            menu::Action::Delete => self.confirm_delete(id, from_detail),
        }
    }

    /// Copy the memo's content to the system clipboard.
    fn copy_content(&self, memo: &MemoView) {
        if let Some(display) = gtk::gdk::Display::default() {
            display.clipboard().set_text(&memo.content);
            super::toast(&self.inner.toasts, "Copied to clipboard");
        }
    }

    fn toggle_pin(&self, id: &str, pinned: bool, close_detail: bool) {
        let client = self.inner.client.clone();
        let id = id.to_string();
        let this = self.clone();
        runtime::spawn(
            async move { client.set_pinned(&id, pinned).await },
            move |result| match result {
                Ok(_) => {
                    super::toast(&this.inner.toasts, if pinned { "Pinned" } else { "Unpinned" });
                    if close_detail {
                        this.inner.nav.pop();
                    }
                    this.refresh();
                }
                Err(err) => super::toast(&this.inner.toasts, &err.to_string()),
            },
        );
    }

    /// Archive or restore the memo `id` on the server, then refresh. `prev` is
    /// the memo's state before the toggle, used to pick the confirmation toast.
    fn apply_state(&self, id: &str, target: State, prev: State, close_detail: bool) {
        let client = self.inner.client.clone();
        let id = id.to_string();
        let this = self.clone();
        runtime::spawn(
            async move { client.set_state(&id, target).await },
            move |result| match result {
                Ok(_) => {
                    super::toast(&this.inner.toasts, menu::archive_toast(prev));
                    if close_detail {
                        this.inner.nav.pop();
                    }
                    this.refresh();
                }
                Err(err) => super::toast(&this.inner.toasts, &err.to_string()),
            },
        );
    }

    fn confirm_delete(&self, id: &str, close_detail: bool) {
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
                this.do_delete(&id, close_detail);
            }
        });
        dialog.present(Some(&self.content));
    }

    fn do_delete(&self, id: &str, close_detail: bool) {
        let client = self.inner.client.clone();
        let id = id.to_string();
        let this = self.clone();
        runtime::spawn(
            async move { client.delete(&id).await },
            move |result| match result {
                Ok(()) => {
                    super::toast(&this.inner.toasts, "Memo deleted");
                    if close_detail {
                        this.inner.nav.pop();
                    }
                    this.refresh();
                }
                Err(err) => super::toast(&this.inner.toasts, &err.to_string()),
            },
        );
    }
}
