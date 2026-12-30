use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::data::athlete::AthleteProfile;
use crate::data::biome::WorldLook;
use crate::data::ghost::{self, Ghost, NewBest};
use crate::data::route::Route;
use crate::data::session::{DataPoint, LiveReadings, ReadingsTracker, SensorChoice, Session};
use crate::devices::dfly::Shift;
use crate::devices::ftms::SimParameters;
use crate::devices::manager::DeviceCommand;
use crate::training::auto_pause::{self, AutoPause, RideState};
use crate::training::course_cues::{self, CourseCue};
use crate::training::engine::{
    is_pedalling, PausedTime, INTENSITY_STEP_PCT, MAX_INTENSITY_PCT, MIN_INTENSITY_PCT,
    PRE_START_SECS,
};
use crate::training::gearing::{Drivetrain, Gearing};
use crate::training::route_engine::{self, RouteEngine};
use crate::ui::overlay::{CourseReadings, RideOverlay};
use crate::ui::pages::route_immersion::{Immersion, Parts};
use crate::ui::widgets::course_view::CourseView;
use crate::ui::widgets::metric_column::{metric_column, CLOCK_DIGITS, POWER_DIGITS, RATE_DIGITS};
use crate::ui::widgets::ride_hud::{FinishedCard, HudReadings};
use crate::ui::widgets::route_map::RouteMap;
use crate::ui::widgets::zone_color::gradient_rgb;
use crate::ui::widgets::zone_meter::ZoneMeter;
use crate::ui::WINDOWED_CLAMP;

/// Debug builds only: set this to a power in watts and the route player rides
/// itself — steady power, a heart rate and a cadence, in SIM mode — so the 3D
/// course can be watched at a desk without a trainer.
///
/// ```text
/// CYCLE_FAKE_RIDER=200 cargo run
/// ```
#[cfg(debug_assertions)]
const FAKE_RIDER_ENV: &str = "CYCLE_FAKE_RIDER";
/// Debug builds only, with the pretend rider: start this many metres from
/// the finish, to watch the finish without riding the whole route.
///
/// ```text
/// CYCLE_FAKE_RIDER=200 CYCLE_FAKE_TO_GO=600 cargo run
/// ```
#[cfg(debug_assertions)]
const FAKE_TO_GO_ENV: &str = "CYCLE_FAKE_TO_GO";

/// The pretend rider's power from the environment variable's value, if it is
/// a sensible one: a whole number of watts, held to the same 1000 W ceiling the
/// trainer's targets are (CLAUDE.md §5.1). Zero or nonsense is no rider.
#[cfg(any(debug_assertions, test))]
fn fake_rider_watts(raw: Option<&str>) -> Option<u32> {
    let watts: u32 = raw?.trim().parse().ok()?;
    (watts > 0).then_some(watts.min(1_000))
}

/// A transport button's action — see the note on the player's own alias.
type ButtonCb = crate::ui::ReloadHolder;

/// The route sampled for the profile charts, as `(distance km, elevation m,
/// gradient %)`. Shared between the page and the two charts' draw functions,
/// and replaced wholesale by `reset_route`.
type ProfileSamples = Rc<RefCell<Vec<(f32, f32, f32)>>>;

/// How much road the look-ahead chart shows behind and ahead of the rider, in
/// metres. A little behind for context; two kilometres ahead is about four
/// minutes at a climbing pace and one at a descending one.
const LOOKAHEAD_BEHIND_M: f32 = 300.0;
const LOOKAHEAD_AHEAD_M: f32 = 2000.0;

/// Spacing of the distance ticks along the look-ahead chart, in metres.
const TICK_SPACING_M: f32 = 500.0;

/// Character widths reserved for the route-only cockpit numbers, so the layout
/// stops depending on the value — see
/// [`crate::ui::widgets::metric_column::metric_column`], which holds the rule
/// and the widths shared with the workout player.
///
/// The gradient holds a signed `-12.5`; speed a descent at `72.4`; the climb
/// total four digits of metres.
const GRADIENT_DIGITS: i32 = 5;
const SPEED_DIGITS: i32 = 4;
const CLIMB_DIGITS: i32 = 4;
/// The gap to the ghost: "−10:00" at the most a rider will see.
const GAP_DIGITS: i32 = 6;
/// The gear readout: "12/12" at the widest.
const GEAR_DIGITS: i32 = 5;

/// Show the gear in use as "7/12", with the chainring and cog it stands for.
fn show_gear(label: &gtk::Label, gearing: &Gearing) {
    label.set_label(&format!(
        "{}/{}",
        gearing.gear_number(),
        gearing.gear_count()
    ));
    label.set_tooltip_text(Some(&format!(
        "Gear {} of {}: {} × {}",
        gearing.gear_number(),
        gearing.gear_count(),
        gearing.chainring(),
        gearing.cog()
    )));
}

/// Shift one gear, show it, and send the trainer the new road at once. Past the hardest
/// or the easiest gear nothing changes and nothing is sent.
fn apply_shift(gearing: &RefCell<Gearing>, label: &gtk::Label, resend: &ButtonCb, shift: Shift) {
    let moved = {
        let mut g = gearing.borrow_mut();
        match shift {
            Shift::Harder => g.shift_up(),
            Shift::Easier => g.shift_down(),
        }
    };
    if !moved {
        return;
    }
    // The borrow is gone before the resend, which reads the gear again.
    show_gear(label, &gearing.borrow());
    crate::ui::call_reload(resend);
}

/// Room left under the look-ahead chart for its distance labels, in pixels.
const AXIS_HEIGHT: f64 = 14.0;

/// Smallest elevation span a profile is drawn against, in metres. Without it a
/// flat road's GPS noise is stretched to fill the chart and reads as terrain.
const MIN_PROFILE_SPAN_M: f64 = 10.0;

/// Height of the look-ahead chart, in pixels (6 px grid).
const LOOKAHEAD_CHART_HEIGHT: i32 = 144;

/// Floor under the map's height, in pixels.
///
/// A floor, not a size: the map takes all the height the page has spare, and
/// this only stops it collapsing when there is none. It used to have `vexpand`
/// and nothing else, which under a hero row, a zone ribbon and a four-column
/// metric grid left it a sliver.
///
/// Asking for a *tall* map instead would be worse, and briefly was: a fixed
/// request large enough to look right on a big screen makes the page's minimum
/// height exceed the screen, and then the whole cockpit scrolls — the one thing
/// a rider cannot do mid-effort. Everything on this page must fit in whatever
/// room there is, so the spare height is distributed rather than demanded.
const MAP_MIN_HEIGHT: i32 = 180;

/// Below this window height the full layout no longer fits — the page needs
/// 766 px, plus the header bar and the banner — and Pause and End Ride drop
/// under the bottom edge. [`RoutePlayerPage::compact_breakpoint`] trades chart
/// and map height for them there.
const COMPACT_MAX_WINDOW_HEIGHT_PX: i32 = 860;

/// The look-ahead chart and the map floor on a short window: the overlay's
/// chart height, and a map that still shows the next junction. Together they
/// bring the page to about 700 px tall, the same as the workout cockpit.
const LOOKAHEAD_COMPACT_HEIGHT: i32 = 72;
const MAP_COMPACT_MIN_HEIGHT: i32 = 96;

/// Stamp the moment the ride actually begins.
///
/// The session is created when the route page opens, which can be well before the
/// rider starts pedalling. Recording the real start keeps the ride's duration (and
/// its TSS) free of the waiting time, and lines the session up with what a head
/// unit or Intervals.icu records for the same ride.
///
/// Pauses pressed before this belong to the wait, not the ride, so the pause
/// record starts again here — otherwise they would be taken off a duration that
/// never included them. A ride started while paused is paused from now.
fn stamp_start(session: &Rc<RefCell<Session>>, paused_time: &RefCell<PausedTime>, paused: bool) {
    let now = chrono::Utc::now();
    session.borrow_mut().started_at = now;
    let mut fresh = PausedTime::default();
    if paused {
        fresh.pause(now);
    }
    *paused_time.borrow_mut() = fresh;
}

/// Sample a route into `(distance km, elevation m, gradient %)` for the profile
/// chart, at about one sample per 25 m so the gradient colouring is smooth
/// without redrawing thousands of segments each tick.
fn profile_samples(route: &Route) -> Vec<(f32, f32, f32)> {
    const SAMPLE_SPACING_M: f32 = 25.0;
    let total = route.total_distance_m;
    if total <= 0.0 || route.points.len() < 2 {
        return Vec::new();
    }
    let steps = (total / SAMPLE_SPACING_M).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|i| {
            let d = (i as f32 * SAMPLE_SPACING_M).min(total);
            (
                d / 1000.0,
                route.elevation_at(d),
                route.gradient_at(d) * 100.0,
            )
        })
        .collect()
}

/// How far ahead the map highlights the road, in metres, and how finely that
/// highlight is sampled.
///
/// A kilometre is far enough to make the next junction unambiguous at any speed
/// a trainer produces, and at 50 m steps it is about twenty coordinates — cheap
/// enough to rebuild every tick, which the full route line is emphatically not.
const MAP_LOOKAHEAD_M: f32 = 1000.0;
const MAP_LOOKAHEAD_STEP_M: f32 = 50.0;

/// The coordinates of the next [`MAP_LOOKAHEAD_M`] of road from `distance_m`.
fn lookahead_points(engine: &RouteEngine, distance_m: f32) -> Vec<(f64, f64)> {
    let end = (distance_m + MAP_LOOKAHEAD_M).min(engine.route.total_distance_m);
    let mut points = Vec::new();
    let mut d = distance_m;
    while d < end {
        if let Some(p) = engine.position_at(d) {
            points.push(p);
        }
        d += MAP_LOOKAHEAD_STEP_M;
    }
    // Always finish on the real end point, so a highlight that runs out at the
    // finish line stops there rather than one step short of it.
    if let Some(p) = engine.position_at(end) {
        points.push(p);
    }
    points
}

