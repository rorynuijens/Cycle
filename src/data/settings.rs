//! Typed access to the rider's stored settings.
//!
//! Every settings key is named exactly once, in [`keys`], and every default
//! lives beside the type it belongs to. Before this module the keys were bare
//! string literals spread across the UI, each read site re-deriving its own
//! parse-and-fallback chain — four keys were being read in two places with
//! independently written defaults, agreeing only by coincidence.
//!
//! Reads follow the rule the preferences window already documents: **an unset
//! key falls back to its default; a failed read does not.** The two mean
//! different things — one is a rider who has never touched the setting, the
//! other is a database that could not be read — and collapsing them shows the
//! rider a value that is not the one saved.
//!
//! Cached AI output also lives in the settings table but is not a setting; it
//! has its own module, [`super::ai_cache`].

use anyhow::Result;
use sqlx::SqlitePool;

use super::atmosphere::{Conditions, TimeOfDay, Weather};
use super::biome::{Scenery, WorldLook};
use super::db;
use super::rider::{Part, RiderLook};
use super::session::{DataSource, SensorChoice};
use super::training_profile::TrainingProfile;
use crate::devices::peripheral::Transport;
use crate::training::ftp_detect::Snooze;
use crate::training::gearing::Drivetrain;

/// The settings keys this app reads and writes.
///
/// `reset_athlete_data` also names several of these when it decides what
/// survives a data wipe, and two keys it preserves — `anthropic.api_key` and
/// `intervals.api_key` — are legacy rows that moved to the keyring and are kept
/// only so an old database is not silently stripped.
pub mod keys {
    pub const ERG_RAMP_RATE: &str = "training.erg_ramp_rate";
    pub const SIM_DIFFICULTY: &str = "training.sim_difficulty";
    pub const SIM_MAX_GRADIENT: &str = "training.sim_max_gradient";
    pub const INTERVAL_CUES: &str = "training.interval_cues";
    pub const AUTO_PAUSE: &str = "training.auto_pause";
    /// Where power and cadence come from: `data::session::DataSource`.
    pub const POWER_SOURCE: &str = "training.power_source";
    pub const CADENCE_SOURCE: &str = "training.cadence_source";
    /// The drivetrain the virtual gears are cut from: the chainring ridden, the cassette and
    /// the trainer's own cog (`training::gearing::Drivetrain`).
    pub const CHAINRING: &str = "training.chainring";
    pub const CASSETTE: &str = "training.cassette";
    pub const REFERENCE_COG: &str = "training.reference_cog";
    /// Animals in the 3D world: herds, birds and encounters.
    pub const ANIMALS_3D: &str = "view3d.animals";
    /// The scenery every workout is ridden through in 3D.
    pub const WORKOUT_SCENERY: &str = "view3d.workout_scenery";
    /// The time of day and weather every workout is ridden under in 3D.
    pub const WORKOUT_TIME_OF_DAY: &str = "view3d.workout_time_of_day";
    pub const WORKOUT_WEATHER: &str = "view3d.workout_weather";
    /// The rider's own look in 3D, one key per part (`rider::Part`).
    pub const RIDER_JERSEY: &str = "view3d.rider_jersey";
    pub const RIDER_BAND: &str = "view3d.rider_band";
    pub const RIDER_HELMET: &str = "view3d.rider_helmet";
    pub const RIDER_SHORTS: &str = "view3d.rider_shorts";
    pub const RIDER_FRAME: &str = "view3d.rider_frame";
    pub const RIDER_SKIN: &str = "view3d.rider_skin";
    pub const RIDER_HAIR: &str = "view3d.rider_hair";
    pub const RIDER_HAIR_STYLE: &str = "view3d.rider_hair_style";
    /// Whether the workout page last showed the 3D road in place of its graph.
    pub const WORKOUT_ROAD: &str = "view3d.workout_road";
    /// The sound of the land the 3D road passes through, and how loud.
    pub const AMBIENT_SOUND: &str = "sound.ambient";
    pub const AMBIENT_VOLUME: &str = "sound.ambient_volume";

    pub const INTERVALS_ATHLETE_ID: &str = "intervals.athlete_id";
    pub const INTERVALS_UPLOAD: &str = "intervals.upload";
    pub const INTERVALS_SYNC: &str = "intervals.sync";
    /// Show the planned workouts on the rider's Intervals.icu calendar.
    pub const INTERVALS_PUBLISH_PLAN: &str = "intervals.publish_plan";
    /// Set once every stream cached by the broken pre-0.12.0 fetch is gone.
    pub const INTERVALS_STREAMS_REFETCHED: &str = "intervals.streams_refetched";
    /// Set once the rides from before v9 have been linked to their routes.
    pub const ROUTE_RIDES_LINKED: &str = "sessions.route_rides_linked";
    /// The newest withheld activity the rider has been told about.
    pub const INTERVALS_WITHHELD_ANNOUNCED: &str = "intervals.withheld_announced";

    /// The day the Garmin personal API key stops working, as the rider typed
    /// it from Garmin Connect. Kept through a data reset, like the key.
    pub const GARMIN_KEY_EXPIRES: &str = "garmin.key_expires";
    /// Lactate-threshold heart rate, which a synced activity without power is
    /// scored against. Unset means derived from max heart rate.
    pub const ATHLETE_LTHR: &str = "athlete.lthr";

    pub const WINDOW_WIDTH: &str = "window.width";
    pub const WINDOW_HEIGHT: &str = "window.height";

    pub const OVERLAY_WIDTH: &str = "overlay.width";
    pub const OVERLAY_HEIGHT: &str = "overlay.height";
    pub const OVERLAY_OPACITY: &str = "overlay.opacity";
    pub const OVERLAY_HINT_SEEN: &str = "overlay.hint_seen";
    /// The one radio devices are found and connected over. Kept through a
    /// data reset, like the saved devices it decides between.
    pub const DEVICE_RADIO: &str = "devices.radio";
    /// "Not now" on the FTP check-in: until when, and the verdict set aside.
    pub const FTP_CHECK_IN_SNOOZE: &str = "ftp.check_in_snooze";

    pub const FIRST_USE_COMPLETE: &str = "first_use_complete";
    pub const COACHING_CONTEXT: &str = "coaching.athlete_context";
    pub const TRAINING_PROFILE: &str = "coaching.training_profile";
}

/// Booleans are stored as `"1"` / `"0"`; anything else reads as unset.
fn flag(raw: Option<String>, default: bool) -> bool {
    raw.map(|v| v == "1").unwrap_or(default)
}

fn flag_value(on: bool) -> &'static str {
    if on {
        "1"
    } else {
        "0"
    }
}

// ── Training ─────────────────────────────────────────────────────────────────

