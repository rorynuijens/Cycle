//! One ride at a time.
//!
//! A new ride takes over the page, the engine and the checkpoint row of the one before, so
//! starting it over a ride under way would lose that ride. The rider is asked first.

use adw::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

/// What the guard has to know about one kind of ride.
struct Kind {
    /// Whether such a ride has recorded anything yet.
    recording: Box<dyn Fn() -> bool>,
    /// End it as its End button does, once confirmed: saved, with its summary shown.
    end: Box<dyn Fn()>,
    /// Let go of one that is loaded and waiting for the rider to pedal.
    unload: Box<dyn Fn()>,
}

pub struct RideGuard {
    window: glib::WeakRef<adw::ApplicationWindow>,
    kinds: RefCell<Vec<Rc<Kind>>>,
}

impl RideGuard {
    pub fn new(window: &adw::ApplicationWindow) -> Rc<Self> {
        Rc::new(Self {
            window: window.downgrade(),
            kinds: RefCell::default(),
        })
    }

    /// Watch one kind of ride: a workout or a route.
    pub fn watch(
        &self,
        recording: impl Fn() -> bool + 'static,
        end: impl Fn() + 'static,
        unload: impl Fn() + 'static,
    ) {
        self.kinds.borrow_mut().push(Rc::new(Kind {
            recording: Box::new(recording),
            end: Box::new(end),
            unload: Box::new(unload),
        }));
    }

    /// Run `start`, unless a ride is under way. Then ask whether to end that one.
    ///
    /// Ending it does not go on to `start`: the summary and the effort rating of the ride
    /// just ended come first.
    pub fn start(&self, start: impl FnOnce()) {
        // Copied out, so no borrow is held while they run (CLAUDE.md §2.4).
        let kinds = self.kinds.borrow().clone();
        if let Some(riding) = kinds.iter().find(|k| (k.recording)()) {
            self.ask(Rc::clone(riding));
            return;
        }
        // One still waiting would start by itself once the rider pedals, beside the new one.
        for kind in &kinds {
            (kind.unload)();
        }
        start();
    }

