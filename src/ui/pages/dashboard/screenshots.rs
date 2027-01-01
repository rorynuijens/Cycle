//! Pictures of the whole page, for looking at rather than asserting on.
//!
//! ```text
//! cargo test -- --ignored --test-threads=1 dashboard_screenshots
//! ```
//!
//! Every figure is invented: each situation gets a small database of its own.

use super::*;
use crate::ai::brief::{DailyBrief, BRIEF_VERSION};
use crate::data::ai_cache;
use crate::data::db::testing::test_pool;
use crate::data::settings;
use crate::training::program::CoachVerdict;
use crate::ui::pages::calendar::screenshots::{shoot, start, theme};

/// Three months of synced rides with a hard spell in the middle, and two weeks of sleep.
/// Tall enough for the whole page.
const HEIGHT: i32 = 2150;

async fn seed(pool: &SqlitePool, today: NaiveDate, weekly_tss: [i64; 13], hrv_today: f64) {
    settings::mark_first_use_complete(pool).await.unwrap();
    for (i, tss) in weekly_tss.into_iter().enumerate() {
        for ride in 0..3_i64 {
            let day = today - Duration::days((12 - i as i64) * 7 + 1 + ride * 2);
            sqlx::query(
                "INSERT INTO intervals_activities (icu_id, date, name, sport_type, tss, duration_secs)
                 VALUES (?, ?, 'Ride', 'Ride', ?, 3600)",
            )
            .bind(format!("a{i}-{ride}"))
            .bind(day.to_string())
            .bind(tss / 3)
            .execute(pool)
            .await
            .unwrap();
        }
    }
    for ago in 0..14_i64 {
        let hrv = if ago == 0 {
            hrv_today
        } else {
            38.0 + (ago % 3) as f64
        };
        sqlx::query(
            "INSERT INTO wellness_entries (date, hrv, resting_hr, sleep_score) VALUES (?, ?, ?, ?)",
        )
        .bind((today - Duration::days(ago)).to_string())
        .bind(hrv)
        .bind(53 + ago % 2)
        .bind(75 + ago % 5)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn brief(pool: &SqlitePool, today: NaiveDate, verdict: CoachVerdict, pick: Option<&str>) {
    let brief = DailyBrief {
        version: BRIEF_VERSION,
        written_for: today.to_string(),
        verdict,
        recommended_workout: pick.map(str::to_string),
        readiness: Some("Your signals sit near your average.".into()),
        session: Some(if verdict == CoachVerdict::Rest {
            "Your body has not caught up with last week yet. Leave the hard session for another day."
                .into()
        } else {
            "A steady ride gets you going again after three quiet weeks, without costing you \
             the freshness you have built up. Keep it in zone 2."
                .into()
        }),
        ..Default::default()
    };
    ai_cache::save_daily_brief(pool, &brief).await.unwrap();
}

/// The first workout of a kind in the built-in library.
async fn workout(pool: &SqlitePool, easy: bool) -> Workout {
    use crate::data::workout::WorkoutCategory::{Endurance, Threshold};
    let wanted = if easy { Endurance } else { Threshold };
    db::load_workouts(pool)
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.category == wanted)
        .expect("the built-in library has one")
}

async fn situation(name: &str, today: NaiveDate) -> SqlitePool {
    let pool = test_pool().await;
    db::seed_workouts(&pool).await.unwrap();
    let day = today.to_string();
    const STEADY: [i64; 13] = [120, 90, 60, 150, 180, 240, 200, 160, 180, 120, 60, 30, 0];
    const BUILDING: [i64; 13] = [
        120, 150, 180, 200, 220, 240, 260, 280, 300, 320, 340, 420, 600,
    ];
    match name {
        "pick" => {
            seed(&pool, today, STEADY, 38.0).await;
            let pick = workout(&pool, true).await.name;
            brief(&pool, today, CoachVerdict::Proceed, Some(&pick)).await;
        }
        "program" => {
            seed(&pool, today, BUILDING, 30.0).await;
            let program = db::save_program(
                &pool,
                crate::training::analytics::week_start_of(today),
                4,
                "monday",
                crate::training::program::Cycle::default(),
            )
            .await
            .unwrap();
            let hard = workout(&pool, false).await.id;
            db::schedule_workout(&pool, hard, &day, Some(program))
                .await
                .unwrap();
            brief(&pool, today, CoachVerdict::Ease, None).await;
        }
        "rest" => {
            seed(&pool, today, BUILDING, 30.0).await;
            let hard = workout(&pool, false).await.id;
            db::schedule_workout(&pool, hard, &day, None).await.unwrap();
            brief(&pool, today, CoachVerdict::Rest, None).await;
        }
        "quiet" => seed(&pool, today, STEADY, 30.0).await,
        "done" => {
            seed(&pool, today, STEADY, 38.0).await;
            let easy = workout(&pool, true).await.id;
            let entry = db::schedule_workout(&pool, easy, &day, None).await.unwrap();
            db::set_entry_completed(&pool, entry, true).await.unwrap();
        }
        _ => {}
    }
    pool
}

#[test]
#[ignore = "a tool for reviewing UI, not an assertion"]
fn dashboard_screenshots() {
    start();
    let rt = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let today = Local::now().date_naive();
    let only = std::env::var("CYCLE_SHOTS_ONLY").ok();
    // The page's width beside the sidebar in the smallest window, and in a wide one.
    for (width, size) in [(730, "narrow"), (1160, "wide")] {
        for dark in [false, true] {
            theme(dark);
            for name in ["pick", "program", "rest", "quiet", "done", "new"] {
                if only
                    .as_deref()
                    .is_some_and(|o| !o.split(',').any(|n| n == name))
                {
                    continue;
                }
                let pool = rt.block_on(situation(name, today));
                let athlete = Rc::new(RefCell::new(AthleteProfile::default()));
                let store = BriefStore::new(
                    pool.clone(),
                    rt.handle().clone(),
                    Rc::clone(&athlete),
                    Rc::new(|_| {}),
                );
                let page = DashboardPage::new(
                    pool,
                    rt.handle().clone(),
                    athlete,
                    Links {
                        on_start: Rc::new(|_| {}),
                        on_open_calendar: Rc::new(|| {}),
                        on_go_to_coaching: Rc::new(|| {}),
                        on_toast: Rc::new(|t| eprintln!("toast: {:?}", t.title())),
                        riding: Rc::new(|| false),
                    },
                    &store,
                );
                store.start();
                let window = adw::Window::builder().content(page.widget()).build();
                window.set_default_size(width, HEIGHT);
                window.present();
                // Loaded on the runtime, drawn here: run the main loop until both have come.
                let until = std::time::Instant::now() + std::time::Duration::from_millis(600);
                while std::time::Instant::now() < until {
                    glib::MainContext::default().iteration(false);
                }
                // These need a ride's streams, so they are put straight on the page.
                page.zones.set(
                    &[9_000, 61_000, 22_000, 12_400, 4_300, 1_100, 190],
                    &[21_000, 48_000, 25_000, 9_000, 1_500],
                );
                page.best_power.set(
                    [720, 655, 480, 365, 310, 262, 241, 226, 214, 198]
                        .map(|w| (w, w * 9 / 10))
                        .to_vec(),
                );
                let mode = if dark { "dark" } else { "light" };
                shoot(
                    &window,
                    width,
                    HEIGHT,
                    &format!("dash-{name}-{size}-{mode}"),
                );
            }
        }
    }
}

/// The Coach rows, and the dialog each one opens.
#[test]
#[ignore = "a tool for reviewing UI, not an assertion"]
fn dashboard_dialog_screenshots() {
    use crate::ai::retrospective::RetroPeriod;
    use crate::ui::leak_tests::{coach_section, press_row};
    start();
    let rt = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let today = Local::now().date_naive();
    let pool = rt.block_on(async {
        let pool = situation("pick", today).await;
        let text = "1. **Training load**: Three rides and 180 TSS, a little more than the week \
                    before.\n2. **Quality**: Both threshold sessions were finished on target.\n\
                    3. **Next week**: Keep two hard days, and leave a day between them.";
        ai_cache::set_retrospective(&pool, RetroPeriod::Weekly, text)
            .await
            .unwrap();
        pool
    });
    let wait = || {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
        while std::time::Instant::now() < until {
            glib::MainContext::default().iteration(false);
        }
    };
    for (dark, mode) in [(false, "light"), (true, "dark")] {
        theme(dark);
        for (title, name) in [
            ("", "rows"),
            ("Morning Brief", "brief"),
            ("FTP Check-in", "ftp"),
            ("Retrospective", "retro"),
        ] {
            let (section, store) = coach_section(&pool, rt.handle());
            let shown = Rc::clone(&section);
            store.observe(move |state| shown.set_brief(state));
            store.start();
            let content = gtk::Box::builder()
                .margin_top(24)
                .margin_start(24)
                .margin_end(24)
                .build();
            section.widget().set_hexpand(true);
            content.append(section.widget());
            let window = adw::Window::builder().content(&content).build();
            window.set_default_size(936, 760);
            window.present();
            wait();
            if !title.is_empty() {
                press_row(section.widget().upcast_ref(), title);
                wait();
            }
            shoot(&window, 936, 760, &format!("coach-{name}-{mode}"));
        }
    }
}

/// The comparison with the planned workout is the rider's way to keep to the plan.
#[test]
#[ignore = "needs a display"]
fn should_start_the_planned_workout_from_the_comparison() {
    use crate::ui::leak_tests::{collect, run_for};
    let wait = || run_for(std::time::Duration::from_millis(600));
    start();
    let rt = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let today = Local::now().date_naive();
    for (dark, mode) in [(false, "light"), (true, "dark")] {
        theme(dark);
        for name in ["program", "rest"] {
            let pool = rt.block_on(situation(name, today));
            let planned = rt.block_on(workout(&pool, false));
            let athlete = Rc::new(RefCell::new(AthleteProfile::default()));
            let store = BriefStore::new(
                pool.clone(),
                rt.handle().clone(),
                Rc::clone(&athlete),
                Rc::new(|_| {}),
            );
            let started = Rc::new(RefCell::new(Vec::new()));
            let page = DashboardPage::new(
                pool.clone(),
                rt.handle().clone(),
                athlete,
                Links {
                    on_start: Rc::new({
                        let started = Rc::clone(&started);
                        move |w| started.borrow_mut().push(w.name)
                    }),
                    on_open_calendar: Rc::new(|| {}),
                    on_go_to_coaching: Rc::new(|| {}),
                    on_toast: Rc::new(|_| {}),
                    riding: Rc::new(|| false),
                },
                &store,
            );
            store.start();
            let window = adw::Window::builder().content(page.widget()).build();
            window.set_default_size(730, 1100);
            window.present();
            wait();
            // The visible buttons by what they say, toggles apart from the rest.
            let button = |label: &str, toggle: bool| {
                let mut all = Vec::new();
                collect(page.widget().upcast_ref(), &mut all);
                all.iter()
                    .filter_map(glib::WeakRef::upgrade)
                    .filter_map(|w| w.downcast::<gtk::Button>().ok())
                    .find(|b| {
                        b.is_mapped()
                            && b.is::<gtk::ToggleButton>() == toggle
                            && b.label().as_deref() == Some(label)
                    })
            };
            assert!(button("Do As Planned", false).is_none(), "{name}");
            let compared = button(&planned.name, true).expect("the planned workout to compare");
            compared.emit_clicked();
            wait();
            assert!(button("Start", false).is_none(), "{name}");
            assert!(button("Update Plan", false).is_none(), "{name}");
            // A reload in the background leaves the rider where they were.
            page.reload();
            wait();
            let go = button("Do As Planned", false).expect("the rider's own say");
            go.emit_clicked();
            assert!(started.borrow().iter().eq([&planned.name]), "{name}");
            let entry = rt
                .block_on(db::load_today_entry(&pool, &today.to_string()))
                .unwrap()
                .expect("still on the calendar");
            assert_eq!((entry.workout.id, entry.completed), (planned.id, false));

            if let Some(rest) = button("Rest", true) {
                rest.emit_clicked();
                wait();
                assert!(button("Do As Planned", false).is_none(), "{name}");
            }
            compared.emit_clicked();
            wait();
            // Last: it closes the window.
            shoot(
                &window,
                730,
                1100,
                &format!("dash-as-planned-{name}-{mode}"),
            );
        }
    }
}
