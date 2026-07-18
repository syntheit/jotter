//! The per-memo action menu, shared by the detail page header and each list
//! row's trailing overflow button.
//!
//! MoeMemos exposes the same actions from both the memo card and the detail
//! view: Pin/Unpin, Edit, Copy, Archive/Restore, Delete. This module owns the
//! [`Action`] enum (reported back to the list, which owns the client + refresh)
//! and a [`menu_model`] / [`install_actions`] pair so the row and detail page
//! share one definition of the menu rather than duplicating the button wiring.
//!
//! The menu is built as a `gio::Menu` + `gio::SimpleActionGroup` installed on
//! the widget, giving correct `menu` / `menu-item` ARIA roles, keyboard
//! navigation, and guaranteed ≥44 px touch targets in the popover theme.

use gtk::gio;
use gtk::prelude::*;

use crate::api::{MemoView, State};

/// An action the user triggered on a memo, from either the row menu or the
/// detail header. The list handles it against the concrete memo.
#[derive(Clone, Copy)]
pub enum Action {
    Edit,
    TogglePin,
    /// Copy the memo content to the clipboard.
    Copy,
    ToggleArchive,
    Delete,
}

/// The label + icon for the pin entry, given the memo's current pinned state.
/// Pure so the choice is unit-testable without a display.
pub fn pin_entry(pinned: bool) -> (&'static str, &'static str) {
    if pinned {
        ("Unpin", "view-unpin-symbolic")
    } else {
        ("Pin", "view-pin-symbolic")
    }
}

/// The label + icon for the archive entry. When the memo is already archived
/// the action restores it (MoeMemos labels this "Restore" in the archived
/// list). Pure so it can be unit-tested.
pub fn archive_entry(state: State) -> (&'static str, &'static str) {
    if state == State::Archived {
        ("Restore", "view-restore-symbolic")
    } else {
        ("Archive", "folder-download-symbolic")
    }
}

/// The toast text to show after a successful archive/restore for `state` (the
/// memo's state *before* the toggle).
pub fn archive_toast(state: State) -> &'static str {
    if state == State::Archived {
        "Restored"
    } else {
        "Archived"
    }
}

/// Build a `gio::Menu` describing the per-memo actions. Labels for Pin and
/// Archive reflect the memo's current state. Pair with [`install_actions`] on
/// the widget that hosts this menu.
///
/// The menu uses a section separator between the main actions and the
/// destructive Delete item so `GtkPopoverMenu` renders the visual divider.
pub fn menu_model(memo: &MemoView) -> gio::Menu {
    let (pin_label, pin_icon) = pin_entry(memo.pinned);
    let (archive_label, archive_icon) = archive_entry(memo.state);

    let main_section = gio::Menu::new();
    main_section.append(
        Some(pin_label),
        Some("memo-actions.toggle-pin"),
    );
    main_section.append_item(&labeled_item("Edit", "document-edit-symbolic", "memo-actions.edit"));
    main_section.append_item(&labeled_item("Copy", "edit-copy-symbolic", "memo-actions.copy"));
    main_section.append_item(&labeled_item(archive_label, archive_icon, "memo-actions.toggle-archive"));
    // Give the pin entry its icon via attribute (popover menus render it when present).
    let pin_item = gio::MenuItem::new(Some(pin_label), Some("memo-actions.toggle-pin"));
    pin_item.set_attribute_value("verb-icon", Some(&glib::Variant::from(pin_icon)));
    // Replace the plain append above with the attributed item.
    main_section.remove(0);
    main_section.prepend_item(&pin_item);

    let delete_section = gio::Menu::new();
    delete_section.append_item(&labeled_item("Delete", "edit-delete-symbolic", "memo-actions.delete"));

    let menu = gio::Menu::new();
    menu.append_section(None, &main_section);
    menu.append_section(None, &delete_section);
    menu
}

/// Install a `SimpleActionGroup` named `"memo-actions"` on `widget`, wiring
/// each action to invoke `on_action`. The group is replaced on every call, so
/// this can be called again if the memo state changes (though the menu model
/// also needs to be rebuilt for updated labels).
pub fn install_actions<W, F>(widget: &W, on_action: F)
where
    W: IsA<gtk::Widget>,
    F: Fn(Action) + 'static,
{
    let on_action = std::rc::Rc::new(on_action);
    let group = gio::SimpleActionGroup::new();

    add_action(&group, "toggle-pin", {
        let cb = on_action.clone();
        move |_, _| cb(Action::TogglePin)
    });
    add_action(&group, "edit", {
        let cb = on_action.clone();
        move |_, _| cb(Action::Edit)
    });
    add_action(&group, "copy", {
        let cb = on_action.clone();
        move |_, _| cb(Action::Copy)
    });
    add_action(&group, "toggle-archive", {
        let cb = on_action.clone();
        move |_, _| cb(Action::ToggleArchive)
    });
    add_action(&group, "delete", {
        let cb = on_action.clone();
        move |_, _| cb(Action::Delete)
    });

    widget.insert_action_group("memo-actions", Some(&group));
}

fn add_action<F>(group: &gio::SimpleActionGroup, name: &str, callback: F)
where
    F: Fn(&gio::SimpleAction, Option<&glib::Variant>) + 'static,
{
    let action = gio::SimpleAction::new(name, None);
    action.connect_activate(callback);
    group.add_action(&action);
}

/// Build a `gio::MenuItem` with a `verb-icon` attribute so `GtkPopoverMenu`
/// renders the icon alongside the label.
fn labeled_item(label: &str, icon: &str, action: &str) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), Some(action));
    item.set_attribute_value("verb-icon", Some(&glib::Variant::from(icon)));
    item
}

use gtk::glib;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_entry_toggles_label_and_icon() {
        let (label, icon) = pin_entry(false);
        assert_eq!(label, "Pin");
        assert_eq!(icon, "view-pin-symbolic");
        let (label, icon) = pin_entry(true);
        assert_eq!(label, "Unpin");
        assert_eq!(icon, "view-unpin-symbolic");
    }

    #[test]
    fn archive_entry_restores_when_archived() {
        assert_eq!(archive_entry(State::Normal).0, "Archive");
        assert_eq!(archive_entry(State::Archived).0, "Restore");
        // The unspecified fallback is treated as active, so it archives.
        assert_eq!(archive_entry(State::Unspecified).0, "Archive");
    }

    #[test]
    fn archive_toast_matches_direction() {
        assert_eq!(archive_toast(State::Normal), "Archived");
        assert_eq!(archive_toast(State::Archived), "Restored");
    }
}
