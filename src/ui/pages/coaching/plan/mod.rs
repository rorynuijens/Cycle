//! "Your Program" — the plan the rider is living with, and what should change
//! about it.
//!
//! The card has four faces, and shows exactly one:
//!
//! * a program is being followed → where it has got to, what was missed, and
//!   any adjustment the rules propose;
//! * a program that has run out → what the block delivered, and the offer to
//!   start the next one locally;
//! * no program, but the calendar holds scheduled workouts that belong to none
//!   → an offer to adopt them, so a rider who plainly has a plan is not told
//!   they have none;
//! * neither → nothing at all. The Build Program section below is the answer.
//!
//! The adjustments come from [`crate::training::program`], which is pure and
//! costs nothing to run. Only "Rebuild with AI" spends the rider's key.

mod adopt;
mod ending;
mod next_block;
mod rebuild;
mod sessions;
#[cfg(test)]
mod shots;
mod status;
#[cfg(test)]
mod testing;

use adw::prelude::*;
use chrono::{Local, NaiveDate};
use sqlx::SqlitePool;
use std::cell::RefCell;
use std::rc::Rc;

use crate::data::{athlete::AthleteProfile, workout::Workout};
use crate::training::program::{
    block_summary, last_day, plan_view, Adjustment, CoachVerdict, ProgramStatus,
};

use super::data::{load_plan_data, PlanData};

pub struct PlanCard {
    root: gtk::Box,
    /// Offers to clear workouts that ended programs left on the calendar.
    leftover_banner: adw::Banner,
    group: adw::PreferencesGroup,
    /// Rows added per reload, tracked so they can be removed cleanly —
    /// AdwPreferencesGroup's first_child() returns internal layout widgets.
    rows: Rc<RefCell<Vec<adw::ActionRow>>>,
    apply_btn: gtk::Button,
    rebuild_btn: gtk::Button,
    end_btn: gtk::Button,
    adopt_btn: gtk::Button,
    rollover_btn: gtk::Button,
    actions: gtk::Box,
    /// What "Apply Adjustments" will write, as of the last reload.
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
    ) -> Rc<Self> {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .visible(false)
            .build();

        let leftover_banner = adw::Banner::builder()
            .button_label("_Remove…")
            .revealed(false)
            .build();
        root.append(&leftover_banner);

        let group = adw::PreferencesGroup::builder()
            .title("Your Program")
            .build();
        root.append(&group);

        let actions = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .halign(gtk::Align::Start)
            .build();

        let apply_btn = gtk::Button::builder()
            .label("Apply Adjustments")
            .css_classes(["pill", "suggested-action"])
            .tooltip_text("Change the upcoming session as suggested")
            .sensitive(false)
            .build();
        let rebuild_btn = gtk::Button::builder()
            .label("Rebuild with AI")
            .css_classes(["pill"])
            .tooltip_text(
                "Ask the AI Coach to replan the remaining weeks around what you have \
                 actually ridden. This sends one request to your AI provider.",
            )
            .build();
        let rollover_btn = gtk::Button::builder()
            .label("Start the Next Block")
            .css_classes(["pill", "suggested-action"])
            .tooltip_text(
                "Build the next block from your own workout library. \
                 Local rules only — nothing is sent to your AI provider.",
            )
            .visible(false)
            .build();
        let adopt_btn = gtk::Button::builder()
            .label("Track These as a Program")
            .css_classes(["pill", "suggested-action"])
            .tooltip_text("Follow the workouts already on your calendar as one program")
            .visible(false)
            .build();
        let end_btn = gtk::Button::builder()
            .label("End Program")
            .css_classes(["pill", "destructive-action"])
            .tooltip_text(
                "Stop following this program and remove its upcoming workouts from \
                 your calendar",
            )
            .hexpand(true)
            .halign(gtk::Align::End)
            .build();

        actions.append(&apply_btn);
        actions.append(&rollover_btn);
        actions.append(&rebuild_btn);
        actions.append(&adopt_btn);
        actions.append(&end_btn);
        root.append(&actions);

        let card = Rc::new(Self {
            root,
            leftover_banner,
            group,
            rows: Rc::new(RefCell::new(Vec::new())),
            apply_btn,
            rebuild_btn,
            end_btn,
            adopt_btn,
            rollover_btn,
            actions,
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
        card.connect_end();
        card.connect_adopt();
        card.connect_leftovers();
        card.connect_rebuild();
        card
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Read the program's state and redraw. Safe to call on every page visit.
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

    fn clear_rows(&self) {
        for row in self.rows.borrow().iter() {
            self.group.remove(row);
        }
        self.rows.borrow_mut().clear();
    }

    fn add_row(&self, row: adw::ActionRow) {
        self.group.add(&row);
        self.rows.borrow_mut().push(row);
    }

    fn render(self: &Rc<Self>, data: PlanData, today: NaiveDate) {
        self.clear_rows();
        self.pending.borrow_mut().clear();
        *self.last_state.borrow_mut() = None;
        *self.last_program.borrow_mut() = data.program.clone();
        *self.last_sessions.borrow_mut() = data.sessions.clone();
        *self.trained.borrow_mut() = data.trained.clone();
        *self.time_off.borrow_mut() = data.time_off.clone();
        *self.program_id.borrow_mut() = data.program.as_ref().map(|p| p.id);

        self.render_leftovers(data.leftovers);
        let Some(program) = data.program else {
            self.render_orphans(data.orphans, data.leftovers.is_some());
            return;
        };

        self.adopt_btn.set_visible(false);
        self.rebuild_btn.set_visible(true);
        self.end_btn.set_visible(true);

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
        self.apply_btn.set_visible(!state.over);
        self.rollover_btn.set_visible(state.over);

        self.group
            .set_description(Some(&Self::describe(&state, last_day(&program))));
        if state.over {
            self.render_finished(&block_summary(&program, &data.sessions, &data.pmc));
        } else {
            self.render_progress(&state, data.metrics.tsb(), today);
            self.render_adjustments(&adjustments, &state);
        }

        *self.pending.borrow_mut() = adjustments;
        self.apply_btn
            .set_sensitive(!self.pending.borrow().is_empty());
        *self.last_state.borrow_mut() = Some(state);
        self.root.set_visible(true);
    }
}