/// How the trainer is driven. Read at startup and again by the preferences
/// window, which is why the defaults have to live in one place.
#[derive(Debug, Clone, PartialEq)]
pub struct TrainingSettings {
    /// Maximum watts per second the ERG target may move. 0 means instant.
    pub erg_ramp_rate: u32,
    /// SIM resistance scale as a **percentage** — 100 rides the full gradient.
    /// Stored in percent and divided down at the point of use.
    pub sim_difficulty_pct: f32,
    /// Gradient ceiling in percent, whatever the route actually climbs.
    pub sim_max_gradient_pct: f32,
    /// Whether the player narrates each interval. On by default: a rider who
    /// has never opened Preferences is the one who benefits most from being
    /// told which rep they are on.
    pub interval_cues: bool,
    /// Whether a ride pauses itself when the rider stops pedalling. On by
    /// default — the rider asked for it, and a pause that never comes is the
    /// failure they reported.
    pub auto_pause: bool,
    /// Where power and cadence come from. The trainer until the rider picks otherwise.
    pub sensors: SensorChoice,
}

impl Default for TrainingSettings {
    fn default() -> Self {
        Self {
            erg_ramp_rate: 25,
            sim_difficulty_pct: 100.0,
            sim_max_gradient_pct: 20.0,
            interval_cues: true,
            auto_pause: true,
            sensors: SensorChoice::default(),
        }
    }
}

/// A stored source. The trainer for anything unset or unknown.
fn data_source(raw: Option<String>) -> DataSource {
    raw.as_deref()
        .and_then(DataSource::from_key)
        .unwrap_or_default()
}

/// Read the training settings in one pass. Fails only if the database does.
pub async fn load_training(pool: &SqlitePool) -> Result<TrainingSettings> {
    let d = TrainingSettings::default();
    Ok(TrainingSettings {
        erg_ramp_rate: db::get_setting(pool, keys::ERG_RAMP_RATE)
            .await?
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.erg_ramp_rate),
        sim_difficulty_pct: db::get_setting(pool, keys::SIM_DIFFICULTY)
            .await?
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.sim_difficulty_pct),
        sim_max_gradient_pct: db::get_setting(pool, keys::SIM_MAX_GRADIENT)
            .await?
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.sim_max_gradient_pct),
        interval_cues: flag(
            db::get_setting(pool, keys::INTERVAL_CUES).await?,
            d.interval_cues,
        ),
        auto_pause: flag(db::get_setting(pool, keys::AUTO_PAUSE).await?, d.auto_pause),
        sensors: SensorChoice {
            power: data_source(db::get_setting(pool, keys::POWER_SOURCE).await?),
            cadence: data_source(db::get_setting(pool, keys::CADENCE_SOURCE).await?),
        },
    })
}

pub async fn set_erg_ramp_rate(pool: &SqlitePool, watts_per_sec: u32) -> Result<()> {
    db::set_setting(pool, keys::ERG_RAMP_RATE, &watts_per_sec.to_string()).await
}

pub async fn set_sim_difficulty_pct(pool: &SqlitePool, percent: f32) -> Result<()> {
    db::set_setting(pool, keys::SIM_DIFFICULTY, &percent.to_string()).await
}

pub async fn set_sim_max_gradient_pct(pool: &SqlitePool, percent: f32) -> Result<()> {
    db::set_setting(pool, keys::SIM_MAX_GRADIENT, &percent.to_string()).await
}

pub async fn set_interval_cues(pool: &SqlitePool, on: bool) -> Result<()> {
    db::set_setting(pool, keys::INTERVAL_CUES, flag_value(on)).await
}

pub async fn set_auto_pause(pool: &SqlitePool, on: bool) -> Result<()> {
    db::set_setting(pool, keys::AUTO_PAUSE, flag_value(on)).await
}

pub async fn set_power_source(pool: &SqlitePool, source: DataSource) -> Result<()> {
    db::set_setting(pool, keys::POWER_SOURCE, source.key()).await
}

pub async fn set_cadence_source(pool: &SqlitePool, source: DataSource) -> Result<()> {
    db::set_setting(pool, keys::CADENCE_SOURCE, source.key()).await
}

/// The drivetrain the virtual gears are cut from. The rider's own bike until they pick another,
/// and the same again for anything stored that is not a drivetrain the trainer can be told about.
pub async fn drivetrain(pool: &SqlitePool) -> Result<Drivetrain> {
    let chainring = db::get_setting(pool, keys::CHAINRING).await?;
    let cassette = db::get_setting(pool, keys::CASSETTE).await?;
    let reference_cog = db::get_setting(pool, keys::REFERENCE_COG).await?;
    Ok(Drivetrain::from_stored(
        chainring.as_deref(),
        cassette.as_deref(),
        reference_cog.as_deref(),
    ))
}

/// Store the drivetrain: its three parts, each under its own key.
pub async fn set_drivetrain(pool: &SqlitePool, drivetrain: &Drivetrain) -> Result<()> {
    db::set_setting(pool, keys::CHAINRING, &drivetrain.chainring.to_string()).await?;
    db::set_setting(pool, keys::CASSETTE, drivetrain.cassette.key()).await?;
    db::set_setting(
        pool,
        keys::REFERENCE_COG,
        &drivetrain.reference_cog.to_string(),
    )
    .await
}

// ── The 3D world ─────────────────────────────────────────────────────────────

/// Whether animals are about in the 3D world — herds, birds and the
/// encounters. On until the rider turns them off.
pub async fn animals_3d(pool: &SqlitePool) -> Result<bool> {
    Ok(flag(db::get_setting(pool, keys::ANIMALS_3D).await?, true))
}

pub async fn set_animals_3d(pool: &SqlitePool, on: bool) -> Result<()> {
    db::set_setting(pool, keys::ANIMALS_3D, flag_value(on)).await
}

/// The scenery workouts are ridden through: one choice for them all, since a
/// workout can be started from half a dozen places. The countryside until the
/// rider picks one, or when what is stored is not a choice there is.
pub async fn workout_scenery(pool: &SqlitePool) -> Result<Scenery> {
    Ok(db::get_setting(pool, keys::WORKOUT_SCENERY)
        .await?
        .as_deref()
        .and_then(Scenery::from_key)
        .unwrap_or_default())
}

pub async fn set_workout_scenery(pool: &SqlitePool, scenery: Scenery) -> Result<()> {
    db::set_setting(pool, keys::WORKOUT_SCENERY, scenery.key()).await
}

/// The time of day and weather workouts are ridden under: one choice for them
/// all, as the scenery is. A clear day until the rider picks otherwise, or when
/// what is stored is not a choice there is.
pub async fn workout_conditions(pool: &SqlitePool) -> Result<Conditions> {
    Ok(Conditions::from_keys(
        db::get_setting(pool, keys::WORKOUT_TIME_OF_DAY)
            .await?
            .as_deref(),
        db::get_setting(pool, keys::WORKOUT_WEATHER)
            .await?
            .as_deref(),
    ))
}

pub async fn set_workout_time_of_day(pool: &SqlitePool, time: TimeOfDay) -> Result<()> {
    db::set_setting(pool, keys::WORKOUT_TIME_OF_DAY, time.key()).await
}

