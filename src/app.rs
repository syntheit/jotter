//! Application shell: the top-level window, adaptive view switcher, and the
//! first-run -> connected transition.
//!
//! Layout:
//!  * An `AdwNavigationView` hosts either the **connect** page (first run) or
//!    the **main** page (once we have credentials). Memo detail pages are pushed
//!    onto this same nav view.
//!  * The main page is an `AdwViewStack` with *Memos* and *Settings* views. On
//!    wide windows the switcher lives in the header; on narrow (phone) windows
//!    an `AdwBreakpoint` moves it to a bottom bar.

use adw::prelude::*;
use gtk::glib;
use gtk::glib::clone;

use crate::api::{Client, State};
use crate::config;
use crate::runtime;
use crate::ui::list::MemoList;
use crate::ui::onboarding;
use crate::ui::tags::TagList;

/// Build the main window and kick off credential loading.
pub fn build_ui(app: &adw::Application) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Jotter")
        .default_width(420)
        .default_height(720)
        .width_request(300)
        .height_request(400)
        .build();

    let nav = adw::NavigationView::new();
    window.set_content(Some(&nav));

    // Show a loading page while we consult the keyring.
    let loading = loading_page();
    nav.push(&loading);

    window.present();

    // Load credentials off the main thread (keyring is async).
    let nav_weak = nav.downgrade();
    let app = app.clone();
    runtime::spawn(config::load(), move |result| {
        let Some(nav) = nav_weak.upgrade() else { return };
        match result {
            Ok(Some(creds)) => {
                let client = Client::new(&creds.url, &creds.token);
                show_main(&app, &nav, client);
            }
            Ok(None) => show_connect(&app, &nav, config::stored_url()),
            Err(err) => {
                tracing::warn!(%err, "keyring unavailable; routing to connect");
                show_connect(&app, &nav, config::stored_url());
            }
        }
    });
}

fn loading_page() -> adw::NavigationPage {
    let spinner = gtk::Spinner::builder()
        .width_request(32)
        .height_request(32)
        .build();
    spinner.start();
    let status = adw::StatusPage::builder()
        .title("Jotter")
        .child(&spinner)
        .build();
    let toolbar = adw::ToolbarView::builder().content(&status).build();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    adw::NavigationPage::builder()
        .title("Jotter")
        .tag("loading")
        .child(&toolbar)
        .build()
}

/// Replace the navigation stack with the connect page.
fn show_connect(app: &adw::Application, nav: &adw::NavigationView, prefill: String) {
    let app = app.clone();
    let nav_weak = nav.downgrade();
    let page = onboarding::page(&prefill, move |client| {
        if let Some(nav) = nav_weak.upgrade() {
            show_main(&app, &nav, client);
        }
    });
    nav.replace(&[page]);
}

/// Replace the navigation stack with the main connected UI.
fn show_main(app: &adw::Application, nav: &adw::NavigationView, client: Client) {
    let page = main_page(app, nav, client);
    nav.replace(&[page]);
}

