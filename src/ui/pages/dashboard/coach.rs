//! The Coach rows: the morning brief, the FTP check-in and the retrospective, each of which
//! opens in a dialog.

use adw::prelude::*;
use chrono::NaiveDate;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;

use super::ftp_check_in::{self, Answers};
use super::retrospective::Retrospective;
use crate::training::ftp_detect::CheckIn;
use crate::ui::brief_store::{BriefState, BriefStatus, BriefStore};
use crate::ui::markdown::to_pango;
use crate::ui::AiFailure;

/// What the open brief dialog is updated through.
struct BriefView {
    provenance: gtk::Label,
    prose: gtk::Label,
    spinner: gtk::Spinner,
    refresh_btn: gtk::Button,
}

impl BriefView {
    fn show(&self, state: &BriefState) {
        self.provenance.set_label(state.provenance());
        if state.status == BriefStatus::OutOfDate {
            self.provenance.set_css_classes(&["warning"]);
        } else {
            self.provenance.set_css_classes(&["dim-label"]);
        }
        let loading = state.status == BriefStatus::Loading;
        self.spinner.set_visible(loading);
        self.spinner.set_spinning(loading);
        self.refresh_btn.set_sensitive(state.can_refresh());
        match body(state) {
            Body::Written(prose) => self.prose.set_markup(&to_pango(&prose)),
            Body::Said(text) => self.prose.set_text(text),
        }
    }
}