pub async fn set_workout_weather(pool: &SqlitePool, weather: Weather) -> Result<()> {
    db::set_setting(pool, keys::WORKOUT_WEATHER, weather.key()).await
}

/// How a workout's 3D world looks: its scenery and conditions, and the animals
/// switch and rider every 3D ride shares.
pub async fn workout_look(pool: &SqlitePool) -> Result<WorldLook> {
    Ok(WorldLook {
        scenery: workout_scenery(pool).await?,
        animals: animals_3d(pool).await?,
        conditions: workout_conditions(pool).await?,
        rider: rider_look(pool).await?,
    })
}

/// The settings key holding the rider's pick for `part`.
fn rider_key(part: Part) -> &'static str {
    match part {
        Part::Jersey => keys::RIDER_JERSEY,
        Part::Band => keys::RIDER_BAND,
        Part::Helmet => keys::RIDER_HELMET,
        Part::Shorts => keys::RIDER_SHORTS,
        Part::Frame => keys::RIDER_FRAME,
        Part::Skin => keys::RIDER_SKIN,
        Part::Hair => keys::RIDER_HAIR,
        Part::HairStyle => keys::RIDER_HAIR_STYLE,
    }
}

/// The rider's own look, the same on every route and workout. Today's rider
/// for any part not picked, or stored as something that is not a choice.
pub async fn rider_look(pool: &SqlitePool) -> Result<RiderLook> {
    let mut stored = Vec::with_capacity(Part::ALL.len());
    for part in Part::ALL {
        stored.push((part, db::get_setting(pool, rider_key(part)).await?));
    }
    Ok(RiderLook::from_keys(|part| {
        stored
            .iter()
            .find(|(p, _)| *p == part)
            .and_then(|(_, v)| v.as_deref())
    }))
}

/// Store what `look` has picked for `part`.
pub async fn set_rider_part(pool: &SqlitePool, look: &RiderLook, part: Part) -> Result<()> {
    db::set_setting(pool, rider_key(part), look.key(part)).await
}

/// Whether the workout page opens on the 3D road. Off for a new rider: the
/// graph is the page they know.
pub async fn workout_road(pool: &SqlitePool) -> Result<bool> {
    Ok(flag(
        db::get_setting(pool, keys::WORKOUT_ROAD).await?,
        false,
    ))
}

pub async fn set_workout_road(pool: &SqlitePool, on: bool) -> Result<()> {
    db::set_setting(pool, keys::WORKOUT_ROAD, flag_value(on)).await
}

// ── Sound ────────────────────────────────────────────────────────────────────

/// The ambient sound of the 3D world: on until the rider turns it off, at a
/// volume in percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmbientSound {
    pub on: bool,
    pub volume_pct: u32,
}

impl Default for AmbientSound {
    fn default() -> Self {
        Self {
            on: true,
            volume_pct: 70,
        }
    }
}

impl AmbientSound {
    /// What the player plays at: the volume from 0 to 1, or 0 when off.
    pub fn level(self) -> f32 {
        if self.on {
            self.volume_pct.min(100) as f32 / 100.0
        } else {
            0.0
        }
    }
}

/// The ambient sound setting. A stored volume that is no percentage reads as
/// the default, not as silence or as a blare.
pub async fn ambient_sound(pool: &SqlitePool) -> Result<AmbientSound> {
    let default = AmbientSound::default();
    Ok(AmbientSound {
        on: flag(
            db::get_setting(pool, keys::AMBIENT_SOUND).await?,
            default.on,
        ),
        volume_pct: db::get_setting(pool, keys::AMBIENT_VOLUME)
            .await?
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|v| *v <= 100)
            .unwrap_or(default.volume_pct),
    })
}

pub async fn set_ambient_on(pool: &SqlitePool, on: bool) -> Result<()> {
    db::set_setting(pool, keys::AMBIENT_SOUND, flag_value(on)).await
}

pub async fn set_ambient_volume(pool: &SqlitePool, percent: u32) -> Result<()> {
    db::set_setting(pool, keys::AMBIENT_VOLUME, &percent.min(100).to_string()).await
}

// ── Intervals.icu ────────────────────────────────────────────────────────────

/// The Intervals.icu link. The API key itself is not here — it lives in the
/// keyring (see [`super::keystore`]), never in the database.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IntervalsSettings {
    /// Empty when the rider has not connected an account.
    pub athlete_id: String,
    /// Upload finished rides.
    pub upload: bool,
    /// Pull activities and planned workouts back down.
    pub sync: bool,
    /// Publish the planned workouts to the Intervals.icu calendar, to read on a phone.
    pub publish_plan: bool,
}

pub async fn load_intervals(pool: &SqlitePool) -> Result<IntervalsSettings> {
    let d = IntervalsSettings::default();
    Ok(IntervalsSettings {
        athlete_id: db::get_setting(pool, keys::INTERVALS_ATHLETE_ID)
            .await?
            .unwrap_or(d.athlete_id),
        upload: flag(
            db::get_setting(pool, keys::INTERVALS_UPLOAD).await?,
            d.upload,
        ),
        sync: flag(db::get_setting(pool, keys::INTERVALS_SYNC).await?, d.sync),
        publish_plan: flag(
            db::get_setting(pool, keys::INTERVALS_PUBLISH_PLAN).await?,
            d.publish_plan,
        ),
    })
}

pub async fn set_intervals_athlete_id(pool: &SqlitePool, id: &str) -> Result<()> {
    db::set_setting(pool, keys::INTERVALS_ATHLETE_ID, id).await
}

pub async fn set_intervals_upload(pool: &SqlitePool, on: bool) -> Result<()> {
    db::set_setting(pool, keys::INTERVALS_UPLOAD, flag_value(on)).await
}

pub async fn set_intervals_sync(pool: &SqlitePool, on: bool) -> Result<()> {
    db::set_setting(pool, keys::INTERVALS_SYNC, flag_value(on)).await
}

pub async fn set_intervals_publish_plan(pool: &SqlitePool, on: bool) -> Result<()> {
    db::set_setting(pool, keys::INTERVALS_PUBLISH_PLAN, flag_value(on)).await
}

/// Whether the stream cache has been emptied of what the pre-0.12.0 fetch
/// stored. Before then every request went to a path Intervals.icu does not
/// serve, so each cached row is a GPS track standing in for a ride's data.
pub async fn streams_refetched(pool: &SqlitePool) -> Result<bool> {
    Ok(flag(
        db::get_setting(pool, keys::INTERVALS_STREAMS_REFETCHED).await?,
        false,
    ))
}

pub async fn set_streams_refetched(pool: &SqlitePool) -> Result<()> {
    db::set_setting(pool, keys::INTERVALS_STREAMS_REFETCHED, flag_value(true)).await
}

/// Whether the rides from before v9 have been linked to their routes.
pub async fn route_rides_linked(pool: &SqlitePool) -> Result<bool> {
    Ok(flag(
        db::get_setting(pool, keys::ROUTE_RIDES_LINKED).await?,
        false,
    ))
}

