//! The rows that manage one stored API key.
//!
//! A key is either configured — shown as a status row with edit and remove
//! buttons — or not, in which case a password entry takes its place. The rows
//! swap as the rider moves between those states. The key is read from the keyring
//! to describe it, and again when Edit is pressed; no copy is kept in between.

use adw::prelude::*;

use crate::data::keystore;

/// How a stored key is described without showing it.
///
/// The tail is taken in *characters*, not bytes. The key is pasted by the
/// rider and nothing guarantees it is ASCII, so slicing four bytes off the end
/// could land inside a character and panic.
fn key_subtitle(key: &str) -> String {
    let key = key.trim();
    if key.is_empty() {
        return "Not configured".to_string();
    }
    let chars = key.chars().count();
    if chars >= 8 {
        let tail: String = key.chars().skip(chars - 4).collect();
        format!("Configured · ends in ···{tail}")
    } else {
        // Too short to show a tail without giving away most of the key.
        "Configured".to_string()
    }
}

pub struct ApiKeyRow {
    status: adw::ActionRow,
    entry: adw::PasswordEntryRow,
    cancel: gtk::Button,
}

impl ApiKeyRow {
    /// Build the rows for the key stored under `keystore_key`.
    ///
    /// `title` names the key in the UI; toasts go to `win`.
    pub fn new(win: &adw::PreferencesWindow, title: &str, keystore_key: &'static str) -> Self {
        // Keyring reads are fast local D-Bus calls, not database or network work.
        let current = keystore::get_secret(keystore_key)
            .unwrap_or(None)
            .unwrap_or_default();
        let configured = !current.trim().is_empty();

        let status = adw::ActionRow::builder()
            .title(title)
            .subtitle(key_subtitle(&current))
            .visible(configured)
            .build();

        let edit = gtk::Button::builder()
            .icon_name("document-edit-symbolic")
            .css_classes(["flat", "circular"])
            .tooltip_text("Edit API key")
            .valign(gtk::Align::Center)
            .build();
        let remove = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .css_classes(["destructive-action", "flat", "circular"])
            .tooltip_text("Remove API key")
            .valign(gtk::Align::Center)
            .build();
        status.add_suffix(&edit);
        status.add_suffix(&remove);

        let entry = adw::PasswordEntryRow::builder()
            .title(title)
            .visible(!configured)
            .build();
        entry.set_show_apply_button(true);

        // Only offered when editing an existing key — there is nothing to
        // return to when entering one for the first time.
        let cancel = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .css_classes(["flat", "circular"])
            .tooltip_text("Cancel")
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        entry.add_suffix(&cancel);

        let row = Self {
            status,
            entry,
            cancel,
        };
        row.connect(&edit, &remove, win, keystore_key);
        row
    }

    /// Add both rows to a group, in display order.
    pub fn add_to(&self, group: &adw::PreferencesGroup) {
        group.add(&self.status);
        group.add(&self.entry);
    }

    fn connect(
        &self,
        edit: &gtk::Button,
        remove: &gtk::Button,
        win: &adw::PreferencesWindow,
        keystore_key: &'static str,
    ) {
        let Self {
            status,
            entry,
            cancel,
        } = self;
        // Weak throughout: the buttons are inside these rows, and the rows inside the
        // preferences window (CLAUDE.md §2.4).

        // Edit — prefill the entry and switch to edit mode.
        edit.connect_clicked(glib::clone!(
            #[weak]
            win,
            #[weak]
            status,
            #[weak]
            entry,
            #[weak]
            cancel,
            move |_| {
                let key = match keystore::get_secret(keystore_key) {
                    Ok(key) => key.unwrap_or_default(),
                    Err(e) => {
                        tracing::error!("Could not read {keystore_key}: {e}");
                        toast(&win, "Could not read the API key");
                        return;
                    }
                };
                fill(&entry, &key);
                status.set_visible(false);
                entry.set_visible(true);
                cancel.set_visible(true);
            }
        ));

        // Cancel — back to view mode without saving.
        cancel.connect_clicked(glib::clone!(
            #[weak]
            status,
            #[weak]
            entry,
            move |btn| {
                entry.set_visible(false);
                fill(&entry, "");
                status.set_visible(true);
                btn.set_visible(false);
            }
        ));

        // Remove — clear the key and return to entry mode.
        remove.connect_clicked(glib::clone!(
            #[weak]
            win,
            #[weak]
            status,
            #[weak]
            entry,
            #[weak]
            cancel,
            move |_| {
                fill(&entry, "");
                status.set_visible(false);
                entry.set_visible(true);
                cancel.set_visible(false);
                toast(&win, "API key removed");
                if let Err(e) = keystore::delete_secret(keystore_key) {
                    tracing::error!("Could not clear {keystore_key}: {e}");
                }
            }
        ));

        // Apply — store the key and switch to view mode.
        entry.connect_apply(glib::clone!(
            #[weak]
            win,
            #[weak]
            status,
            #[weak]
            cancel,
            move |entry| {
                let key = entry.text().trim().to_string();
                if key.is_empty() {
                    return;
                }
                // Kept in the field on a failure: it is the only copy there is.
                if let Err(e) = keystore::set_secret(keystore_key, &key) {
                    tracing::error!("Could not save {keystore_key}: {e}");
                    toast(&win, "Could not save the API key");
                    offer_again(entry);
                    return;
                }
                // Never log the key itself (CLAUDE.md §5.6).
                tracing::debug!("{keystore_key} saved (not logged)");
                status.set_subtitle(&key_subtitle(&key));
                status.set_visible(true);
                entry.set_visible(false);
                fill(entry, "");
                cancel.set_visible(false);
                toast(&win, "API key saved");
            }
        ));
    }
}

