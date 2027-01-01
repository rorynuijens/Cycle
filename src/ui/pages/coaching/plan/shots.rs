//! Offscreen renders of the end-of-program card, for reviewing it without a
//! screen. See [`crate::ui::pages::calendar::screenshots`] for why this exists
//! and how to run it.

use super::*;
use crate::data::workout::{Segment, WorkoutCategory};
use crate::training::program::{PlannedSession, Program};
use chrono::Duration as CDuration;

use crate::ui::pages::calendar::screenshots::{shoot, start, theme};

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("hardcoded valid date")
}

/// The rider's own program, as it will stand on 28 September.
fn program() -> Program {
    Program {
        id: 1,
        start_monday: date(2026, 6, 15),
        num_weeks: 15,
        training_days: String::new(),
        cycle: crate::training::program::Cycle::default(),
    }
}

fn session(d: NaiveDate, name: &str, cat: WorkoutCategory, completed: bool) -> PlannedSession {
    PlannedSession {
        trained: false,
        entry_id: 1,
        date: d,
        workout_id: 1,
        workout_name: name.into(),
        category: cat,
        tss: 44.0,
        duration_secs: 3600,
        completed,
        adjusted_from: None,
        previous_step_name: None,
    }
}

fn library() -> Vec<Workout> {
    vec![Workout {
        id: 1,
        name: "Threshold 3x10".into(),
        description: String::new(),
        duration_secs: 3600,
        tss: 70.0,
        category: WorkoutCategory::Threshold,
        segments: vec![Segment::steady(3600, 100.0, "Threshold")],
    }]
}

/// The card drawn from a real database, when one is named.
///
/// `CYCLE_SHOT_DB=/path/to/cycle.db` renders the card through the same
/// `load_plan_data` the app uses, against a copy of real training history.
/// The fixture below is the fallback; this is what proves the page.
fn card_window_from_db(rt: &tokio::runtime::Runtime, path: &str, today: NaiveDate) -> adw::Window {
    let (pool, data, library) = rt
        .block_on(async {
            let pool = sqlx::SqlitePool::connect(&format!("sqlite://{path}")).await?;
            let data = super::super::data::load_plan_data(&pool, today, 200).await?;
            let library = crate::data::db::load_workouts(&pool).await?;
            Ok::<_, anyhow::Error>((pool, data, library))
        })
        .expect("the named database");

    let card = PlanCard::new(
        pool,
        rt.handle().clone(),
        Rc::new(RefCell::new(AthleteProfile::default())),
        Rc::new(library),
        Rc::new(|_| {}),
        Rc::new(|_| {}),
        Rc::new(RefCell::new(None)),
    );
    card.render(data, today);
    frame(card)
}

/// Wrap a rendered card in a window, clamped as the page clamps it.
fn frame(card: Rc<PlanCard>) -> adw::Window {
    let clamp = adw::Clamp::builder()
        .maximum_size(900)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .child(card.widget())
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&clamp));
    let window = adw::Window::builder().title("Coaching").build();
    window.set_content(Some(&view));
    // The card owns callbacks the window outlives; keep it alive for the shot.
    unsafe { window.set_data("plan-card", card) };
    window
}

/// The card as a named database really renders it.
///
/// ```text
/// CYCLE_SHOT_DB=~/cycle-rollover-test/cycle.db \
///   cargo test -- --ignored --test-threads=1 shot_plan_card_live
/// ```
#[test]
#[ignore]
fn shot_plan_card_live() {
    let Ok(path) = std::env::var("CYCLE_SHOT_DB") else {
        println!("CYCLE_SHOT_DB not set — nothing to render");
        return;
    };
    let name = std::env::var("CYCLE_SHOT_NAME").unwrap_or_else(|_| "plan-live".into());
    start();
    let rt = tokio::runtime::Runtime::new().expect("a runtime for the card's reads");
    let today = Local::now().date_naive();
    for (dark, suffix) in [(false, "light"), (true, "dark")] {
        theme(dark);
        for width in [736, 1160] {
            let w = card_window_from_db(&rt, &path, today);
            shoot(&w, width, 1100, &format!("{name}-{width}-{suffix}"));
        }
    }
}

