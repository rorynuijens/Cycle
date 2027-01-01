pub mod brief_store;
pub mod ftp_change;
pub mod markdown;
pub mod overlay;
pub mod pages;
pub mod preferences;
pub mod resources;
pub mod ride_card;
pub mod startup_error;
pub mod widgets;
pub mod window;

#[cfg(test)]
mod leak_tests;

/// App-wide stylesheet defining the `display` typography class from the
/// CLAUDE.md §1.5 type scale (hero numbers, e.g. live power), which libadwaita
/// itself does not ship, plus the three cockpit classes above it.
///
/// The cockpit scale exists because the ride page is read at arm's length, on a
/// bike, by someone breathing hard — Adwaita's `title-2` is a fine label on a
/// desk and unreadable there. `display` stops being big enough once the numbers
/// are the point of the page rather than an accent on it.
///
/// The same argument applies to the interval and course cues, which are the one
/// part of the cockpit made of words. They were `title-4` over `caption` — a
/// perfectly good pair of sizes for a settings page, and too small to read from
/// the saddle, which is the only place they are ever read. `cockpit-cue` sits
/// just under the metric numbers, and its detail line above body text.
///
/// Sizes are relative, never pixels, so every one of these still follows the
/// user's system font size (CLAUDE.md §1.5).
///
/// No colour here is a new one: the training sheet's tint is the system accent,
/// and the ride overlay's background is not so much a colour as an alpha: `alpha(@window_bg_color, …)` takes libadwaita's
/// own window background and lets the desktop through it, so the overlay still
/// follows both themes rather than baking in a grey (CLAUDE.md §1.6). The
/// translucency is on the panel only — never on the text, and never via
/// `set_opacity`, which would fade the numbers along with the ground and defeat
/// the point of reading them over moving video.
const APP_CSS: &str = "
.display {
    font-size: 400%;
    font-weight: 800;
}
.cockpit-hero {
    font-size: 620%;
    font-weight: 800;
}
.cockpit-compact .cockpit-hero {
    font-size: 480%;
}
.cockpit-major {
    font-size: 300%;
    font-weight: 700;
}
.cockpit-metric {
    font-size: 210%;
    font-weight: 700;
}
.cockpit-cue {
    font-size: 180%;
    font-weight: 700;
}
.cockpit-cue-detail {
    font-size: 130%;
}
window.ride-overlay {
    background-color: transparent;
}
.ride-overlay-body {
    background-color: alpha(@window_bg_color, 0.78);
    border-radius: 12px;
}
.ride-overlay-body.semi {
    background-color: alpha(@window_bg_color, 0.54);
}
.ride-overlay-body.faint {
    background-color: alpha(@window_bg_color, 0.28);
}
.plan-week {
    padding: 12px 18px;
}
.plan-week + .plan-week {
    border-top: 1px solid alpha(currentColor, 0.12);
}
.plan-week.current {
    background-color: alpha(@accent_bg_color, 0.12);
}
.plan-offer {
    padding: 18px;
}
.plan-session {
    padding: 0;
    min-width: 0;
    border-radius: 6px;
    font-weight: normal;
}
";

/// Content width for a ride page in a normal window, in pixels.
///
/// The app-wide clamp width (CLAUDE.md §1.1): wide enough for the cockpit's
/// four-column metric rows, narrow enough not to strand them beside a sidebar.
pub const WINDOWED_CLAMP: i32 = 900;

/// Content width for a ride page in fullscreen, in pixels.
///
/// Fullscreen has neither sidebar nor header, so the windowed clamp would leave
/// a ride floating in the middle of a large screen with the metrics no larger
/// for it. The wide clamp is reserved for genuinely wide layouts, and a cockpit
/// with the frame stood down is one.
pub const FULLSCREEN_CLAMP: i32 = 1440;

/// Install the app stylesheet on the default display. Call once at activate,
/// before the main window is built.
pub fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(APP_CSS);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        // Make the bundled symbolic icons (gresource icons/scalable/actions/…)
        // resolvable by name. GtkApplication normally registers the base path
        // itself; adding it explicitly keeps icon lookup independent of how
        // the application id maps to a resource base path.
        let theme = gtk::IconTheme::for_display(&display);
        theme.add_resource_path("/io/github/rorynuijens/Cycle/icons");
    }
}

/// Why an AI request produced no answer.
///
/// The two cases need different wording: one points at the rider's API key, the
/// other at their database. Telling someone to check their key when the database
/// is at fault sends them to the wrong place, and the wording is worth keeping
/// identical across the pages that ask the coach for something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiFailure {
    /// There is no API key to ask with, so nothing was sent.
    NoApiKey,
    /// The training history could not be read, so nothing was sent.
    DataUnavailable,
    /// The request was sent but did not come back with an answer.
    Request,
    /// The coach read the request and declined to answer it.
    Declined,
}

