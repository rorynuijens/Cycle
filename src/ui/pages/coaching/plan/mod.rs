//! The plan the rider is living with, and what should change about it.
//!
//! It has four faces, and shows exactly one:
//!
//! * a program is being followed → where it has got to, any change the rules
//!   suggest, and every week on the training sheet;
//! * a program that has run out → what the block delivered, the offer to start
//!   the next one locally, and the weeks as they were ridden;
//! * no program, but the calendar holds scheduled workouts that belong to none
//!   → an offer to adopt them, so a rider who plainly has a plan is not told
//!   they have none;
//! * neither → nothing at all. The Build Program section below is the answer.
//!
//! The adjustments come from [`crate::training::program`], which is pure and
//! costs nothing to run. Only rebuilding with the coach spends the rider's key.

mod adopt;
mod ending;
mod next_block;
mod rebuild;
mod sessions;
mod sheet;
#[cfg(test)]
mod shots;
mod status;
#[cfg(test)]
mod testing;

use adw::prelude::*;
use chrono::{Local, NaiveDate};
use gtk::gio;
use sqlx::SqlitePool;
use std::cell::RefCell;
use std::rc::Rc;

use crate::data::{athlete::AthleteProfile, workout::Workout};
use crate::training::plan_outline::plan_weeks;
use crate::training::program::{
    block_summary, mark_trained, plan_view, Adjustment, CoachVerdict, ProgramStatus,
};
use crate::ui::pages::calendar::{marks::ProgramOverlay, opener::SessionOpener};

use super::data::{load_plan_data, PlanData};

pub struct PlanCard {
    opener: SessionOpener,
    root: gtk::Box,
    /// Offers to clear workouts that ended programs left on the calendar.
    leftover_banner: adw::Banner,
    /// Where the plan stands, with its menu.
    head: gtk::Box,
    title: gtk::Label,
    subtitle: gtk::Label,
    /// Why nothing is suggested, when nothing is.
    remark: gtk::Label,
    menu_btn: gtk::MenuButton,
    suggestion: status::SuggestionCard,
    /// The next block, once the plan is over.
    next_block: Offer,
    /// Loose workouts that could be followed as a plan.
    adopt: Offer,
    sheet_section: gtk::Box,
    sheet_title: gtk::Label,
    sheet: sheet::Sheet,
    /// What "Swap Session" will write, as of the last reload.
    pending: Rc<RefCell<Vec<Adjustment>>>,
    /// The program on screen, so the action buttons know what they act on.
    program_id: Rc<RefCell<Option<i64>>>,
    /// The state the card was last drawn from, which the AI rebuild describes
    /// to the coach rather than reading the whole plan a second time.
    last_state: Rc<RefCell<Option<ProgramStatus>>>,
    /// The program, its sessions, the days really trained and the days away, as
    /// of the last reload — everything the roll-over needs to build the next
    /// block without going back to the database on the main thread.
    last_program: Rc<RefCell<Option<crate::training::program::Program>>>,
    last_sessions: Rc<RefCell<Vec<crate::training::program::PlannedSession>>>,
    trained: Rc<RefCell<std::collections::HashSet<NaiveDate>>>,
    time_off: Rc<RefCell<Vec<NaiveDate>>>,
    /// What the morning brief made of today, as of the last time it changed.
    ///
    /// Held rather than passed in because the card reloads on navigation and
    /// the brief arrives on its own schedule; whichever happens last must still
    /// see the other.
    verdict: Rc<std::cell::Cell<CoachVerdict>>,
    athlete: Rc<RefCell<AthleteProfile>>,
    workouts: Rc<Vec<Workout>>,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    on_toast: Rc<dyn Fn(adw::Toast)>,
}

impl PlanCard {
    pub fn new(
        pool: SqlitePool,
        rt_handle: tokio::runtime::Handle,
        athlete: Rc<RefCell<AthleteProfile>>,
        workouts: Rc<Vec<Workout>>,
        on_toast: Rc<dyn Fn(adw::Toast)>,
        on_start_workout: Rc<dyn Fn(Workout)>,
        on_start_route: crate::ui::StartRouteHolder,
    ) -> Rc<Self> {
        let column = |spacing: i32| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(spacing)
                .build()
        };
        let root = column(24);
        root.set_visible(false);

        let leftover_banner = adw::Banner::builder()
            .button_label("_Remove…")
            .revealed(false)
            .build();
        root.append(&leftover_banner);