pub async fn set_route_rides_linked(pool: &SqlitePool) -> Result<()> {
    db::set_setting(pool, keys::ROUTE_RIDES_LINKED, flag_value(true)).await
}

/// The id of the newest activity Intervals.icu withheld that the rider has
/// already been told about, if any.
pub async fn withheld_announced(pool: &SqlitePool) -> Result<Option<String>> {
    db::get_setting(pool, keys::INTERVALS_WITHHELD_ANNOUNCED).await
}

pub async fn set_withheld_announced(pool: &SqlitePool, icu_id: &str) -> Result<()> {
    db::set_setting(pool, keys::INTERVALS_WITHHELD_ANNOUNCED, icu_id).await
}

// ── Garmin Connect ───────────────────────────────────────────────────────────

/// When the Garmin key expires. `None` when the rider has not said, or what is
/// stored is not a date.
pub async fn garmin_key_expires(pool: &SqlitePool) -> Result<Option<chrono::NaiveDate>> {
    Ok(db::get_setting(pool, keys::GARMIN_KEY_EXPIRES)
        .await?
        .and_then(|v| chrono::NaiveDate::parse_from_str(v.trim(), "%Y-%m-%d").ok()))
}

/// Record when the Garmin key expires; `None` forgets it.
pub async fn set_garmin_key_expires(
    pool: &SqlitePool,
    expires: Option<chrono::NaiveDate>,
) -> Result<()> {
    let value = expires.map(|d| d.format("%Y-%m-%d").to_string());
    db::set_setting(
        pool,
        keys::GARMIN_KEY_EXPIRES,
        value.as_deref().unwrap_or(""),
    )
    .await
}

// ── Heart-rate threshold ─────────────────────────────────────────────────────

/// The LTHR used when the rider has not set one: 90 % of max heart rate, the
/// usual rule of thumb (an hour's effort sits at about that share of max).
pub fn default_lthr(max_hr: u32) -> u32 {
    (max_hr as f32 * 0.9).round() as u32
}

/// The rider's LTHR, or `None` when it has never been set.
///
/// A stored value that is not a plausible heart rate reads as unset rather
/// than being used: a load scored against a threshold of 0 or 4000 is not a
/// load at all.
pub async fn lthr(pool: &SqlitePool) -> Result<Option<u32>> {
    Ok(db::get_setting(pool, keys::ATHLETE_LTHR)
        .await?
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|v| (60..=240).contains(v)))
}

pub async fn set_lthr(pool: &SqlitePool, bpm: u32) -> Result<()> {
    db::set_setting(pool, keys::ATHLETE_LTHR, &bpm.to_string()).await
}

// ── Window geometry ──────────────────────────────────────────────────────────

/// The size the window was last closed at. `None` means never recorded, and the
/// window should keep its own default rather than invent one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowSettings {
    pub width: Option<i32>,
    pub height: Option<i32>,
}

impl WindowSettings {
    /// Both dimensions, or `None` if either is missing — half a remembered size
    /// is not usable.
    pub fn size(self) -> Option<(i32, i32)> {
        self.width.zip(self.height)
    }
}

pub async fn load_window(pool: &SqlitePool) -> Result<WindowSettings> {
    Ok(WindowSettings {
        width: db::get_setting(pool, keys::WINDOW_WIDTH)
            .await?
            .and_then(|v| v.parse().ok()),
        height: db::get_setting(pool, keys::WINDOW_HEIGHT)
            .await?
            .and_then(|v| v.parse().ok()),
    })
}

/// Written together on close — a width without its height is not useful.
pub async fn set_window_size(pool: &SqlitePool, width: i32, height: i32) -> Result<()> {
    db::set_setting(pool, keys::WINDOW_WIDTH, &width.to_string()).await?;
    db::set_setting(pool, keys::WINDOW_HEIGHT, &height.to_string()).await
}

// ── Ride overlay ─────────────────────────────────────────────────────────────

/// How much of the desktop shows through the ride overlay.
///
/// The overlay sits over whatever the rider is watching, so this trades the
/// legibility of the numbers against seeing the video behind them. Stored by
/// name rather than as a number: the three steps are a design decision about
/// what stays readable, not a free parameter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OverlayOpacity {
    #[default]
    Solid,
    Semi,
    Faint,
}

impl OverlayOpacity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Semi => "semi",
            Self::Faint => "faint",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "solid" => Some(Self::Solid),
            "semi" => Some(Self::Semi),
            "faint" => Some(Self::Faint),
            _ => None,
        }
    }

    /// The CSS class carrying this step's alpha, or `None` for the default.
    pub fn css_class(self) -> Option<&'static str> {
        match self {
            Self::Solid => None,
            Self::Semi => Some("semi"),
            Self::Faint => Some("faint"),
        }
    }
}

/// The ride overlay's remembered size, opacity, and whether the rider has been
/// shown how to pin it on top.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlaySettings {
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub opacity: OverlayOpacity,
    pub hint_seen: bool,
}

impl OverlaySettings {
    /// Both dimensions, or `None` if either is missing — half a remembered size
    /// is not usable.
    pub fn size(self) -> Option<(i32, i32)> {
        self.width.zip(self.height)
    }
}

pub async fn load_overlay(pool: &SqlitePool) -> Result<OverlaySettings> {
    Ok(OverlaySettings {
        width: db::get_setting(pool, keys::OVERLAY_WIDTH)
            .await?
            .and_then(|v| v.parse().ok()),
        height: db::get_setting(pool, keys::OVERLAY_HEIGHT)
            .await?
            .and_then(|v| v.parse().ok()),
        opacity: db::get_setting(pool, keys::OVERLAY_OPACITY)
            .await?
            .and_then(|v| OverlayOpacity::parse(&v))
            .unwrap_or_default(),
        hint_seen: flag(db::get_setting(pool, keys::OVERLAY_HINT_SEEN).await?, false),
    })
}

/// Written together on close — a width without its height is not useful.
pub async fn set_overlay_size(pool: &SqlitePool, width: i32, height: i32) -> Result<()> {
    db::set_setting(pool, keys::OVERLAY_WIDTH, &width.to_string()).await?;
    db::set_setting(pool, keys::OVERLAY_HEIGHT, &height.to_string()).await
}

pub async fn set_overlay_opacity(pool: &SqlitePool, opacity: OverlayOpacity) -> Result<()> {
    db::set_setting(pool, keys::OVERLAY_OPACITY, opacity.as_str()).await
}

/// Recorded once the rider has been told how to keep the overlay on top, so the
/// explanation appears on first use and never again.
pub async fn mark_overlay_hint_seen(pool: &SqlitePool) -> Result<()> {
    db::set_setting(pool, keys::OVERLAY_HINT_SEEN, flag_value(true)).await
}

// ── Devices ──────────────────────────────────────────────────────────────────