/// Build the connected main page (view stack + switcher + adaptive breakpoint).
fn main_page(
    app: &adw::Application,
    nav: &adw::NavigationView,
    client: Client,
) -> adw::NavigationPage {
    let memos = MemoList::new(client.clone(), nav.clone());
    let settings = settings_view(app, nav, &client);

    let stack = adw::ViewStack::new();

    // Tapping a tag filters the timeline by it and returns to the Memos view.
    let tags = {
        let memos = memos.clone();
        let stack_weak = stack.downgrade();
        TagList::new(client.clone(), move |tag| {
            let name = tag.to_string();
            if let Some(stack) = stack_weak.upgrade() {
                stack.set_visible_child_name("memos");
            }
            memos.set_tag(&name);
        })
    };

    stack.add_titled_with_icon(
        memos.widget(),
        Some("memos"),
        "Memos",
        "document-edit-symbolic",
    );
    stack.add_titled_with_icon(tags.widget(), Some("tags"), "Tags", "tag-symbolic");
    stack.add_titled_with_icon(
        &settings,
        Some("settings"),
        "Settings",
        "emblem-system-symbolic",
    );

    // --- Header buttons ------------------------------------------------------
    let refresh_btn = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Refresh")
        .build();

    let add_btn = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text("New memo")
        .css_classes(["suggested-action"])
        .build();

    // Toggle between active and archived memos.
    let archived_btn = gtk::ToggleButton::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text("Show archived")
        .build();

    // Reveal / hide the search bar over the timeline.
    let search_btn = gtk::ToggleButton::builder()
        .icon_name("edit-find-symbolic")
        .tooltip_text("Search")
        .build();

    let switcher_title = adw::ViewSwitcher::builder()
        .stack(&stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();

    let header = adw::HeaderBar::builder()
        .title_widget(&switcher_title)
        .build();
    header.pack_end(&add_btn);
    header.pack_end(&refresh_btn);
    header.pack_end(&archived_btn);
    header.pack_start(&search_btn);

    let switcher_bar = adw::ViewSwitcherBar::builder().stack(&stack).build();

    let toolbar = adw::ToolbarView::builder().content(&stack).build();
    toolbar.add_top_bar(&header);
    toolbar.add_bottom_bar(&switcher_bar);

    // Refresh acts on whichever refreshable view is showing (Memos or Tags);
    // add only makes sense on the memo list.
    refresh_btn.connect_clicked(clone!(
        #[strong] memos,
        #[strong] tags,
        #[strong] stack,
        move |_| {
            if stack.visible_child_name().as_deref() == Some("tags") {
                tags.refresh();
            } else {
                memos.refresh();
            }
        }
    ));
    add_btn.connect_clicked(clone!(
        #[strong] memos,
        move |_| memos.open_compose()
    ));

    // Keep the search toggle and the list's search bar in lock-step, so closing
    // the bar with Escape untoggles the button and vice-versa.
    search_btn
        .bind_property("active", memos.search_bar(), "search-mode-enabled")
        .bidirectional()
        .sync_create()
        .build();

    // Toggle switches the timeline between active and archived memos. Composing
    // a new memo only makes sense in the active view, so hide + when archived.
    archived_btn.connect_toggled(clone!(
        #[strong] memos,
        #[strong] add_btn,
        move |btn| {
            let archived = btn.is_active();
            btn.set_tooltip_text(Some(if archived {
                "Show active"
            } else {
                "Show archived"
            }));
            add_btn.set_visible(!archived);
            memos.set_state(if archived {
                State::Archived
            } else {
                State::Normal
            });
        }
    ));

    // Show the right header buttons per view, and lazy-load the tag list the
    // first time it's shown.
    let tags_loaded = std::rc::Rc::new(std::cell::Cell::new(false));
    stack.connect_visible_child_name_notify(clone!(
        #[strong] refresh_btn,
        #[strong] add_btn,
        #[strong] archived_btn,
        #[strong] search_btn,
        #[strong] memos,
        #[strong] tags,
        #[strong] tags_loaded,
        move |stack| {
            let view = stack.visible_child_name();
            let view = view.as_deref();
            let on_memos = view == Some("memos");
            let on_tags = view == Some("tags");
            // Refresh works on both memo and tag views.
            refresh_btn.set_visible(on_memos || on_tags);
            archived_btn.set_visible(on_memos);
            search_btn.set_visible(on_memos);
            // The add button is also hidden while viewing archived memos.
            add_btn.set_visible(on_memos && memos.state() == State::Normal);

            if on_tags && !tags_loaded.replace(true) {
                tags.refresh();
            }
        }
    ));

    // Load the timeline eagerly.
    memos.refresh();

    let page = adw::NavigationPage::builder()
        .title("Jotter")
        .tag("main")
        .child(&toolbar)
        .build();

    // Breakpoint: below 550px show the bottom switcher bar, hide the header one.
    if let Some(window) = app.active_window().and_downcast::<adw::ApplicationWindow>() {
        install_breakpoint(&window, &switcher_bar, &switcher_title);
    }

    page
}

/// Install an adaptive breakpoint on the window: narrow -> reveal bottom switcher
/// and hide the header switcher.
fn install_breakpoint(
    window: &adw::ApplicationWindow,
    bottom: &adw::ViewSwitcherBar,
    header_switcher: &adw::ViewSwitcher,
) {
    // Default (wide): bottom hidden, header switcher shown.
    bottom.set_reveal(false);
    header_switcher.set_visible(true);

    let condition = adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        550.0,
        adw::LengthUnit::Px,
    );
    let breakpoint = adw::Breakpoint::new(condition);

    let reveal = true.to_value();
    breakpoint.add_setter(bottom, "reveal", Some(&reveal));
    let hide = false.to_value();
    breakpoint.add_setter(header_switcher, "visible", Some(&hide));

    window.add_breakpoint(breakpoint);
}

/// The Settings view: returns just the `adw::PreferencesPage` — embedded
/// directly as a stack child.
fn settings_view(
    app: &adw::Application,
    nav: &adw::NavigationView,
    client: &Client,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();

    let server_group = adw::PreferencesGroup::builder().title("Server").build();
    let server_row = adw::ActionRow::builder()
        .title("Connected to")
        .subtitle(client.base_url())
        .build();
    server_group.add(&server_row);

    let disconnect = gtk::Button::builder()
        .label("Disconnect from server")
        .css_classes(["destructive-action", "pill"])
        .halign(gtk::Align::Center)
        .margin_top(12)
        .build();
    let disconnect_group = adw::PreferencesGroup::new();
    disconnect_group.add(&disconnect);

    let about_group = adw::PreferencesGroup::builder().title("About").build();
    let about_row = adw::ActionRow::builder()
        .title("About Jotter")
        .activatable(true)
        .build();
    about_row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    about_group.add(&about_row);

    page.add(&server_group);
    page.add(&disconnect_group);
    page.add(&about_group);

    // Disconnect: confirm, clear keyring, return to connect page.
    disconnect.connect_clicked(clone!(
        #[strong] app,
        #[weak] nav,
        #[strong] page,
        move |_| {
            let dialog = adw::AlertDialog::builder()
                .heading("Disconnect?")
                .body("The stored server URL and token will be removed.")
                .build();
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("disconnect", "Disconnect");
            dialog.set_response_appearance("disconnect", adw::ResponseAppearance::Destructive);
            dialog.set_close_response("cancel");

            let app = app.clone();
            let nav = nav.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "disconnect" {
                    return;
                }
                let app = app.clone();
                let nav = nav.clone();
                runtime::spawn(config::clear(), move |res| {
                    if let Err(err) = res {
                        tracing::warn!(%err, "failed to clear stored credentials on disconnect");
                    }
                    show_connect(&app, &nav, String::new());
                });
            });
            dialog.present(Some(&page));
        }
    ));

    // About dialog.
    about_row.connect_activated(clone!(
        #[strong] page,
        move |_| {
            let about = adw::AboutDialog::builder()
                .application_name("Jotter")
                .application_icon("io.matv.Jotter")
                .version(env!("CARGO_PKG_VERSION"))
                .developer_name("Daniel Miller")
                .website("https://github.com/syntheit/jotter")
                .issue_url("https://github.com/syntheit/jotter/issues")
                .license_type(gtk::License::Gpl30)
                .build();
            about.present(Some(&page));
        }
    ));

    page
}
