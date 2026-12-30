//! Application actions, keyboard shortcuts, and what happens on close.

use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use sqlx::SqlitePool;

use crate::data::athlete::AthleteProfile;
use crate::data::settings;
use crate::training::engine::WorkoutEngine;

/// Register the app-wide actions and their accelerators.
#[allow(clippy::too_many_arguments)]
pub fn install(
    app: &adw::Application,
    window: &adw::ApplicationWindow,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    athlete_rc: Rc<RefCell<AthleteProfile>>,
    engine_rc: Rc<RefCell<WorkoutEngine>>,
    player_rc: Rc<RefCell<crate::ui::pages::player::PlayerPage>>,
    workout_active: Rc<Cell<bool>>,
    sim_difficulty: Rc<Cell<f32>>,
    sim_max_grade: Rc<Cell<f32>>,
    auto_pause: Rc<Cell<bool>>,
    route_player: Rc<crate::ui::pages::route_player::RoutePlayerPage>,
    route_timer_alive: Rc<Cell<bool>>,
) {
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    let close_action = gio::SimpleAction::new("close", None);
    let window_for_close_action = window.clone();
    close_action.connect_activate(move |_, _| window_for_close_action.close());
    window.add_action(&close_action);
    app.set_accels_for_action("win.close", &["<Control>w"]);

    // Fullscreen as an action rather than a raw key handler, so the menu item,
    // the two exit buttons and the on-page buttons in both ride players all
    // drive one thing — and none of them has to capture the window to do it
    // (CLAUDE.md §2.4).
    let fullscreen_action = gio::SimpleAction::new("toggle-fullscreen", None);
    fullscreen_action.connect_activate(glib::clone!(
        #[weak]
        window,
        move |_, _| {
            if window.is_fullscreen() {
                window.unfullscreen();
            } else {
                window.fullscreen();
            }
        }
    ));
    window.add_action(&fullscreen_action);
    app.set_accels_for_action("win.toggle-fullscreen", &["F11"]);

    // The compact ride overlay, on the same footing as fullscreen: the on-page
    // button and the accelerator drive one action. Weak, because the window
    // owns the page this reaches back into (CLAUDE.md §2.4).
    //
    // Routed to whichever ride is running: a workout and a course each have
    // their own overlay, fed by their own page. With neither running it does
    // nothing — an overlay of no ride would show the last-loaded workout and an
    // empty session, which is the window that lied in 0.12.0. Closing an
    // overlay that is already open stays allowed either way.
    let player_for_overlay = Rc::downgrade(&player_rc);
    let route_for_overlay = Rc::downgrade(&route_player);
    let overlay_action = gio::SimpleAction::new("toggle-overlay", None);
    overlay_action.connect_activate(move |_, _| {
        if let Some(route) = route_for_overlay.upgrade() {
            if route_timer_alive.get() || route.overlay_is_open() {
                route.toggle_overlay();
                return;
            }
        }
        let Some(player) = player_for_overlay.upgrade() else {
            return;
        };
        let player = player.borrow();
        if workout_active.get() || player.overlay_is_open() {
            player.toggle_overlay();
        }
    });
    window.add_action(&overlay_action);
    app.set_accels_for_action("win.toggle-overlay", &["F10"]);

    // ── App actions ──────────────────────────────────────────────────────
    let window_for_about = window.clone();
    let about_action = gio::SimpleAction::new("about", None);
    about_action.connect_activate(move |_, _| {
        let dialog = adw::AboutDialog::builder()
            .application_name("Tour du Salon")
            .application_icon("io.github.rorynuijens.Cycle")
            .version(env!("CARGO_PKG_VERSION"))
            .developer_name("Rory Nuijens")
            .build();
        let sounds = crate::audio::beds::credits();
        let sounds: Vec<&str> = sounds.iter().map(String::as_str).collect();
        dialog.add_credit_section(Some("Sounds"), &sounds);
        dialog.add_credit_section(
            Some("Map data"),
            &["© OpenStreetMap contributors (ODbL) https://www.openstreetmap.org/copyright"],
        );
        dialog.present(Some(&window_for_about));
    });
    app.add_action(&about_action);

    let engine_for_prefs = Rc::clone(&engine_rc);
    let pool_for_prefs = pool.clone();
    let rt_for_prefs = rt_handle.clone();
    let window_for_prefs = window.clone();
    let athlete_for_prefs = Rc::clone(&athlete_rc);
    let sim_difficulty_for_prefs = Rc::clone(&sim_difficulty);
    let sim_max_grade_for_prefs = Rc::clone(&sim_max_grade);
    let player_for_prefs = Rc::clone(&player_rc);
    let route_player_for_prefs = Rc::clone(&route_player);
    let auto_pause_for_prefs = Rc::clone(&auto_pause);
    let route_for_sources = Rc::clone(&route_player);
    let prefs_action = gio::SimpleAction::new("preferences", None);
    prefs_action.connect_activate(move |_, _| {
        let current_athlete = athlete_for_prefs.borrow().clone();
        let athlete_on_save = Rc::clone(&athlete_for_prefs);
        let engine_for_erg = Rc::clone(&engine_for_prefs);
        let sim_difficulty_prefs = Rc::clone(&sim_difficulty_for_prefs);
        let sim_max_grade_prefs = Rc::clone(&sim_max_grade_for_prefs);
        let player_for_cues = Rc::clone(&player_for_prefs);
        let auto_pause_prefs = Rc::clone(&auto_pause_for_prefs);
        let player_for_sources = Rc::clone(&player_for_prefs);
        let route_for_sources = Rc::clone(&route_for_sources);
        let route_player_for_gears = Rc::clone(&route_player_for_prefs);
        crate::ui::preferences::show(
            &window_for_prefs,
            current_athlete,
            pool_for_prefs.clone(),
            rt_for_prefs.clone(),
            // One write, one reader set: every page and the running engine
            // share this cell, so there is nothing else to keep in step.
            move |new_athlete| {
                *athlete_on_save.borrow_mut() = new_athlete;
            },
            move |rate| {
                engine_for_erg.borrow_mut().erg_ramp_rate = rate;
            },
            move |difficulty_pct, max_grade_pct| {
                sim_difficulty_prefs.set(difficulty_pct as f32 / 100.0);
                sim_max_grade_prefs.set(max_grade_pct as f32);
            },
            move |on| {
                player_for_cues.borrow().set_cues_enabled(on);
            },
            // Both ride pages read this cell every tick, so a change applies
            // to a ride already under way.
            move |on| auto_pause_prefs.set(on),
            // Likewise: the next reading comes from the source chosen.
            move |choice| {
                player_for_sources.borrow().set_sensor_choice(choice);
                route_for_sources.set_sensor_choice(choice);
            },
            // The next route ride is geared with it; one under way keeps its own gears.
            move |drivetrain| route_player_for_gears.set_drivetrain(drivetrain),
        );
    });
    app.add_action(&prefs_action);
}