/// Put `text` in the field as the app's doing, not the rider's: no tick to save it.
///
/// The row takes any change to a focused field for the rider's, but not while its tick is
/// off, and turning that off also forgets an earlier change.
fn fill(entry: &adw::PasswordEntryRow, text: &str) {
    entry.set_show_apply_button(false);
    entry.set_text(text);
    entry.set_show_apply_button(true);
}

/// Bring back the tick for the key in the field, which pressing it took away.
fn offer_again(entry: &adw::PasswordEntryRow) {
    let key = entry.text();
    // Only a change to a focused field brings it back.
    entry.grab_focus();
    entry.set_text("");
    entry.set_text(&key);
    entry.set_position(-1);
}

fn toast(win: &adw::PreferencesWindow, title: &str) {
    win.add_toast(adw::Toast::builder().title(title).timeout(3).build());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_say_nothing_is_configured_for_an_empty_key() {
        assert_eq!(key_subtitle(""), "Not configured");
        assert_eq!(key_subtitle("   "), "Not configured");
    }

    #[test]
    fn should_show_the_last_four_characters_of_a_long_key() {
        assert_eq!(
            key_subtitle("sk-ant-api03-abcd1234"),
            "Configured · ends in ···1234"
        );
    }

    #[test]
    fn should_hide_the_tail_of_a_short_key() {
        // Four of seven characters would give most of it away.
        assert_eq!(key_subtitle("abc1234"), "Configured");
    }

    #[test]
    fn should_show_a_tail_at_exactly_eight_characters() {
        assert_eq!(key_subtitle("abcd1234"), "Configured · ends in ···1234");
    }

    #[test]
    fn should_ignore_whitespace_around_a_pasted_key() {
        assert_eq!(
            key_subtitle("  sk-ant-api03-abcd1234\n"),
            "Configured · ends in ···1234"
        );
    }

    #[test]
    fn should_not_panic_on_a_key_ending_in_multibyte_characters() {
        // Nothing stops the rider pasting arbitrary text into the entry, and
        // taking the last four *bytes* would land inside a character here.
        // "anahtarım-şğüöç" is 15 characters but 20 bytes.
        assert_eq!(
            key_subtitle("anahtarım-şğüöç"),
            "Configured · ends in ···ğüöç"
        );
    }

    #[test]
    fn should_count_characters_not_bytes_when_deciding_to_show_a_tail() {
        // Five characters, but ten bytes — a byte-length test would wrongly
        // treat this as long enough to show a tail.
        assert_eq!(key_subtitle("şğüöç"), "Configured");
    }

    fn buttons(widget: &gtk::Widget, into: &mut Vec<gtk::Button>) {
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            into.push(button.clone());
        }
        let mut child = widget.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            buttons(&c, into);
        }
    }

    fn button(row: &impl IsA<gtk::Widget>, icon: &str) -> gtk::Button {
        let mut all = Vec::new();
        buttons(row.upcast_ref(), &mut all);
        all.into_iter()
            .find(|b| b.icon_name().as_deref() == Some(icon))
            .unwrap_or_else(|| panic!("no {icon} button"))
    }

    fn settle() {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(200) {
            while glib::MainContext::default().iteration(false) {}
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The row counts a change as the rider's only while its field has the focus, so this
    /// needs a real window.
    #[test]
    #[ignore = "needs a display"]
    fn should_offer_to_save_only_what_the_rider_typed() {
        adw::init().expect("a display");
        #[allow(deprecated)]
        let win = adw::PreferencesWindow::new();
        let page = adw::PreferencesPage::new();
        let group = adw::PreferencesGroup::new();
        let row = ApiKeyRow::new(&win, "API Key", "test");
        row.add_to(&group);
        page.add(&group);
        win.add(&page);
        win.present();
        settle();

        let tick = button(&row.entry, "adw-entry-apply-symbolic");
        let edit = button(&row.status, "document-edit-symbolic");
        let remove = button(&row.status, "user-trash-symbolic");
        let press = |b: &gtk::Button| {
            b.emit_clicked();
            settle();
        };
        // What the rider types, with the field focused as it is then.
        let type_key = || {
            row.entry.grab_focus();
            settle();
            row.entry.set_text("a-new-key-1234");
            settle();
            assert!(tick.is_child_visible(), "typing must offer the tick");
        };
        let mut wrong = Vec::new();
        let mut check = |step: &str, wanted: bool| {
            if tick.is_child_visible() != wanted {
                wrong.push(format!("{step}: tick {}", tick.is_child_visible()));
            }
        };

        type_key();
        press(&tick);
        assert!(row.status.is_visible(), "saved");
        press(&edit);
        check("save, edit", false);
        row.entry.grab_focus();
        press(&row.cancel);
        press(&edit);
        check("cancel untouched, edit", false);
        type_key();
        press(&row.cancel);
        press(&edit);
        check("type, cancel, edit", false);
        type_key();
        press(&tick);
        press(&remove);
        check("save, remove", false);

        type_key();
        // Pressing the tick takes it away before the save is tried.
        row.entry.set_show_apply_button(false);
        row.entry.set_show_apply_button(true);
        assert!(!tick.is_child_visible());
        offer_again(&row.entry);
        settle();
        check("failed save", true);
        assert_eq!(row.entry.text(), "a-new-key-1234");

        win.destroy();
        assert!(wrong.is_empty(), "{}", wrong.join("; "));
    }
}