/// The card, drawn from real-shaped data, in a window of its own.
///
/// `following` is whether there is a plan; without one it holds loose workouts.
fn card_window(rt: &tokio::runtime::Runtime, today: NaiveDate, following: bool) -> adw::Window {
    let pool = rt
        .block_on(async {
            let pool = sqlx::SqlitePool::connect(":memory:").await?;
            crate::data::migrate::run(&pool).await?;
            Ok::<_, anyhow::Error>(pool)
        })
        .expect("an empty database");

    let card = PlanCard::new(
        pool,
        rt.handle().clone(),
        Rc::new(RefCell::new(AthleteProfile::default())),
        Rc::new(library()),
        Rc::new(|_| {}),
        Rc::new(|_| {}),
        Rc::new(RefCell::new(None)),
    );

    // The live block: 26 planned, 5 ridden, over fifteen weeks.
    let mut sessions = vec![
        session(
            date(2026, 6, 16),
            "Endurance 75",
            WorkoutCategory::Endurance,
            true,
        ),
        session(date(2026, 7, 3), "2x15 Tempo", WorkoutCategory::Tempo, true),
        session(
            date(2026, 8, 7),
            "Endurance 60",
            WorkoutCategory::Endurance,
            true,
        ),
        session(
            date(2026, 8, 28),
            "2x15 Tempo",
            WorkoutCategory::Tempo,
            true,
        ),
        session(
            date(2026, 9, 7),
            "Endurance 75",
            WorkoutCategory::Endurance,
            true,
        ),
    ];
    // One still to come that has been eased twice, so its Undo line shows.
    sessions.push(PlannedSession {
        adjusted_from: Some("Threshold 3x10".into()),
        previous_step_name: Some("Endurance 60".into()),
        ..session(
            date(2026, 9, 10),
            "Recovery Ride",
            WorkoutCategory::Recovery,
            false,
        )
    });
    for n in 0..20 {
        sessions.push(session(
            date(2026, 6, 17) + CDuration::days(n * 4),
            "Sweet Spot Base I",
            WorkoutCategory::SweetSpot,
            false,
        ));
    }

    let pmc = vec![
        crate::training::fitness::PmcPoint {
            date: date(2026, 6, 15),
            ctl: 11.0,
            atl: 9.0,
            tsb: 2.0,
        },
        crate::training::fitness::PmcPoint {
            date: date(2026, 9, 27),
            ctl: 16.0,
            atl: 2.0,
            tsb: 14.0,
        },
    ];

    card.render(
        PlanData {
            program: following.then(program),
            sessions,
            trained: std::collections::HashSet::new(),
            metrics: crate::training::fitness::LoadMetrics::default(),
            pmc,
            wellness: Vec::new(),
            orphans: (!following).then(|| (date(2026, 9, 29), date(2026, 11, 6), 12)),
            leftovers: (!following).then(|| (date(2026, 9, 29), date(2026, 10, 9), 4)),
            time_off: (23..=28).map(|d| date(2026, 9, d)).collect(),
        },
        today,
    );

    frame(card)
}

/// Every face, both themes, in one test.
///
/// One test function, not two: GTK may only be initialised from a single
/// thread, and the test harness gives each `#[test]` its own even at
/// `--test-threads=1`.
#[test]
#[ignore]
fn shot_plan_card() {
    start();
    let rt = tokio::runtime::Runtime::new().expect("a runtime for the card's reads");
    for (dark, suffix) in [(false, "light"), (true, "dark")] {
        theme(dark);
        // 28 September: the day after the rider's program runs out.
        let finished = card_window(&rt, date(2026, 9, 28), true);
        shoot(&finished, 900, 1400, &format!("plan-finished-{suffix}"));
        // The ordinary face, to compare the change against.
        let running = card_window(&rt, date(2026, 9, 8), true);
        shoot(&running, 900, 1400, &format!("plan-running-{suffix}"));
        let loose = card_window(&rt, date(2026, 9, 28), false);
        shoot(&loose, 736, 300, &format!("plan-loose-{suffix}"));
    }
}