/// Save the window geometry, and confirm before discarding a ride in progress.
pub fn connect_close(
    window: &adw::ApplicationWindow,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    workout_active: Rc<Cell<bool>>,
    route_timer_alive: Rc<Cell<bool>>,
) {
    // A ride exists only in memory until it ends: nothing reaches the database
    // until `finish_session` runs. Closing the window mid-ride would therefore
    // discard it with no warning, so confirm first. "End Workout" / "End Ride"
    // stay the paths that save — this dialog only makes the loss deliberate.
    //
    // Structured workouts and route rides track their in-progress state
    // separately, so both flags are consulted.
    let pool_close = pool.clone();
    let rt_close = rt_handle.clone();
    let workout_active_close = Rc::clone(&workout_active);
    let route_active_close = Rc::clone(&route_timer_alive);
    window.connect_close_request(move |win| {
        let width = win.width();
        let height = win.height();
        crate::ui::spawn_write(
            &rt_close,
            &pool_close,
            "the window size",
            move |pool| async move { settings::set_window_size(&pool, width, height).await },
        );

        if !workout_active_close.get() && !route_active_close.get() {
            return glib::Propagation::Proceed;
        }

        let dialog = adw::AlertDialog::builder()
            .heading("Quit with a ride in progress?")
            .body(
                "The ride so far has been saved. Tour du Salon will offer to recover it \
             the next time it starts.\n\n\
             To finish it properly instead, cancel and end the ride from the \
             ride screen.",
            )
            .build();
        dialog.add_response("cancel", "_Keep Riding");
        dialog.add_response("quit", "_Quit");
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        let win_resp = win.clone();
        dialog.connect_response(None, move |_, response| {
            if response == "quit" {
                // destroy() rather than close(): close() re-emits close-request
                // and would land back in this handler.
                win_resp.destroy();
            }
        });
        dialog.present(Some(win));
        glib::Propagation::Stop
    });
}