impl AiFailure {
    pub fn message(self) -> &'static str {
        match self {
            Self::NoApiKey => {
                "No AI provider key configured. \
                 Add your API key in Preferences → Integrations."
            }
            Self::DataUnavailable => {
                "Could not read your training history, so nothing was sent to the AI Coach."
            }
            Self::Request => {
                "The AI Coach couldn't complete this request. \
                 Please check your API key and try again."
            }
            Self::Declined => {
                "The AI Coach declined to answer this request. \
                 Your API key is fine. Trying again may help."
            }
        }
    }
}

/// Why a request to the coach failed.
impl From<&anyhow::Error> for AiFailure {
    fn from(error: &anyhow::Error) -> Self {
        if error.is::<crate::ai::coach::Declined>() {
            Self::Declined
        } else {
            Self::Request
        }
    }
}

impl From<crate::ai::brief::BriefError> for AiFailure {
    fn from(error: crate::ai::brief::BriefError) -> Self {
        match error {
            crate::ai::brief::BriefError::DataUnavailable => Self::DataUnavailable,
            crate::ai::brief::BriefError::Request => Self::Request,
            crate::ai::brief::BriefError::Declined => Self::Declined,
        }
    }
}

/// A page's reload callback.
pub type ReloadFn = std::rc::Rc<dyn Fn()>;

/// A reload callback a page holds a reference to *inside itself*.
///
/// Every page hits the same problem: a row's delete or edit button has to
/// trigger a rebuild of the list it lives in, but that rebuild closure does not
/// exist yet when the row is built. The holder is filled in once the closure is
/// made, and the callbacks read it when they fire.
pub type ReloadHolder = std::rc::Rc<std::cell::RefCell<Option<ReloadFn>>>;

/// Call a callback a widget holds a reference to inside itself.
///
/// The clone is the whole point. These callbacks rebuild the widget tree that
/// owns the holder, and the rebuild drops the old widgets — on several pages
/// including the very `Rc` the borrow is reading through. Holding a `RefCell`
/// borrow across that call is an `already borrowed` panic waiting for the right
/// timing (CLAUDE.md §2.4). Cloning the inner `Rc` out first makes the call
/// re-entrant-safe, so a reload may install a fresh callback over the one that
/// is still running.
///
/// A free function rather than a wrapper that returns a closure, because two
/// callers are `&self` methods rather than GTK handlers
/// ([`crate::ui::pages::player::PlayerPage::trigger_pause_toggle`] and
/// `toggle_overlay`) and need the same guarantee with no closure to hang it on.
///
/// Not every holder passed here is a *reload* — the player's transport
/// callbacks are not — but the hazard is identical for any callback a widget
/// holds inside itself, which is why they share one type and one read.
///
/// Does nothing when the holder has not been filled in yet: a page whose rows
/// exist before its rebuild closure does is the ordinary case, not an error.
/// Show a ride page's fullscreen button as what pressing it will do: enter
/// fullscreen, or leave it. It drives the same toggle either way, so only the
/// icon and the label change — matching the window's own exit button.
pub fn dress_fullscreen_button(btn: &gtk::Button, fullscreen: bool) {
    use adw::prelude::*;
    if fullscreen {
        btn.set_icon_name("view-restore-symbolic");
        btn.set_tooltip_text(Some("Exit Fullscreen"));
    } else {
        btn.set_icon_name("view-fullscreen-symbolic");
        btn.set_tooltip_text(Some("Fullscreen"));
    }
}

pub fn call_reload(holder: &ReloadHolder) {
    let f = holder.borrow().clone();
    if let Some(f) = f {
        f();
    }
}

/// Somewhere to put "ride this route", for a page built before it exists.
///
/// The calendar can hold a planned route, and opening one offers to ride it —
/// but the callback that starts a route needs the route player, the trainer
/// command channel and the SIM settings, all of which are built *after* the
/// calendar page in `window::build_ui`. Reordering that would mean reordering a
/// dependency graph; filling a holder afterwards is the same answer this module
/// already gives for reload callbacks.
pub type StartRouteHolder = std::rc::Rc<std::cell::RefCell<Option<StartRoute>>>;

/// A ride on a route, as the route window or the calendar asks for one.
pub struct RouteRide {
    pub route: crate::data::route::Route,
    /// The saved route it is, if it is saved: the ride is filed under it,
    /// closes its planned day, and races its ghost.
    pub route_id: Option<i64>,
    /// How its 3D world looks.
    pub look: crate::data::biome::WorldLook,
    /// Race the route's ghost, if it has one.
    pub race: bool,
}

/// Starts a ride on a route.
pub type StartRoute = std::rc::Rc<dyn Fn(RouteRide)>;

/// Banner text for the sensors that have stopped reporting mid-ride, or `None`
/// while everything is still live.
///
/// Both ride pages raise the same banner off the same
/// [`ReadingsTracker::stale_sensors`](crate::data::session::ReadingsTracker::stale_sensors)
/// list, so the wording lives here rather than being written out twice.
pub fn dropout_banner_text(stale: &[&'static str]) -> Option<String> {
    // Sentence-case only the first name; the rest read as a mid-sentence list.
    fn lead(name: &str) -> String {
        let mut chars = name.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        }
    }

    let joined = match stale {
        [] => return None,
        [one] => lead(one),
        [first, second] => format!("{} and {}", lead(first), second),
        [first, middle @ .., last] => {
            format!("{}, {} and {}", lead(first), middle.join(", "), last)
        }
    };
    Some(format!("{joined} dropped out — searching…"))
}

