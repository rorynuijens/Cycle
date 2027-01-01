//! The Plan page, called `coaching` in the code: the plan, what it is aimed at, and the builder for a new
//! one.
//!
//! Three views, one pushed over the other: the plan, New Plan and the draft.
//! What to ride today is the Dashboard's to say. The morning brief still counts
//! here: its verdict goes to the plan, whose rules may ease a session over it.

pub(crate) mod builder;
pub(crate) mod data;
mod draft;
mod goals;
mod plan;
mod sheet;

use adw::prelude::*;
use gtk::gio;
use sqlx::SqlitePool;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::data::{athlete::AthleteProfile, db, workout::Workout};

use builder::{Builder, DraftSlot};
use draft::DraftPage;
use goals::GoalsSection;
use plan::PlanCard;

#[derive(Clone)]
pub struct CoachingPage {
    root: gtk::Box,
    nav: adw::NavigationView,
    /// For the start of the window's header bar: back, and New Plan.
    header: gtk::Box,
    /// Holds the plan, the builder and the draft. Their widgets only know them weakly, so
    /// without it every button on the page would do nothing.
    _parts: Rc<dyn Fn()>,
}

/// Whether the view called `tag` is the one on show.
fn shows(nav: &adw::NavigationView, tag: &str) -> bool {
    nav.visible_page()
        .and_then(|page| page.tag())
        .is_some_and(|t| t == tag)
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
        let nav = adw::NavigationView::builder().vexpand(true).build();
        root.append(&nav);

        let workouts = Rc::new(workouts);
        let draft: DraftSlot = Rc::new(RefCell::new(None));

        let plan = PlanCard::new(
            pool.clone(),
            rt_handle.clone(),
            Rc::clone(&athlete),
            Rc::clone(&workouts),
            Rc::clone(&on_toast),
            on_start_workout,
            on_start_route,
        );
        // Weak throughout: the navigation view holds the pages that hold these
        // (CLAUDE.md §2.4).
        let open_builder = {
            let nav = nav.downgrade();
            move || {
                if let Some(nav) = nav.upgrade() {
                    // Every New Plan button leads here, and one may be pressed
                    // twice.
                    if shows(&nav, "plan") {
                        nav.push_by_tag("builder");
                    }
                }
            }
        };
        let goals = Rc::new(GoalsSection::new(
            pool.clone(),
            rt_handle.clone(),
            open_builder.clone(),
        ));
        let builder = Builder::new(
            pool.clone(),
            rt_handle.clone(),
            Rc::clone(&athlete),
            Rc::clone(&workouts),
            Rc::clone(&on_toast),
            Rc::clone(&draft),
            builder::Links {
                show_draft: Box::new({
                    let nav = nav.downgrade();
                    move || {
                        if let Some(nav) = nav.upgrade() {
                            if shows(&nav, "builder") {
                                nav.push_by_tag("draft");
                            }
                        }
                    }
                }),
                on_profile: Box::new({
                    let goals = Rc::clone(&goals);
                    move |profile| goals.set_profile(profile)
                }),
            },
        );
        let draft_page = DraftPage::new(
            pool.clone(),
            rt_handle.clone(),
            athlete,
            workouts,
            Rc::clone(&on_toast),
            draft,
            draft::Links {
                on_used: Box::new({
                    let nav = nav.downgrade();
                    let plan = Rc::downgrade(&plan);
                    move || {
                        if let (Some(nav), Some(plan)) = (nav.upgrade(), plan.upgrade()) {
                            nav.pop_to_tag("plan");
                            plan.reload();
                        }
                    }
                }),
                on_discarded: Box::new({
                    let nav = nav.downgrade();
                    move || {
                        if let Some(nav) = nav.upgrade() {
                            nav.pop_to_tag("builder");
                        }
                    }
                }),
            },
        );

        // ── The plan's own view ──────────────────────────────────────────────
        let inner = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(24)
            .build();
        inner.append(plan.widget());
        inner.append(goals.widget());
        let clamp = adw::Clamp::builder()
            .maximum_size(900)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .child(&inner)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();
        let view = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        view.append(plan.banner());
        view.append(&scroll);
        let plan_page = adw::NavigationPage::builder()
            .title("Plan")
            .tag("plan")
            .child(&view)
            .build();
        nav.add(&plan_page);
        nav.add(builder.page());
        nav.add(draft_page.page());

        // The plan page's own buttons reach the builder through this.
        let actions = gio::SimpleActionGroup::new();
        let new_plan = gio::SimpleAction::new("new-plan", None);
        new_plan.connect_activate({
            let open_builder = open_builder.clone();
            move |_, _| open_builder()
        });
        actions.add_action(&new_plan);
        root.insert_action_group("coaching", Some(&actions));

        let header = Self::build_header(&nav, &plan, open_builder);

        // The reconciliation: the brief's verdict reaches the plan, which is
        // the only thing that produces an adjustment. Re-run the rules whenever
        // the verdict changes, so easing follows the brief without the brief
        // ever picking a session — see training::program::suggest.
        brief_store.observe({
            let plan = Rc::downgrade(&plan);
            move |state: &crate::ui::brief_store::BriefState| {
                let Some(plan) = plan.upgrade() else { return };
                let verdict = state.brief.as_ref().map(|b| b.verdict).unwrap_or_default();
                plan.set_verdict(verdict);
            }
        });

        let reload: Rc<dyn Fn()> = {
            let goals = Rc::clone(&goals);
            Rc::new(move || {
                // The program's state is read on every visit: a ride finished
                // since the page was last open changes what it has to say.
                plan.reload();
                builder.reload();
                draft_page.reload();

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
        // Weak: the reload holds the goals.
        goals.set_reload(Rc::new({
            let reload = Rc::downgrade(&reload);
            move || {
                if let Some(reload) = reload.upgrade() {
                    reload();
                }
            }
        }));
        reload();

        let page = Self {
            root,
            nav,
            header,
            _parts: Rc::clone(&reload),
        };
        (page, reload)
    }

    /// Back on the pushed views; New Plan on the plan, while there is one. With
    /// none, the page itself offers it.
    fn build_header(
        nav: &adw::NavigationView,
        plan: &PlanCard,
        open_builder: impl Fn() + 'static,
    ) -> gtk::Box {
        let header = gtk::Box::builder().spacing(6).build();
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text("Back")
            .visible(false)
            .build();
        let new_plan = gtk::Button::builder()
            .label("New Plan")
            .tooltip_text("Build a new plan with the coach")
            .css_classes(["text-button", "flat"])
            .visible(false)
            .build();
        header.append(&back);
        header.append(&new_plan);
        new_plan.connect_clicked(move |_| open_builder());
        let weak = nav.downgrade();
        back.connect_clicked(move |_| {
            if let Some(nav) = weak.upgrade() {
                nav.pop();
            }
        });

        let following = Rc::new(Cell::new(false));
        let refresh = {
            let following = Rc::clone(&following);
            let (nav, back, new_plan) = (nav.downgrade(), back.downgrade(), new_plan.downgrade());
            move || {
                let (Some(nav), Some(back), Some(new_plan)) =
                    (nav.upgrade(), back.upgrade(), new_plan.upgrade())
                else {
                    return;
                };
                let on_plan = shows(&nav, "plan");
                back.set_visible(!on_plan);
                new_plan.set_visible(on_plan && following.get());
            }
        };
        nav.connect_visible_page_notify({
            let refresh = refresh.clone();
            move |_| refresh()
        });
        plan.connect_following(move |on| {
            following.set(on);
            refresh();
        });
        header
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// The buttons for the start of the window's header bar.
    pub fn header(&self) -> &gtk::Box {
        &self.header
    }

    /// The title of the view on show.
    pub fn title(&self) -> glib::GString {
        self.nav
            .visible_page()
            .map_or_else(|| "Plan".into(), |page| page.title())
    }

    /// Call `f` when another view is shown.
    pub fn connect_title_changed(&self, f: impl Fn(&str) + 'static) {
        self.nav.connect_visible_page_notify(move |nav| {
            if let Some(page) = nav.visible_page() {
                f(&page.title());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::brief::{DailyBrief, BRIEF_VERSION};
    use crate::ai::plan_draft::{testing::reply, PlanDraft};
    use crate::data::ai_cache;
    use crate::data::training_profile::TrainingProfile;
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
    ) -> (SqlitePool, CoachingPage, Rc<dyn Fn()>) {
        let today = Local::now().date_naive();
        let monday = today - Duration::days(today.weekday().num_days_from_monday().into());
        let iso = today.format("%Y-%m-%d").to_string();
        let (pool, library) = rt.block_on(async {
            let pool = db::testing::test_pool().await;
            let next = PlanDraft::from_reply(
                &reply("Lighter One", 2),
                &TrainingProfile::default(),
                monday + Duration::days(7),
                &[],
            );
            ai_cache::save_plan_draft(&pool, next.as_ref())
                .await
                .expect("a draft");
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
        let (page, reload) = CoachingPage::new(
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
        (pool, page, reload)
    }

    fn labels_after(rt: &tokio::runtime::Runtime, verdict: CoachVerdict) -> Vec<String> {
        let (_, page, _) = page_after(rt, verdict);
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
        let (pool, page, _) = page_after(&rt, CoachVerdict::Ease);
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

    /// From the plan to the builder, to a draft built earlier, and back to the
    /// plan with the draft in place of the old one.
    #[test]
    #[ignore = "needs a display"]
    fn should_follow_a_waiting_draft_once_it_is_agreed_to() {
        crate::ui::pages::calendar::screenshots::start();
        let rt = tokio::runtime::Runtime::new().expect("a runtime for the page's reads");
        let (pool, page, _) = page_after(&rt, CoachVerdict::Proceed);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(page.header());
        content.append(page.widget());
        let window = adw::Window::builder().content(&content).build();
        window.present();
        let wait = || crate::ui::leak_tests::run_for(Wait::from_millis(600));
        let press = |text: &str| {
            let button = button_saying(window.upcast_ref(), text);
            button.unwrap_or_else(|| panic!("no {text}")).emit_clicked();
            wait();
        };
        wait();
        let old = rt.block_on(db::active_program(&pool)).unwrap().unwrap();

        press("New Plan");
        assert_eq!(page.title(), "New Plan");
        press("Show Draft");
        assert_eq!(page.title(), "Draft");
        // Looking changes nothing.
        let still = rt.block_on(db::active_program(&pool)).unwrap().unwrap();
        assert_eq!(still.id, old.id);

        press("Use This Plan");
        assert_eq!(page.title(), "Plan");
        let new = rt.block_on(db::active_program(&pool)).unwrap().unwrap();
        assert_eq!(
            (new.num_weeks, new.start_monday),
            (2, old.start_monday + Duration::days(7))
        );
        assert!(button_saying(page.widget().upcast_ref(), "Lighter One").is_some());
        press("New Plan");
        assert!(button_saying(window.upcast_ref(), "Show Draft").is_none());
    }

    /// Reload the page over and over, its plan coming and going, then open and close the
    /// builder and the draft. Nothing may pile up, and a closed page must be gone.
    #[test]
    #[ignore = "needs a display"]
    fn should_free_the_page_and_make_no_widgets() {
        use crate::ui::leak_tests::{collect, left_in_the_end, run_for};
        crate::ui::pages::calendar::screenshots::start();
        let rt = tokio::runtime::Runtime::new().expect("a runtime for the page's reads");
        let (pool, page, reload) = page_after(&rt, CoachVerdict::Ease);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(page.header());
        content.append(page.widget());
        let window = adw::Window::builder().content(&content).build();
        window.set_default_size(936, 760);
        window.present();
        run_for(Wait::from_millis(400));
        let count = || {
            let mut widgets = Vec::new();
            collect(content.upcast_ref(), &mut widgets);
            widgets
        };

        let mut second = 0;
        for n in 1..=20 {
            let sql = format!("UPDATE programs SET active = {}", (n + 1) % 2);
            rt.block_on(sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool))
                .expect("the plan comes or goes");
            reload();
            run_for(Wait::from_millis(150));
            if n == 2 {
                second = count().len();
            }
        }
        assert!(second > 100, "only {second} widgets: did the page load?");
        assert_eq!(count().len(), second, "widgets after 20 reloads, and 2");

        let press = |text: &str| {
            let button = button_saying(content.upcast_ref(), text);
            button.unwrap_or_else(|| panic!("no {text}")).emit_clicked();
            run_for(Wait::from_millis(200));
        };
        let back = page.header().first_child().and_downcast::<gtk::Button>();
        let back = back.expect("the back button");
        let mut first = 0;
        for n in 1..=8 {
            press("New Plan");
            press("Show Draft");
            // A session of the draft, which says what it is in a popover.
            press("Lighter One");
            back.emit_clicked();
            run_for(Wait::from_millis(200));
            back.emit_clicked();
            run_for(Wait::from_millis(200));
            assert_eq!(page.title(), "Plan");
            if n == 1 {
                first = count().len();
            }
        }
        let widgets = count();
        assert_eq!(widgets.len(), first, "widgets after 8 visits, and 1");

        window.destroy();
        drop((page, reload, content, window, back));
        let left = left_in_the_end(&widgets);
        assert!(
            left.is_empty(),
            "{} widgets left: {:?}",
            left.len(),
            &left[..left.len().min(9)]
        );
    }

    /// The field takes a goal of a sentence or two, and the list shows it.
    #[test]
    #[ignore = "needs a display"]
    fn should_add_a_goal_in_the_riders_own_words() {
        use crate::ui::leak_tests::{collect, run_for};
        use crate::ui::pages::calendar::screenshots::{find_dialog, shoot, start, theme};
        start();
        let rt = tokio::runtime::Runtime::new().expect("a runtime for the page's reads");
        for (dark, mode) in [(false, "light"), (true, "dark")] {
            theme(dark);
            let (pool, page, reload) = page_after(&rt, CoachVerdict::Proceed);
            rt.block_on(sqlx::query("UPDATE programs SET active = 0").execute(&pool))
                .expect("no plan");
            reload();
            let window = adw::Window::builder().content(page.widget()).build();
            window.set_default_size(736, 900);
            window.present();
            run_for(Wait::from_millis(400));
            let open = || {
                button_saying(page.widget().upcast_ref(), "Add Goal")
                    .expect("the button")
                    .emit_clicked();
                run_for(Wait::from_millis(400));
                find_dialog(window.upcast_ref()).expect("the dialog opened")
            };
            let dialog = open();
            let add = button_saying(dialog.upcast_ref(), "Add").expect("Add");
            assert!(!add.is_sensitive(), "nothing to add yet");
            let mut all = Vec::new();
            collect(dialog.upcast_ref(), &mut all);
            let field = all
                .iter()
                .filter_map(glib::WeakRef::upgrade)
                .find_map(|w| w.downcast::<gtk::TextView>().ok())
                .expect("the field");
            assert!(field.width() >= 360, "only {} px wide", field.width());
            field
                .buffer()
                .set_text("  Hold more power for longer\non climbs & reach 3.5 W/kg. ");
            add.emit_clicked();
            run_for(Wait::from_millis(500));
            let goals = rt.block_on(db::load_goals(&pool)).expect("goals");
            assert_eq!(
                goals[0].description,
                "Hold more power for longer on climbs & reach 3.5 W/kg."
            );
            let mut said = Vec::new();
            labels(page.widget().upcast_ref(), &mut said);
            assert!(said.contains(&goals[0].description), "{said:?}");
            open();
            shoot(&window, 736, 900, &format!("coaching-goal-{mode}"));
        }
    }

    /// Renders of the plan's own view, to look at. Not a check.
    #[test]
    #[ignore = "needs a display"]
    fn coaching_screenshots() {
        use crate::ui::pages::calendar::screenshots::{shoot, start, theme};
        start();
        let rt = tokio::runtime::Runtime::new().expect("a runtime for the page's reads");
        for (dark, mode) in [(false, "light"), (true, "dark")] {
            theme(dark);
            for (name, sql) in [
                ("running", "SELECT 1"),
                ("suggested", "SELECT 1"),
                (
                    "finished",
                    "UPDATE programs SET start_monday = '2026-08-03', num_weeks = 4;
                     UPDATE calendar_entries SET scheduled_date = '2026-08-03'",
                ),
                ("none", "UPDATE programs SET active = 0"),
            ] {
                let verdict = match name {
                    "suggested" => CoachVerdict::Ease,
                    _ => CoachVerdict::Proceed,
                };
                let (pool, page, reload) = page_after(&rt, verdict);
                let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
                let bar = adw::HeaderBar::new();
                bar.pack_start(page.header());
                content.append(&bar);
                content.append(page.widget());
                let window = adw::Window::builder().content(&content).build();
                window.present();
                rt.block_on(db::save_goal(&pool, "Ride up the long climb & back"))
                    .expect("a goal");
                rt.block_on(sqlx::raw_sql(sql).execute(&pool)).expect(name);
                reload();
                crate::ui::leak_tests::run_for(Wait::from_millis(500));
                shoot(&window, 736, 900, &format!("coaching-{name}-{mode}"));
            }
        }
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
