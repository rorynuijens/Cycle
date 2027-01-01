//! The Coaching page: the plan, what to aim at, and the builder for a new plan.
//!
//! What to ride today is the Dashboard's to say. The morning brief still counts
//! here: its verdict goes to the plan, whose rules may ease a session over it.

pub(crate) mod data;
mod goals;
mod plan;
pub(crate) mod profile_wizard;
mod program;

use adw::prelude::*;
use sqlx::SqlitePool;
use std::cell::RefCell;
use std::rc::Rc;

use crate::data::{athlete::AthleteProfile, db, workout::Workout};
use crate::ui::widgets::api_key_banner::ApiKeyBanner;

use goals::GoalsSection;
use plan::PlanCard;
use program::ProgramSection;

pub struct CoachingPage {
    root: gtk::Box,
}

impl CoachingPage {
    /// Returns `(page, reload_fn)`. Call `reload_fn()` when the page becomes
    /// visible or after a goal changes.
    #[allow(clippy::too_many_arguments)] // page constructor wiring, as the Calendar's
    pub fn new(
        pool: SqlitePool,
        rt_handle: tokio::runtime::Handle,
        athlete: Rc<RefCell<AthleteProfile>>,
        workouts: Vec<Workout>,
        on_toast: Rc<dyn Fn(adw::Toast)>,
        brief_store: Rc<crate::ui::brief_store::BriefStore>,
        on_start_workout: Rc<dyn Fn(Workout)>,
        on_start_route: crate::ui::StartRouteHolder,
    ) -> (Self, Rc<dyn Fn()>) {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();

        let api_banner = ApiKeyBanner::new(
            "Add your AI provider API key in Preferences → Integrations to use AI features",
        );
        root.append(api_banner.widget());

        let clamp = adw::Clamp::builder()
            .maximum_size(900)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();

        let inner = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(24)
            .build();

        let workouts = Rc::new(workouts);

        let goals = Rc::new(GoalsSection::new(pool.clone(), rt_handle.clone()));
        let plan = PlanCard::new(
            pool.clone(),
            rt_handle.clone(),
            Rc::clone(&athlete),
            Rc::clone(&workouts),
            Rc::clone(&on_toast),
            on_start_workout,
            on_start_route,
        );

        // The reconciliation: the brief's verdict reaches the plan, which is
        // the only thing that produces an adjustment. Re-run the rules whenever
        // the verdict changes, so easing follows the brief without the brief
        // ever picking a session — see training::program::suggest.
        brief_store.observe({
            let plan = Rc::clone(&plan);
            move |state: &crate::ui::brief_store::BriefState| {
                let verdict = state.brief.as_ref().map(|b| b.verdict).unwrap_or_default();
                plan.set_verdict(verdict);
            }
        });
        let program = ProgramSection::new(
            pool.clone(),
            rt_handle.clone(),
            athlete,
            workouts,
            on_toast.clone(),
        );

        // The plan the rider is living with comes before the builder that makes
        // a new one: following one is the common case, starting one is not.
        inner.append(plan.widget());
        inner.append(goals.widget());
        inner.append(program.widget());

        clamp.set_child(Some(&inner));
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();
        root.append(&scroll);

        let reload: Rc<dyn Fn()> = {
            let pool = pool.clone();
            let goals = Rc::clone(&goals);
            let on_toast = Rc::clone(&on_toast);
            let plan = Rc::clone(&plan);
            Rc::new(move || {
                api_banner.refresh();
                // The program's state is read on every visit: a ride finished
                // since the page was last open changes what it has to say.
                plan.reload();

                // Load off the main thread (CLAUDE.md §2.3), then fill the goals
                // list once it arrives.
                let pool_load = pool.clone();
                let goals = Rc::clone(&goals);
                let on_toast = Rc::clone(&on_toast);
                crate::ui::spawn_to_main(
                    &rt_handle,
                    async move { db::load_goals(&pool_load).await },
                    move |result| match result {
                        Ok(entries) => goals.set_goals(&entries),
                        // A failed load must not redraw the page as empty: an
                        // empty goals list reads as "you have no goals", which
                        // is a statement about the rider, not the database.
                        Err(e) => {
                            tracing::error!("Could not load the goals: {e}");
                            on_toast(
                                adw::Toast::builder()
                                    .title("Could not load your goals")
                                    .timeout(5)
                                    .build(),
                            );
                        }
                    },
                );
            })
        };

        // Adding or removing a goal reloads the page it came from.
        goals.set_reload(Rc::clone(&reload));
        reload();

        (Self { root }, reload)
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::brief::{DailyBrief, BRIEF_VERSION};
    use crate::data::ai_cache;
    use crate::data::workout::WorkoutCategory;
    use crate::training::program::{CoachVerdict, Cycle};
    use crate::ui::brief_store::BriefStore;
    use chrono::{Datelike, Duration, Local};
    use std::time::Duration as Wait;

    /// The text of every label under `widget` that is on show.
    fn labels(widget: &gtk::Widget, into: &mut Vec<String>) {
        if !widget.is_visible() {
            return;
        }
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            into.push(label.text().to_string());
        }
        let mut child = widget.first_child();
        while let Some(c) = child {
            labels(&c, into);
            child = c.next_sibling();
        }
    }

