//! The README's screenshots: the whole window, every main page, on real data.
//!
//! GNOME refuses every screen-capture route from a session like Claude's, so
//! this builds the real `CycleGtkWindow` against a *copy* of a database and
//! renders it through GSK, the same way `pages/calendar/screenshots.rs` renders
//! single widgets. It never touches the keyring (`data::keystore` returns
//! nothing under `cfg(test)`), so no daily brief is billed and nothing syncs.
//! No device manager runs either: device commands go into a channel nobody
//! reads.
//!
//! ```text
//! CYCLE_DATA_HOME=<a copy of the data dir> \
//!     cargo test -- --ignored --test-threads=1 readme_screenshots
//! ```
//!
//! Writes `/tmp/cycle-shots/readme/*.png`.

use adw::prelude::*;

use super::CycleGtkWindow;
use crate::data::{athlete::AthleteProfile, db};
use crate::devices::peripheral::Transport;

const OUT: &str = "/tmp/cycle-shots/readme";
const WIDTH: i32 = 1440;
const HEIGHT: i32 = 1000;
/// Drawn at twice the logical size, so text is sharp on a high-DPI screen.
const SCALE: f64 = 2.0;

pub(super) fn drain(ms: u64) {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while std::time::Instant::now() < end {
        while glib::MainContext::default().iteration(false) {}
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Render a presented window into a PNG, leaving it open.
fn render(window: &impl IsA<gtk::Widget>, name: &str) {
    let widget: &gtk::Widget = window.as_ref();
    let (w, h) = (widget.width() as f64, widget.height() as f64);
    // A page mid-relayout can come back empty; give it a moment and ask again.
    let node = (0..20)
        .find_map(|_| {
            let paintable = gtk::WidgetPaintable::new(Some(widget));
            let snapshot = gtk::Snapshot::new();
            snapshot.scale(SCALE as f32, SCALE as f32);
            paintable.snapshot(&snapshot, w, h);
            let node = snapshot.to_node();
            if node.is_none() {
                drain(250);
            }
            node
        })
        .expect("the window produced no render node");
    let renderer = gtk::gsk::CairoRenderer::new();
    renderer
        .realize(None)
        .expect("a Cairo renderer realizes with no surface");
    let texture = renderer.render_texture(&node, None);
    let path = format!("{OUT}/{name}.png");
    texture.save_to_png(&path).expect("PNG written");
    renderer.unrealize();
    println!("wrote {path}");
}

/// Every descendant of `w`, depth first.
pub(crate) fn descendants(w: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut child = w.first_child();
    while let Some(c) = child {
        out.push(c.clone());
        out.extend(descendants(&c));
        child = c.next_sibling();
    }
    out
}

pub(super) fn sidebar(window: &gtk::Widget) -> gtk::ListBox {
    descendants(window)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::ListBox>().ok())
        .find(|l| l.has_css_class("navigation-sidebar"))
        .expect("the sidebar list")
}

pub(super) fn go(list: &gtk::ListBox, index: i32) {
    let row = list.row_at_index(index).expect("a sidebar row");
    list.select_row(Some(&row));
}

/// Feed the window what a ride would: devices up, live numbers arriving.
pub(super) struct Rig {
    pub(super) events: async_channel::Sender<crate::devices::manager::DeviceEvent>,
    pub(super) tick: std::cell::Cell<u32>,
}

impl Rig {
    fn connect(&self, saved: &[db::SavedDevice]) {
        use crate::devices::manager::{DeviceEvent, DeviceType};
        for d in saved.iter().filter(|d| d.transport == "ble") {
            // One of each role: the rider's newest trainer and strap. A power meter would
            // take the trainer's place in Your Setup.
            if d.display_name == "Heart rate Bluetooth"
                || DeviceType::from_db_str(&d.device_type) == DeviceType::CyclingPowerMeter
            {
                continue;
            }
            let _ = self.events.try_send(DeviceEvent::ConnectionChanged {
                address: d.address.clone(),
                connected: true,
                device_type: Some(DeviceType::from_db_str(&d.device_type)),
            });
        }
    }

    /// One reading, wandering a little so the graphs have something to draw.
    fn read(&self) {
        use crate::data::session::LiveReadings;
        use crate::devices::manager::DeviceEvent;
        let t = self.tick.get();
        self.tick.set(t + 1);
        let wobble = ((t as f32) * 0.7).sin();
        let _ = self.events.try_send(DeviceEvent::Readings(LiveReadings {
            power_watts: Some((182.0 + 9.0 * wobble) as u32),
            heart_rate_bpm: Some(138 + (t / 8).min(10)),
            cadence_rpm: Some((89.0 + 2.0 * wobble) as u32),
            speed_kmh: Some(31.0 + wobble),
            from_trainer: true,
            ..Default::default()
        }));
    }

    /// Drain the loop for `ms`, a reading every quarter second.
    pub(super) fn ride(&self, ms: u64) {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < end {
            self.read();
            drain(250);
        }
    }
}

/// Settle the picture before it is taken: no pointer hover left on a row, and
/// no "add your API key" banner — the harness has no keys on purpose, and the
/// rider's app does. The "Connected" toasts go too, one after the other.
fn tidy(root: &gtk::Widget) {
    for _ in 0..20 {
        let Some(toast) = descendants(root)
            .into_iter()
            .find(|w| w.type_().name() == "AdwToastWidget")
        else {
            break;
        };
        for close in descendants(&toast) {
            if let Some(close) = close.downcast_ref::<gtk::Button>() {
                close.emit_clicked();
            }
        }
        drain(300);
    }
    for w in descendants(root) {
        w.unset_state_flags(gtk::StateFlags::PRELIGHT);
        if let Some(banner) = w.downcast_ref::<adw::Banner>() {
            if banner.title().contains("API key") {
                banner.set_revealed(false);
            }
        }
    }
    drain(600);
}

pub(super) fn button(root: &gtk::Widget, label: &str) -> Option<gtk::Button> {
    descendants(root)
        .into_iter()
        .filter(|w| w.is_mapped())
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .find(|b| b.label().as_deref() == Some(label))
}

/// On a day the coach suggests rest, choose the session it is compared with: a ride shows
/// what the page does, moving the dot on the gauge.
fn pick_a_ride(root: &gtk::Widget) {
    if button(root, "Start").is_some() {
        return;
    }
    let other = descendants(root)
        .into_iter()
        .filter(|w| w.is_mapped())
        .filter_map(|w| w.downcast::<gtk::ToggleButton>().ok())
        .find(|b| !b.is_active() && b.label().is_some_and(|l| l != "Rest"));
    if let Some(other) = other {
        other.set_active(true);
    }
}

/// Scroll the page so that the heading saying `text` is at the top.
fn scroll_to(root: &gtk::Widget, text: &str) {
    let heading = descendants(root)
        .into_iter()
        .filter(|w| w.is_mapped() && w.has_css_class("heading"))
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .find(|l| l.label() == text)
        .expect("the heading");
    let scroller = heading
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("the page scrolls");
    let top = heading
        .compute_point(&scroller, &gtk::graphene::Point::zero())
        .expect("both are in one window")
        .y() as f64;
    let at = scroller.vadjustment();
    at.set_value(at.value() + top - 24.0);
}

fn toplevel(title: &str) -> Option<gtk::Window> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Window>().ok())
        .find(|w| w.title().as_deref() == Some(title) && w.is_visible())
}