pub struct RoutePlayerPage {
    root: gtk::Box,
    /// Shown during the pre-start countdown — hides once the ride begins.
    countdown_banner: adw::Banner,
    /// Raised mid-ride when a sensor stops reporting. A dropout used to show up
    /// only as a chip quietly leaving the row above, which is far too easy to
    /// miss while riding hard.
    dropout_banner: adw::Banner,
    /// Consecutive seconds of power data seen while waiting to start.
    power_countdown: Rc<Cell<u32>>,
    /// Callback wired by `start_timer` for the countdown banner's "Start Now" button.
    start_now_cb: ButtonCb,
    route_name_label: gtk::Label,
    mode_label: gtk::Label,
    /// Wrapper around the connected-device chips — hidden until one connects.
    devices_section: gtk::Box,
    devices_flow: gtk::Box,
    power_label: gtk::Label,
    hr_label: gtk::Label,
    cadence_label: gtk::Label,
    climb_label: gtk::Label,
    /// The gap to the ghost, shown only while racing one.
    ghost_box: gtk::Box,
    ghost_label: gtk::Label,
    /// The ghost being raced on this ride, and the saved route the ride is
    /// on — a ghost loaded for another route is not taken.
    ghost: RefCell<Option<Ghost>>,
    ghost_route: Cell<Option<i64>>,
    /// Whether the ghost is raced — shown and timed against — or only kept
    /// to tell whether this ride beats it.
    racing: Cell<bool>,
    /// What the last finished ride did to the route's ghost.
    new_best: Cell<Option<NewBest>>,
    gradient_label: gtk::Label,
    speed_label: gtk::Label,
    elapsed_label: gtk::Label,
    dist_remaining_label: gtk::Label,
    progress_bar: gtk::ProgressBar,
    /// Effort ribbon across Z1–Z7, as on the workout screen.
    zone_meter: ZoneMeter,
    /// Slippy map following the rider along the route.
    route_map: RouteMap,
    /// The road from the saddle, in 3D — shown in the map's place on request.
    course_view: CourseView,
    /// Holds the map and the 3D view in one slot, one visible at a time. Sizes
    /// are set on this rather than on either view, so both get the same room.
    map_stack: gtk::Stack,
    /// The next two kilometres of road, drawn large.
    lookahead_chart: gtk::DrawingArea,
    /// ── Course cues ─────────────────────────────────────────────────────────
    /// What the road ahead does, in words. Derived from the route file each
    /// tick, so it costs nothing per ride and needs no API key.
    cue_box: gtk::Box,
    cue_headline: gtk::Label,
    cue_detail: gtk::Label,
    /// What is currently rendered — the stretch's start and whether it had been
    /// reached — so the labels and CSS classes are only touched when the cue
    /// actually changes rather than every second.
    cue_rendered: Cell<Option<(i32, bool)>>,
    /// The windowed, fullscreen and fullscreen-on-the-road layouts.
    immersion: Rc<Immersion>,
    /// The on-page fullscreen button, which turns into the way back out.
    fullscreen_btn: gtk::Button,
    pause_btn: gtk::Button,
    end_btn: gtk::Button,
    /// The intensity dial for this ride, in percent of the road as it is.
    ///
    /// Per-ride and deliberately not written back to Preferences: the Trainer
    /// Difficulty setting stays the baseline this multiplies, so dialling a climb
    /// down mid-ride cannot silently follow the rider into every later ride.
    /// Read live by the ride loop, so it applies from the next tick.
    intensity_pct: Rc<Cell<u32>>,
    /// Reads the dial's position, e.g. "90%".
    intensity_label: gtk::Label,
    /// The virtual gears. Per ride: every ride starts in the reference gear.
    gearing: Rc<RefCell<Gearing>>,
    /// The drivetrain the next ride is geared with, set from Preferences. A ride keeps the
    /// one it started with.
    drivetrain: Cell<Drivetrain>,
    /// Reads the gear in use, e.g. "7/12", in the readings row.
    gear_label: gtk::Label,
    /// Sends the road again at once after a shift, rather than at the next tick;
    /// installed by `start_timer`, which owns what the road is made from.
    shift_cb: ButtonCb,
    pub last_readings: Rc<RefCell<ReadingsTracker>>,
    end_cb: ButtonCb,
    /// Ends the ride as the End button does, once that has been confirmed.
    finish_cb: ButtonCb,
    pause_cb: ButtonCb,
    /// Current distance_m for the playhead marker on the chart.
    playhead_dist: Rc<Cell<f32>>,
    /// Profile samples as (distance km, elevation m, gradient %) — rebuilt by
    /// reset_route() for each new ride. The gradient colours the trace.
    ele_pts: ProfileSamples,
    /// The ride currently being recorded, published so the checkpoint timer in
    /// `window.rs` can persist it. `None` outside a route ride.
    live_session: RefCell<Option<Rc<RefCell<Session>>>>,
    /// The compact window, while it is open. Fed from this page's tick.
    overlay: Rc<RefCell<Option<RideOverlay>>>,
    /// Whose turn the one-second timer is.
    turn: crate::ui::RideTurn,
    /// Builds and opens the overlay; installed by [`attach_overlay`], which is
    /// the only place that knows the application and the database.
    overlay_cb: ButtonCb,
}

impl RoutePlayerPage {
    pub fn new(route: &Route, ftp_watts: u32) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();

        // ── Countdown banner (pre-start) ─────────────────────────────────────
        // Same gate as the workout player: the ride waits for the rider to be
        // pedalling before the clock and the route start moving.
        let countdown_banner = adw::Banner::builder()
            .title("Connect a power meter or trainer to begin")
            .button_label("Start Now")
            .revealed(true)
            .build();

        let start_now_cb: ButtonCb = Rc::new(RefCell::new(None));
        {
            let cb = Rc::clone(&start_now_cb);
            countdown_banner.connect_button_clicked(move |_| {
                crate::ui::call_reload(&cb);
            });
        }
        root.append(&countdown_banner);

        let dropout_banner = adw::Banner::builder().revealed(false).build();
        root.append(&dropout_banner);

        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();

        let clamp = adw::Clamp::builder()
            .maximum_size(WINDOWED_CLAMP)
            .vexpand(true)
            .margin_top(20)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();

        let inner = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .build();
        // The cockpit above the map slot and below it, each one box, so
        // fullscreen on the 3D road can put both away whole.
        let above = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .build();
        let below = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .build();

        // ── Route name + ride mode ───────────────────────────────────────────
        let name_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();
        let route_name_label = gtk::Label::builder()
            .label(&route.name)
            .halign(gtk::Align::Start)
            .css_classes(["title-3"])
            .build();
        // Which mode drives the trainer: SIM (resistance follows the road) or
        // ERG fallback (fixed-speed power targets). Set by the ride loop.
        let mode_label = gtk::Label::builder()
            .css_classes(["caption", "dim-label"])
            .halign(gtk::Align::End)
            .hexpand(true)
            .build();
        name_row.append(&route_name_label);
        name_row.append(&mode_label);
        above.append(&name_row);