        let line = |classes: &[&str]| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .css_classes(classes.to_vec())
                .build()
        };
        let head = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();
        let words = column(6);
        words.set_hexpand(true);
        let title = line(&["title-1"]);
        let subtitle = line(&["dim-label"]);
        let remark = line(&["dim-label"]);
        words.append(&title);
        words.append(&subtitle);
        words.append(&remark);
        head.append(&words);
        let menu_btn = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("Plan Menu")
            .css_classes(["flat"])
            .valign(gtk::Align::Start)
            .build();
        head.append(&menu_btn);
        root.append(&head);

        let suggestion = status::SuggestionCard::new();
        root.append(suggestion.widget());
        let next_block = Offer::new("Start Next Block…");
        root.append(&next_block.root);
        let adopt = Offer::new("Follow as a Plan");
        root.append(&adopt.root);

        let sheet_section = column(12);
        let sheet_head = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();
        let sheet_title = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["heading"])
            .build();
        sheet_head.append(&sheet_title);
        sheet_head.append(
            &gtk::Label::builder()
                .label("Wider is longer, taller is harder")
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        sheet_section.append(&sheet_head);
        let sheet = sheet::Sheet::new();
        sheet_section.append(sheet.widget());
        root.append(&sheet_section);

        let opener = SessionOpener {
            pool: pool.clone(),
            rt_handle: rt_handle.clone(),
            workouts: Rc::clone(&workouts),
            athlete: Rc::clone(&athlete),
            on_start_workout,
            on_start_route,
            on_toast: Rc::clone(&on_toast),
            reload: Rc::new(RefCell::new(None)),
            busy: Rc::default(),
        };

        let card = Rc::new(Self {
            opener,
            root,
            leftover_banner,
            head,
            title,
            subtitle,
            remark,
            menu_btn,
            suggestion,
            next_block,
            adopt,
            sheet_section,
            sheet_title,
            sheet,
            pending: Rc::new(RefCell::new(Vec::new())),
            program_id: Rc::new(RefCell::new(None)),
            last_state: Rc::new(RefCell::new(None)),
            last_program: Rc::new(RefCell::new(None)),
            last_sessions: Rc::new(RefCell::new(Vec::new())),
            trained: Rc::new(RefCell::new(std::collections::HashSet::new())),
            time_off: Rc::new(RefCell::new(Vec::new())),
            verdict: Rc::new(std::cell::Cell::new(CoachVerdict::Proceed)),
            athlete,
            workouts,
            pool,
            rt_handle,
            on_toast,
        });

        card.connect_apply();
        card.connect_rollover();
        card.connect_adopt();
        card.connect_leftovers();
        card.connect_menu();
        card.connect_sessions();
        card
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Pressing a session opens the Calendar's own dialog for it, and a change
    /// made there redraws this page.
    fn connect_sessions(self: &Rc<Self>) {
        // Weak, both: the card owns the sheet and the opener.
        let card = Rc::downgrade(self);
        *self.opener.reload.borrow_mut() = Some(Rc::new(move || {
            if let Some(card) = card.upgrade() {
                card.reload();
            }
        }));
        let card = Rc::downgrade(self);
        self.sheet.connect_open(move |entry_id, from| {
            let Some(card) = card.upgrade() else { return };
            let overlay = ProgramOverlay {
                program: card.last_program.borrow().clone(),
                adjustment: card.pending.borrow().first().cloned(),
            };
            card.opener.load_and_show(from, entry_id, overlay);
        });
    }

    /// The menu's two actions. What its entries say depends on the plan, so
    /// [`Self::render`] sets those.
    fn connect_menu(self: &Rc<Self>) {
        let actions = gio::SimpleActionGroup::new();
        for (name, act) in [
            ("rebuild", Self::ask_to_rebuild as fn(&Rc<Self>)),
            ("end", Self::ask_to_end),
        ] {
            let action = gio::SimpleAction::new(name, None);
            // Weak: the card holds the widget that holds this action.
            let card = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(card) = card.upgrade() {
                    act(&card);
                }
            });
            actions.add_action(&action);
        }
        self.root.insert_action_group("plan", Some(&actions));
    }

    fn set_menu(&self, over: bool) {
        let menu = gio::Menu::new();
        let (rebuild, end) = (gio::Menu::new(), gio::Menu::new());
        rebuild.append(
            Some(if over {
                "Plan the Next Weeks with the Coach…"
            } else {
                "Rebuild Remaining Weeks…"
            }),
            Some("plan.rebuild"),
        );
        end.append(Some("End Plan…"), Some("plan.end"));
        menu.append_section(None, &rebuild);
        menu.append_section(None, &end);
        self.menu_btn.set_menu_model(Some(&menu));
    }

    /// Record what the morning brief said, and redraw if it changed.
    ///
    /// Only a change redraws: the store notifies on every state transition,
    /// including ones that say nothing about the verdict, and reloading the
    /// plan on each of those would re-query the database for nothing.
    pub fn set_verdict(self: &Rc<Self>, verdict: CoachVerdict) {
        if self.verdict.replace(verdict) != verdict {
            self.reload();
        }
    }

    /// Read the program's state and redraw. Safe to call on every page visit.
    pub fn reload(self: &Rc<Self>) {
        let today = Local::now().date_naive();
        let ftp = self.athlete.borrow().ftp_watts;
        let card = Rc::clone(self);
        let pool = self.pool.clone();

        crate::ui::spawn_to_main(
            &self.rt_handle.clone(),
            async move { load_plan_data(&pool, today, ftp).await },
            move |result| match result {
                Ok(data) => card.render(data, today),
                // The card describes itself or it is not shown. An empty one
                // would read as "you have no program", which is a claim about
                // the rider rather than about the database.
                Err(e) => {
                    tracing::error!("Could not load your program: {e}");
                    card.root.set_visible(false);
                }
            },
        );
    }

    fn render(self: &Rc<Self>, data: PlanData, today: NaiveDate) {
        self.pending.borrow_mut().clear();
        *self.last_state.borrow_mut() = None;
        *self.last_program.borrow_mut() = data.program.clone();
        *self.last_sessions.borrow_mut() = data.sessions.clone();
        *self.trained.borrow_mut() = data.trained.clone();
        *self.time_off.borrow_mut() = data.time_off.clone();
        *self.program_id.borrow_mut() = data.program.as_ref().map(|p| p.id);

        self.render_leftovers(data.leftovers);
        let following = data.program.is_some();
        self.head.set_visible(following);
        self.sheet_section.set_visible(following);
        let Some(program) = data.program else {
            self.suggestion.widget().set_visible(false);
            self.next_block.root.set_visible(false);
            self.render_orphans(data.orphans);
            // Leftovers are worth showing with no plan at all: the card then
            // holds the banner and nothing else.
            self.root
                .set_visible(data.orphans.is_some() || data.leftovers.is_some());
            return;
        };
        self.adopt.root.set_visible(false);

        // The brief says how hard today should be; these rules decide what
        // that means for the plan, and are the only thing that produces an
        // adjustment. One authority, so the rider gets one answer — the
        // calendar reads the same `plan_view`.
        let (state, adjustments) = plan_view(
            &program,
            &data.sessions,
            &data.trained,
            &data.metrics,
            &data.wellness,
            &self.workouts,
            today,
            self.verdict.get(),
        );

        // One suggested action at a time: once the plan is over, starting the
        // next block is the thing to do and there is nothing left to adjust.
        let sessions = mark_trained(&data.sessions, &data.trained);
        self.set_menu(state.over);
        if state.over {
            let summary = block_summary(&program, &sessions, &data.pmc);
            self.render_finished(&program, &summary, today);
        } else {
            self.render_status(&program, &sessions, &state, &adjustments, today);
        }
        self.next_block.root.set_visible(state.over);
        self.suggestion
            .widget()
            .set_visible(!state.over && !adjustments.is_empty());

        let weeks = plan_weeks(&program, &sessions, today);
        self.sheet_title.set_label(&if state.over {
            "The Weeks You Rode".to_string()
        } else {
            status::weeks_title(weeks.len())
        });
        let notes = self.session_notes(&program, &state, today);
        let ftp = self.athlete.borrow().ftp_watts;
        self.sheet.set(&weeks, notes, &self.workouts, ftp);

        *self.pending.borrow_mut() = adjustments;
        *self.last_state.borrow_mut() = Some(state);
        self.root.set_visible(true);
    }
}

/// Something the rider could do next, with the button that does it.
struct Offer {
    root: gtk::Box,
    title: gtk::Label,
    text: gtk::Label,
    button: gtk::Button,
}

impl Offer {
    fn new(action: &str) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(18)
            .css_classes(["card", "plan-offer"])
            .visible(false)
            .build();
        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .build();
        let line = |class: &str| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .css_classes([class])
                .build()
        };
        let (title, text) = (line("title-3"), line("dim-label"));
        words.append(&title);
        words.append(&text);
        root.append(&words);
        let button = gtk::Button::builder()
            .label(action)
            .css_classes(["suggested-action"])
            .valign(gtk::Align::Center)
            .build();
        root.append(&button);
        Self {
            root,
            title,
            text,
            button,
        }
    }

    fn show(&self, title: &str, text: &str) {
        self.title.set_label(title);
        self.text.set_label(text);
        self.root.set_visible(true);
    }
}
