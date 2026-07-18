//! Application shell: the top-level window, adaptive view switcher, and the
//! first-run -> connected transition.
//!
//! Layout:
//!  * An `AdwNavigationView` hosts either the **connect** page (first run) or
//!    the **main** page (once we have credentials). Memo detail pages are pushed
//!    onto this same nav view.
//!  * The main page is an `AdwViewStack` with *Memos* and *Tags* views. On wide
//!    windows the switcher lives in the header; on narrow (phone) windows an
//!    `AdwBreakpoint` moves it to a bottom bar.
//!  * Settings + Refresh + Archive-toggle live in a primary menu button (≤3
//!    header controls: search, add, overflow-menu).

use adw::prelude::*;
use gtk::gio;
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

    // ViewStack has only Memos + Tags; Settings moves to the primary menu button.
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

    // --- Header buttons (≤3 controls) ----------------------------------------
    let add_btn = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text("New memo")
        .css_classes(["suggested-action"])
        .build();

    // Reveal / hide the search bar over the timeline.
    let search_btn = gtk::ToggleButton::builder()
        .icon_name("edit-find-symbolic")
        .tooltip_text("Search")
        .build();

    // Primary menu button: carries Refresh, Archive-toggle, and Settings.
    // This keeps the header to ≤3 controls on narrow (phone) windows.
    let primary_menu = primary_menu_button(app, nav, &client, &memos, &tags, &stack);

    let switcher_title = adw::ViewSwitcher::builder()
        .stack(&stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();

    let header = adw::HeaderBar::builder()
        .title_widget(&switcher_title)
        .build();
    header.pack_end(&add_btn);
    header.pack_end(&primary_menu);
    header.pack_start(&search_btn);

    let switcher_bar = adw::ViewSwitcherBar::builder().stack(&stack).build();

    let toolbar = adw::ToolbarView::builder().content(&stack).build();
    toolbar.add_top_bar(&header);
    toolbar.add_bottom_bar(&switcher_bar);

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

    // Show the right header buttons per view, and lazy-load the tag list the
    // first time it's shown.
    let tags_loaded = std::rc::Rc::new(std::cell::Cell::new(false));
    stack.connect_visible_child_name_notify(clone!(
        #[strong] add_btn,
        #[strong] search_btn,
        #[strong] memos,
        #[strong] tags,
        #[strong] tags_loaded,
        move |stack| {
            let view = stack.visible_child_name();
            let view = view.as_deref();
            let on_memos = view == Some("memos");
            search_btn.set_visible(on_memos);
            // The add button is hidden while viewing archived memos.
            add_btn.set_visible(on_memos && memos.state() == State::Normal);

            if view == Some("tags") && !tags_loaded.replace(true) {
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

/// Build the primary overflow menu button that carries secondary actions:
/// Refresh, Archived toggle, Settings, and About. This keeps the header bar
/// to ≤3 controls (search / add / this menu).
fn primary_menu_button(
    app: &adw::Application,
    nav: &adw::NavigationView,
    client: &Client,
    memos: &MemoList,
    tags: &TagList,
    stack: &adw::ViewStack,
) -> gtk::MenuButton {
    // The menu model describes the items; actions are wired via a
    // SimpleActionGroup installed on the button widget itself.
    let menu = gio::Menu::new();

    let view_section = gio::Menu::new();
    view_section.append(Some("Refresh"), Some("app-menu.refresh"));
    view_section.append(Some("Show Archived"), Some("app-menu.toggle-archived"));

    let settings_section = gio::Menu::new();
    settings_section.append(Some("Settings"), Some("app-menu.settings"));

    menu.append_section(None, &view_section);
    menu.append_section(None, &settings_section);

    let btn = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Menu")
        .menu_model(&menu)
        .build();

    // Archive toggle state: track whether we're currently showing archived memos.
    let archived = std::rc::Rc::new(std::cell::Cell::new(false));

    let group = gio::SimpleActionGroup::new();

    // Refresh action: reloads whichever view is active.
    {
        let memos = memos.clone();
        let tags = tags.clone();
        let stack = stack.clone();
        let refresh = gio::SimpleAction::new("refresh", None);
        refresh.connect_activate(move |_, _| {
            if stack.visible_child_name().as_deref() == Some("tags") {
                tags.refresh();
            } else {
                memos.refresh();
            }
        });
        group.add_action(&refresh);
    }

    // Toggle-archived action: switches the memo list between Normal and Archived.
    {
        let memos = memos.clone();
        let archived = archived.clone();
        let toggle = gio::SimpleAction::new("toggle-archived", None);
        toggle.connect_activate(move |_, _| {
            let now_archived = !archived.get();
            archived.set(now_archived);
            memos.set_state(if now_archived {
                State::Archived
            } else {
                State::Normal
            });
        });
        group.add_action(&toggle);
    }

    // Settings action: open the settings page pushed onto nav.
    {
        let app = app.clone();
        let nav = nav.clone();
        let client = client.clone();
        let settings_action = gio::SimpleAction::new("settings", None);
        settings_action.connect_activate(move |_, _| {
            let page = settings_page(&app, &nav, &client);
            nav.push(&page);
        });
        group.add_action(&settings_action);
    }

    btn.insert_action_group("app-menu", Some(&group));
    btn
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

/// Build the Settings navigation page, pushed onto the nav view from the
/// primary menu button. Contains server info, disconnect, and about.
fn settings_page(
    app: &adw::Application,
    nav: &adw::NavigationView,
    client: &Client,
) -> adw::NavigationPage {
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

    let toolbar = adw::ToolbarView::builder().content(&page).build();
    toolbar.add_top_bar(&adw::HeaderBar::new());

    adw::NavigationPage::builder()
        .title("Settings")
        .tag("settings")
        .child(&toolbar)
        .build()
}