        // ── Connected devices ────────────────────────────────────────────────
        // Same chip strip as the workout player, so the rider can see at a glance
        // which sensors are feeding the ride.
        let devices_section = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .visible(false)
            .halign(gtk::Align::Start)
            .build();
        devices_section.append(
            &gtk::Label::builder()
                .label("Connected:")
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        let devices_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .build();
        devices_section.append(&devices_flow);
        above.append(&devices_section);

        // ── Gradient profile ──────────────────────────────────────────────────
        let ele_pts_rc: ProfileSamples = Rc::new(RefCell::new(profile_samples(route)));
        let playhead_dist = Rc::new(Cell::new(0.0f32));
        let total_dist_km = route.total_distance_m / 1000.0;

        let lookahead_chart = Self::build_lookahead_chart(&ele_pts_rc, &playhead_dist);

        // ── Overall progress bar ──────────────────────────────────────────────
        let progress_bar = gtk::ProgressBar::builder()
            .fraction(0.0)
            .show_text(false)
            .build();
        progress_bar.add_css_class("accent");

        let time_dist_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .build();
        let elapsed_label = gtk::Label::builder()
            .label("0:00")
            .css_classes(["dim-label", "caption", "numeric"])
            .build();
        let dist_remaining_label = gtk::Label::builder()
            .label(format!("{:.1} km remaining", total_dist_km))
            .css_classes(["dim-label", "caption", "numeric"])
            .halign(gtk::Align::End)
            .hexpand(true)
            .build();
        time_dist_row.append(&elapsed_label);
        time_dist_row.append(&dist_remaining_label);

        // ── Hero row: gradient | live power | speed ──────────────────────────
        // Mirrors the workout screen: power is the page's reason to exist and
        // takes the centre with the `display` class (CLAUDE.md §1.5), flanked by
        // what the road is doing and what it is producing.
        let hero_grid = gtk::Grid::builder()
            .column_spacing(12)
            .column_homogeneous(true)
            .build();
        let (gradient_box, gradient_label) = metric_column(
            "Gradient",
            Some("%"),
            "—",
            &["title-1", "numeric"],
            GRADIENT_DIGITS,
        );
        let (power_box, power_label) = metric_column(
            "Power",
            Some("W"),
            "—",
            &["display", "numeric"],
            POWER_DIGITS,
        );
        let (speed_box, speed_label) = metric_column(
            "Speed",
            Some("km/h"),
            "—",
            &["title-1", "numeric"],
            SPEED_DIGITS,
        );
        hero_grid.attach(&gradient_box, 0, 0, 1, 1);
        hero_grid.attach(&power_box, 1, 0, 1, 1);
        hero_grid.attach(&speed_box, 2, 0, 1, 1);
        above.append(&hero_grid);

        // ── Zone ribbon ──────────────────────────────────────────────────────
        let zone_meter = ZoneMeter::new(ftp_watts);
        above.append(zone_meter.widget());

        // ── Course cue ───────────────────────────────────────────────────────
        // What the road is about to do, in words, in the same slot and the same
        // voice the workout player gives its interval cues. The gradient number
        // in the hero row says what is under the wheels; this says what is
        // coming, which is the thing a rider changes gear for.
        let cue_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .halign(gtk::Align::Center)
            .visible(false)
            .build();
        let cue_headline = gtk::Label::builder()
            .css_classes(["cockpit-cue"])
            .justify(gtk::Justification::Center)
            .wrap(true)
            .build();
        let cue_detail = gtk::Label::builder()
            .css_classes(["cockpit-cue-detail", "dim-label"])
            .justify(gtk::Justification::Center)
            .wrap(true)
            .build();
        cue_box.append(&cue_headline);
        cue_box.append(&cue_detail);
        above.append(&cue_box);

        // ── Secondary metrics: HR · cadence · elapsed · remaining ────────────
        let secondary_grid = gtk::Grid::builder()
            .column_spacing(12)
            .column_homogeneous(true)
            .build();
        let (hr_box, hr_label) = metric_column(
            "Heart Rate",
            Some("bpm"),
            "—",
            &["title-2", "numeric"],
            RATE_DIGITS,
        );
        let (cadence_box, cadence_label) = metric_column(
            "Cadence",
            Some("rpm"),
            "—",
            &["title-2", "numeric"],
            RATE_DIGITS,
        );
        let (elapsed_box, elapsed_label) = metric_column(
            "Elapsed",
            None,
            "0:00",
            &["title-2", "numeric"],
            CLOCK_DIGITS,
        );
        let (climb_box, climb_label) = metric_column(
            "Climbed",
            Some("m"),
            "—",
            &["title-2", "numeric"],
            CLIMB_DIGITS,
        );
        // The virtual gear, beside cadence: the two a rider reads together. The hood
        // buttons and the [ and ] keys shift it.
        let (gear_box, gear_label) =
            metric_column("Gear", None, "—", &["title-2", "numeric"], GEAR_DIGITS);
        gear_box.set_tooltip_text(Some(
            "Virtual gear, 1 is the easiest — shift with the hood buttons, [ and ], or a clicker",
        ));
        secondary_grid.attach(&hr_box, 0, 0, 1, 1);
        secondary_grid.attach(&cadence_box, 1, 0, 1, 1);
        secondary_grid.attach(&gear_box, 2, 0, 1, 1);
        secondary_grid.attach(&elapsed_box, 3, 0, 1, 1);
        secondary_grid.attach(&climb_box, 4, 0, 1, 1);
        let (ghost_box, ghost_label) =
            metric_column("Ghost", None, "0:00", &["title-2", "numeric"], GAP_DIGITS);
        ghost_box.set_visible(false);
        ghost_box.set_tooltip_text(Some(
            "How far behind your best ride of this route you are (+) or ahead of it (−)",
        ));
        secondary_grid.attach(&ghost_box, 5, 0, 1, 1);
        above.append(&secondary_grid);

        // ── Map and profiles — the slot the workout screen gives its graph ───
        // All three span the full width and stack in the order the rider reads
        // them: where am I (map), what is coming (look-ahead), how much is left
        // (whole-route strip). Full-width rows stay legible at any window size,
        // so this needs no breakpoint.
        let route_map = RouteMap::new();
        route_map.widget().set_vexpand(true);
        route_map.widget().set_tooltip_text(Some(
            "Route map — drag to look around; following resumes automatically",
        ));
        let course_view = CourseView::new();
        let map_stack = gtk::Stack::builder()
            .vexpand(true)
            .height_request(MAP_MIN_HEIGHT)
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        map_stack.add_named(route_map.widget(), Some("map"));
        map_stack.add_named(course_view.widget(), Some("3d"));

        let graph_column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .vexpand(true)
            .build();
        graph_column.append(&map_stack);
        graph_column.append(&lookahead_chart);
        inner.append(&above);
        inner.append(&graph_column);

        below.append(&progress_bar);
        below.append(&time_dist_row);
        inner.append(&below);

        // ── Controls ─────────────────────────────────────────────────────────
        let controls = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .hexpand(true)
            .build();

        let pause_btn = gtk::Button::builder()
            .icon_name("media-playback-pause-symbolic")
            .tooltip_text("Pause ride")
            .css_classes(["circular", "flat"])
            .build();
        let end_btn = gtk::Button::builder()
            .label("End Ride")
            .css_classes(["destructive-action", "pill"])
            .tooltip_text("End the route ride and save the session")
            .build();

        // ── Intensity dial ───────────────────────────────────────────────────
        // The same control as the workout page, applied to whatever the trainer
        // is being asked for: the climb in SIM, the power target in ERG
        // emulation. It multiplies the Trainer Difficulty baseline from
        // Preferences rather than replacing it.
        let intensity_pct = Rc::new(Cell::new(100u32));
        let intensity_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .valign(gtk::Align::Center)
            .tooltip_text("Ride intensity — scales how hard the trainer makes the road")
            .build();
        let intensity_down_btn = gtk::Button::builder()
            .icon_name("list-remove-symbolic")
            .tooltip_text("Lower ride intensity")
            .css_classes(["circular", "flat"])
            .build();
        let intensity_label = gtk::Label::builder()
            .label("100%")
            .width_chars(4)
            .css_classes(["caption", "numeric"])
            .build();
        let intensity_up_btn = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Raise ride intensity")
            .css_classes(["circular", "flat"])
            .build();
        intensity_box.update_property(&[gtk::accessible::Property::Label(
            "Ride intensity, percent of the road as it is",
        )]);
        intensity_box.append(&intensity_down_btn);
        intensity_box.append(&intensity_label);
        intensity_box.append(&intensity_up_btn);

        // Fullscreen from the page itself — a rider clipped into the pedals is
        // not in a position to go looking for F11.
        let fullscreen_btn = gtk::Button::builder()
            .icon_name("view-fullscreen-symbolic")
            .tooltip_text("Fullscreen")
            .css_classes(["circular", "flat"])
            .action_name("win.toggle-fullscreen")
            .build();

        // The same compact window as a workout's, saying what a course needs.
        // Through the window action, so F10 and this button are one thing.
        let overlay_btn = gtk::Button::builder()
            .icon_name("picture-in-picture-symbolic")
            .tooltip_text("Open the compact overlay window")
            .css_classes(["circular", "flat"])
            .action_name("win.toggle-overlay")
            .build();

        // Map or road: the same slot, either way round.
        let view_3d_btn = gtk::ToggleButton::builder()
            .label("3D")
            .tooltip_text("Show the road from the saddle instead of the map")
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        {
            let map_stack = map_stack.clone();
            view_3d_btn.connect_toggled(move |btn| {
                map_stack.set_visible_child_name(if btn.is_active() { "3d" } else { "map" });
            });
        }

        controls.append(&pause_btn);
        controls.append(&intensity_box);
        controls.append(&gtk::Box::builder().hexpand(true).build());
        controls.append(&view_3d_btn);
        controls.append(&overlay_btn);
        controls.append(&fullscreen_btn);
        controls.append(&end_btn);
        inner.append(&controls);

        let immersion = Immersion::new(Parts {
            clamp: clamp.clone(),
            inner: inner.clone(),
            windowed_top: 20,
            around: vec![
                above.upcast(),
                below.upcast(),
                lookahead_chart.clone().upcast(),
            ],
            controls: controls.clone(),
            course_view: course_view.clone(),
        });
        view_3d_btn.connect_toggled(Immersion::road_toggle(&immersion));

        clamp.set_child(Some(&inner));
        scroll.set_child(Some(&clamp));
        root.append(&scroll);

        // Wire buttons through replaceable callbacks
        let end_cb: ButtonCb = Rc::new(RefCell::new(None));
        let pause_cb: ButtonCb = Rc::new(RefCell::new(None));

        {
            let cb = Rc::clone(&end_cb);
            end_btn.connect_clicked(move |_| {
                crate::ui::call_reload(&cb);
            });
        }
        {
            let cb = Rc::clone(&pause_cb);
            pause_btn.connect_clicked(move |_| {
                crate::ui::call_reload(&cb);
            });
        }

        // The dial's state lives on the page rather than in a per-ride engine, so
        // these wire straight through instead of via the replaceable callbacks
        // that pause and end need.
        let dial = {
            let intensity_pct = Rc::clone(&intensity_pct);
            let intensity_label = intensity_label.clone();
            move |delta: i32| {
                let next = (intensity_pct.get() as i32 + delta)
                    .clamp(MIN_INTENSITY_PCT as i32, MAX_INTENSITY_PCT as i32)
                    as u32;
                intensity_pct.set(next);
                intensity_label.set_label(&format!("{next}%"));
            }
        };
        {
            let dial = dial.clone();
            intensity_down_btn.connect_clicked(move |_| dial(-INTENSITY_STEP_PCT));
        }
        {
            let dial = dial.clone();
            intensity_up_btn.connect_clicked(move |_| dial(INTENSITY_STEP_PCT));
        }
        Self::add_intensity_shortcuts(&root, dial);

        let gearing = Rc::new(RefCell::new(Gearing::default()));
        show_gear(&gear_label, &gearing.borrow());
        let shift_cb: ButtonCb = Rc::new(RefCell::new(None));
        let shift = {
            let gearing = Rc::clone(&gearing);
            let gear_label = gear_label.clone();
            let shift_cb = Rc::clone(&shift_cb);
            move |shift: Shift| apply_shift(&gearing, &gear_label, &shift_cb, shift)
        };
        Self::add_gear_shortcuts(&root, shift);

        Self {
            root,
            countdown_banner,
            dropout_banner,
            power_countdown: Rc::new(Cell::new(0)),
            start_now_cb,
            route_name_label,
            mode_label,
            devices_section,
            devices_flow,
            power_label,
            hr_label,
            cadence_label,
            climb_label,
            ghost_box,
            ghost_label,
            ghost: RefCell::new(None),
            ghost_route: Cell::new(None),
            racing: Cell::new(false),
            new_best: Cell::new(None),
            gradient_label,
            speed_label,
            elapsed_label,
            dist_remaining_label,
            progress_bar,
            zone_meter,
            route_map,
            course_view,
            map_stack,
            lookahead_chart,
            cue_box,
            cue_headline,
            cue_detail,
            cue_rendered: Cell::new(None),
            immersion,
            fullscreen_btn,
            pause_btn,
            end_btn,
            intensity_pct,
            intensity_label,
            gearing,
            drivetrain: Cell::new(Drivetrain::default()),
            gear_label,
            shift_cb,
            last_readings: Rc::new(RefCell::new(ReadingsTracker::default())),
            end_cb,
            finish_cb: Rc::new(RefCell::new(None)),
            pause_cb,
            playhead_dist,
            ele_pts: ele_pts_rc,
            live_session: RefCell::new(None),
            overlay: Rc::new(RefCell::new(None)),
            turn: crate::ui::RideTurn::default(),
            overlay_cb: Rc::new(RefCell::new(None)),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// A look-ahead chart over this page's own route and position, for the
    /// offscreen screenshots. The overlay builds its own through
    /// [`attach_overlay`], which holds the same cells without the page.
    #[cfg(test)]
    pub(crate) fn overlay_chart(&self) -> gtk::DrawingArea {
        Self::build_lookahead_chart(&self.ele_pts, &self.playhead_dist)
    }

    /// A breakpoint for the window this page lives in, shrinking the chart and
    /// the map floor on a short window so the controls stay on screen.
    ///
    /// A breakpoint rather than smaller sizes outright: on a tall window the
    /// layout is the rider's, unchanged; only a window that cannot fit it
    /// gives anything up.
    pub fn compact_breakpoint(&self) -> adw::Breakpoint {
        let condition = adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxHeight,
            COMPACT_MAX_WINDOW_HEIGHT_PX as f64,
            adw::LengthUnit::Px,
        );
        let breakpoint = adw::Breakpoint::new(condition);
        breakpoint.add_setter(
            &self.lookahead_chart,
            "content-height",
            Some(&LOOKAHEAD_COMPACT_HEIGHT.to_value()),
        );
        breakpoint.add_setter(
            &self.map_stack,
            "height-request",
            Some(&MAP_COMPACT_MIN_HEIGHT.to_value()),
        );
        breakpoint
    }

    /// Open the compact overlay, or close it if it is already open.
    pub fn toggle_overlay(&self) {
        if self.overlay_is_open() {
            self.close_overlay();
            return;
        }
        crate::ui::call_reload(&self.overlay_cb);
    }

    /// Whether the compact overlay window is open.
    pub fn overlay_is_open(&self) -> bool {
        self.overlay.borrow().is_some()
    }

    /// End the ride under way without asking: saved, with its summary shown.
    pub fn end_ride(&self) {
        crate::ui::call_reload(&self.finish_cb);
    }

    /// Close the overlay if it is open, and forget it.
    ///
    /// Taken out of its cell *before* the window is closed: closing fires the
    /// close handler, which clears the same cell, and holding the borrow across
    /// that would panic (CLAUDE.md §2.4).
    pub fn close_overlay(&self) {
        let overlay = self.overlay.borrow_mut().take();
        if let Some(overlay) = overlay {
            overlay.close();
        }
    }

    /// Gear the next ride with `drivetrain`. A ride already under way keeps its own gears.
    pub fn set_drivetrain(&self, drivetrain: Drivetrain) {
        self.drivetrain.set(drivetrain);
    }

    /// Lay the cockpit out for the room fullscreen gives it.
    ///
    /// Windowed, the map and the charts are rationed against everything else on
    /// the page. Fullscreen there is no sidebar and no header bar, and that room
    /// goes where it does the most good: the map roughly doubles and the
    /// look-ahead profile grows with it.
    pub fn set_fullscreen(&self, fullscreen: bool) {
        crate::ui::dress_fullscreen_button(&self.fullscreen_btn, fullscreen);
        // Wider and tighter on the map; the whole screen on the 3D road. The
        // map itself needs no resizing: it carries `vexpand`, so whatever
        // height fullscreen frees reaches it on its own.
        Immersion::set_fullscreen(&self.immersion, fullscreen);
    }

    /// Show what the road ahead does, re-rendering only when it changes.
    ///
    /// Rewriting two labels every second would make the cue flicker and would
    /// churn CSS classes for no reason, so a cue is identified by where its
    /// stretch starts and whether the rider has reached it — the two things that
    /// change the words.
    fn update_cue(&self, cue: Option<&CourseCue>, distance_m: f32) {
        let Some(cue) = cue else {
            self.cue_box.set_visible(false);
            self.cue_rendered.set(None);
            return;
        };

        let under_way = cue.is_under_way(distance_m);
        let identity = (cue.starts_at_m as i32, under_way);
        if self.cue_rendered.get() == Some(identity) {
            // The detail line counts down, so it still needs refreshing even
            // when the stretch itself has not changed.
            self.cue_detail.set_label(&cue.detail);
            return;
        }
        self.cue_rendered.set(Some(identity));

        self.cue_headline.set_label(&cue.headline);
        self.cue_detail.set_label(&cue.detail);
        // A climb underway is the one thing here worth colouring, the same way
        // the workout player accents a work interval.
        let classes: &[&str] = if cue.terrain.is_effort() && under_way {
            &["cockpit-cue", "accent"]
        } else {
            &["cockpit-cue"]
        };
        self.cue_headline.set_css_classes(classes);
        self.cue_box.set_visible(true);
    }

    /// Shift the virtual gears: from the Di2 hood buttons, through the device events.
    pub fn shift(&self, shift: Shift) {
        apply_shift(&self.gearing, &self.gear_label, &self.shift_cb, shift);
    }

    /// Bind `]` and Page Down to a harder gear, `[` and Page Up to an easier one — for a
    /// ride without the Di2, or with its battery flat. A presentation clicker sends Page
    /// Up and Page Down, its "next" button the harder gear, as right is on the hoods.
    /// Global and mapped-checked, like the intensity keys.
    fn add_gear_shortcuts(root: &gtk::Box, shift: impl Fn(Shift) + Clone + 'static) {
        let controller = gtk::ShortcutController::new();
        controller.set_scope(gtk::ShortcutScope::Global);
        for (keys, direction) in [
            ("bracketleft|Page_Up", Shift::Easier),
            ("bracketright|Page_Down", Shift::Harder),
        ] {
            let Some(trigger) = gtk::ShortcutTrigger::parse_string(keys) else {
                tracing::warn!("Could not parse gear shortcut '{keys}'");
                continue;
            };
            let shift = shift.clone();
            let action = gtk::CallbackAction::new(move |widget, _| {
                if !widget.is_mapped() {
                    return glib::Propagation::Proceed;
                }
                shift(direction);
                glib::Propagation::Stop
            });
            controller.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(action)));
        }
        root.add_controller(controller);
    }

    /// Bind `+` and `−` (and their keypad twins) to the intensity dial.
    ///
    /// Global scope with a mapped check, as on the workout page: the rider
    /// reaches this page by starting a ride, so focus is not on it and a
    /// page-local shortcut would never fire.
    fn add_intensity_shortcuts(root: &gtk::Box, dial: impl Fn(i32) + Clone + 'static) {
        let controller = gtk::ShortcutController::new();
        controller.set_scope(gtk::ShortcutScope::Global);

        for (keys, delta) in [
            ("minus|KP_Subtract", -INTENSITY_STEP_PCT),
            ("plus|equal|KP_Add", INTENSITY_STEP_PCT),
        ] {
            let Some(trigger) = gtk::ShortcutTrigger::parse_string(keys) else {
                tracing::warn!("Could not parse intensity shortcut '{keys}'");
                continue;
            };
            let dial = dial.clone();
            let action = gtk::CallbackAction::new(move |widget, _| {
                if !widget.is_mapped() {
                    return glib::Propagation::Proceed;
                }
                dial(delta);
                glib::Propagation::Stop
            });
            controller.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(action)));
        }

        root.add_controller(controller);
    }

    /// Whether the last ride started here has recorded anything. Says nothing about whether
    /// it is still going.
    pub fn has_recorded(&self) -> bool {
        self.live_session
            .borrow()
            .as_ref()
            .is_some_and(|s| !s.borrow().data_points.is_empty())
    }

    /// A snapshot of the ride in progress, or `None` when no route ride is
    /// running. Used by the checkpoint timer; cloned rather than lent out so no
    /// borrow is held across the database write.
    pub fn live_session_snapshot(&self) -> Option<Session> {
        self.live_session
            .borrow()
            .as_ref()
            .map(|s| s.borrow().clone())
    }

    /// Take power and cadence from where the rider wants them, a ride under way included.
    pub fn set_sensor_choice(&self, choice: SensorChoice) {
        self.last_readings.borrow_mut().set_choice(choice);
    }

    pub fn set_readings(&self, readings: LiveReadings) {
        self.last_readings
            .borrow_mut()
            .merge(readings, std::time::Instant::now());
    }

    /// Show a chip for a newly connected device. Repeat calls for the same
    /// `address` are ignored, so reconnections do not stack up chips.
    pub fn add_connected_device(&self, address: &str, display_name: &str) {
        let mut child = self.devices_flow.first_child();
        while let Some(c) = child {
            if c.widget_name() == address {
                return;
            }
            child = c.next_sibling();
        }

        let chip = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(8)
            .margin_end(8)
            .build();
        chip.add_css_class("card");
        chip.set_widget_name(address);
        chip.append(
            &gtk::Image::builder()
                .icon_name("bluetooth-symbolic")
                .css_classes(["dim-label"])
                .build(),
        );
        chip.append(
            &gtk::Label::builder()
                .label(display_name)
                .css_classes(["caption"])
                .build(),
        );
        chip.update_property(&[gtk::accessible::Property::Label(&format!(
            "{display_name} connected"
        ))]);

        self.devices_flow.append(&chip);
        self.devices_section.set_visible(true);
    }

    /// Remove a connected-device chip by address.
    pub fn remove_connected_device(&self, address: &str) {
        let mut child = self.devices_flow.first_child();
        while let Some(c) = child {
            let next = c.next_sibling();
            if c.widget_name() == address {
                self.devices_flow.remove(&c);
            }
            child = next;
        }
        if self.devices_flow.first_child().is_none() {
            self.devices_section.set_visible(false);
        }
    }

    /// Raise or clear the dropout banner for the sensors that have gone quiet.
    ///
    /// Driven by sensor staleness rather than by BLE connection events, so it
    /// also catches a device that is still nominally connected but has stopped
    /// sending — which looks identical to the rider.
    pub fn set_stale_sensors(&self, stale: &[&'static str]) {
        match crate::ui::dropout_banner_text(stale) {
            Some(title) => {
                self.dropout_banner.set_title(&title);
                self.dropout_banner.set_revealed(true);
            }
            None => self.dropout_banner.set_revealed(false),
        }
    }

    /// Reset the page for a new route, its 3D world looking as `look`.
    pub fn reset_route(&self, route: &Route, look: WorldLook) {
        self.route_name_label.set_label(&route.name);
        self.mode_label.set_label("");
        self.countdown_banner
            .set_title("Connect a power meter or trainer to begin");
        self.countdown_banner.set_revealed(true);
        // A ride that ended while auto-paused leaves the banner saying
        // "Resume Now"; the next one has nothing to resume.
        self.countdown_banner.set_button_label(Some("Start Now"));
        self.dropout_banner.set_revealed(false);
        self.power_countdown.set(0);
        let total_dist_km = route.total_distance_m / 1000.0;
        self.dist_remaining_label
            .set_label(&format!("{total_dist_km:.1} km remaining"));
        self.progress_bar.set_fraction(0.0);
        self.elapsed_label.set_label("0:00");
        self.power_label.set_label("—");
        self.hr_label.set_label("—");
        self.cadence_label.set_label("—");
        self.climb_label.set_label("—");
        self.gradient_label.set_label("—");
        self.speed_label.set_label("—");
        self.playhead_dist.set(0.0);
        self.pause_btn
            .set_icon_name("media-playback-pause-symbolic");
        self.pause_btn.set_tooltip_text(Some("Pause ride"));
        self.pause_btn.set_sensitive(true);
        self.end_btn.set_sensitive(true);
        *self.ghost.borrow_mut() = None;
        self.ghost_route.set(None);
        self.racing.set(false);
        self.new_best.set(None);
        self.ghost_box.set_visible(false);
        self.route_map.set_ghost_position(None);
        self.immersion.set_finished(false);
        // The dial is a judgement about today's legs, so each ride starts from
        // the Preferences baseline rather than inheriting the last ride's.
        self.intensity_pct.set(100);
        self.intensity_label.set_label("100%");

        // Clear the previous ride's course cue rather than leaving its last
        // climb on screen until the new ride's first tick replaces it.
        self.cue_box.set_visible(false);
        self.cue_rendered.set(None);

        // Rebuild the profiles and hand the map the new route line. The
        // look-ahead highlight is cleared with it: it belongs to the old route
        // and would otherwise sit on the map until the ride starts moving.
        *self.ele_pts.borrow_mut() = profile_samples(route);
        self.lookahead_chart.queue_draw();
        self.zone_meter.set_power(None);
        let line: Vec<(f64, f64)> = route.points.iter().map(|p| (p.lat, p.lng)).collect();
        self.route_map.set_route(&line);
        self.route_map.set_lookahead(&[]);
        self.course_view.set_route(route, look);
    }

    /// The ride is over and the rider has gone to another page: save it if the
    /// finished card was never answered, and let go of its 3D world. Shows the
    /// summary when it saves, so not to be called while the page is changing.
    pub fn leave_ride(&self) {
        self.course_view.leave();
    }

    /// The ghost of the saved route `route_id`, if that is the ride under
    /// way — a ghost that took a while to load for a ride since replaced is
    /// dropped. Raced when `race`; kept either way, to tell whether this
    /// ride beats it.
    pub fn set_ghost(&self, route_id: i64, ghost: Option<Ghost>, race: bool) {
        if self.ghost_route.get() != Some(route_id) {
            return;
        }
        let shown = race && ghost.is_some();
        self.racing.set(shown);
        self.ghost_box.set_visible(shown);
        self.course_view.set_ghost(ghost.clone().filter(|_| shown));
        *self.ghost.borrow_mut() = ghost;
    }

    /// What the ride that just finished did to the route's ghost, once.
    pub fn take_new_best(&self) -> Option<NewBest> {
        self.new_best.take()
    }

    /// Start the 1 Hz ride loop. Calls `on_complete` with the session when the route
    /// is finished or the user ends the ride.
    ///
    /// The ride does not begin until 10 consecutive seconds of power data arrive
    /// (or the rider presses "Start Now" on the countdown banner).
    ///
    /// `sim_difficulty` (0.0–1.0) scales the road gradient before it reaches the
    /// trainer and `sim_max_grade` (percent) caps it; both are read live each tick
    /// so a change in Preferences applies mid-ride.
    #[allow(clippy::too_many_arguments)]
    pub fn start_timer(
        page: Rc<Self>,
        route: Route,
        route_id: Option<i64>,
        athlete: &AthleteProfile,
        cmd_tx: async_channel::Sender<DeviceCommand>,
        sim_capable: Rc<Cell<bool>>,
        sim_difficulty: Rc<Cell<f32>>,
        sim_max_grade: Rc<Cell<f32>>,
        auto_pause_on: Rc<Cell<bool>>,
        on_complete: impl Fn(Session) + 'static,
        timer_alive: Rc<Cell<bool>>,
    ) {
        // A ride this one replaces has its timer stopped, and its overlay closed here: that
        // timer must not touch the page again.
        page.close_overlay();
        let my_turn = page.turn.take();
        timer_alive.set(true);
        let on_complete: Rc<dyn Fn(Session)> = Rc::new(on_complete);
        let completed = Rc::new(Cell::new(false));
        // False until the pre-start countdown completes — the clock, the route
        // position and the trainer commands all wait for it.
        let started = Rc::new(Cell::new(false));

        // Read once at ride start rather than at page construction, so a profile
        // edit made between launching the app and starting the ride applies.
        let mass_kg = athlete.weight_kg;
        page.zone_meter.set_ftp(athlete.ftp_watts);

        // The route names the activity, so it appears in the calendar and history
        // as the ride it was rather than as an unstructured session.
        let mut new_session = Session::new(None);
        new_session.title = Some(route.name.clone());
        // Stamp the executing FTP exactly as WorkoutEngine::new does. Without it a
        // route ride scores against whatever the profile says later, and there is
        // no way to tell an unstamped route ride from a pre-phase-1 one.
        new_session.ftp_watts = Some(athlete.ftp_watts);
        // Filed under the saved route from the start, so a ride recovered after
        // a crash still knows which route it was. Rider-driven until a tick
        // says otherwise.
        new_session.route_id = route_id;
        new_session.rider_driven = true;
        page.ghost_route.set(route_id);
        let engine = Rc::new(RefCell::new(RouteEngine::new(route, 6.944, mass_kg)));
        #[cfg(debug_assertions)]
        if fake_rider_watts(std::env::var(FAKE_RIDER_ENV).ok().as_deref()).is_some() {
            if let Some(to_go) = std::env::var(FAKE_TO_GO_ENV)
                .ok()
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|m| m.is_finite() && *m >= 0.0)
            {
                let mut e = engine.borrow_mut();
                e.distance_m = (e.route.total_distance_m - to_go).max(0.0);
            }
        }
        let session = Rc::new(RefCell::new(new_session));
        // Publish it so the checkpoint timer can reach this ride. Gated on
        // route_timer_alive there, so a finished ride is never re-written.
        *page.live_session.borrow_mut() = Some(Rc::clone(&session));
        let paused = Rc::new(Cell::new(false));
        // Wall-clock time spent paused, taken off `ended_at` so a paused
        // minute is not saved as a ridden one — see `PausedTime`.
        let paused_time = Rc::new(RefCell::new(PausedTime::default()));
        let elapsed_secs = Rc::new(Cell::new(0u32));
        // The road last sent to the trainer — SIM commands go out only on a real
        // change (or as a periodic keepalive), not every tick.
        let last_sent_sim: Rc<Cell<Option<SimParameters>>> = Rc::new(Cell::new(None));
        // Every ride starts in the reference gear of the rider's drivetrain, whatever the last
        // one ended in. Preferences only stores drivetrains the trainer can be told about.
        *page.gearing.borrow_mut() = page.drivetrain.get().gearing().unwrap_or_else(|e| {
            tracing::error!("The stored drivetrain was refused: {e}");
            Gearing::default()
        });
        show_gear(&page.gear_label, &page.gearing.borrow());

        // ── "Start Now" — skip the pre-start wait ────────────────────────────
        // The same banner says "Resume Now" while auto-paused. Stamping the
        // start again then would misdate the ride, so a started ride goes
        // through the pause button's own path instead.
        {
            let started_btn = Rc::clone(&started);
            let banner = page.countdown_banner.clone();
            let countdown = Rc::clone(&page.power_countdown);
            let session_btn = Rc::clone(&session);
            let paused_btn = Rc::clone(&paused);
            let paused_time_btn = Rc::clone(&paused_time);
            let pause_cb_btn = Rc::clone(&page.pause_cb);
            *page.start_now_cb.borrow_mut() = Some(Rc::new(move || {
                if started_btn.get() {
                    if paused_btn.get() {
                        crate::ui::call_reload(&pause_cb_btn);
                    }
                    banner.set_revealed(false);
                    return;
                }
                started_btn.set(true);
                countdown.set(0);
                banner.set_revealed(false);
                stamp_start(&session_btn, &paused_time_btn, paused_btn.get());
            }));
        }

        // ── Pause / resume ───────────────────────────────────────────────────
        {
            let pause_btn = page.pause_btn.clone();
            let paused_c = Rc::clone(&paused);
            let paused_time_c = Rc::clone(&paused_time);
            let cmd_tx_c = cmd_tx.clone();
            let sim_capable_c = Rc::clone(&sim_capable);
            let last_sent_sim_c = Rc::clone(&last_sent_sim);
            *page.pause_cb.borrow_mut() = Some(Rc::new(move || {
                let is_paused = !paused_c.get();
                paused_c.set(is_paused);
                let now = chrono::Utc::now();
                if is_paused {
                    paused_time_c.borrow_mut().pause(now);
                    // Let the trainer go while the rider is off it; a paused
                    // tick sends nothing, so this holds until they resume.
                    let _ = cmd_tx_c.try_send(route_engine::release_command(sim_capable_c.get()));
                    // And send the road again on the first tick back rather
                    // than waiting for the keepalive.
                    last_sent_sim_c.set(None);
                    pause_btn.set_icon_name("media-playback-start-symbolic");
                    pause_btn.set_tooltip_text(Some("Resume ride"));
                } else {
                    paused_time_c.borrow_mut().resume(now);
                    pause_btn.set_icon_name("media-playback-pause-symbolic");
                    pause_btn.set_tooltip_text(Some("Pause ride"));
                }
            }));
        }

        // ── A shift: send the new road now ───────────────────────────────────
        // A tick is a second away, and a shift that waits that long feels broken. This
        // sends the road the next tick would, in the new gear. Nothing here holds the
        // page: the page holds this.
        {
            let engine = Rc::clone(&engine);
            let gearing = Rc::clone(&page.gearing);
            let intensity_pct = Rc::clone(&page.intensity_pct);
            let (sim_difficulty, sim_max_grade) =
                (Rc::clone(&sim_difficulty), Rc::clone(&sim_max_grade));
            let (paused, started) = (Rc::clone(&paused), Rc::clone(&started));
            let (sim_capable, timer_alive) = (Rc::clone(&sim_capable), Rc::clone(&timer_alive));
            let last_sent_sim = Rc::clone(&last_sent_sim);
            let cmd_tx = cmd_tx.clone();
            *page.shift_cb.borrow_mut() = Some(Rc::new(move || {
                // Paused, the trainer has been let go; before the start, nothing has been
                // sent; without a trainer there is no road to send. The tick picks the gear
                // up in every case.
                if !timer_alive.get() || paused.get() || !started.get() || !sim_capable.get() {
                    return;
                }
                let params = route_engine::sim_parameters(
                    engine.borrow().trainer_grade_percent(),
                    sim_difficulty.get(),
                    intensity_pct.get() as f32 / 100.0,
                    sim_max_grade.get(),
                    gearing.borrow().factor(),
                );
                if route_engine::sim_needs_sending(last_sent_sim.get().as_ref(), &params, false) {
                    let _ = cmd_tx.try_send(DeviceCommand::SetSimulation { params });
                    last_sent_sim.set(Some(params));
                }
            }));
        }

        // ── End Ride ─────────────────────────────────────────────────────────
        {
            let end_btn = page.end_btn.clone();
            let finish: Rc<dyn Fn()> = {
                let session = Rc::clone(&session);
                let on_complete = Rc::clone(&on_complete);
                let completed = Rc::clone(&completed);
                let timer_alive = Rc::clone(&timer_alive);
                let paused_time = Rc::clone(&paused_time);
                let cmd_tx = cmd_tx.clone();
                let sim_capable = Rc::clone(&sim_capable);
                Rc::new(move || {
                    if completed.replace(true) {
                        return;
                    }
                    timer_alive.set(false);
                    let _ = cmd_tx.try_send(route_engine::release_command(sim_capable.get()));
                    let mut sess = session.borrow().clone();
                    let now = chrono::Utc::now();
                    sess.ended_at = Some(now - paused_time.borrow().total(now));
                    on_complete(sess);
                })
            };
            *page.finish_cb.borrow_mut() = Some(Rc::clone(&finish));
            *page.end_cb.borrow_mut() = Some(Rc::new(move || {
                let dialog = adw::AlertDialog::builder()
                    .heading("End Ride?")
                    .body("Your progress so far will be saved.")
                    .build();
                dialog.add_response("cancel", "_Cancel");
                dialog.add_response("end", "_End Ride");
                dialog.set_response_appearance("end", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");

                let finish = Rc::clone(&finish);
                dialog.connect_response(None, move |_, resp| {
                    if resp == "end" {
                        finish();
                    }
                });
                dialog.present(Some(&end_btn));
            }));
        }

        // ── 1 Hz tick ────────────────────────────────────────────────────────
        let readings_rc = Rc::clone(&page.last_readings);
        // Sensors already reported as dropped, so each is logged once per ride.
        let stale_warned: Rc<RefCell<std::collections::HashSet<&'static str>>> =
            Rc::new(RefCell::new(std::collections::HashSet::new()));
        let timer_alive_tick = Rc::clone(&timer_alive);
        let completed_tick = Rc::clone(&completed);
        let started_tick = Rc::clone(&started);
        let power_countdown = Rc::clone(&page.power_countdown);
        let auto_pause = RefCell::new(AutoPause::default());

        glib::timeout_add_local(Duration::from_secs(1), move || {
            if !my_turn() {
                return glib::ControlFlow::Break;
            }
            if !timer_alive_tick.get() {
                // Ended: the overlay has nothing left to say.
                page.close_overlay();
                page.course_view.set_riding(false);
                return glib::ControlFlow::Break;
            }
            // However the ride started — pedalling or "Start Now" — the land
            // is heard from then on.
            page.course_view.set_riding(started_tick.get());

            // Only sensors that are still transmitting contribute; a strap that
            // has gone quiet must not have its last value recorded all ride.
            let now = std::time::Instant::now();
            let readings = readings_rc.borrow().current(now);
            // Debug builds only: a pretend rider for watching the course at a
            // desk. See `fake_rider_watts`.
            #[cfg(debug_assertions)]
            let fake = fake_rider_watts(std::env::var(FAKE_RIDER_ENV).ok().as_deref());
            #[cfg(not(debug_assertions))]
            let fake: Option<u32> = None;
            let readings = match fake {
                Some(watts) => LiveReadings {
                    power_watts: Some(watts),
                    heart_rate_bpm: Some(140),
                    cadence_rpm: Some(88),
                    averaged_power_watts: None,
                    ..readings
                },
                None => readings,
            };
            let stale = readings_rc.borrow().stale_sensors(now);
            for sensor in &stale {
                if stale_warned.borrow_mut().insert(*sensor) {
                    tracing::warn!("{sensor} sensor stopped reporting — dropping it from the ride");
                }
            }
            page.set_stale_sensors(&stale);

            // Auto-pause acts through the pause button's own callback, so the
            // icon, the paused time and the trainer release all follow as they
            // would for a press.
            let ride_state = if !started_tick.get() {
                RideState::NotRiding
            } else if paused.get() {
                RideState::Paused
            } else {
                RideState::Running
            };
            let action =
                auto_pause
                    .borrow_mut()
                    .tick(ride_state, readings.power_watts, auto_pause_on.get());
            if action != auto_pause::Action::None {
                crate::ui::call_reload(&page.pause_cb);
            }
            // The pre-start banner doubles as the auto-pause one. A pause the
            // rider pressed needs no banner — the button they pressed says it.
            if started_tick.get() {
                let ap = auto_pause.borrow();
                if ap.is_auto_paused() {
                    page.countdown_banner
                        .set_title(&auto_pause::banner_title(ap.pedalling_for()));
                    page.countdown_banner.set_button_label(Some("Resume Now"));
                    page.countdown_banner.set_revealed(true);
                } else {
                    page.countdown_banner.set_revealed(false);
                    page.countdown_banner.set_button_label(Some("Start Now"));
                }
            }
            if let Some(overlay) = page.overlay.borrow().as_ref() {
                let ap = auto_pause.borrow();
                let status = if ap.is_auto_paused() {
                    Some(auto_pause::banner_title(ap.pedalling_for()))
                } else if started_tick.get() && paused.get() {
                    Some("Paused".to_string())
                } else {
                    None
                };
                overlay.set_pause_status(status.as_deref());
            }

            if paused.get() {
                // Stopped: the 3D view would otherwise carry the rider on
                // for its late-tick grace.
                page.course_view
                    .set_progress(engine.borrow().distance_m, 0.0);
                page.course_view.hold_ride_clock();
                page.course_view.set_cadence(readings.cadence_rpm);
                return glib::ControlFlow::Continue;
            }

            // ── Pre-start: count consecutive seconds of power data ───────────
            if !started_tick.get() {
                if is_pedalling(readings.power_watts) {
                    let n = power_countdown.get() + 1;
                    power_countdown.set(n);
                    if n >= PRE_START_SECS {
                        started_tick.set(true);
                        power_countdown.set(0);
                        page.countdown_banner.set_revealed(false);
                        // Never paused here: a paused tick returns above.
                        stamp_start(&session, &paused_time, false);
                    }
                } else {
                    power_countdown.set(0);
                }

                if !started_tick.get() {
                    let n = power_countdown.get();
                    let title = if n == 0 {
                        "Start pedalling to begin".to_string()
                    } else {
                        format!("Starting in {} s…", PRE_START_SECS.saturating_sub(n))
                    };
                    page.countdown_banner.set_title(&title);
                    return glib::ControlFlow::Continue;
                }
            }

            let elapsed = elapsed_secs.get() + 1;
            elapsed_secs.set(elapsed);

            // SIM when a controllable trainer is connected (checked live, so a
            // mid-ride trainer drop falls back to ERG emulation gracefully);
            // otherwise the original fixed-speed ERG-target emulation.
            // The rider's live dial, read each tick so a press applies at once.
            // It multiplies the Preferences baseline rather than replacing it.
            let dial = page.intensity_pct.get() as f32 / 100.0;

            // The pretend rider rides in SIM, so the course is ridden with the
            // real physics; the grade it sends goes to no trainer.
            let sim = sim_capable.get() || fake.is_some();
            if !RouteEngine::rider_sets_speed(sim, readings.power_watts, readings.speed_kmh) {
                session.borrow_mut().rider_driven = false;
            }
            let speed_ms = if sim {
                let power = readings.power_watts.unwrap_or(0);
                let speed_ms = engine.borrow_mut().tick_sim(power);
                // The rate-limited grade, scaled by the rider's difficulty setting
                // and their live dial, and capped at their trainer's usable
                // maximum. Virtual speed still comes from the true gradient —
                // both change how the climb feels, not how fast the route goes by.
                // The gear then scales it after the slew, so a shift bites at once.
                let params = route_engine::sim_parameters(
                    engine.borrow().trainer_grade_percent(),
                    sim_difficulty.get(),
                    dial,
                    sim_max_grade.get(),
                    page.gearing.borrow().factor(),
                );
                // Send on any change of the road — a shift on a flat road moves only
                // the coefficients — with a 5 s keepalive.
                let last = last_sent_sim.get();
                if route_engine::sim_needs_sending(
                    last.as_ref(),
                    &params,
                    elapsed.is_multiple_of(5),
                ) {
                    let _ = cmd_tx.try_send(DeviceCommand::SetSimulation { params });
                    last_sent_sim.set(Some(params));
                }
                speed_ms
            } else {
                // No power and no speed sensor means the rider is not riding, so
                // the route does not advance — see RouteEngine::emulated_speed_ms.
                let speed_ms =
                    RouteEngine::emulated_speed_ms(readings.power_watts, readings.speed_kmh);
                engine.borrow_mut().set_speed(speed_ms);
                // The trainer cannot follow the road here, so the dial scales the
                // power target instead of the climb — the same intent either way.
                let target_watts = (engine.borrow_mut().tick() as f32 * dial).round() as u32;
                // Send power target to trainer (clamped per CLAUDE.md §5.1)
                if target_watts > 0 {
                    let watts = target_watts.min(1000) as u16;
                    let _ = cmd_tx.try_send(DeviceCommand::SetTargetPower { watts });
                }
                speed_ms
            };

            let gradient_pct = engine.borrow().current_gradient() * 100.0;
            let distance_m = engine.borrow().distance_m;
            let total_dist = engine.borrow().route.total_distance_m;
            let is_done = engine.borrow().is_done();
            // The rider's position on the course, recorded so the ride exports as a
            // mapped activity rather than a stationary indoor session.
            let position = engine.borrow().current_position();
            let altitude_m = engine.borrow().current_elevation();

            // Record data point
            session.borrow_mut().data_points.push(DataPoint {
                elapsed_secs: elapsed,
                power_watts: readings.power_watts,
                target_watts: None,
                heart_rate_bpm: readings.heart_rate_bpm,
                cadence_rpm: readings.cadence_rpm,
                speed_kmh: Some(speed_ms * 3.6),
                lat: position.map(|(lat, _)| lat),
                lng: position.map(|(_, lng)| lng),
                altitude_m: Some(altitude_m),
            });

            // ── Update UI ────────────────────────────────────────────────────
            // Units are in the captions (see `metric_column`), so a reading is
            // its digits and nothing else.
            page.power_label.set_label(
                &readings
                    .shown_power()
                    .map(|w| w.to_string())
                    .unwrap_or_else(|| "—".into()),
            );
            page.hr_label.set_label(
                &readings
                    .heart_rate_bpm
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "—".into()),
            );
            page.cadence_label.set_label(
                &readings
                    .cadence_rpm
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "—".into()),
            );
            page.climb_label.set_label(&format!(
                "{:.0}",
                session.borrow().elevation_gain_m().unwrap_or(0.0)
            ));
            let mode_text = if sim {
                "SIM · resistance follows the road"
            } else {
                "ERG · fixed-speed power targets"
            };
            if page.mode_label.label() != mode_text {
                page.mode_label.set_label(mode_text);
            }
            page.gradient_label
                .set_label(&format!("{gradient_pct:+.1}"));
            page.speed_label
                .set_label(&format!("{:.1}", speed_ms * 3.6));

            let mins = elapsed / 60;
            let secs = elapsed % 60;
            page.elapsed_label.set_label(&format!("{mins}:{secs:02}"));

            let remaining_km = (total_dist - distance_m).max(0.0) / 1000.0;
            page.dist_remaining_label
                .set_label(&format!("{remaining_km:.1} km remaining"));

            if total_dist > 0.0 {
                page.progress_bar
                    .set_fraction((distance_m / total_dist) as f64);
            }

            page.playhead_dist.set(distance_m);
            page.lookahead_chart.queue_draw();
            page.zone_meter.set_power(readings.shown_power());

            // The overlay rides this tick rather than one of its own, so the two
            // windows can never show different seconds of the same ride.
            if let Some(overlay) = page.overlay.borrow().as_ref() {
                overlay.update_course(
                    &CourseReadings {
                        power_watts: readings.shown_power(),
                        heart_rate_bpm: readings.heart_rate_bpm,
                        gradient_pct,
                        remaining_km,
                        climb_left_m: engine.borrow().route.gain_after(distance_m),
                        progress: if total_dist > 0.0 {
                            (distance_m / total_dist) as f64
                        } else {
                            0.0
                        },
                    },
                    &stale,
                );
            }

            // The road ahead, on the map and in words. Both are read off the
            // route file, so they cost a handful of interpolations a second.
            let (lookahead, cue) = {
                let eng = engine.borrow();
                (
                    lookahead_points(&eng, distance_m),
                    course_cues::cue_at(&eng.route, distance_m),
                )
            };
            page.route_map.set_lookahead(&lookahead);
            page.update_cue(cue.as_ref(), distance_m);

            // Ordered after the look-ahead so the marker layer is added over it
            // on the first fix and the rider is never drawn under the highlight.
            if let Some((lat, lng)) = position {
                page.route_map.set_position(lat, lng);
            }
            page.course_view.set_progress(distance_m, speed_ms);
            page.course_view.set_cadence(readings.cadence_rpm);
            page.course_view.set_ride_clock(elapsed);
            // The ghost: where it is after as much riding, and the gap to it.
            let ghost_now = page
                .ghost
                .borrow()
                .as_ref()
                .filter(|_| page.racing.get())
                .map(|g| {
                    let at = g.distance_at(elapsed as f32);
                    (at, g.gap(distance_m, elapsed as f32))
                });
            if let Some((ghost_m, gap)) = ghost_now {
                let text = ghost::format_gap(gap.secs);
                page.ghost_label.set_label(&text);
                // Green ahead, amber behind, plain when level.
                page.ghost_label.remove_css_class("success");
                page.ghost_label.remove_css_class("warning");
                match text.chars().next() {
                    Some('−') => page.ghost_label.add_css_class("success"),
                    Some('+') => page.ghost_label.add_css_class("warning"),
                    _ => {}
                }
                page.route_map
                    .set_ghost_position(engine.borrow().position_at(ghost_m));
            }
            page.course_view.set_hud(HudReadings {
                route_name: engine.borrow().route.name.clone(),
                power_watts: readings.shown_power(),
                ftp_watts: session.borrow().ftp_watts.unwrap_or(0),
                speed_kmh: speed_ms * 3.6,
                to_go_m: (total_dist - distance_m).max(0.0),
                heart_rate_bpm: readings.heart_rate_bpm,
                cadence_rpm: readings.cadence_rpm,
                gear: {
                    let g = page.gearing.borrow();
                    Some((g.gear_number(), g.gear_count()))
                },
                gradient_pct,
                elapsed_secs: elapsed,
                climbed_m: session.borrow().elevation_gain_m().unwrap_or(0.0),
                progress: if total_dist > 0.0 {
                    distance_m / total_dist
                } else {
                    0.0
                },
                ghost_gap_secs: ghost_now.map(|(_, gap)| gap.secs),
                ghost_progress: ghost_now
                    .filter(|_| total_dist > 0.0)
                    .map(|(m, _)| m / total_dist),
            });

            if is_done && !completed_tick.get() {
                completed_tick.set(true);
                timer_alive_tick.set(false);
                page.close_overlay();
                let _ = cmd_tx.try_send(route_engine::release_command(sim));
                let mut sess = session.borrow().clone();
                let now = chrono::Utc::now();
                sess.ended_at = Some(now - paused_time.borrow().total(now));
                let best =
                    ghost::new_best(page.ghost.borrow().as_ref(), elapsed, sess.rider_driven)
                        .filter(|_| sess.route_id.is_some());
                page.new_best.set(best);
                // Nothing left to pause or end, and the land falls quiet.
                page.pause_btn.set_sensitive(false);
                page.end_btn.set_sensitive(false);
                page.course_view.set_riding(false);
                if page.course_view.is_showing() {
                    // Watching the road: roll through the arch to the
                    // finished card, and on to the summary when asked.
                    page.immersion.set_finished(true);
                    let card = FinishedCard {
                        route_name: engine.borrow().route.name.clone(),
                        elapsed_secs: elapsed,
                        distance_m: total_dist,
                        avg_power_watts: sess.average_power().map(|w| w.round() as u32),
                        climbed_m: sess.elevation_gain_m().unwrap_or(0.0),
                        avg_heart_rate_bpm: sess.average_hr().map(|b| b.round() as u32),
                        best,
                    };
                    let on_complete = Rc::clone(&on_complete);
                    page.course_view
                        .show_finished(card, move || on_complete(sess));
                } else {
                    on_complete(sess);
                }
                return glib::ControlFlow::Break;
            }

            glib::ControlFlow::Continue
        });
    }

    /// The road immediately ahead, drawn large.
    ///
    /// The whole-route profile answers "how big is this ride"; it cannot answer
    /// "what happens in the next minute", because at forty kilometres across a
    /// strip the next kilometre is a few pixels wide. This chart shows a fixed
    /// window around the rider instead — a little of the road just ridden for
    /// context, and two kilometres of what is coming — so a climb arrives as a
    /// wall growing from the right rather than as a number changing.
    ///
    /// Colours follow the accent convention the fitness chart already uses: the
    /// `accent` class makes `widget.color()` the GNOME accent, and the neutral
    /// theme foreground comes from the parent.
    fn build_lookahead_chart(
        ele_pts: &ProfileSamples,
        playhead: &Rc<Cell<f32>>,
    ) -> gtk::DrawingArea {
        let chart = gtk::DrawingArea::builder()
            .content_height(LOOKAHEAD_CHART_HEIGHT)
            .hexpand(true)
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        chart.update_property(&[gtk::accessible::Property::Label(
            "The road ahead: the next two kilometres of the route, coloured by steepness",
        )]);

        let pts = Rc::clone(ele_pts);
        let ph = Rc::clone(playhead);
        chart.set_draw_func(move |widget, cr, width, height| {
            let pts = pts.borrow();
            if pts.len() < 2 {
                return;
            }
            let accent = widget.color();
            let fg = widget.parent().map(|p| p.color()).unwrap_or(accent);
            let (fr, fgr, fb) = (fg.red() as f64, fg.green() as f64, fg.blue() as f64);
            let w = width as f64;
            let h = height as f64;

            // The window, in kilometres, and where the rider sits inside it.
            // Its width is fixed so the scale never changes under the rider, but
            // it is held inside the route: in the first three hundred metres
            // there is no road behind to show, and a window that ran off the
            // start would open the ride on a third of a chart of blank paper.
            let route_end_km = pts.last().map(|p| p.0).unwrap_or(0.0);
            let span_km = ((LOOKAHEAD_BEHIND_M + LOOKAHEAD_AHEAD_M) / 1000.0) as f64;
            let here_km = ph.get() / 1000.0;
            let from_km = (here_km - LOOKAHEAD_BEHIND_M / 1000.0)
                .max(0.0)
                .min((route_end_km - span_km as f32).max(0.0));
            let to_km = from_km + span_km as f32;

            // Only the samples inside the window matter, plus one either side so
            // the fill reaches the edges instead of stopping short of them.
            let lo = pts.partition_point(|p| p.0 < from_km).saturating_sub(1);
            let hi = (pts.partition_point(|p| p.0 <= to_km) + 1).min(pts.len());
            let window = &pts[lo..hi];
            if window.len() < 2 {
                return;
            }

            let y_min = window.iter().map(|p| p.1).fold(f32::INFINITY, f32::min) as f64;
            let y_max = window.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max) as f64;
            // A minimum span so a flat stretch draws as a flat line rather than
            // as noise amplified to fill the chart.
            let y_span = (y_max - y_min).max(MIN_PROFILE_SPAN_M);
            let pad_t = 6.0;
            let usable = h - pad_t - AXIS_HEIGHT;

            let to_x = |km: f32| (km as f64 - from_km as f64) / span_km * w;
            let to_y = |m: f32| pad_t + (1.0 - (m as f64 - y_min) / y_span) * usable;
            let base_y = pad_t + usable;
            let here_x = to_x(here_km);

            // Fill, one quad per 25 m sample. What is already ridden is dimmed:
            // it is context, not information.
            for pair in window.windows(2) {
                let (p0, p1) = (pair[0], pair[1]);
                let (r, g, b) = gradient_rgb(p1.2);
                let alpha = if p1.0 < here_km { 0.30 } else { 0.85 };
                cr.set_source_rgba(r, g, b, alpha);
                // Sides on whole pixels: neighbouring slices share an edge, and
                // two anti-aliased edges over the same pixel left a pale seam
                // between every slice.
                let (x0, x1) = (to_x(p0.0).round(), to_x(p1.0).round());
                cr.move_to(x0, base_y);
                cr.line_to(x0, to_y(p0.1));
                cr.line_to(x1, to_y(p1.1));
                cr.line_to(x1, base_y);
                cr.close_path();
                cr.fill().ok();
            }

            // Ridge line over the fill.
            cr.set_source_rgba(fr, fgr, fb, 0.75);
            cr.set_line_width(1.5);
            cr.move_to(to_x(window[0].0), to_y(window[0].1));
            for p in &window[1..] {
                cr.line_to(to_x(p.0), to_y(p.1));
            }
            cr.stroke().ok();

            // Distance ticks every 500 m ahead, so "how far to the top" has
            // something to be read against.
            cr.set_source_rgba(fr, fgr, fb, 0.55);
            cr.set_font_size(10.0);
            let mut ahead_m = TICK_SPACING_M;
            while ahead_m <= LOOKAHEAD_AHEAD_M {
                let tick_km = here_km + ahead_m / 1000.0;
                // Near the finish the window stops advancing, so the further
                // ticks fall outside it and would be drawn off the edge.
                if tick_km > to_km {
                    break;
                }
                let x = to_x(tick_km);
                cr.set_line_width(1.0);
                cr.move_to(x, base_y);
                cr.line_to(x, base_y + 4.0);
                cr.stroke().ok();
                cr.move_to(x + 3.0, h - 2.0);
                cr.show_text(&format!("{:.1} km", ahead_m / 1000.0)).ok();
                ahead_m += TICK_SPACING_M;
            }

            // The rider: a full-height line in the accent colour, matching the
            // dot on the map above.
            cr.set_source_rgba(
                accent.red() as f64,
                accent.green() as f64,
                accent.blue() as f64,
                1.0,
            );
            cr.set_line_width(3.0);
            cr.move_to(here_x, 0.0);
            cr.line_to(here_x, base_y);
            cr.stroke().ok();
        });

        chart
    }
}

