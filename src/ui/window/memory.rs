//! What visiting a page over and over costs in memory.
//!
//! Opens the real window on a *copy* of a database, as `screenshots.rs` does, visits one
//! page many times and prints what the app holds after each. It measures and does not
//! judge: compare its table before and after a change (docs/DASHBOARD_PLAN.md).
//!
//! ```text
//! CYCLE_DATA_HOME=<a copy of the data dir> CYCLE_MEMORY_PAGE=Dashboard \
//!     cargo test --release -- --ignored --nocapture page_memory
//! ```
//!
//! `CYCLE_MEMORY_VISITS` sets how many visits (20).

use adw::prelude::*;
use std::time::{Duration, Instant};

use super::screenshots::{descendants, drain, sidebar};
use super::CycleGtkWindow;
use crate::data::db;
use crate::devices::peripheral::Transport;

/// One line of `/proc/self/status`, in MB.
fn status_mb(field: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .expect("Linux")
        .lines()
        .find_map(|l| l.strip_prefix(field)?.strip_prefix(':'))
        .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        .expect("a figure in kB")
        / 1024
}

/// Processor time this process has used, on every thread, in clock ticks.
fn ticks() -> u64 {
    let stat = std::fs::read_to_string("/proc/self/stat").expect("Linux");
    // After the name, which may hold spaces: utime and stime are fields 14 and 15.
    let after = stat.rsplit(')').next().unwrap_or_default();
    let fields: Vec<&str> = after.split_whitespace().collect();
    fields[11].parse::<u64>().unwrap_or(0) + fields[12].parse::<u64>().unwrap_or(0)
}

/// Run the main loop until the loading is over: a second and a half with the processor all
/// but idle. Returns how long it was busy.
fn settle() -> Duration {
    let start = Instant::now();
    let mut busy_until = start;
    while busy_until.elapsed() < Duration::from_millis(1500) {
        let before = ticks();
        drain(250);
        if ticks() - before > 3 {
            busy_until = Instant::now();
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "the page never came to rest"
        );
    }
    busy_until - start
}

/// Open the page named `label` in the sidebar.
fn visit(window: &gtk::Widget, label: &str) {
    let list = sidebar(window);
    let row = (0..)
        .map_while(|i| list.row_at_index(i))
        .find(|row| {
            descendants(row.upcast_ref())
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .any(|l| l.label() == label)
        })
        .unwrap_or_else(|| panic!("no {label} in the sidebar"));
    list.select_row(Some(&row));
}

#[test]
#[ignore = "measures memory on a copy of a database; needs a display"]
fn page_memory() {
    let home = std::env::var("CYCLE_DATA_HOME").expect("CYCLE_DATA_HOME names a COPY of the data");
    assert!(
        !home.contains(".var/app"),
        "point CYCLE_DATA_HOME at a copy, never the live data"
    );
    let page = std::env::var("CYCLE_MEMORY_PAGE").unwrap_or_else(|_| "Dashboard".into());
    let visits: u32 = std::env::var("CYCLE_MEMORY_VISITS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);

    let _ = gio::resources_register_include!("cycle.gresource");
    adw::init().expect("a display");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let pool = rt.block_on(db::open()).expect("the copied database opens");
    let athlete = rt
        .block_on(db::load_or_create_athlete(&pool))
        .expect("athlete");
    let workouts = rt.block_on(db::load_workouts(&pool)).expect("workouts");
    let workout = workouts.first().cloned().expect("a workout");
    let (cmd_tx, _cmd_rx) = async_channel::unbounded();
    let (_event_tx, event_rx) = async_channel::unbounded();
    let app = adw::Application::builder()
        .application_id("io.github.rorynuijens.Cycle.Memory")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE).expect("registered");

    println!("MEM {page}: before the window {} MB", status_mb("RssAnon"));
    let window = CycleGtkWindow::new(
        &app,
        cmd_tx,
        event_rx,
        pool,
        rt.handle().clone(),
        Vec::new(),
        Transport::BluetoothLe,
        athlete,
        workout,
        workouts,
    );
    window.present();
    let root: gtk::Widget = window.window.clone().upcast();
    let report = |when: &str, busy: Duration| {
        println!(
            "MEM {page}: {when:<10} held {:>5} MB  peak {:>5} MB  widgets {:>5}  busy {:>5.1} s",
            status_mb("RssAnon"),
            status_mb("VmHWM"),
            descendants(&root).len(),
            busy.as_secs_f32()
        );
    };
    let busy = settle();
    report("launch", busy);
    for n in 1..=visits {
        // Away first: selecting the row already selected goes nowhere.
        visit(&root, "Devices");
        settle();
        visit(&root, &page);
        let busy = settle();
        if n <= 3 || n % 5 == 0 {
            report(&format!("visit {n}"), busy);
        }
    }
}