/// The radio the app uses for every device: ANT+ or Bluetooth, never both.
///
/// ANT+ unless the rider has chosen otherwise: it is the only radio this
/// rider's trainer can be controlled over. Anything unreadable falls back to
/// ANT+ too, rather than to whatever `Transport::from_db_str` defaults to.
pub async fn device_radio(pool: &SqlitePool) -> Result<Transport> {
    Ok(
        match db::get_setting(pool, keys::DEVICE_RADIO).await?.as_deref() {
            Some("ble") => Transport::BluetoothLe,
            _ => Transport::AntPlus,
        },
    )
}

pub async fn set_device_radio(pool: &SqlitePool, radio: Transport) -> Result<()> {
    db::set_setting(pool, keys::DEVICE_RADIO, radio.as_db_str()).await
}

// ── FTP check-in ─────────────────────────────────────────────────────────────

/// The snooze on the FTP check-in card, if the rider set one aside.
pub async fn ftp_check_in_snooze(pool: &SqlitePool) -> Result<Option<Snooze>> {
    Ok(db::get_setting(pool, keys::FTP_CHECK_IN_SNOOZE)
        .await?
        .as_deref()
        .and_then(Snooze::parse))
}

pub async fn set_ftp_check_in_snooze(pool: &SqlitePool, snooze: &Snooze) -> Result<()> {
    db::set_setting(pool, keys::FTP_CHECK_IN_SNOOZE, &snooze.to_setting()).await
}

// ── First run ────────────────────────────────────────────────────────────────

/// Whether the rider has finished onboarding.
pub async fn first_use_complete(pool: &SqlitePool) -> Result<bool> {
    Ok(flag(
        db::get_setting(pool, keys::FIRST_USE_COMPLETE).await?,
        false,
    ))
}

pub async fn mark_first_use_complete(pool: &SqlitePool) -> Result<()> {
    db::set_setting(pool, keys::FIRST_USE_COMPLETE, flag_value(true)).await
}

// ── Coaching context ─────────────────────────────────────────────────────────

/// Free text the rider writes about themselves, sent with every AI prompt.
/// Empty when never filled in.
pub async fn coaching_context(pool: &SqlitePool) -> Result<String> {
    Ok(db::get_setting(pool, keys::COACHING_CONTEXT)
        .await?
        .unwrap_or_default())
}

pub async fn set_coaching_context(pool: &SqlitePool, context: &str) -> Result<()> {
    db::set_setting(pool, keys::COACHING_CONTEXT, context).await
}

// ── Training profile ─────────────────────────────────────────────────────────

/// The answers the program builder last saved, or `None` when the rider has
/// never answered or the stored value cannot be trusted (see
/// [`TrainingProfile::from_json`]). Errors only when the database read fails.
pub async fn training_profile(pool: &SqlitePool) -> Result<Option<TrainingProfile>> {
    Ok(db::get_setting(pool, keys::TRAINING_PROFILE)
        .await?
        .and_then(|raw| TrainingProfile::from_json(&raw)))
}