    fn ask(&self, riding: Rc<Kind>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let dialog = adw::AlertDialog::builder()
            .heading("End the Current Ride First?")
            .body(
                "A ride is still under way. Ending it saves it and shows its summary. \
                 You can start the new ride after that.",
            )
            .build();
        dialog.add_response("cancel", "_Keep Riding");
        dialog.add_response("end", "_End Ride");
        dialog.set_response_appearance("end", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(None, move |_, response| {
            // It may have reached its own end while the question was up.
            if response == "end" && (riding.recording)() {
                (riding.end)();
            }
        });
        dialog.present(Some(&window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A guard without a window: it can be asked, but has nowhere to show the question.
    fn guard_watching(recording: bool) -> (RideGuard, Rc<Cell<u32>>, Rc<Cell<u32>>) {
        let guard = RideGuard {
            window: glib::WeakRef::new(),
            kinds: RefCell::default(),
        };
        let (ended, unloaded) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (e, u) = (Rc::clone(&ended), Rc::clone(&unloaded));
        guard.watch(
            move || recording,
            move || e.set(e.get() + 1),
            move || u.set(u.get() + 1),
        );
        (guard, ended, unloaded)
    }

    #[test]
    fn should_not_start_or_end_anything_when_a_ride_is_under_way() {
        let (guard, ended, unloaded) = guard_watching(true);
        let started = Cell::new(false);
        guard.start(|| started.set(true));
        assert!(!started.get());
        assert_eq!((ended.get(), unloaded.get()), (0, 0));
    }

    #[test]
    fn should_unload_a_waiting_ride_and_start_when_nothing_is_recorded() {
        let (guard, ended, unloaded) = guard_watching(false);
        let started = Cell::new(false);
        guard.start(|| {
            // Before the new ride: it may be of the same kind.
            assert_eq!(unloaded.get(), 1);
            started.set(true);
        });
        assert!(started.get());
        assert_eq!(ended.get(), 0);
    }

    #[test]
    fn should_ask_when_the_other_kind_of_ride_is_under_way() {
        let (guard, _, _) = guard_watching(false);
        guard.watch(|| true, || {}, || {});
        let started = Cell::new(false);
        guard.start(|| started.set(true));
        assert!(!started.get());
    }

    // ── In the real window ────────────────────────────────────────────────

    use super::super::screenshots::{button, descendants, drain, go, sidebar, Rig};
    use crate::data::db;

    /// Open a row of the library and press `press` in what it shows.
    fn from_library(window: &gtk::Widget, row: &str, press: &str) {
        // Off it first: selecting the row already selected goes nowhere.
        go(&sidebar(window), 0);
        drain(300);
        go(&sidebar(window), 2);
        drain(1200);
        let row = descendants(window)
            .into_iter()
            .filter_map(|w| w.downcast::<adw::ActionRow>().ok())
            .find(|r| r.title() == row && r.is_mapped())
            .unwrap_or_else(|| panic!("{row} is not in the library"));
        ActionRowExt::activate(&row);
        for _ in 0..20 {
            drain(200);
            let found = gtk::Window::list_toplevels()
                .iter()
                .find_map(|w| button(w, press));
            if let Some(found) = found {
                found.emit_clicked();
                drain(800);
                return;
            }
        }
        panic!("no {press}");
    }

    fn question(window: &adw::ApplicationWindow) -> Option<adw::AlertDialog> {
        window
            .visible_dialog()
            .and_then(|d| d.downcast::<adw::AlertDialog>().ok())
            .filter(|d| d.heading().as_deref() == Some("End the Current Ride First?"))
    }

    fn answer(window: &adw::ApplicationWindow, response: &str) {
        let asked = question(window).expect("the rider is asked");
        button(
            asked.upcast_ref(),
            if response == "end" {
                "_End Ride"
            } else {
                "_Keep Riding"
            },
        )
        .expect("the answer's button")
        .emit_clicked();
        drain(1200);
    }

    /// Needs a display, and `CYCLE_DATA_HOME` at an empty folder:
    ///
    /// ```sh
    /// CYCLE_DATA_HOME=$(mktemp -d) cargo test -- --ignored --test-threads=1 one_ride_at_a_time
    /// ```
    #[test]
    #[ignore = "needs a display"]
    fn one_ride_at_a_time_in_the_real_window() {
        let home = std::env::var("CYCLE_DATA_HOME").expect("an empty CYCLE_DATA_HOME");
        assert!(
            !std::path::Path::new(&home).join("cycle.db").exists(),
            "CYCLE_DATA_HOME must be empty"
        );
        adw::init().expect("a display");
        let _ = gio::resources_register_include!("cycle.gresource");
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let pool = rt.block_on(db::open()).expect("a new database");
        let points: String = (0..400)
            .map(|i| {
                let lat = 52.0 + f64::from(i) * 1e-4;
                format!("<trkpt lat=\"{lat}\" lon=\"6.0\"><ele>10</ele></trkpt>")
            })
            .collect();
        std::fs::write(
            db::routes_dir().expect("a routes folder").join("test.gpx"),
            format!("<gpx version=\"1.1\"><trk><trkseg>{points}</trkseg></trk></gpx>"),
        )
        .expect("a GPX");
        rt.block_on(db::save_route(&pool, "Test Road", "test.gpx", 4400.0, 0.0))
            .expect("a saved route");
        let athlete = rt
            .block_on(db::load_or_create_athlete(&pool))
            .expect("an athlete");
        rt.block_on(db::seed_workouts(&pool)).expect("seeded");
        let workouts = rt.block_on(db::load_workouts(&pool)).expect("workouts");
        let workout = workouts[0].clone();

        let (cmd_tx, _cmd_rx) = async_channel::unbounded();
        let (events, event_rx) = async_channel::unbounded();
        let rig = Rig {
            events,
            tick: Cell::new(0),
        };
        let app = adw::Application::builder()
            .application_id("io.github.rorynuijens.Cycle.RideGuard")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).expect("registered");
        let win = super::super::CycleGtkWindow::new(
            &app,
            cmd_tx,
            event_rx,
            pool.clone(),
            rt.handle().clone(),
            Vec::new(),
            crate::devices::peripheral::Transport::BluetoothLe,
            athlete,
            workout.clone(),
            workouts,
        );
        win.present();
        drain(1500);
        // A new database opens the first-run wizard.
        while let Some(dialog) = win.window.visible_dialog() {
            dialog.force_close();
            drain(400);
        }
        let root: gtk::Widget = win.window.clone().upcast();
        let count = |sql: &'static str| -> i64 {
            rt.block_on(sqlx::query_scalar(sql).fetch_one(&pool))
                .expect("a count")
        };
        let finished = || count("SELECT COUNT(*) FROM sessions WHERE ended_at IS NOT NULL");

        // A workout under way, and then a route: asked, and kept.
        from_library(&root, &workout.name, "Start Workout");
        button(&root, "Start Now")
            .expect("Start Now")
            .emit_clicked();
        rig.ride(3000);
        from_library(&root, "Test Road", "Ride this Route");
        answer(&win.window, "cancel");
        assert!(button(&root, "Resume Workout").is_some(), "still riding");
        assert_eq!(finished(), 0);

        // Asked again, and ended: saved, and the route does not start.
        from_library(&root, "Test Road", "Ride this Route");
        answer(&win.window, "end");
        assert_eq!(finished(), 1);
        assert!(button(&root, "Resume Workout").is_none());
        assert!(button(&root, "Back to Ride").is_none());
        while let Some(dialog) = win.window.visible_dialog() {
            dialog.force_close();
            drain(400);
        }

        // A workout that never started is let go without a question. Pedalling past the ten
        // seconds that would have started it must not record it beside the route.
        from_library(&root, &workout.name, "Start Workout");
        from_library(&root, "Test Road", "Ride this Route");
        assert!(question(&win.window).is_none(), "nothing to lose");
        button(&root, "Start Now")
            .expect("Start Now")
            .emit_clicked();
        rig.ride(12_000);
        from_library(&root, &workout.name, "Start Workout");
        answer(&win.window, "end");
        assert_eq!(finished(), 2);
        go(&sidebar(&root), 0);
        drain(500);
        assert!(button(&root, "Resume Workout").is_none(), "a second ride");
        let routes = count(
            "SELECT COUNT(*) FROM sessions WHERE route_id IS NOT NULL AND ended_at IS NOT NULL",
        );
        assert_eq!(routes, 1);
    }
}