    /// The page for a rider with a threshold session today, and a brief that
    /// says `verdict`, started the way the window starts it.
    fn page_after(
        rt: &tokio::runtime::Runtime,
        verdict: CoachVerdict,
    ) -> (SqlitePool, CoachingPage) {
        let today = Local::now().date_naive();
        let monday = today - Duration::days(today.weekday().num_days_from_monday().into());
        let iso = today.format("%Y-%m-%d").to_string();
        let (pool, library) = rt.block_on(async {
            let pool = db::testing::test_pool().await;
            let mut library = Vec::new();
            for (name, category, tss) in [
                ("Hard One", WorkoutCategory::Threshold, 80.0),
                ("Lighter One", WorkoutCategory::SweetSpot, 50.0),
            ] {
                let mut w = Workout {
                    name: name.into(),
                    category,
                    tss,
                    ..db::testing::sample_workout()
                };
                w.id = db::save_workout(&pool, &w).await.expect("a workout");
                library.push(w);
            }
            let plan = db::save_program(&pool, monday, 4, "monday", Cycle::default())
                .await
                .expect("a plan");
            db::schedule_workout(&pool, library[0].id, &iso, Some(plan))
                .await
                .expect("today's session");
            let brief = DailyBrief {
                version: BRIEF_VERSION,
                written_for: iso.clone(),
                session: Some("Take it easy.".into()),
                verdict,
                ..DailyBrief::default()
            };
            ai_cache::save_daily_brief(&pool, &brief)
                .await
                .expect("a brief");
            (pool, library)
        });

        let athlete = Rc::new(RefCell::new(AthleteProfile::default()));
        let store = BriefStore::new(
            pool.clone(),
            rt.handle().clone(),
            Rc::clone(&athlete),
            Rc::new(|_| {}),
        );
        let (page, _reload) = CoachingPage::new(
            pool.clone(),
            rt.handle().clone(),
            athlete,
            library,
            Rc::new(|_| {}),
            Rc::clone(&store),
            Rc::new(|_| {}),
            Rc::new(RefCell::new(None)),
        );
        // After the page, as the window does, so the verdict arrives late.
        store.start();
        crate::ui::leak_tests::run_for(Wait::from_millis(800));
        (pool, page)
    }

    fn labels_after(rt: &tokio::runtime::Runtime, verdict: CoachVerdict) -> Vec<String> {
        let (_, page) = page_after(rt, verdict);
        let mut found = Vec::new();
        labels(page.widget().upcast_ref(), &mut found);
        found
    }

    /// The first button under `widget` with a label reading `text` in it.
    fn button_saying(widget: &gtk::Widget, text: &str) -> Option<gtk::Button> {
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            let mut said = Vec::new();
            labels(widget, &mut said);
            if said.iter().any(|l| l == text) {
                return Some(button.clone());
            }
        }
        let mut child = widget.first_child();
        while let Some(c) = child {
            if let Some(found) = button_saying(&c, text) {
                return Some(found);
            }
            child = c.next_sibling();
        }
        None
    }

    /// A session on the sheet opens the Calendar's dialog, with the plan's
    /// suggestion in it, and a change made there shows on the sheet.
    #[test]
    #[ignore = "needs a display"]
    fn should_open_a_session_from_the_sheet_and_show_what_changed() {
        use crate::ui::pages::calendar::screenshots::{find_dialog, start};
        start();
        let rt = tokio::runtime::Runtime::new().expect("a runtime for the page's reads");
        let (pool, page) = page_after(&rt, CoachVerdict::Ease);
        let window = adw::Window::builder().content(page.widget()).build();
        window.present();

        let session = button_saying(page.widget().upcast_ref(), "Hard One").expect("on the sheet");
        session.emit_clicked();
        session.emit_clicked();
        crate::ui::leak_tests::run_for(Wait::from_millis(500));
        let dialog = find_dialog(window.upcast_ref()).expect("the dialog opened");
        assert_eq!(dialog.title(), "Workout Details");
        let mut said = Vec::new();
        labels(dialog.upcast_ref(), &mut said);
        assert!(said.iter().any(|l| l == "Hard One"), "{said:?}");
        assert!(
            said.iter().any(|l| l.contains("Lighter One")),
            "the suggestion: {said:?}"
        );

        button_saying(dialog.upcast_ref(), "Apply")
            .expect("the suggestion's button")
            .emit_clicked();
        crate::ui::leak_tests::run_for(Wait::from_millis(800));
        assert!(button_saying(page.widget().upcast_ref(), "Lighter One").is_some());
        dialog.force_close();
        crate::ui::leak_tests::run_for(Wait::from_millis(500));
        assert!(
            find_dialog(window.upcast_ref()).is_none(),
            "two presses opened one dialog"
        );

        // Removed elsewhere while this page was open: no dialog, no crash.
        rt.block_on(sqlx::query("DELETE FROM calendar_entries").execute(&pool))
            .expect("the calendar is emptied");
        session.emit_clicked();
        crate::ui::leak_tests::run_for(Wait::from_millis(500));
        assert!(find_dialog(window.upcast_ref()).is_none());
        assert!(button_saying(page.widget().upcast_ref(), "Lighter One").is_none());
    }

    /// The page shows no brief, but the brief still has its say in the plan.
    #[test]
    #[ignore = "needs a display"]
    fn should_bring_the_briefs_verdict_to_the_plan() {
        crate::ui::pages::calendar::screenshots::start();
        let rt = tokio::runtime::Runtime::new().expect("a runtime for the page's reads");
        let eased = labels_after(&rt, CoachVerdict::Ease);
        assert!(
            eased.iter().any(|l| l == "Ride Lighter One instead"),
            "{eased:?}"
        );
        assert!(
            eased.iter().any(|l| l.starts_with("Your morning brief")),
            "{eased:?}"
        );
        let proceed = labels_after(&rt, CoachVerdict::Proceed);
        assert!(
            !proceed.iter().any(|l| l.ends_with("instead")),
            "{proceed:?}"
        );
        assert!(
            proceed.iter().any(|l| l == "Hard One"),
            "on the sheet: {proceed:?}"
        );
    }
}