/// What the brief dialog has to say.
#[derive(Debug, PartialEq)]
enum Body {
    Written(String),
    Said(&'static str),
}

/// The brief, or why there is none. A brief outlives a failed refresh.
fn body(state: &BriefState) -> Body {
    let prose = state.brief.as_ref().map(|b| b.full_prose());
    if let Some(prose) = prose.filter(|p| !p.trim().is_empty()) {
        return Body::Written(prose);
    }
    Body::Said(match state.status {
        BriefStatus::NoApiKey => AiFailure::NoApiKey.message(),
        BriefStatus::Failed(failure) => failure.message(),
        BriefStatus::Loading => "Your coach is writing today’s brief.",
        BriefStatus::Idle | BriefStatus::OutOfDate => "Your coach has not written one today.",
    })
}

/// A check-in, and what is needed to open it.
#[derive(Clone)]
struct Offer {
    check_in: CheckIn,
    ftp_watts: u32,
    today: NaiveDate,
}

pub struct CoachSection {
    root: gtk::Box,
    store: Rc<BriefStore>,
    answers: Answers,
    brief_row: adw::ActionRow,
    brief_spinner: gtk::Spinner,
    ftp_row: adw::ActionRow,
    /// Shown while the check-in has a new FTP to decide on.
    decide: gtk::Label,
    /// `None` while there is nothing to open: the rides are still being read, or there is no
    /// FTP to judge and the row is hidden.
    offer: RefCell<Option<Offer>>,
    /// The brief dialog on screen, if there is one. This section hears of a new brief and
    /// tells it, because the store cannot be told to forget a listener.
    open_brief: RefCell<Option<BriefView>>,
}

impl CoachSection {
    pub fn new(
        store: Rc<BriefStore>,
        retrospective: Rc<Retrospective>,
        answers: Answers,
    ) -> Rc<Self> {
        let (root, _) = super::section("Coach");
        let list = gtk::ListBox::builder()
            .css_classes(["boxed-list"])
            .selection_mode(gtk::SelectionMode::None)
            .build();
        root.append(&list);
        let row = |title: &str, tooltip: &str| {
            let row = adw::ActionRow::builder()
                .title(title)
                .activatable(true)
                .tooltip_text(tooltip)
                .use_markup(false)
                .build();
            list.append(&row);
            row
        };
        let brief_row = row("Morning Brief", "Read the coach’s full text");
        let ftp_row = row(
            "FTP Check-in",
            "See what your hard rides say about your FTP",
        );
        // There from the start, or it would turn up seconds later, once every ride is read.
        ftp_row.set_subtitle("Reading your rides…");
        ftp_row.set_activatable(false);
        let retro_row = row("Retrospective", "Look back over the week or month");
        retro_row.set_subtitle("A look back over the week or month, written by the coach");

        let brief_spinner = gtk::Spinner::builder().visible(false).build();
        brief_row.add_suffix(&brief_spinner);
        let decide = gtk::Label::builder()
            .label("Your decision")
            .css_classes(["caption-heading", "accent"])
            .visible(false)
            .build();
        ftp_row.add_suffix(&decide);
        for row in [&brief_row, &ftp_row, &retro_row] {
            row.add_suffix(
                &gtk::Image::builder()
                    .icon_name("go-next-symbolic")
                    .css_classes(["dim-label"])
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build(),
            );
        }
        retro_row.connect_activated(move |row| retrospective.open(row));

        let section = Rc::new(Self {
            root,
            store,
            answers,
            brief_row,
            brief_spinner,
            ftp_row,
            decide,
            offer: RefCell::new(None),
            open_brief: RefCell::new(None),
        });
        // Weak in both: the section owns the rows.
        section.brief_row.connect_activated(glib::clone!(
            #[weak]
            section,
            move |_| section.show_brief()
        ));
        section.ftp_row.connect_activated(glib::clone!(
            #[weak]
            section,
            move |row| {
                let offer = section.offer.borrow().clone();
                if let Some(offer) = offer {
                    ftp_check_in::open(
                        row,
                        &offer.check_in,
                        offer.ftp_watts,
                        offer.today,
                        section.answers.clone(),
                    );
                }
            }
        ));
        section
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Say where the brief stands, on the row and in the dialog if it is open.
    pub fn set_brief(&self, state: &BriefState) {
        self.brief_row.set_subtitle(state.provenance());
        let loading = state.status == BriefStatus::Loading;
        self.brief_spinner.set_visible(loading);
        self.brief_spinner.set_spinning(loading);
        if let Some(view) = self.open_brief.borrow().as_ref() {
            view.show(state);
        }
    }

    /// Offer the check-in, or hide its row when there is none to show.
    pub fn set_check_in(&self, check_in: Option<CheckIn>, ftp_watts: u32, today: NaiveDate) {
        self.ftp_row.set_visible(check_in.is_some());
        self.ftp_row.set_activatable(true);
        if let Some(check_in) = &check_in {
            let (line, decision) = ftp_check_in::summary(check_in, ftp_watts);
            self.ftp_row.set_subtitle(&line);
            self.decide.set_visible(decision);
        }
        *self.offer.borrow_mut() = check_in.map(|check_in| Offer {
            check_in,
            ftp_watts,
            today,
        });
    }

    fn show_brief(self: &Rc<Self>) {
        let provenance = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .build();
        let spinner = gtk::Spinner::new();
        let refresh_btn = gtk::Button::builder()
            .label("Refresh")
            .tooltip_text("Ask your coach to write today’s brief again")
            .build();
        let store = Rc::clone(&self.store);
        refresh_btn.connect_clicked(move |_| store.refresh());
        let controls = gtk::Box::builder().spacing(12).build();
        controls.append(&provenance);
        controls.append(&spinner);
        controls.append(&refresh_btn);

        let prose = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .hexpand(true)
            .selectable(true)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let card = gtk::Box::builder().css_classes(["card"]).build();
        card.append(&prose);
        let content = super::dialog_content();
        content.append(&controls);
        content.append(&card);
        let dialog = super::dialog("Morning Brief", &content, Some(super::READING_HEIGHT));
        // Otherwise the text takes the focus, and opens with all of it selected.
        dialog.set_focus(Some(&refresh_btn));

        let view = BriefView {
            provenance,
            prose,
            spinner,
            refresh_btn,
        };
        view.show(&self.store.state());
        *self.open_brief.borrow_mut() = Some(view);
        dialog.connect_closed(glib::clone!(
            #[strong(rename_to = section)]
            self,
            move |_| {
                section.open_brief.replace(None);
            }
        ));
        dialog.present(Some(&self.brief_row));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::brief::DailyBrief;

    #[test]
    fn should_keep_the_brief_when_a_refresh_fails() {
        let brief = DailyBrief {
            readiness: Some("Rested.".into()),
            ..Default::default()
        };
        let state = |brief, status| BriefState { brief, status };
        let failed = BriefStatus::Failed(AiFailure::Request);
        assert_eq!(
            body(&state(Some(brief), failed)),
            Body::Written("**Readiness**\n\nRested.".into())
        );
        assert_eq!(
            body(&state(None, failed)),
            Body::Said(AiFailure::Request.message())
        );
        // An empty one is no brief.
        assert_eq!(
            body(&state(Some(DailyBrief::default()), BriefStatus::NoApiKey)),
            Body::Said(AiFailure::NoApiKey.message())
        );
    }
}