pub async fn set_training_profile(pool: &SqlitePool, profile: &TrainingProfile) -> Result<()> {
    db::set_setting(pool, keys::TRAINING_PROFILE, &profile.to_json()?).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, migrated in-memory database. Never the real XDG path
    /// (CLAUDE.md §3.5).
    async fn test_pool() -> SqlitePool {
        // One connection: a pool of them shares one in-memory database and
        // races on its schema lock. See `db::testing::empty_memory_pool`.
        let pool = crate::data::db::testing::empty_memory_pool().await;
        crate::data::migrate::run(&pool)
            .await
            .expect("migration should succeed");
        pool
    }

    #[tokio::test]
    async fn should_read_an_unset_or_implausible_lthr_as_unset() {
        let pool = test_pool().await;
        assert_eq!(lthr(&pool).await.unwrap(), None);
        for (raw, read) in [
            ("165", Some(165)),
            (" 172 ", Some(172)),
            ("60", Some(60)),
            ("240", Some(240)),
            ("59", None),
            ("241", None),
            ("0", None),
            ("-150", None),
            ("abc", None),
            ("", None),
        ] {
            db::set_setting(&pool, keys::ATHLETE_LTHR, raw)
                .await
                .unwrap();
            assert_eq!(lthr(&pool).await.unwrap(), read, "{raw:?}");
        }
        set_lthr(&pool, 168).await.unwrap();
        assert_eq!(lthr(&pool).await.unwrap(), Some(168));
    }

    #[tokio::test]
    async fn should_take_power_and_cadence_from_the_trainer_until_chosen() {
        let pool = test_pool().await;
        let sensors = load_training(&pool).await.unwrap().sensors;
        assert_eq!(sensors.power, DataSource::Trainer);
        assert_eq!(sensors.cadence, DataSource::Trainer);

        // Each has a key of its own.
        set_power_source(&pool, DataSource::Sensor).await.unwrap();
        let sensors = load_training(&pool).await.unwrap().sensors;
        assert_eq!(sensors.power, DataSource::Sensor);
        assert_eq!(sensors.cadence, DataSource::Trainer);
        set_cadence_source(&pool, DataSource::Sensor).await.unwrap();
        let sensors = load_training(&pool).await.unwrap().sensors;
        assert_eq!(sensors.cadence, DataSource::Sensor);

        db::set_setting(&pool, keys::POWER_SOURCE, "Sensor")
            .await
            .unwrap();
        let sensors = load_training(&pool).await.unwrap().sensors;
        assert_eq!(sensors.power, DataSource::Trainer, "unknown value");
    }

    #[tokio::test]
    async fn should_ride_the_riders_own_bike_until_a_drivetrain_is_stored() {
        let pool = test_pool().await;
        assert_eq!(drivetrain(&pool).await.unwrap(), Drivetrain::default());
    }

    #[tokio::test]
    async fn should_read_back_the_drivetrain_that_was_stored() {
        let pool = test_pool().await;
        let stored = Drivetrain {
            chainring: 50,
            cassette: crate::training::gearing::Cassette::Road11To30,
            reference_cog: 16,
        };
        set_drivetrain(&pool, &stored).await.unwrap();
        assert_eq!(drivetrain(&pool).await.unwrap(), stored);
    }

    #[tokio::test]
    async fn should_read_a_tampered_drivetrain_as_the_default() {
        let pool = test_pool().await;
        db::set_setting(&pool, keys::CHAINRING, "0").await.unwrap();
        db::set_setting(&pool, keys::CASSETTE, "11-28")
            .await
            .unwrap();
        db::set_setting(&pool, keys::REFERENCE_COG, "x")
            .await
            .unwrap();
        assert_eq!(drivetrain(&pool).await.unwrap(), Drivetrain::default());
    }

    #[tokio::test]
    async fn should_play_ambient_sound_by_default_and_remember_the_rider_s_choice() {
        let pool = test_pool().await;
        let fresh = ambient_sound(&pool).await.unwrap();
        assert_eq!(
            fresh,
            AmbientSound {
                on: true,
                volume_pct: 70
            }
        );
        assert_eq!(fresh.level(), 0.7);
        set_ambient_on(&pool, false).await.unwrap();
        set_ambient_volume(&pool, 35).await.unwrap();
        let set = ambient_sound(&pool).await.unwrap();
        assert_eq!(
            set,
            AmbientSound {
                on: false,
                volume_pct: 35
            }
        );
        assert_eq!(set.level(), 0.0);
        set_ambient_volume(&pool, 400).await.unwrap();
        assert_eq!(ambient_sound(&pool).await.unwrap().volume_pct, 100);
    }

    #[tokio::test]
    async fn should_read_a_nonsense_ambient_volume_as_the_default() {
        let pool = test_pool().await;
        for (raw, read) in [
            ("0", 0),
            ("100", 100),
            ("101", 70),
            ("-5", 70),
            ("loud", 70),
            ("", 70),
        ] {
            db::set_setting(&pool, keys::AMBIENT_VOLUME, raw)
                .await
                .unwrap();
            assert_eq!(
                ambient_sound(&pool).await.unwrap().volume_pct,
                read,
                "{raw:?}"
            );
        }
    }

    #[test]
    fn should_default_lthr_to_ninety_percent_of_max_rounded() {
        assert_eq!(default_lthr(190), 171);
        // 0.9 × 185 = 166.5, which rounds up.
        assert_eq!(default_lthr(185), 167);
        assert_eq!(default_lthr(0), 0);
    }

    #[tokio::test]
    async fn should_round_trip_and_forget_the_garmin_key_expiry() {
        let pool = test_pool().await;
        assert_eq!(garmin_key_expires(&pool).await.unwrap(), None);
        let day = chrono::NaiveDate::from_ymd_opt(2027, 1, 31).expect("hardcoded valid date");
        set_garmin_key_expires(&pool, Some(day)).await.unwrap();
        assert_eq!(garmin_key_expires(&pool).await.unwrap(), Some(day));
        set_garmin_key_expires(&pool, None).await.unwrap();
        assert_eq!(garmin_key_expires(&pool).await.unwrap(), None);
        db::set_setting(&pool, keys::GARMIN_KEY_EXPIRES, "31/01/2027")
            .await
            .unwrap();
        assert_eq!(garmin_key_expires(&pool).await.unwrap(), None);
    }

    // ── Training ─────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn should_use_training_defaults_when_nothing_was_ever_saved() {
        let pool = test_pool().await;
        assert_eq!(
            load_training(&pool).await.unwrap(),
            TrainingSettings::default()
        );
    }

    #[tokio::test]
    async fn should_round_trip_every_training_setting() {
        let pool = test_pool().await;
        set_erg_ramp_rate(&pool, 40).await.unwrap();
        set_sim_difficulty_pct(&pool, 75.0).await.unwrap();
        set_sim_max_gradient_pct(&pool, 12.5).await.unwrap();
        set_interval_cues(&pool, false).await.unwrap();
        set_auto_pause(&pool, false).await.unwrap();

        let loaded = load_training(&pool).await.unwrap();
        assert_eq!(loaded.erg_ramp_rate, 40);
        assert_eq!(loaded.sim_difficulty_pct, 75.0);
        assert_eq!(loaded.sim_max_gradient_pct, 12.5);
        assert!(!loaded.interval_cues);
        assert!(!loaded.auto_pause);
    }

    #[tokio::test]
    async fn should_keep_animals_on_until_turned_off_and_remember_either_way() {
        let pool = test_pool().await;
        assert!(animals_3d(&pool).await.unwrap(), "on for a new rider");
        set_animals_3d(&pool, false).await.unwrap();
        assert!(!animals_3d(&pool).await.unwrap());
        set_animals_3d(&pool, true).await.unwrap();
        assert!(animals_3d(&pool).await.unwrap());
    }

    #[tokio::test]
    async fn should_ride_workouts_on_a_clear_day_until_other_conditions_are_picked() {
        let pool = test_pool().await;
        assert_eq!(
            workout_look(&pool).await.unwrap().conditions,
            Conditions::default()
        );
        set_workout_time_of_day(&pool, TimeOfDay::Evening)
            .await
            .unwrap();
        set_workout_weather(&pool, Weather::Rain).await.unwrap();
        assert_eq!(
            workout_look(&pool).await.unwrap().conditions,
            Conditions {
                time: TimeOfDay::Evening,
                weather: Weather::Rain,
            }
        );
        // What is stored but is no choice reads as the default, on its own.
        db::set_setting(&pool, keys::WORKOUT_WEATHER, "mist")
            .await
            .unwrap();
        assert_eq!(
            workout_conditions(&pool).await.unwrap(),
            Conditions {
                time: TimeOfDay::Evening,
                weather: Weather::Clear,
            }
        );
    }

    #[tokio::test]
    async fn should_ride_workouts_through_the_countryside_until_another_scenery_is_picked() {
        use crate::data::biome::Biome;
        let pool = test_pool().await;
        assert_eq!(workout_look(&pool).await.unwrap(), WorldLook::default());
        let desert = Scenery::Only(Biome::Desert);
        set_workout_scenery(&pool, desert).await.unwrap();
        set_animals_3d(&pool, false).await.unwrap();
        assert_eq!(
            workout_look(&pool).await.unwrap(),
            WorldLook {
                scenery: desert,
                animals: false,
                conditions: Conditions::default(),
                rider: RiderLook::default(),
            }
        );
        // A tampered or retired key is read as the countryside, not an error.
        db::set_setting(&pool, keys::WORKOUT_SCENERY, "atlantis")
            .await
            .unwrap();
        assert_eq!(workout_scenery(&pool).await.unwrap(), Scenery::Countryside);
        db::set_setting(&pool, keys::WORKOUT_SCENERY, "")
            .await
            .unwrap();
        assert_eq!(workout_scenery(&pool).await.unwrap(), Scenery::Countryside);
    }

    #[tokio::test]
    async fn should_open_workouts_on_the_graph_until_the_road_is_chosen() {
        let pool = test_pool().await;
        assert!(!workout_road(&pool).await.unwrap(), "graph for a new rider");
        set_workout_road(&pool, true).await.unwrap();
        assert!(workout_road(&pool).await.unwrap());
        set_workout_road(&pool, false).await.unwrap();
        assert!(!workout_road(&pool).await.unwrap());
    }

    #[tokio::test]
    async fn should_default_auto_pause_on() {
        let pool = test_pool().await;
        assert!(load_training(&pool).await.unwrap().auto_pause);
    }

    #[tokio::test]
    async fn should_keep_auto_pause_off_once_turned_off() {
        let pool = test_pool().await;
        set_auto_pause(&pool, false).await.unwrap();
        assert!(!load_training(&pool).await.unwrap().auto_pause);
        set_auto_pause(&pool, true).await.unwrap();
        assert!(load_training(&pool).await.unwrap().auto_pause);
    }

    #[tokio::test]
    async fn should_default_interval_cues_on() {
        let pool = test_pool().await;
        assert!(load_training(&pool).await.unwrap().interval_cues);
    }

    #[tokio::test]
    async fn should_keep_interval_cues_off_once_turned_off() {
        // The flag helper treats anything but "1" as unset, so an explicit "off"
        // has to survive a reload rather than falling back to the default.
        let pool = test_pool().await;
        set_interval_cues(&pool, false).await.unwrap();
        assert!(!load_training(&pool).await.unwrap().interval_cues);
        set_interval_cues(&pool, true).await.unwrap();
        assert!(load_training(&pool).await.unwrap().interval_cues);
    }

    #[tokio::test]
    async fn should_fall_back_to_the_default_when_a_stored_value_is_unparseable() {
        // A hand-edited or corrupted row must not take the trainer with it.
        let pool = test_pool().await;
        db::set_setting(&pool, keys::ERG_RAMP_RATE, "not a number")
            .await
            .unwrap();
        assert_eq!(
            load_training(&pool).await.unwrap().erg_ramp_rate,
            TrainingSettings::default().erg_ramp_rate
        );
    }

    #[tokio::test]
    async fn should_keep_an_erg_ramp_rate_of_zero_rather_than_defaulting_it() {
        // 0 means "no smoothing" and is a real choice, not an absent one.
        let pool = test_pool().await;
        set_erg_ramp_rate(&pool, 0).await.unwrap();
        assert_eq!(load_training(&pool).await.unwrap().erg_ramp_rate, 0);
    }

    // ── Intervals.icu ────────────────────────────────────────────────────────

    #[tokio::test]
    async fn should_default_intervals_to_disconnected_and_off() {
        let pool = test_pool().await;
        let loaded = load_intervals(&pool).await.unwrap();
        assert_eq!(loaded, IntervalsSettings::default());
        assert!(loaded.athlete_id.is_empty());
        assert!(!loaded.upload);
        assert!(!loaded.sync);
        assert!(!loaded.publish_plan);
    }

    #[tokio::test]
    async fn should_round_trip_the_intervals_link() {
        let pool = test_pool().await;
        set_intervals_athlete_id(&pool, "i12345").await.unwrap();
        set_intervals_upload(&pool, true).await.unwrap();
        set_intervals_sync(&pool, true).await.unwrap();
        set_intervals_publish_plan(&pool, true).await.unwrap();

        let loaded = load_intervals(&pool).await.unwrap();
        assert_eq!(loaded.athlete_id, "i12345");
        assert!(loaded.upload);
        assert!(loaded.sync);
        assert!(loaded.publish_plan);
    }

    #[tokio::test]
    async fn should_turn_a_flag_back_off() {
        // Writing "0" has to read back as false, not as unset-and-defaulted.
        let pool = test_pool().await;
        set_intervals_upload(&pool, true).await.unwrap();
        set_intervals_upload(&pool, false).await.unwrap();
        assert!(!load_intervals(&pool).await.unwrap().upload);
    }

    #[tokio::test]
    async fn should_read_an_unexpected_flag_value_as_off() {
        let pool = test_pool().await;
        db::set_setting(&pool, keys::INTERVALS_UPLOAD, "yes")
            .await
            .unwrap();
        assert!(!load_intervals(&pool).await.unwrap().upload);
    }

    // ── Window ───────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn should_report_no_window_size_before_one_is_recorded() {
        let pool = test_pool().await;
        assert_eq!(load_window(&pool).await.unwrap().size(), None);
    }

    #[tokio::test]
    async fn should_round_trip_the_window_size() {
        let pool = test_pool().await;
        set_window_size(&pool, 1280, 800).await.unwrap();
        assert_eq!(load_window(&pool).await.unwrap().size(), Some((1280, 800)));
    }

    #[tokio::test]
    async fn should_ignore_half_a_remembered_window_size() {
        let pool = test_pool().await;
        db::set_setting(&pool, keys::WINDOW_WIDTH, "1280")
            .await
            .unwrap();
        let loaded = load_window(&pool).await.unwrap();
        assert_eq!(loaded.width, Some(1280));
        assert_eq!(loaded.size(), None);
    }

    // ── Devices ──────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn should_default_the_device_radio_to_ant() {
        let pool = test_pool().await;
        assert_eq!(device_radio(&pool).await.unwrap(), Transport::AntPlus);
    }

    #[tokio::test]
    async fn should_remember_the_device_radio() {
        let pool = test_pool().await;
        set_device_radio(&pool, Transport::BluetoothLe)
            .await
            .unwrap();
        assert_eq!(device_radio(&pool).await.unwrap(), Transport::BluetoothLe);
        set_device_radio(&pool, Transport::AntPlus).await.unwrap();
        assert_eq!(device_radio(&pool).await.unwrap(), Transport::AntPlus);
    }

    #[tokio::test]
    async fn should_read_an_unrecognised_device_radio_as_ant() {
        // `Transport::from_db_str` reads anything unknown as Bluetooth, which
        // here would silently take the rider's trainer away.
        let pool = test_pool().await;
        db::set_setting(&pool, keys::DEVICE_RADIO, "zigbee")
            .await
            .unwrap();
        assert_eq!(device_radio(&pool).await.unwrap(), Transport::AntPlus);
    }

    #[tokio::test]
    async fn should_keep_the_device_radio_through_a_full_data_reset() {
        let pool = test_pool().await;
        set_device_radio(&pool, Transport::BluetoothLe)
            .await
            .unwrap();
        db::reset_athlete_data(&pool, true).await.unwrap();
        assert_eq!(device_radio(&pool).await.unwrap(), Transport::BluetoothLe);
    }

    // ── FTP check-in ─────────────────────────────────────────────────────────

    #[tokio::test]
    async fn should_remember_a_check_in_snooze() {
        use crate::training::ftp_detect::Direction;
        let pool = test_pool().await;
        assert_eq!(ftp_check_in_snooze(&pool).await.unwrap(), None);
        let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 23).expect("valid date");
        let snooze = Snooze::starting(today, Direction::Hold);
        set_ftp_check_in_snooze(&pool, &snooze).await.unwrap();
        assert_eq!(ftp_check_in_snooze(&pool).await.unwrap(), Some(snooze));
    }

    #[tokio::test]
    async fn should_read_a_damaged_check_in_snooze_as_none() {
        let pool = test_pool().await;
        db::set_setting(&pool, keys::FTP_CHECK_IN_SNOOZE, "forever")
            .await
            .unwrap();
        assert_eq!(ftp_check_in_snooze(&pool).await.unwrap(), None);
    }

    #[tokio::test]
    async fn should_clear_the_check_in_snooze_with_the_athlete_data() {
        // A reset starts the rider over; a snooze from the old data must not
        // hide the new rider's first check-in.
        use crate::training::ftp_detect::Direction;
        let pool = test_pool().await;
        let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 23).expect("valid date");
        set_ftp_check_in_snooze(&pool, &Snooze::starting(today, Direction::Up))
            .await
            .unwrap();
        db::reset_athlete_data(&pool, true).await.unwrap();
        assert_eq!(ftp_check_in_snooze(&pool).await.unwrap(), None);
    }

    // ── First run and coaching context ───────────────────────────────────────

    #[tokio::test]
    async fn should_treat_a_new_database_as_a_first_run() {
        let pool = test_pool().await;
        assert!(!first_use_complete(&pool).await.unwrap());
        mark_first_use_complete(&pool).await.unwrap();
        assert!(first_use_complete(&pool).await.unwrap());
    }

    #[tokio::test]
    async fn should_round_trip_the_coaching_context() {
        let pool = test_pool().await;
        assert_eq!(coaching_context(&pool).await.unwrap(), "");

        set_coaching_context(&pool, "Masters rider, 3 rides a week.")
            .await
            .unwrap();
        assert_eq!(
            coaching_context(&pool).await.unwrap(),
            "Masters rider, 3 rides a week."
        );
    }

    // ── Keys ─────────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn should_not_let_two_settings_share_a_key() {
        let all = [
            keys::ERG_RAMP_RATE,
            keys::SIM_DIFFICULTY,
            keys::SIM_MAX_GRADIENT,
            keys::INTERVAL_CUES,
            keys::AUTO_PAUSE,
            keys::POWER_SOURCE,
            keys::CADENCE_SOURCE,
            keys::CHAINRING,
            keys::CASSETTE,
            keys::REFERENCE_COG,
            keys::INTERVALS_ATHLETE_ID,
            keys::INTERVALS_UPLOAD,
            keys::INTERVALS_SYNC,
            keys::WINDOW_WIDTH,
            keys::WINDOW_HEIGHT,
            keys::OVERLAY_WIDTH,
            keys::OVERLAY_HEIGHT,
            keys::OVERLAY_OPACITY,
            keys::OVERLAY_HINT_SEEN,
            keys::FIRST_USE_COMPLETE,
            keys::COACHING_CONTEXT,
            keys::TRAINING_PROFILE,
        ];
        let mut seen = std::collections::HashSet::new();
        for key in all {
            assert!(seen.insert(key), "duplicate settings key: {key}");
        }
    }

    #[tokio::test]
    async fn should_read_no_training_profile_before_one_is_saved() {
        let pool = test_pool().await;
        assert_eq!(training_profile(&pool).await.unwrap(), None);
    }

    #[tokio::test]
    async fn should_read_back_the_training_profile_that_was_saved() {
        let pool = test_pool().await;
        let profile = TrainingProfile {
            approach: crate::data::training_profile::Approach::Polarised,
            ..TrainingProfile::default()
        };
        set_training_profile(&pool, &profile).await.unwrap();
        assert_eq!(training_profile(&pool).await.unwrap(), Some(profile));
    }

    #[tokio::test]
    async fn should_read_a_damaged_training_profile_as_none_not_an_error() {
        // A bad row must open the wizard on defaults, not lock the rider out of
        // building a program.
        let pool = test_pool().await;
        db::set_setting(&pool, keys::TRAINING_PROFILE, "{\"goal\":")
            .await
            .unwrap();
        assert_eq!(training_profile(&pool).await.unwrap(), None);
    }

    #[tokio::test]
    async fn should_keep_settings_groups_independent() {
        // Writing one group must not disturb another — they share a table.
        let pool = test_pool().await;
        set_erg_ramp_rate(&pool, 40).await.unwrap();
        set_intervals_upload(&pool, true).await.unwrap();
        set_window_size(&pool, 1280, 800).await.unwrap();

        assert_eq!(load_training(&pool).await.unwrap().erg_ramp_rate, 40);
        assert!(load_intervals(&pool).await.unwrap().upload);
        assert_eq!(load_window(&pool).await.unwrap().size(), Some((1280, 800)));
    }

    // ── Ride overlay ─────────────────────────────────────────────────────────

    #[tokio::test]
    async fn should_default_the_overlay_when_nothing_is_stored() {
        let pool = test_pool().await;
        let s = load_overlay(&pool).await.unwrap();
        assert_eq!(s.size(), None);
        assert_eq!(s.opacity, OverlayOpacity::Solid);
        assert!(!s.hint_seen);
    }

    #[tokio::test]
    async fn should_round_trip_every_overlay_setting() {
        let pool = test_pool().await;
        set_overlay_size(&pool, 420, 300).await.unwrap();
        set_overlay_opacity(&pool, OverlayOpacity::Faint)
            .await
            .unwrap();
        mark_overlay_hint_seen(&pool).await.unwrap();

        let s = load_overlay(&pool).await.unwrap();
        assert_eq!(s.size(), Some((420, 300)));
        assert_eq!(s.opacity, OverlayOpacity::Faint);
        assert!(s.hint_seen);
    }

    #[tokio::test]
    async fn should_fall_back_to_solid_when_the_stored_opacity_is_unreadable() {
        // A hand-edited or older database must not leave the overlay invisible.
        let pool = test_pool().await;
        db::set_setting(&pool, keys::OVERLAY_OPACITY, "transparent")
            .await
            .unwrap();
        assert_eq!(
            load_overlay(&pool).await.unwrap().opacity,
            OverlayOpacity::Solid
        );
    }

    #[tokio::test]
    async fn should_not_remember_half_an_overlay_size() {
        let pool = test_pool().await;
        db::set_setting(&pool, keys::OVERLAY_WIDTH, "420")
            .await
            .unwrap();
        assert_eq!(load_overlay(&pool).await.unwrap().size(), None);
    }

    #[tokio::test]
    async fn should_keep_the_overlay_size_apart_from_the_window_size() {
        let pool = test_pool().await;
        set_window_size(&pool, 1280, 800).await.unwrap();
        set_overlay_size(&pool, 420, 300).await.unwrap();
        assert_eq!(load_window(&pool).await.unwrap().size(), Some((1280, 800)));
        assert_eq!(load_overlay(&pool).await.unwrap().size(), Some((420, 300)));
    }

    #[tokio::test]
    async fn should_store_and_read_back_the_riders_look_part_by_part() {
        let pool = test_pool().await;
        assert_eq!(rider_look(&pool).await.unwrap(), RiderLook::default());

        let look = RiderLook::default()
            .with(Part::Jersey, 1)
            .with(Part::Band, 9)
            .with(Part::HairStyle, 1);
        for part in [Part::Jersey, Part::Band, Part::HairStyle] {
            set_rider_part(&pool, &look, part).await.unwrap();
        }
        assert_eq!(rider_look(&pool).await.unwrap(), look);
        assert_eq!(workout_look(&pool).await.unwrap().rider, look);
    }

    #[tokio::test]
    async fn should_read_a_tampered_rider_key_as_todays_rider() {
        let pool = test_pool().await;
        db::set_setting(&pool, keys::RIDER_HELMET, "chrome")
            .await
            .unwrap();
        assert_eq!(rider_look(&pool).await.unwrap(), RiderLook::default());
    }
}