/// Wire the route page's overlay to the course it is riding.
///
/// Installed once. Each open reads the route's name off the page and builds a
/// fresh look-ahead chart over the page's own samples and playhead, so the
/// overlay always shows the ride that is running now. Nothing here captures
/// the page itself, only the cells it shares, so no cycle forms (CLAUDE.md §2.4).
pub fn attach_overlay(
    page: &Rc<RoutePlayerPage>,
    app: &adw::Application,
    pool: sqlx::SqlitePool,
    rt: tokio::runtime::Handle,
) {
    let overlay_cell = Rc::clone(&page.overlay);
    let ele_pts = Rc::clone(&page.ele_pts);
    let playhead = Rc::clone(&page.playhead_dist);
    let name_label = page.route_name_label.clone();
    let cb: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        app,
        move || {
            // Already open: bring it forward rather than opening a second one.
            if let Some(open) = overlay_cell.borrow().as_ref() {
                open.present();
                return;
            }
            let name = name_label.label().to_string();
            let cell = Rc::clone(&overlay_cell);
            let ele_pts = Rc::clone(&ele_pts);
            let playhead = Rc::clone(&playhead);
            let pool_build = pool.clone();
            let rt_build = rt.clone();
            let pool_read = pool.clone();
            crate::ui::spawn_to_main(
                &rt,
                async move { crate::data::settings::load_overlay(&pool_read).await },
                move |loaded| {
                    // Cosmetic, as for a workout's overlay: an unreadable
                    // database costs the last size, not the window.
                    let saved = loaded.unwrap_or_else(|e| {
                        tracing::error!("Could not read the overlay settings: {e}");
                        crate::data::settings::OverlaySettings::default()
                    });
                    let overlay = RideOverlay::for_course(
                        app.upcast_ref::<gtk::Application>(),
                        &name,
                        RoutePlayerPage::build_lookahead_chart(&ele_pts, &playhead),
                        saved,
                        pool_build.clone(),
                        rt_build.clone(),
                    );
                    let weak_cell = Rc::downgrade(&cell);
                    overlay.connect_closed(move || {
                        if let Some(cell) = weak_cell.upgrade() {
                            *cell.borrow_mut() = None;
                        }
                    });
                    overlay.present();
                    crate::ui::overlay::show_pin_help_once(
                        &app,
                        &overlay,
                        saved.hint_seen,
                        &pool_build,
                        &rt_build,
                    );
                    *cell.borrow_mut() = Some(overlay);
                },
            );
        }
    ));
    *page.overlay_cb.borrow_mut() = Some(cb);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_a_pretend_riders_power() {
        assert_eq!(fake_rider_watts(Some("200")), Some(200));
        assert_eq!(fake_rider_watts(Some(" 180 ")), Some(180));
    }

    #[test]
    fn should_hold_a_pretend_rider_to_the_trainer_ceiling() {
        assert_eq!(fake_rider_watts(Some("65535")), Some(1_000));
    }

    #[test]
    fn should_have_no_pretend_rider_for_nothing_or_nonsense() {
        for raw in [
            None,
            Some(""),
            Some("0"),
            Some("-5"),
            Some("fast"),
            Some("2.5e2"),
        ] {
            assert_eq!(fake_rider_watts(raw), None, "{raw:?}");
        }
    }
}
