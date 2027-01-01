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
    pub fn new(
        pool: SqlitePool,
        rt_handle: tokio::runtime::Handle,
        athlete: Rc<RefCell<AthleteProfile>>,
        workouts: Vec<Workout>,
        on_toast: Rc<dyn Fn(adw::Toast)>,
        brief_store: Rc<crate::ui::brief_store::BriefStore>,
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
    fn labels_after(rt: &tokio::runtime::Runtime, verdict: CoachVerdict) -> Vec<String> {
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
            pool,
            rt.handle().clone(),
            athlete,
            library,
            Rc::new(|_| {}),
            Rc::clone(&store),
        );
        // After the page, as the window does, so the verdict arrives late.
        store.start();
        crate::ui::leak_tests::run_for(Wait::from_millis(800));
        let mut found = Vec::new();
        labels(page.widget().upcast_ref(), &mut found);
        found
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
