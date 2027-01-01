//! Every dialog is freed once it closes, and one ride has one timer.
//!
//! A handler that holds its own widget keeps it for the life of the app (CLAUDE.md §2.4).
//! Nothing else notices: the dialog works, and closes, and stays in memory.
//!
//! These need a display:
//!
//! ```sh
//! cargo test -- --ignored --test-threads=1 leak_tests
//! ```
//!
//! The Plan page's own, `should_free_the_page_and_make_no_widgets`, is beside its other
//! tests in `pages::coaching`, and needs a process to itself.

use adw::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::data::athlete::AthleteProfile;
use crate::data::db;
use crate::data::workout::{Workout, WorkoutCategory};
use crate::ui::pages;

pub(crate) fn run_for(time: Duration) {
    let start = Instant::now();
    while start.elapsed() < time {
        while glib::MainContext::default().iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn collect(widget: &gtk::Widget, into: &mut Vec<glib::WeakRef<gtk::Widget>>) {
    // GTK makes one window for tooltips, moves it to where the pointer rests, and keeps it.
    if widget.type_().name() == "GtkTooltipWindow" {
        return;
    }
    into.push(widget.downgrade());
    let mut child = widget.first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        collect(&c, into);
    }
}

/// What is left of `widgets`, by type.
fn left(widgets: &[glib::WeakRef<gtk::Widget>]) -> Vec<String> {
    widgets
        .iter()
        .filter_map(glib::WeakRef::upgrade)
        .map(|w| w.type_().name().to_string())
        .collect()
}

/// What is still there once it has had its time to go.
///
/// It waits for the widgets, not for the clock: a fixed wait fails on a busy machine. What is
/// really leaked is still there at the end of it.
pub(crate) fn left_in_the_end(widgets: &[glib::WeakRef<gtk::Widget>]) -> Vec<String> {
    let start = Instant::now();
    while !left(widgets).is_empty() && start.elapsed() < Duration::from_secs(4) {
        run_for(Duration::from_millis(50));
    }
    left(widgets)
}

/// Without this a dialog closes on an animation, which stands still while the window is hidden
/// behind another. The dialog then looks leaked.
pub(crate) fn no_animations() {
    gtk::Settings::default()
        .expect("a display")
        .set_gtk_enable_animations(false);
}

/// The "Remove this segment" buttons under `widget`.
fn remove_buttons(widget: &gtk::Widget) -> Vec<gtk::Button> {
    let mut all = Vec::new();
    collect(widget, &mut all);
    all.iter()
        .filter_map(glib::WeakRef::upgrade)
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .filter(|b| b.tooltip_text().as_deref() == Some("Remove this segment"))
        .collect()
}

/// Press the row called `title` under `widget`.
pub(crate) fn press_row(widget: &gtk::Widget, title: &str) {
    let mut all = Vec::new();
    collect(widget, &mut all);
    let row = all
        .iter()
        .filter_map(glib::WeakRef::upgrade)
        .filter_map(|w| w.downcast::<adw::ActionRow>().ok())
        .find(|row| row.title() == title)
        .unwrap_or_else(|| panic!("no row {title}"));
    adw::prelude::ActionRowExt::activate(&row);
}

/// The Dashboard's Coach rows, with a new FTP on offer.
pub(crate) fn coach_section(
    pool: &sqlx::SqlitePool,
    rt: &tokio::runtime::Handle,
) -> (
    Rc<pages::dashboard::coach::CoachSection>,
    Rc<crate::ui::brief_store::BriefStore>,
) {
    use crate::training::ftp_detect::{CheckIn, Direction, FtpSuggestion};
    use pages::dashboard::{coach, ftp_check_in, retrospective};
    let athlete = Rc::new(RefCell::new(AthleteProfile::default()));
    let store = crate::ui::brief_store::BriefStore::new(
        pool.clone(),
        rt.clone(),
        Rc::clone(&athlete),
        Rc::new(|_| {}),
    );
    let section = coach::CoachSection::new(
        Rc::clone(&store),
        retrospective::Retrospective::new(pool.clone(), rt.clone(), athlete),
        ftp_check_in::Answers {
            on_accept: Rc::new(|_| {}),
            on_snooze: Rc::new(|_| {}),
        },
    );
    let offer = FtpSuggestion {
        new_ftp: 206,
        delta_pct: 3.0,
        direction: Direction::Up,
        evidence: vec!["Three hard rides, all finished on target".into()],
    };
    let today = chrono::Local::now().date_naive();
    section.set_check_in(Some(CheckIn::Verdict(offer)), 200, today);
    (section, store)
}

/// Open a dialog on `host`, close it, and return what it leaves behind.
fn left_by_dialog(host: &adw::Window, name: &str, open: impl FnOnce()) -> Vec<String> {
    open();
    run_for(Duration::from_millis(500));
    let mut widgets = Vec::new();
    {
        let dialog = host
            .visible_dialog()
            .unwrap_or_else(|| panic!("{name}: no dialog"));
        collect(dialog.upcast_ref(), &mut widgets);
        dialog.force_close();
    }
    assert!(widgets.len() > 20, "{name}: only {}", widgets.len());
    left_in_the_end(&widgets)
}

/// Load a workout twice, as pressing Load Now on a second one does, and count the seconds
/// the ride records.
fn assert_one_ride_has_one_timer() {
    let workout = Workout::sample_threshold();
    let athlete = AthleteProfile::default();
    let (cmd_tx, _cmd_rx) = async_channel::bounded(64);
    let page = Rc::new(RefCell::new(pages::player::PlayerPage::new(
        &workout, &athlete,
    )));
    let engine = Rc::new(RefCell::new(crate::training::engine::WorkoutEngine::new(
        workout,
        Rc::new(RefCell::new(athlete)),
        cmd_tx,
    )));
    let alive = Rc::new(Cell::new(false));
    for _ in 0..2 {
        alive.set(false);
        pages::player::PlayerPage::start_timer(
            Rc::clone(&page),
            Rc::clone(&engine),
            |_| {},
            || {},
            Rc::clone(&alive),
            Rc::new(Cell::new(false)),
        );
    }
    engine.borrow_mut().start();
    run_for(Duration::from_millis(3500));
    alive.set(false);
    let recorded = engine.borrow().session.data_points.len();
    run_for(Duration::from_millis(1200));
    assert!((2..=4).contains(&recorded), "{recorded} points in 3.5 s");
}

/// Reload the Dashboard over and over, its day changing under it, and count its widgets. Then
/// close it, and it must be gone.
fn assert_the_dashboard_makes_no_widgets(pool: &sqlx::SqlitePool, rt: &tokio::runtime::Runtime) {
    use pages::dashboard::{DashboardPage, Links};
    let today = chrono::Local::now().date_naive().to_string();
    let workout = rt.block_on(async {
        crate::data::settings::mark_first_use_complete(pool).await?;
        db::seed_workouts(pool).await?;
        Ok::<_, anyhow::Error>(db::load_workouts(pool).await?[0].id)
    });
    let workout = workout.expect("a library");
    let athlete = Rc::new(RefCell::new(AthleteProfile::default()));
    let store = crate::ui::brief_store::BriefStore::new(
        pool.clone(),
        rt.handle().clone(),
        Rc::clone(&athlete),
        Rc::new(|_| {}),
    );
    let page = DashboardPage::new(
        pool.clone(),
        rt.handle().clone(),
        athlete,
        Links {
            on_start: Rc::new(|_| {}),
            on_open_calendar: Rc::new(|| {}),
            on_go_to_coaching: Rc::new(|| {}),
            on_toast: Rc::new(|_| {}),
            riding: Rc::new(|| false),
        },
        &store,
    );
    let window = adw::Window::builder().content(page.widget()).build();
    window.set_default_size(936, 760);
    window.present();
    run_for(Duration::from_millis(400));

    let count = || {
        let mut widgets = Vec::new();
        collect(page.widget().upcast_ref(), &mut widgets);
        widgets
    };
    let mut second = 0;
    for n in 1..=20 {
        // A workout for today on the odd reloads, an empty day on the even ones.
        rt.block_on(async {
            if n % 2 == 1 {
                db::schedule_workout(pool, workout, &today, None)
                    .await
                    .map(|_| ())
            } else {
                sqlx::query("DELETE FROM calendar_entries")
                    .execute(pool)
                    .await
                    .map(|_| ())
                    .map_err(Into::into)
            }
        })
        .expect("the day changes");
        page.reload();
        run_for(Duration::from_millis(150));
        if n == 2 {
            second = count().len();
        }
    }
    let widgets = count();
    assert!(second > 100, "only {second} widgets: did the page load?");
    assert_eq!(widgets.len(), second, "widgets after 20 reloads, and 2");

    let weak = Rc::downgrade(&page);
    window.destroy();
    drop((page, window));
    let left = left_in_the_end(&widgets);
    assert!(weak.upgrade().is_none(), "something still holds the page");
    assert!(left.is_empty(), "{} widgets left: {left:?}", left.len());
}

/// One test, not several: GTK can only be used from the thread that started it.
#[test]
#[ignore = "needs a display"]
fn should_free_every_dialog_when_it_closes() {
    adw::init().expect("a display");
    no_animations();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    // One connection: each one to `:memory:` is a database of its own.
    let pool = rt
        .block_on(async {
            let pool = sqlx::sqlite::SqlitePoolOptions::new()
                .max_connections(1)
                .connect("sqlite::memory:")
                .await?;
            crate::data::migrate::run(&pool).await?;
            Ok::<_, anyhow::Error>(pool)
        })
        .expect("an empty database");
    let handle = rt.handle().clone();

    let app = adw::Application::builder()
        .application_id("io.github.rorynuijens.Cycle.LeakTests")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE).expect("registered");

    let anchor = gtk::Button::with_label("anchor");
    let (coach, _store) = coach_section(&pool, &handle);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&anchor);
    content.append(coach.widget());
    let host = adw::Window::builder()
        .default_width(1000)
        .default_height(800)
        .content(&content)
        .build();
    host.present();
    run_for(Duration::from_millis(300));

    let workouts = vec![Workout::sample_threshold()];
    let nothing: Rc<dyn Fn()> = Rc::new(|| {});
    let no_toast: Rc<dyn Fn(adw::Toast)> = Rc::new(|_| {});
    let today = chrono::Local::now().date_naive();
    let mut leaks: Vec<(&str, Vec<String>)> = Vec::new();

    leaks.push((
        "effort rating",
        left_by_dialog(&host, "effort rating", || {
            crate::ui::widgets::rpe_dialog::show(&anchor, |_| {});
        }),
    ));
    leaks.push((
        "schedule",
        left_by_dialog(&host, "schedule", || {
            pages::calendar::dialogs::show_schedule_dialog(
                &anchor,
                &workouts,
                today,
                pool.clone(),
                handle.clone(),
                250,
                75.0,
                Rc::clone(&nothing),
            );
        }),
    ));
    leaks.push((
        "time off",
        left_by_dialog(&host, "time off", || {
            pages::calendar::dialogs::show_time_off_dialog(
                &anchor,
                pool.clone(),
                handle.clone(),
                Rc::clone(&nothing),
            );
        }),
    ));
    leaks.push((
        "planned session",
        left_by_dialog(&host, "planned session", || {
            let entry = db::CalendarEntry {
                id: 1,
                item: db::ScheduledItem::Workout {
                    id: workouts[0].id,
                    name: workouts[0].name.clone(),
                },
                scheduled_date: (today + chrono::Duration::days(1)).to_string(),
                completed: false,
                category: WorkoutCategory::Threshold,
                tss: 60.0,
                duration_secs: 3600,
                program_id: None,
                adjusted_from: None,
                previous_step_name: None,
            };
            let opener = pages::calendar::opener::SessionOpener {
                pool: pool.clone(),
                rt_handle: handle.clone(),
                workouts: Rc::new(workouts.clone()),
                athlete: Rc::new(RefCell::new(AthleteProfile::default())),
                on_start_workout: Rc::new(|_| {}),
                on_start_route: Rc::new(RefCell::new(None)),
                on_toast: Rc::clone(&no_toast),
                reload: Rc::new(RefCell::new(None)),
                busy: Rc::default(),
            };
            let day = opener.day(today, &[]);
            opener.show(&anchor, &entry, Default::default(), day);
        }),
    ));
    leaks.push((
        "first-run wizard",
        left_by_dialog(&host, "first-run wizard", || {
            pages::onboarding::show(
                Some(&anchor),
                pool.clone(),
                handle.clone(),
                Rc::clone(&nothing),
            );
        }),
    ));

    for title in ["Morning Brief", "FTP Check-in", "Retrospective"] {
        leaks.push((
            title,
            left_by_dialog(&host, title, || {
                press_row(coach.widget().upcast_ref(), title)
            }),
        ));
    }

    // The other two are windows of their own.
    let parent = adw::ApplicationWindow::builder().application(&app).build();
    parent.present();
    run_for(Duration::from_millis(300));
    let mut left_by_window = |name: &'static str, open: &dyn Fn()| {
        let before = gtk::Window::list_toplevels();
        open();
        run_for(Duration::from_millis(900));
        let mut widgets = Vec::new();
        if let Some(dialog) = parent.visible_dialog() {
            collect(dialog.upcast_ref(), &mut widgets);
            dialog.force_close();
        }
        for window in gtk::Window::list_toplevels() {
            if !before.contains(&window) {
                collect(&window, &mut widgets);
                window
                    .downcast::<gtk::Window>()
                    .expect("a toplevel is a window")
                    .destroy();
            }
        }
        drop(before);
        assert!(widgets.len() > 20, "{name}: only {}", widgets.len());
        leaks.push((name, left_in_the_end(&widgets)));
    };
    left_by_window("workout editor", &|| {
        pages::library::editor::show_workout_editor(
            Some(parent.upcast_ref()),
            pool.clone(),
            handle.clone(),
            250,
            Rc::new(RefCell::new(workouts.clone())),
            Rc::clone(&nothing),
            Rc::clone(&no_toast),
            None,
        );
        // Its rows redraw the list through a weak link, which must still be there.
        run_for(Duration::from_millis(400));
        let segments = || -> Vec<gtk::Button> {
            let windows = gtk::Window::list_toplevels();
            windows.iter().flat_map(remove_buttons).collect()
        };
        let before = segments();
        before[0].emit_clicked();
        assert_eq!(
            segments().len(),
            before.len() - 1,
            "the list was not redrawn"
        );
    });
    left_by_window("preferences", &|| {
        crate::ui::preferences::show(
            &parent,
            AthleteProfile::default(),
            pool.clone(),
            handle.clone(),
            |_| {},
            |_| {},
            |_, _| {},
            |_| {},
            |_| {},
            |_| {},
            |_| {},
        );
    });

    leaks.retain(|(_, left)| !left.is_empty());
    let said: Vec<String> = leaks
        .iter()
        .map(|(name, left)| {
            let some: Vec<&str> = left.iter().take(6).map(String::as_str).collect();
            format!("{name}: {} widgets left ({})", left.len(), some.join(", "))
        })
        .collect();
    assert!(said.is_empty(), "\n{}", said.join("\n"));

    assert_one_ride_has_one_timer();
    assert_the_dashboard_makes_no_widgets(&pool, &rt);
}