/// Run an async task on the tokio runtime and deliver its result to `on_done`
/// back on the GTK main thread — without ever blocking the GLib loop.
///
/// This is the non-blocking replacement for `rt.block_on(...)` in GTK callbacks
/// (see CLAUDE.md §2.3): the future runs on the tokio runtime, its result is sent
/// over an `async_channel`, and `on_done` is invoked from the GLib main context,
/// so it is safe to touch widgets inside it.
///
/// `on_done` runs at most once. If the task is dropped before completing (e.g. the
/// runtime shuts down) it simply never fires.
pub fn spawn_to_main<T, Fut>(
    rt: &tokio::runtime::Handle,
    fut: Fut,
    on_done: impl FnOnce(T) + 'static,
) where
    Fut: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = async_channel::bounded(1);
    rt.spawn(async move {
        let _ = tx.send(fut.await).await;
    });
    glib::MainContext::default().spawn_local(async move {
        if let Ok(value) = rx.recv().await {
            on_done(value);
        }
    });
}

/// Run a database write on the tokio runtime, logging a failure rather than
/// surfacing it.
///
/// Settings writes from the UI are fire-and-forget: the value is already showing
/// in the widget the rider is looking at, and usually already applied to the
/// running engine, so a failed write earns a log line rather than a dialog.
/// `what` completes the sentence "Could not save …".
///
/// Several pages had each grown their own copy of this.
pub fn spawn_write<F, Fut>(
    rt: &tokio::runtime::Handle,
    pool: &sqlx::SqlitePool,
    what: &'static str,
    write: F,
) where
    F: FnOnce(sqlx::SqlitePool) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
{
    let pool = pool.clone();
    rt.spawn(async move {
        if let Err(e) = write(pool).await {
            tracing::error!("Could not save {what}: {e}");
        }
    });
}

/// Which ride a page's one-second timer belongs to.
///
/// "Is a ride under way" is one flag for every ride, so a second ride raises it again
/// before the first one's timer has seen it drop, and both would go on ticking.
#[derive(Clone, Default)]
pub struct RideTurn(std::rc::Rc<std::cell::Cell<u64>>);

impl RideTurn {
    /// Start a ride: every earlier one's turn is over. The answer says whether this one's
    /// still is not.
    pub fn take(&self) -> impl Fn() -> bool {
        let mine = self.0.get().wrapping_add(1);
        self.0.set(mine);
        let now = std::rc::Rc::clone(&self.0);
        move || now.get() == mine
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_end_the_turn_of_a_ride_when_the_next_one_starts() {
        let turn = RideTurn::default();
        let first = turn.take();
        assert!(first());
        // A clone is the same turn: the page hands them to closures.
        let second = turn.clone().take();
        assert!(!first());
        assert!(second());
    }

    // ── Calling a callback a widget holds inside itself ───────────────────────

    #[test]
    fn should_do_nothing_when_no_reload_has_been_installed() {
        let holder: ReloadHolder = std::rc::Rc::new(std::cell::RefCell::new(None));
        call_reload(&holder);
    }

    #[test]
    fn should_release_the_borrow_before_calling_so_a_reload_can_replace_itself() {
        // The regression this whole sweep exists for. A reload rebuilds the
        // widgets that own the holder, and the rebuild installs a new callback
        // — writing through the same RefCell the old pattern was still
        // borrowing. That panics; this must not.
        let holder: ReloadHolder = std::rc::Rc::new(std::cell::RefCell::new(None));
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));

        let inner = std::rc::Rc::clone(&holder);
        let counter = std::rc::Rc::clone(&calls);
        *holder.borrow_mut() = Some(std::rc::Rc::new(move || {
            counter.set(counter.get() + 1);
            let again = std::rc::Rc::clone(&inner);
            *inner.borrow_mut() = Some(std::rc::Rc::new(move || {
                let _ = &again;
            }));
        }));

        call_reload(&holder);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn should_show_no_banner_when_every_sensor_is_live() {
        assert_eq!(dropout_banner_text(&[]), None);
    }

    #[test]
    fn should_sentence_case_a_single_dropped_sensor() {
        assert_eq!(
            dropout_banner_text(&["power"]).unwrap(),
            "Power dropped out — searching…"
        );
    }

    #[test]
    fn should_join_two_dropped_sensors_with_and() {
        assert_eq!(
            dropout_banner_text(&["power", "cadence"]).unwrap(),
            "Power and cadence dropped out — searching…"
        );
    }

    #[test]
    fn should_join_three_dropped_sensors_with_a_comma_list() {
        assert_eq!(
            dropout_banner_text(&["power", "heart rate", "cadence"]).unwrap(),
            "Power, heart rate and cadence dropped out — searching…"
        );
    }

    #[test]
    fn should_sentence_case_a_multi_word_sensor_name() {
        assert_eq!(
            dropout_banner_text(&["heart rate"]).unwrap(),
            "Heart rate dropped out — searching…"
        );
    }
}
