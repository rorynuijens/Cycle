//! The Coach card: the morning brief's read on the numbers above it.

use adw::prelude::*;
use std::rc::Rc;

use crate::ui::brief_store::{BriefState, BriefStatus, BriefStore};
use crate::ui::pages::dashboard::ai_output::AiOutput;
use crate::ui::AiFailure;

/// The Coach card.
pub struct CoachCard {
    root: gtk::Box,
    analysis: AiOutput,
    provenance: gtk::Label,
    analyse_btn: gtk::Button,
    analyse_spinner: gtk::Spinner,
}

impl CoachCard {
    pub fn new(brief_store: Rc<BriefStore>) -> Self {
        let root = gtk::Box::builder()
            .css_classes(["card"])
            .orientation(gtk::Orientation::Vertical)
            .build();

        // ── Fitness analysis ──────────────────────────────────────────────
        let header = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .margin_top(12)
            .margin_bottom(6)
            .margin_start(12)
            .margin_end(12)
            .build();
        header.append(
            &gtk::Image::builder()
                .icon_name("chat-message-new-symbolic")
                .css_classes(["dim-label"])
                .build(),
        );
        let title_col = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .build();
        title_col.append(
            &gtk::Label::builder()
                .label("Coach")
                .css_classes(["heading"])
                .halign(gtk::Align::Start)
                .tooltip_text("Your morning brief's read on what your training load is doing")
                .build(),
        );
        // Where this came from — the same sentence the dashboard and Coaching
        // page show, so three cards cannot describe one brief three ways.
        let provenance = gtk::Label::builder()
            .label("")
            .halign(gtk::Align::Start)
            .css_classes(["caption", "dim-label"])
            .build();
        title_col.append(&provenance);
        header.append(&title_col);

        let analyse_spinner = gtk::Spinner::new();
        analyse_spinner.set_visible(false);
        header.append(&analyse_spinner);

        // Refreshes the one brief behind all three cards, not this card alone.
        let analyse_btn = gtk::Button::builder()
            .icon_name("view-refresh-symbolic")
            .css_classes(["flat", "circular"])
            .tooltip_text("Ask your coach to write today's brief again")
            .valign(gtk::Align::Center)
            .build();
        {
            let store = Rc::clone(&brief_store);
            analyse_btn.connect_clicked(move |_| store.refresh());
        }
        header.append(&analyse_btn);
        root.append(&header);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let analysis = AiOutput::new("Your morning brief will appear here.", 12);
        root.append(&analysis.container);

        Self {
            root,
            analysis,
            provenance,
            analyse_btn,
            analyse_spinner,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Render the daily brief's slice of what the training load is doing.
    ///
    /// This card used to make its own request, with its own cache that was
    /// never invalidated — so it could describe a fitness state months out of
    /// date while the dashboard described today's. Now it shows a section of
    /// the same brief every other card shows.
    pub fn apply_brief(&self, state: &BriefState) {
        self.provenance.set_label(state.provenance());
        self.analyse_btn.set_sensitive(state.can_refresh());

        let loading = state.status == BriefStatus::Loading;
        self.analyse_spinner.set_visible(loading);
        if loading {
            self.analyse_spinner.start();
        } else {
            self.analyse_spinner.stop();
        }

        match state.brief.as_ref().and_then(|b| b.form_slice()) {
            Some(text) => self.analysis.set_text(text),
            None => self.analysis.set_status(match state.status {
                BriefStatus::Loading => "Asking your coach…",
                BriefStatus::NoApiKey => AiFailure::NoApiKey.message(),
                BriefStatus::Failed(failure) => failure.message(),
                _ => "Your morning brief will appear here.",
            }),
        }
    }
}
