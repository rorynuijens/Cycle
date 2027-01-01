//! The draft: a built plan on the sheet, before anything changes.

use adw::prelude::*;
use chrono::{Duration, Local, NaiveDate};
use sqlx::SqlitePool;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use super::builder::DraftSlot;
use super::sheet::{picture, Sheet};
use crate::ai::plan_draft::{PlanDraft, Settled};
use crate::data::{ai_cache, athlete::AthleteProfile, db, workout::Workout};
use crate::training::plan_outline::plan_weeks;
use crate::training::program::{PlannedSession, Program};

pub(super) struct DraftPage {
    page: adw::NavigationPage,
    title: gtk::Label,
    subtitle: gtk::Label,
    left_out: gtk::Label,
    replaces: gtk::Label,
    discard_btn: gtk::Button,
    use_btn: gtk::Button,
    sheet: Sheet,
    /// The library place of each session on the sheet, by its entry id there.
    shown: RefCell<Vec<usize>>,
    busy: Cell<bool>,
    draft: DraftSlot,
    links: Links,
    athlete: Rc<RefCell<AthleteProfile>>,
    workouts: Rc<Vec<Workout>>,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    on_toast: Rc<dyn Fn(adw::Toast)>,
}

/// What the draft tells the page it sits in.
pub(super) struct Links {
    pub on_used: Box<dyn Fn()>,
    pub on_discarded: Box<dyn Fn()>,
}