#[test]
#[ignore = "renders the README screenshots from a copy of a database"]
fn readme_screenshots() {
    let home = std::env::var("CYCLE_DATA_HOME").expect("CYCLE_DATA_HOME names a COPY of the data");
    assert!(
        !home.contains(".var/app"),
        "point CYCLE_DATA_HOME at a copy, never the live data"
    );
    let _ = gio::resources_register_include!("cycle.gresource");
    crate::ui::pages::calendar::screenshots::start();
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::IconTheme::for_display(&display).add_search_path("data/icons");
    }
    // To check the pages rather than to publish them: dark, and the smallest window.
    crate::ui::pages::calendar::screenshots::theme(std::env::var("CYCLE_SHOTS_DARK").is_ok());
    let width = std::env::var("CYCLE_SHOTS_WIDTH")
        .ok()
        .and_then(|w| w.parse().ok())
        .unwrap_or(WIDTH);
    std::fs::create_dir_all(OUT).expect("output directory");

    let rt = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let pool = rt.block_on(db::open()).expect("the copied database opens");
    let athlete = AthleteProfile {
        // The rider's name stays out of anything published.
        name: "Rider".into(),
        ..rt.block_on(db::load_or_create_athlete(&pool))
            .expect("athlete")
    };
    let workouts = rt.block_on(db::load_workouts(&pool)).expect("workouts");
    let workout = workouts.first().cloned().expect("a workout");
    let saved = rt
        .block_on(db::load_saved_devices(&pool))
        .unwrap_or_default();

    let (cmd_tx, _cmd_rx) = async_channel::unbounded();
    let (event_tx, event_rx) = async_channel::unbounded();
    let rig = Rig {
        events: event_tx,
        tick: std::cell::Cell::new(0),
    };
    let app = adw::Application::builder()
        .application_id("io.github.rorynuijens.Cycle.Readme")
        .build();
    // Registered so its actions (Preferences) can be activated. The id is not
    // the app's own, so a running Tour du Salon is never handed this launch.
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = CycleGtkWindow::new(
        &app,
        cmd_tx,
        event_rx,
        pool,
        rt.handle().clone(),
        saved.clone(),
        Transport::BluetoothLe,
        athlete,
        workout,
        workouts,
    );
    window.window.set_default_size(width, HEIGHT);
    window.present();
    drain(3000);
    rig.connect(&saved);
    // Long enough for the Dashboard to read every ride.
    rig.ride(8000);

    let root: gtk::Widget = window.window.clone().upcast();
    let list = sidebar(&root);
    let only: Option<String> = std::env::var("CYCLE_SHOTS_ONLY").ok();
    let wanted = |name: &str| {
        only.as_deref()
            .is_none_or(|o| o.split(',').any(|n| n == name))
    };

    for (i, name) in ["dashboard", "coaching", "calendar", "library", "devices"]
        .iter()
        .enumerate()
    {
        go(&list, i as i32);
        rig.ride(3000);
        if !wanted(name) {
            continue;
        }
        if *name == "dashboard" {
            pick_a_ride(&root);
            rig.ride(1000);
        }
        tidy(&root);
        render(&root, name);
        if *name == "dashboard" {
            scroll_to(&root, "Fitness, Last 90 Days");
            rig.ride(1000);
            tidy(&root);
            render(&root, "fitness");
        }
        if *name == "calendar" {
            if let Some(b) = descendants(&root)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::ToggleButton>().ok())
                .find(|b| b.label().as_deref() == Some("Month"))
            {
                b.set_active(true);
                rig.ride(2500);
                tidy(&root);
                render(&root, "calendar-month");
                if let Some(w) = descendants(&root)
                    .into_iter()
                    .filter_map(|w| w.downcast::<gtk::ToggleButton>().ok())
                    .find(|b| b.label().as_deref() == Some("Week"))
                {
                    w.set_active(true);
                }
            }
        }
    }

    // Preferences: its own window, one shot per page.
    if wanted("preferences") {
        gio::prelude::ActionGroupExt::activate_action(&app, "preferences", None);
        rig.ride(2500);
        if let Some(prefs) = toplevel("Preferences") {
            prefs.set_default_size(900, 900);
            rig.ride(1500);
            let prefs_w = prefs
                .clone()
                .downcast::<adw::PreferencesWindow>()
                .expect("a preferences window");
            let pages: Vec<adw::PreferencesPage> = descendants(prefs.upcast_ref())
                .into_iter()
                .filter_map(|w| w.downcast::<adw::PreferencesPage>().ok())
                .collect();
            for page in pages.into_iter().filter(|p| !p.title().is_empty()) {
                let title = page.title().to_lowercase();
                prefs_w.set_visible_page(&page);
                rig.ride(1200);
                tidy(prefs.upcast_ref());
                render(&prefs, &format!("preferences-{title}"));
            }
            prefs.close();
            drain(500);
        }
    }

    // A workout under way, from the dashboard's Start.
    if wanted("player") {
        go(&list, 0);
        rig.ride(1500);
        if let Some(start) = button(&root, "Start") {
            start.emit_clicked();
            rig.ride(2000);
            if let Some(now) = button(&root, "Start now") {
                now.emit_clicked();
            }
            let secs: u64 = std::env::var("CYCLE_SHOTS_RIDE_S")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(20);
            rig.ride(secs * 1000);
            tidy(&root);
            render(&root, "workout-player");
            if let Some(cancel) = button(&root, "Cancel") {
                cancel.emit_clicked();
                rig.ride(1500);
            }
        }
    }

    // A route: its preview, then the ride.
    let route = std::env::var("CYCLE_SHOTS_ROUTE").unwrap_or_else(|_| "Monaco".into());
    if wanted("route") {
        go(&list, 3);
        rig.ride(2000);
        let row = descendants(&root)
            .into_iter()
            .filter_map(|w| w.downcast::<adw::ActionRow>().ok())
            .find(|r| r.title() == route)
            .expect("the route's row in the library");
        ActionRowExt::activate(&row);
        rig.ride(6000);
        // Titled with the GPX's own name, which a rename in the library leaves.
        let detail = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .find(|w| w.is_visible() && w.transient_for().is_some())
            .expect("the route preview");
        detail.set_default_size(560, 1000);
        rig.ride(6000);
        tidy(detail.upcast_ref());
        render(&detail, "route-details");
        if let Some(ride) = button(detail.upcast_ref(), "Ride this Route") {
            ride.emit_clicked();
            rig.ride(2000);
            if let Some(now) = button(&root, "Start now") {
                now.emit_clicked();
            }
            rig.ride(15000);
            tidy(&root);
            render(&root, "route-ride");
            if let Some(b) = button(&root, "3D") {
                b.emit_clicked();
                rig.ride(4000);
                tidy(&root);
                render(&root, "route-ride-3d");
            }
            // Where the 3D view sits, for laying its own render into the shot.
            if let Some(gl) = descendants(&root)
                .into_iter()
                .find(|w| w.is::<gtk::GLArea>() && w.is_mapped())
            {
                if let Some(b) = gl.compute_bounds(&root) {
                    println!("glarea {} {} {} {}", b.x(), b.y(), b.width(), b.height());
                }
            }
        }
    }
}
