//! Renders of the builder and the draft, to look at. Not a check.

use super::*;
use crate::ai::plan_draft::testing::draft;
use crate::data::workout::WorkoutCategory;
use crate::ui::pages::calendar::screenshots::{shoot, start, theme};
use crate::ui::pages::coaching::draft::{self as draft_page, DraftPage};
use chrono::Weekday;

fn monday() -> NaiveDate {
    words::start_mondays(Local::now().date_naive())[0]
}

fn window(page: &adw::NavigationPage) -> adw::Window {
    let nav = adw::NavigationView::new();
    nav.add(page);
    adw::Window::builder().content(&nav).build()
}

fn builder(rt: &tokio::runtime::Runtime, pool: &SqlitePool) -> Rc<Builder> {
    let builder = Builder::new(
        pool.clone(),
        rt.handle().clone(),
        Rc::default(),
        Rc::default(),
        Rc::new(|_| {}),
        Rc::default(),
        Links {
            show_draft: Box::new(|| {}),
            on_profile: Box::new(|_| {}),
        },
    );
    builder.loaded.set(true);
    builder
}

/// Open the page, so that it has read what it reads, and then give it a key.
/// Opened wide first, so a narrow one shows what resizing the window does.
fn opened(builder: &Builder, width: i32) -> adw::Window {
    let window = window(builder.page());
    for width in [1160, width] {
        window.set_default_size(width, 1000);
        window.present();
        crate::ui::leak_tests::run_for(std::time::Duration::from_millis(300));
    }
    builder.has_key.set(true);
    builder.show_footer();
    window
}

#[test]
#[ignore = "needs a display"]
fn builder_screenshots() {
    start();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let pool = rt.block_on(db::testing::test_pool());
    for day in 42..49 {
        let day = monday() + Duration::days(day);
        rt.block_on(db::save_time_off(&pool, day, "away"))
            .expect("a day off");
    }
    for (dark, mode) in [(false, "light"), (true, "dark")] {
        theme(dark);
        for width in [736, 1160] {
            let plain = builder(&rt, &pool);
            shoot(
                &opened(&plain, width),
                width,
                1000,
                &format!("builder-{mode}-{width}"),
            );

            let event = builder(&rt, &pool);
            event.set_profile(TrainingProfile {
                goal: Goal::ClimbingEvent,
                event_date: Some(monday() + Duration::days(75)),
                recovery: Recovery::OneEasyDay,
                training_days: vec![Weekday::Mon, Weekday::Wed, Weekday::Fri, Weekday::Sat],
                ..TrainingProfile::default()
            });
            let window = opened(&event, width);
            event.set_status(if dark {
                Status::Building
            } else {
                Status::Failed(AiFailure::Request)
            });
            shoot(
                &window,
                width,
                1000,
                &format!("builder-event-{mode}-{width}"),
            );
        }
    }
}

#[test]
#[ignore = "needs a display"]
fn draft_screenshots() {
    start();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let pool = rt.block_on(db::testing::test_pool());
    let library = Rc::new(vec![Workout {
        name: "Steady".into(),
        category: WorkoutCategory::Endurance,
        ..db::testing::sample_workout()
    }]);
    for (dark, mode) in [(false, "light"), (true, "dark")] {
        theme(dark);
        for width in [736, 1160] {
            let page = DraftPage::new(
                pool.clone(),
                rt.handle().clone(),
                Rc::default(),
                Rc::clone(&library),
                Rc::new(|_| {}),
                Rc::new(RefCell::new(Some(draft("Steady", 8, monday())))),
                draft_page::Links {
                    on_used: Box::new(|| {}),
                    on_discarded: Box::new(|| {}),
                },
            );
            page.reload();
            let window = window(page.page());
            window.present();
            crate::ui::leak_tests::run_for(std::time::Duration::from_millis(500));
            shoot(&window, width, 1000, &format!("draft-{mode}-{width}"));
        }
    }
}