/// How many sessions are left out, and why. `None` when none are.
fn left_out_text(settled: &Settled) -> Option<String> {
    let mut parts = Vec::new();
    let are = |n: usize| match n {
        1 => "1 session is".to_string(),
        n => format!("{n} sessions are"),
    };
    if settled.away > 0 {
        parts.push(format!(
            "{} left out because you are away.",
            are(settled.away)
        ));
    }
    if settled.past > 0 {
        parts.push(format!(
            "{} left out because the day has passed.",
            are(settled.past)
        ));
    }
    if !settled.unknown.is_empty() {
        let mut names = settled.unknown.clone();
        names.sort();
        names.dedup();
        parts.push(format!(
            "{} left out because your library does not have {}.",
            are(settled.unknown.len()),
            names.join(", ")
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// What using the draft does to the plan the rider has. `replaced` is how many
/// of its sessions would go.
fn replaces_text(replaced: usize, start: NaiveDate) -> String {
    let day = start.format("%-d %B");
    match replaced {
        0 => format!("It goes on your calendar from {day}. Nothing already there changes."),
        n => format!(
            "It replaces the {} you have planned from {day}. Everything before that day stays, \
             and so do the rides you have done.",
            if n == 1 {
                "session".to_string()
            } else {
                format!("{n} sessions")
            }
        ),
    }
}

/// The draft's title, and the days it runs over.
fn heading(settled: &Settled, weeks: u32) -> (String, String) {
    let count = settled.sessions.len();
    let (Some((_, first)), Some((_, last))) = (settled.sessions.first(), settled.sessions.last())
    else {
        return (
            "Nothing left to ride".to_string(),
            "Every session in this draft falls away. Discard it and build another.".to_string(),
        );
    };
    (
        format!(
            "{weeks} week{}, {count} session{}",
            if weeks == 1 { "" } else { "s" },
            if count == 1 { "" } else { "s" }
        ),
        format!(
            "{} to {}.",
            first.format("%A %-d %B"),
            last.format("%A %-d %B")
        ),
    )
}

/// The settled draft as the sheet takes a plan.
fn as_sessions(settled: &Settled, library: &[Workout]) -> Vec<PlannedSession> {
    settled
        .sessions
        .iter()
        .enumerate()
        .filter_map(|(id, (at, date))| {
            let workout = library.get(*at)?;
            Some(PlannedSession {
                entry_id: id as i64,
                date: *date,
                workout_id: workout.id,
                workout_name: workout.name.clone(),
                category: workout.category,
                tss: workout.tss,
                duration_secs: workout.duration_secs,
                completed: false,
                trained: false,
                adjusted_from: None,
                previous_step_name: None,
            })
        })
        .collect()
}

async fn time_off_during(
    pool: &SqlitePool,
    draft: &PlanDraft,
) -> anyhow::Result<HashSet<NaiveDate>> {
    let last = draft.start_monday + Duration::weeks(i64::from(draft.weeks()));
    Ok(db::load_time_off_between(
        pool,
        &draft.start_monday.format("%Y-%m-%d").to_string(),
        &last.format("%Y-%m-%d").to_string(),
    )
    .await?
    .into_iter()
    .map(|t| t.date)
    .collect())
}

/// The days away during the draft, and how many planned sessions it replaces.
async fn load(pool: &SqlitePool, draft: &PlanDraft) -> anyhow::Result<(HashSet<NaiveDate>, usize)> {
    let time_off = time_off_during(pool, draft).await?;
    let replaced = match db::active_program(pool).await? {
        Some(program) => db::load_program_sessions(pool, program.id)
            .await?
            .iter()
            .filter(|s| !s.completed && s.date >= draft.start_monday)
            .count(),
        None => 0,
    };
    Ok((time_off, replaced))
}

/// Put the draft on the calendar, and say how many sessions that was. None
/// written is a draft with nothing left in it, and the old plan still stands.
async fn use_draft(
    pool: &SqlitePool,
    draft: &PlanDraft,
    library: &[Workout],
    today: NaiveDate,
) -> anyhow::Result<usize> {
    // Read again rather than trusting the page: a trip may have been booked
    // while the draft waited.
    let time_off = time_off_during(pool, draft).await?;
    let sessions: Vec<(i64, NaiveDate)> = draft
        .settle(library, &time_off, today)
        .sessions
        .iter()
        .filter_map(|(at, date)| Some((library.get(*at)?.id, *date)))
        .collect();
    if sessions.is_empty() {
        return Ok(0);
    }
    db::replace_program(
        pool,
        draft.start_monday,
        draft.weeks(),
        &draft.training_days,
        draft.cycle(),
        &sessions,
    )
    .await?;
    if let Err(e) = ai_cache::save_plan_draft(pool, None).await {
        // The plan is in place; a draft that lingers is only untidy.
        tracing::error!("Could not clear the used plan draft: {e}");
    }
    Ok(sessions.len())
}

impl DraftPage {
    #[allow(clippy::too_many_arguments)] // page constructor wiring
    pub fn new(
        pool: SqlitePool,
        rt_handle: tokio::runtime::Handle,
        athlete: Rc<RefCell<AthleteProfile>>,
        workouts: Rc<Vec<Workout>>,
        on_toast: Rc<dyn Fn(adw::Toast)>,
        draft: DraftSlot,
        links: Links,
    ) -> Rc<Self> {
        let label = |class: &str| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .css_classes([class])
                .build()
        };
        let column = |spacing: i32| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(spacing)
                .build()
        };
        let root = column(24);
        let head = column(6);
        let title = label("title-1");
        let subtitle = label("dim-label");
        let left_out = label("dim-label");
        head.append(&title);
        head.append(&subtitle);
        head.append(&left_out);
        root.append(&head);

        let card = gtk::Box::builder()
            .spacing(12)
            .css_classes(["card", "plan-offer"])
            .build();
        let words = column(6);
        words.set_hexpand(true);
        let question = label("title-3");
        question.set_label("Use this plan?");
        words.append(&question);
        let replaces = label("dim-label");
        words.append(&replaces);
        card.append(&words);
        let discard_btn = gtk::Button::builder()
            .label("Discard")
            .tooltip_text("Throw this draft away")
            .valign(gtk::Align::Center)
            .build();
        card.append(&discard_btn);
        let use_btn = gtk::Button::builder()
            .label("Use This Plan")
            .tooltip_text("Put this plan on your calendar")
            .css_classes(["text-button", "suggested-action"])
            .valign(gtk::Align::Center)
            .build();
        card.append(&use_btn);
        root.append(&card);
        let sheet = Sheet::new();
        root.append(sheet.widget());

        let clamp = adw::Clamp::builder()
            .maximum_size(900)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .child(&root)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();
        let page = adw::NavigationPage::builder()
            .title("Draft")
            .tag("draft")
            .child(&scroll)
            .build();

        let this = Rc::new(Self {
            page,
            title,
            subtitle,
            left_out,
            replaces,
            discard_btn,
            use_btn,
            sheet,
            shown: RefCell::new(Vec::new()),
            busy: Cell::new(false),
            draft,
            links,
            athlete,
            workouts,
            pool,
            rt_handle,
            on_toast,
        });
        this.connect();
        this
    }

    pub fn page(&self) -> &adw::NavigationPage {
        &self.page
    }

    fn connect(self: &Rc<Self>) {
        // All weak: the page holds the widgets these sit on (CLAUDE.md §2.4).
        let weak = Rc::downgrade(self);
        self.page.connect_showing(move |_| {
            if let Some(this) = weak.upgrade() {
                this.reload();
            }
        });
        let weak = Rc::downgrade(self);
        self.use_btn.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.use_it();
            }
        });
        let weak = Rc::downgrade(self);
        self.discard_btn.connect_clicked(move |btn| {
            let weak = weak.clone();
            crate::ui::widgets::dialog::confirm_destructive(
                btn,
                "Discard this draft?",
                "Building another one uses your AI key again.",
                "_Discard",
                move || {
                    if let Some(this) = weak.upgrade() {
                        this.discard();
                    }
                },
            );
        });
        let weak = Rc::downgrade(self);
        self.sheet.connect_open(move |id, from| {
            if let Some(this) = weak.upgrade() {
                this.describe(id, from);
            }
        });
    }

    /// Draw the draft against the calendar as it is now.
    pub fn reload(self: &Rc<Self>) {
        let Some(draft) = self.draft.borrow().clone() else {
            return;
        };
        let pool = self.pool.clone();
        let this = Rc::clone(self);
        crate::ui::spawn_to_main(
            &self.rt_handle,
            async move { load(&pool, &draft).await.map(|read| (draft, read)) },
            move |result| match result {
                Ok((draft, (time_off, replaced))) => {
                    this.render(&draft, &time_off, replaced, Local::now().date_naive());
                }
                Err(e) => {
                    tracing::error!("Could not lay out the plan draft: {e}");
                    this.use_btn.set_sensitive(false);
                    this.toast("Could not read your calendar");
                }
            },
        );
    }

    fn render(
        &self,
        draft: &PlanDraft,
        time_off: &HashSet<NaiveDate>,
        replaced: usize,
        today: NaiveDate,
    ) {
        let settled = draft.settle(&self.workouts, time_off, today);
        let (title, subtitle) = heading(&settled, draft.weeks());
        self.title.set_label(&title);
        self.subtitle.set_label(&subtitle);
        let left_out = left_out_text(&settled);
        self.left_out.set_visible(left_out.is_some());
        self.left_out.set_label(&left_out.unwrap_or_default());
        self.replaces
            .set_label(&replaces_text(replaced, draft.start_monday));
        self.use_btn
            .set_sensitive(!settled.sessions.is_empty() && !self.busy.get());

        let program = Program {
            id: 0,
            start_monday: draft.start_monday,
            num_weeks: draft.weeks(),
            training_days: draft.training_days.clone(),
            cycle: draft.cycle(),
        };
        let sessions = as_sessions(&settled, &self.workouts);
        *self.shown.borrow_mut() = settled.sessions.iter().map(|(at, _)| *at).collect();
        let weeks = plan_weeks(&program, &sessions, today);
        let ftp = self.athlete.borrow().ftp_watts;
        self.sheet.set(&weeks, Vec::new(), &self.workouts, ftp);
    }

    /// Say what a session is. It is on no calendar yet, so there is nothing to
    /// do with it.
    fn describe(&self, id: i64, from: &gtk::Widget) {
        let at = usize::try_from(id)
            .ok()
            .and_then(|i| self.shown.borrow().get(i).copied());
        let Some(workout) = at.and_then(|at| self.workouts.get(at)) else {
            return;
        };
        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let line = |text: &str, class: &str| {
            words.append(
                &gtk::Label::builder()
                    .label(text)
                    .xalign(0.0)
                    .wrap(true)
                    .max_width_chars(40)
                    .css_classes([class])
                    .build(),
            );
        };
        line(&workout.name, "heading");
        line(
            &format!(
                "{} minutes, {:.0} TSS, {}",
                workout.duration_secs / 60,
                workout.tss,
                workout.category.label().to_lowercase()
            ),
            "dim-label",
        );
        words.append(&picture(
            workout,
            self.athlete.borrow().ftp_watts,
            276,
            false,
        ));
        if !workout.description.trim().is_empty() {
            line(workout.description.trim(), "body");
        }
        let popover = gtk::Popover::builder().child(&words).build();
        popover.set_parent(from);
        popover.connect_closed(|popover| {
            // Not from inside its own signal.
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.use_btn.set_sensitive(!busy);
        self.discard_btn.set_sensitive(!busy);
    }

    fn use_it(self: &Rc<Self>) {
        let Some(draft) = self.draft.borrow().clone() else {
            return;
        };
        self.set_busy(true);
        let pool = self.pool.clone();
        let library: Vec<Workout> = (*self.workouts).clone();
        let this = Rc::clone(self);
        crate::ui::spawn_to_main(
            &self.rt_handle,
            async move { use_draft(&pool, &draft, &library, Local::now().date_naive()).await },
            move |result| {
                this.set_busy(false);
                match result {
                    Ok(0) => {
                        this.toast("Nothing in this draft can still be ridden");
                        this.reload();
                    }
                    Ok(n) => {
                        *this.draft.borrow_mut() = None;
                        this.toast(&match n {
                            1 => "1 session added to your calendar".to_string(),
                            n => format!("{n} sessions added to your calendar"),
                        });
                        (this.links.on_used)();
                    }
                    Err(e) => {
                        tracing::error!("Could not put the plan on the calendar: {e}");
                        this.toast("Could not save the plan. Nothing was changed.");
                    }
                }
            },
        );
    }

    fn discard(&self) {
        *self.draft.borrow_mut() = None;
        crate::ui::spawn_write(
            &self.rt_handle,
            &self.pool,
            "the discarded draft",
            |pool| async move { ai_cache::save_plan_draft(&pool, None).await },
        );
        (self.links.on_discarded)();
    }

    fn toast(&self, text: &str) {
        (self.on_toast)(adw::Toast::builder().title(text).timeout(5).build());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::plan_draft::testing::draft;
    use crate::training::program::Cycle;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).expect("valid test date")
    }

    #[test]
    fn should_say_what_using_the_draft_replaces() {
        assert_eq!(
            replaces_text(15, day(4)),
            "It replaces the 15 sessions you have planned from 4 January. Everything before \
             that day stays, and so do the rides you have done."
        );
        assert!(replaces_text(1, day(4)).starts_with("It replaces the session you"));
        assert!(replaces_text(0, day(4)).ends_with("Nothing already there changes."));
    }

    #[test]
    fn should_say_which_sessions_are_left_out() {
        assert_eq!(left_out_text(&Settled::default()), None);
        let settled = Settled {
            away: 1,
            past: 2,
            unknown: vec!["B".into(), "A".into(), "B".into()],
            ..Settled::default()
        };
        assert_eq!(
            left_out_text(&settled).unwrap(),
            "1 session is left out because you are away. \
             2 sessions are left out because the day has passed. \
             3 sessions are left out because your library does not have A, B."
        );
    }

    #[test]
    fn should_head_the_draft_with_what_is_really_in_it() {
        let settled = Settled {
            sessions: vec![(0, day(4)), (0, day(8))],
            ..Settled::default()
        };
        let (title, text) = heading(&settled, 1);
        assert_eq!(title, "1 week, 2 sessions");
        assert_eq!(text, "Monday 4 January to Friday 8 January.");
        assert_eq!(heading(&Settled::default(), 8).0, "Nothing left to ride");
    }

    /// A rider on a plan with a session on 1, 4 and 6 January, the last ridden.
    async fn rider() -> (SqlitePool, Vec<Workout>, i64) {
        let pool = db::testing::test_pool().await;
        let mut workout = Workout {
            name: "Steady".into(),
            ..db::testing::sample_workout()
        };
        workout.id = db::save_workout(&pool, &workout).await.unwrap();
        let old = db::save_program(&pool, day(4) - Duration::weeks(3), 8, "", Cycle::default())
            .await
            .unwrap();
        for (date, ridden) in [
            ("2027-01-01", false),
            ("2027-01-04", false),
            ("2027-01-06", true),
        ] {
            let entry = db::schedule_workout(&pool, workout.id, date, Some(old))
                .await
                .unwrap();
            db::set_entry_completed(&pool, entry, ridden).await.unwrap();
        }
        (pool, vec![workout], old)
    }

    #[tokio::test]
    async fn should_replace_only_what_the_page_said_it_would() {
        let (pool, library, old) = rider().await;
        let plan = draft("Steady", 2, day(4));
        ai_cache::save_plan_draft(&pool, Some(&plan)).await.unwrap();
        db::save_time_off(&pool, day(13), "away").await.unwrap();

        let (time_off, replaced) = load(&pool, &plan).await.unwrap();
        assert_eq!((time_off.len(), replaced), (1, 1));
        // Mondays 4 and 11 and Wednesday 6; away on the 13th.
        assert_eq!(use_draft(&pool, &plan, &library, day(1)).await.unwrap(), 3);

        let program = db::active_program(&pool).await.unwrap().unwrap();
        assert_ne!(program.id, old);
        assert_eq!((program.start_monday, program.num_weeks), (day(4), 2));
        let days = |sessions: Vec<PlannedSession>| -> Vec<NaiveDate> {
            sessions.iter().map(|s| s.date).collect()
        };
        let kept = db::load_program_sessions(&pool, old).await.unwrap();
        assert_eq!(days(kept), [day(1), day(6)]);
        let new = db::load_program_sessions(&pool, program.id).await.unwrap();
        assert_eq!(days(new), [day(4), day(6), day(11)]);
        assert_eq!(ai_cache::plan_draft(&pool).await.unwrap(), None);
    }

    #[tokio::test]
    async fn should_leave_the_old_plan_alone_when_nothing_can_be_ridden() {
        let (pool, library, old) = rider().await;
        let plan = draft("Steady", 1, day(4));
        ai_cache::save_plan_draft(&pool, Some(&plan)).await.unwrap();
        assert_eq!(use_draft(&pool, &plan, &library, day(20)).await.unwrap(), 0);
        assert_eq!(db::active_program(&pool).await.unwrap().unwrap().id, old);
        assert_eq!(ai_cache::plan_draft(&pool).await.unwrap(), Some(plan));
    }

    #[tokio::test]
    async fn should_change_nothing_when_the_swap_fails_half_way() {
        let (pool, mut library, old) = rider().await;
        // A workout deleted since: the calendar refuses it.
        library[0].id = 9999;
        let plan = draft("Steady", 2, day(4));
        assert!(use_draft(&pool, &plan, &library, day(1)).await.is_err());
        assert_eq!(db::active_program(&pool).await.unwrap().unwrap().id, old);
        assert_eq!(
            db::load_program_sessions(&pool, old).await.unwrap().len(),
            3
        );
    }
}
