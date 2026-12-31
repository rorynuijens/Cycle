//! The coach's own words: the morning brief, and where it came from.

use adw::prelude::*;
use std::rc::Rc;

use crate::ui::brief_store::{BriefState, BriefStatus, BriefStore};
use crate::ui::markdown::to_pango;
use crate::ui::AiFailure;

pub struct CoachSection {
    group: adw::PreferencesGroup,
    brief_row: adw::ActionRow,
    refresh_btn: gtk::Button,
    spinner: gtk::Spinner,
    prose_row: adw::ActionRow,
    prose: gtk::Label,
}

impl CoachSection {
    pub fn new(store: Rc<BriefStore>) -> Self {
        let group = adw::PreferencesGroup::builder().title("Coach").build();
        let brief_row = adw::ActionRow::builder().title("Morning brief").build();
        let spinner = gtk::Spinner::builder().visible(false).build();
        brief_row.add_prefix(&spinner);
        // Plain: Start is the page's one primary action.
        let refresh_btn = gtk::Button::builder()
            .label("Refresh")
            .css_classes(["pill"])
            .valign(gtk::Align::Center)
            .tooltip_text("Ask your coach to write today’s brief again")
            .build();
        refresh_btn.connect_clicked(move |_| store.refresh());
        brief_row.add_suffix(&refresh_btn);

        let prose = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .selectable(true)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let prose_row = adw::ActionRow::builder().visible(false).build();
        prose_row.set_child(Some(&prose));
        group.add(&brief_row);
        group.add(&prose_row);
        Self {
            group,
            brief_row,
            refresh_btn,
            spinner,
            prose_row,
            prose,
        }
    }

    pub fn widget(&self) -> &adw::PreferencesGroup {
        &self.group
    }

    /// Show the brief, or say why there is none.
    pub fn apply(&self, state: &BriefState) {
        self.brief_row.set_subtitle(state.provenance());
        self.refresh_btn.set_sensitive(state.can_refresh());
        let loading = state.status == BriefStatus::Loading;
        self.spinner.set_visible(loading);
        self.spinner.set_spinning(loading);

        let trouble = match state.status {
            BriefStatus::NoApiKey => Some(AiFailure::NoApiKey.message()),
            BriefStatus::Failed(failure) => Some(failure.message()),
            _ => None,
        };
        let written = state
            .brief
            .as_ref()
            .map(|b| b.full_prose())
            .filter(|p| !p.trim().is_empty());
        self.prose_row
            .set_visible(written.is_some() || trouble.is_some());
        match (written, trouble) {
            (Some(prose), _) => self.prose.set_markup(&to_pango(&prose)),
            (None, Some(message)) => self.prose.set_text(message),
            (None, None) => self.prose.set_text(""),
        }
    }
}
