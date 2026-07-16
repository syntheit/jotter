//! The per-memo action menu, shared by the detail page header and each list
//! row's trailing overflow button.
//!
//! MoeMemos exposes the same actions from both the memo card and the detail
//! view: Pin/Unpin, Edit, Copy, Archive/Restore, Delete. This module owns the
//! [`Action`] enum (reported back to the list, which owns the client + refresh)
//! and a [`popover`] builder so the row and detail page share one definition of
//! the menu rather than duplicating the button wiring.

use gtk::glib;
use gtk::glib::clone;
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
        ("Unpin", "view-pin-symbolic")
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

/// Build the action popover for `memo`. Each entry closes the popover and fires
/// `on_action` with the chosen [`Action`]. Labels for Pin and Archive reflect
/// the memo's current state. The caller owns wiring the popover to a
/// [`gtk::MenuButton`] and unparenting it when the widget is dropped.
pub fn popover<F>(memo: &MemoView, on_action: F) -> gtk::Popover
where
    F: Fn(Action) + 'static,
{
    let on_action = std::rc::Rc::new(on_action);

    let popover = gtk::Popover::builder().build();
    let menu_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();

    let (pin_label, pin_icon) = pin_entry(memo.pinned);
    let pin_b = entry(pin_label, pin_icon);

    let edit_b = entry("Edit", "document-edit-symbolic");
    let copy_b = entry("Copy", "edit-copy-symbolic");

    let (archive_label, archive_icon) = archive_entry(memo.state);
    let archive_b = entry(archive_label, archive_icon);

    let delete_b = entry("Delete", "edit-delete-symbolic");
    delete_b.add_css_class("destructive-action");

    menu_box.append(&pin_b);
    menu_box.append(&edit_b);
    menu_box.append(&copy_b);
    menu_box.append(&archive_b);
    menu_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    menu_box.append(&delete_b);
    popover.set_child(Some(&menu_box));

    wire(&pin_b, &popover, &on_action, Action::TogglePin);
    wire(&edit_b, &popover, &on_action, Action::Edit);
    wire(&copy_b, &popover, &on_action, Action::Copy);
    wire(&archive_b, &popover, &on_action, Action::ToggleArchive);
    wire(&delete_b, &popover, &on_action, Action::Delete);

    popover
}

/// A flat, left-aligned icon+label button used as a menu entry.
fn entry(label: &str, icon: &str) -> gtk::Button {
    let button = gtk::Button::builder().css_classes(["flat"]).build();
    let bx = gtk::Box::builder().spacing(8).build();
    bx.append(&gtk::Image::from_icon_name(icon));
    bx.append(&gtk::Label::new(Some(label)));
    button.set_child(Some(&bx));
    button.set_halign(gtk::Align::Fill);
    button
}

/// Wire `button` to pop the menu down and report `action`.
fn wire(
    button: &gtk::Button,
    popover: &gtk::Popover,
    on_action: &std::rc::Rc<impl Fn(Action) + 'static>,
    action: Action,
) {
    button.connect_clicked(clone!(
        #[strong]
        on_action,
        #[weak]
        popover,
        move |_| {
            popover.popdown();
            on_action(action);
        }
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_entry_toggles_label() {
        assert_eq!(pin_entry(false).0, "Pin");
        assert_eq!(pin_entry(true).0, "Unpin");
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
