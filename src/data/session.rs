use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::workout::Segment;

/// A completed or in-progress training session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: i64,
    pub workout_id: Option<i64>,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub data_points: Vec<DataPoint>,
    /// Rate of Perceived Exertion (1–10), recorded after the session ends.
    #[serde(default)]
    pub rpe: Option<u8>,
    /// The athlete's FTP at ride time — required by FTP detection to interpret
    /// compliance and zones after the profile FTP changes (docs/ftp-detection.md).
    #[serde(default)]
    pub ftp_watts: Option<u32>,
    /// Display name for the activity — the route name for a GPX ride, or a name
    /// the rider typed. `None` falls back to the linked workout's name.
    #[serde(default)]
    pub title: Option<String>,
    /// The Intervals.icu activity this ride is the same event as, once the two
    /// have been matched. Set when the ride reaches Intervals.icu by any route —
    /// uploaded by the app, or synced in from Garmin or Strava — so the ride is
    /// shown and counted once. See [`crate::data::dedupe`].
    #[serde(default)]
    pub icu_id: Option<String>,
    /// Set when the rider has said to count this ride anyway, despite what
    /// [`crate::training::integrity::check`] found in it.
    ///
    /// Defaulted on read: rides recorded before the check existed carry no such
    /// flag, and a missing one means "never dismissed", not "unreadable".
    #[serde(default)]
    pub integrity_dismissed: bool,
    /// Set when this ride was an FTP test rather than training.
    ///
    /// Stamped by the engine from [`crate::data::workout::Workout::is_ramp_test`]
    /// when the ride is set up, so it records what the ride *was* even if the
    /// workout is later renamed or deleted. FTP detection skips these rides
    /// entirely — a test is designed to end in failure, and counting it as
    /// evidence would read a successful test as a reason to ease FTP. See
    /// [`crate::training::ftp_detect::session_evidence`].
    ///
    /// Defaulted on read: rides recorded before the flag existed carry none,
    /// and a missing one means "ordinary ride", which is what they all were.
    #[serde(default)]
    pub is_ftp_test: bool,
    /// The saved route this ride was on, if it was on one — what its ghost
    /// is looked up by.
    #[serde(default)]
    pub route_id: Option<i64>,
    /// Set when the rider's own effort set the ride's speed throughout:
    /// SIM physics or a speed sensor, never ERG emulation's nominal pace.
    /// Only such a ride can be raced as a ghost.
    #[serde(default)]
    pub rider_driven: bool,
}

impl Session {
    pub fn new(workout_id: Option<i64>) -> Self {
        Self {
            id: 0,
            workout_id,
            started_at: Utc::now(),
            ended_at: None,
            data_points: Vec::new(),
            rpe: None,
            ftp_watts: None,
            title: None,
            icu_id: None,
            integrity_dismissed: false,
            is_ftp_test: false,
            route_id: None,
            rider_driven: false,
        }
    }

    /// Whether the figures derived from this ride may be counted.
    ///
    /// False for a ride whose recording came apart in a way that makes its own
    /// numbers describe something other than what the rider did — unless the
    /// rider has looked at what was found and said to count it anyway. See
    /// [`crate::training::integrity`] for what is checked and why.
    pub fn numbers_are_trusted(&self) -> bool {
        self.integrity_dismissed || crate::training::integrity::check(self).is_trusted()
    }

    pub fn duration_secs(&self) -> u64 {
        let end = self.ended_at.unwrap_or_else(Utc::now);
        (end - self.started_at).num_seconds().max(0) as u64
    }

    pub fn kilojoules(&self) -> f32 {
        let avg_watts = self.average_power().unwrap_or(0.0);
        avg_watts * self.duration_secs() as f32 / 1000.0
    }

    pub fn average_power(&self) -> Option<f32> {
        let readings: Vec<f32> = self
            .data_points
            .iter()
            .filter_map(|p| p.power_watts)
            .map(|w| w as f32)
            .collect();
        if readings.is_empty() {
            None
        } else {
            Some(readings.iter().sum::<f32>() / readings.len() as f32)
        }
    }

    /// Mean of a per-second field over the points where it was recorded.
    fn average_of(&self, f: impl Fn(&DataPoint) -> Option<u32>) -> Option<f32> {
        let values: Vec<f32> = self
            .data_points
            .iter()
            .filter_map(&f)
            .map(|v| v as f32)
            .collect();
        if values.is_empty() {
            None
        } else {
            Some(values.iter().sum::<f32>() / values.len() as f32)
        }
    }

    /// Average heart rate in bpm, over the seconds a monitor was reporting.
    pub fn average_hr(&self) -> Option<f32> {
        self.average_of(|p| p.heart_rate_bpm)
    }

    /// Peak heart rate in bpm.
    pub fn max_hr(&self) -> Option<u32> {
        self.data_points
            .iter()
            .filter_map(|p| p.heart_rate_bpm)
            .max()
    }

    /// Average cadence in rpm, counting only the seconds the rider was pedalling —
    /// coasting zeros would otherwise drag the figure down misleadingly.
    pub fn average_cadence(&self) -> Option<f32> {
        self.average_of(|p| p.cadence_rpm.filter(|&c| c > 0))
    }

    /// Peak power in watts.
    pub fn max_power(&self) -> Option<u32> {
        self.data_points.iter().filter_map(|p| p.power_watts).max()
    }

    /// Distance covered in metres, integrating the per-second speed.
    pub fn distance_m(&self) -> f32 {
        self.data_points
            .iter()
            .filter_map(|p| p.speed_kmh)
            .map(|kmh| kmh / 3.6)
            .sum()
    }

    /// Total elevation gain in metres — the sum of the positive altitude changes.
    ///
    /// Rises below `MIN_CLIMB_STEP_M` are treated as noise and ignored, so a
    /// jittery altitude trace does not accumulate phantom metres.
    pub fn elevation_gain_m(&self) -> Option<f32> {
        const MIN_CLIMB_STEP_M: f32 = 0.5;
        let alts: Vec<f32> = self
            .data_points
            .iter()
            .filter_map(|p| p.altitude_m)
            .collect();
        if alts.len() < 2 {
            return None;
        }
        let mut gain = 0.0;
        let mut reference = alts[0];
        for &a in &alts[1..] {
            let delta = a - reference;
            if delta >= MIN_CLIMB_STEP_M {
                gain += delta;
                reference = a;
            } else if delta < 0.0 {
                reference = a;
            }
        }
        Some(gain)
    }

    /// Total elevation loss in metres — the sum of the negative altitude changes,
    /// with the same noise floor as [`Session::elevation_gain_m`].
    pub fn elevation_loss_m(&self) -> Option<f32> {
        const MIN_DESCENT_STEP_M: f32 = 0.5;
        let alts: Vec<f32> = self
            .data_points
            .iter()
            .filter_map(|p| p.altitude_m)
            .collect();
        if alts.len() < 2 {
            return None;
        }
        let mut loss = 0.0;
        let mut reference = alts[0];
        for &a in &alts[1..] {
            let delta = reference - a;
            if delta >= MIN_DESCENT_STEP_M {
                loss += delta;
                reference = a;
            } else if delta < 0.0 {
                reference = a;
            }
        }
        Some(loss)
    }

    /// Peak speed in km/h.
    pub fn max_speed_kmh(&self) -> Option<f32> {
        self.data_points
            .iter()
            .filter_map(|p| p.speed_kmh)
            .filter(|s| s.is_finite())
            .fold(None, |acc: Option<f32>, s| {
                Some(acc.map_or(s, |m| m.max(s)))
            })
    }

    /// The FTP a ride should be scored against: the one stamped at ride time,
    /// falling back to `fallback_ftp` for rides recorded before the stamp
    /// existed (see docs/ftp-detection.md §2).
    ///
    /// Scoring a past ride against the *current* profile FTP would make its TSS
    /// and zones shift retroactively every time the rider's FTP changes, which
    /// also corrupts the detector's 28-day evidence window.
    fn scoring_ftp(&self, fallback_ftp: u32) -> u32 {
        self.ftp_watts.unwrap_or(fallback_ftp)
    }

    /// Seconds spent in each Coggan power zone Z1–Z7, indexed Z1 = 0.
    ///
    /// `fallback_ftp` is used only when the session carries no stamped FTP.
    pub fn time_in_zones(&self, fallback_ftp: u32) -> [u32; 7] {
        let ftp = self.scoring_ftp(fallback_ftp);
        let mut zones = [0u32; 7];
        for p in &self.data_points {
            if let Some(w) = p.power_watts {
                zones[crate::data::athlete::power_zone_index(w, ftp)] += 1;
            }
        }
        zones
    }

    /// Normalised Power — 30s rolling average → 4th power → mean → 4th root.
    pub fn normalised_power(&self) -> Option<f32> {
        let powers: Vec<f32> = self
            .data_points
            .iter()
            .filter_map(|p| p.power_watts)
            .map(|w| w as f32)
            .collect();
        if powers.len() < 30 {
            return None;
        }
        // Accumulated in f64: a rolling average near 300 W raised to the fourth
        // is ~8×10⁹, and summing thousands of those in f32 — 24 bits of mantissa
        // — starts dropping the low-order bits of each addend once the running
        // total outgrows them. The inputs and the result stay f32; only the
        // arithmetic in between is widened.
        let rolling: Vec<f64> = powers
            .windows(30)
            .map(|w| w.iter().map(|&p| p as f64).sum::<f64>() / 30.0)
            .collect();
        let mean_fourth: f64 =
            rolling.iter().map(|p| p.powi(4)).sum::<f64>() / rolling.len() as f64;
        Some(mean_fourth.powf(0.25) as f32)
    }

    /// Peak average power over a rolling window of `duration_secs` consecutive data points.
    pub fn peak_power_for_duration(&self, duration_secs: usize) -> Option<u32> {
        let powers: Vec<u32> = self
            .data_points
            .iter()
            .filter_map(|p| p.power_watts)
            .collect();
        if powers.len() < duration_secs {
            return None;
        }
        powers
            .windows(duration_secs)
            .map(|w| w.iter().sum::<u32>() / duration_secs as u32)
            .max()
    }

    /// Training Stress Score.
    ///
    /// `fallback_ftp` is used only when the session carries no stamped FTP.
    pub fn tss(&self, fallback_ftp: u32) -> Option<f32> {
        let ftp = self.scoring_ftp(fallback_ftp);
        let np = self.normalised_power()?;
        let if_ = np / ftp as f32;
        let hours = self.duration_secs() as f32 / 3600.0;
        Some(if_.powi(2) * hours * 100.0)
    }
}

/// One data point recorded approximately once per second.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataPoint {
    pub elapsed_secs: u32,
    pub power_watts: Option<u32>,
    /// The workout target in force at this second (`None` outside structured
    /// workouts, e.g. route rides and imported files). Recorded for FTP
    /// detection — see docs/ftp-detection.md.
    #[serde(default)]
    pub target_watts: Option<u32>,
    pub heart_rate_bpm: Option<u32>,
    pub cadence_rpm: Option<u32>,
    pub speed_kmh: Option<f32>,
    /// WGS-84 latitude in degrees. Present only for GPS activities.
    #[serde(default)]
    pub lat: Option<f64>,
    /// WGS-84 longitude in degrees. Present only for GPS activities.
    #[serde(default)]
    pub lng: Option<f64>,
    /// Altitude in metres above sea level. Present only for GPS activities.
    #[serde(default)]
    pub altitude_m: Option<f32>,
}

/// Per-segment stats computed from session data vs. the structured workout plan.
#[derive(Debug, Clone)]
pub struct IntervalStats {
    pub label: String,
    /// Mid-point target watts (average of power_low and power_high at FTP).
    pub target_watts: u32,
    /// Measured average watts for the segment (None if no power data).
    pub avg_watts: Option<f32>,
    /// Seconds within ±10 % of target (out of the segment's duration).
    pub seconds_on_target: u32,
    pub duration_secs: u32,
    /// Segment has a target above 55 % FTP and is counted for compliance.
    pub is_active: bool,
}

impl Session {
    /// The mean target recorded over `[from_secs, to_secs)`, or `None` when the
    /// ride recorded no target there.
    ///
    /// Prefer this over reconstructing a target from the workout: what was
    /// recorded is what the trainer was actually asked for, which accounts for
    /// the intensity dial and follows a ramp segment second by second instead of
    /// flattening it to its mid-point. Rides recorded before target capture
    /// shipped have nothing here, hence the `Option`.
    pub fn mean_recorded_target(&self, from_secs: u32, to_secs: u32) -> Option<u32> {
        let targets: Vec<u32> = self
            .data_points
            .iter()
            .filter(|dp| dp.elapsed_secs >= from_secs && dp.elapsed_secs < to_secs)
            .filter_map(|dp| dp.target_watts)
            .collect();
        if targets.is_empty() {
            return None;
        }
        Some(targets.iter().sum::<u32>() / targets.len() as u32)
    }

    /// Per-segment stats against the structured workout plan.
    ///
    /// Targets come from what the ride recorded where it has them, falling back
    /// to reconstruction from the FTP the ride was executed at. `fallback_ftp` is
    /// used only when the session carries no stamped FTP.
    pub fn interval_analysis(&self, segments: &[Segment], fallback_ftp: u32) -> Vec<IntervalStats> {
        let ftp = self.scoring_ftp(fallback_ftp);
        let mut stats = Vec::with_capacity(segments.len());
        let mut seg_start = 0u32;

        for (i, seg) in segments.iter().enumerate() {
            let seg_end = seg_start + seg.duration_secs;
            let mid_pct = (seg.power_low_pct + seg.power_high_pct) / 2.0;
            let target_watts = self
                .mean_recorded_target(seg_start, seg_end)
                .unwrap_or_else(|| (mid_pct / 100.0 * ftp as f32) as u32);
            // Whether a segment counts for compliance stays a property of the
            // plan: a threshold interval ridden at 90 % is still a hard segment.
            let is_active = mid_pct > 55.0;

            let powers: Vec<u32> = self
                .data_points
                .iter()
                .filter(|dp| dp.elapsed_secs >= seg_start && dp.elapsed_secs < seg_end)
                .filter_map(|dp| dp.power_watts)
                .collect();

            let avg_watts = if powers.is_empty() {
                None
            } else {
                Some(powers.iter().sum::<u32>() as f32 / powers.len() as f32)
            };

            let seconds_on_target = if target_watts == 0 {
                0
            } else {
                let lo = (target_watts as f32 * 0.90) as u32;
                let hi = (target_watts as f32 * 1.10) as u32;
                powers.iter().filter(|&&w| w >= lo && w <= hi).count() as u32
            };

            stats.push(IntervalStats {
                label: seg
                    .label
                    .clone()
                    .unwrap_or_else(|| format!("Segment {}", i + 1)),
                target_watts,
                avg_watts,
                seconds_on_target,
                duration_secs: seg.duration_secs,
                is_active,
            });

            seg_start = seg_end;
        }

        stats
    }

    /// Percentage of active-segment seconds that were within ±10 % of target power.
    /// Returns `None` when the workout has no active segments or no power data.
    ///
    /// `fallback_ftp` is used only when the session carries no stamped FTP.
    pub fn compliance_pct(&self, segments: &[Segment], fallback_ftp: u32) -> Option<u8> {
        // interval_analysis applies the stamped-FTP fallback itself.
        let stats = self.interval_analysis(segments, fallback_ftp);
        let active: Vec<&IntervalStats> = stats.iter().filter(|s| s.is_active).collect();
        if active.is_empty() {
            return None;
        }
        let total: u32 = active.iter().map(|s| s.duration_secs).sum();
        if total == 0 {
            return None;
        }
        let on_target: u32 = active.iter().map(|s| s.seconds_on_target).sum();
        Some(((on_target * 100) / total).min(100) as u8)
    }
}

/// Real-time sensor readings broadcast from the Device Manager to the UI.
#[derive(Debug, Clone, Default)]
pub struct LiveReadings {
    pub power_watts: Option<u32>,
    pub heart_rate_bpm: Option<u32>,
    pub cadence_rpm: Option<u32>,
    pub speed_kmh: Option<f32>,
    pub resistance_target_watts: Option<u32>,
    /// Which radio carried this reading. Defaults to BLE, so only ANT+ sources
    /// need to say so.
    pub source: ReadingSource,
    /// The trainer reported this, rather than a sensor of its own. The trainer is
    /// the source of record (the rider's choice, 2026-12-17): pedals beside it made the
    /// power jump, and its own cadence is steadied in `devices::trainers::d500::TrainerCadence`.
    pub from_trainer: bool,
    /// The power meter's last few seconds averaged, for the screen only. Set by
    /// [`ReadingsTracker::current`] while the rider's own power meter is the source;
    /// recordings always take `power_watts`. Read it through [`Self::shown_power`].
    pub averaged_power_watts: Option<u32>,
}

impl LiveReadings {
    /// The power to put on screen: the average where there is one, else the reading.
    pub fn shown_power(&self) -> Option<u32> {
        self.averaged_power_watts.or(self.power_watts)
    }
}

/// Where the rider wants one reading to come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DataSource {
    /// The trainer's own figure (the rider's choice, 2026-12-17).
    #[default]
    Trainer,
    /// A sensor of the rider's own: the power meter, or whichever crank sensor is connected.
    Sensor,
}

impl DataSource {
    /// Every choice, in the order Preferences lists them.
    pub const CHOICES: [DataSource; 2] = [DataSource::Trainer, DataSource::Sensor];

    /// The name stored in the settings table.
    pub fn key(self) -> &'static str {
        match self {
            DataSource::Trainer => "trainer",
            DataSource::Sensor => "sensor",
        }
    }

    /// The choice stored as `key`; `None` for anything else.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::CHOICES.into_iter().find(|c| c.key() == key)
    }
}

/// The rider's choice of source for the two readings a trainer and a sensor both send.
///
/// Speed is only ever the trainer's, and a strap's heart rate fills in by itself, so
/// neither has a choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SensorChoice {
    pub power: DataSource,
    pub cadence: DataSource,
}

/// Which radio a reading arrived over.
///
/// ANT+ is preferred wherever it is available: it is a broadcast protocol with no
/// connection to lose, so it does not suffer the notification stalls BLE is prone
/// to on a busy adapter. Anything not explicitly ANT+ is treated as the fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadingSource {
    /// Bluetooth LE, or a source that did not say.
    #[default]
    Ble,
    Ant,
}

/// How long a sensor value stays usable after it last arrived.
///
/// Heart-rate straps and trainers transmit at roughly 1 Hz, so ten seconds of
/// silence means the sensor has stopped — not that the rider's heart rate has
/// been perfectly constant.
pub const SENSOR_TIMEOUT: Duration = Duration::from_secs(10);

/// How much of the power meter's past the on-screen figure averages, as a head unit does.
pub const SHOWN_POWER_WINDOW: Duration = Duration::from_secs(3);

/// How long the power meter must have said 0 W before a further 0 is believed. The Assiomas
/// drop to 0 for a single packet mid-effort, one packet a second, so this is the second zero
/// in a row, with jitter allowed.
pub const METER_ZERO_CONFIRM: Duration = Duration::from_millis(800);

/// How long a lone 0 W is carried over when no packet follows to settle it. More than a
/// packet's interval, so that a tick landing between two packets does not record the drop.
pub const METER_ZERO_SILENCE: Duration = Duration::from_secs(2);

/// The latest value from each sensor, with the time it arrived.
///
/// Sensors report independently and at different rates, so readings have to be
/// merged field by field rather than wholesale. But a merged value must not
/// outlive its sensor: a strap that drops mid-ride would otherwise have its last
/// reading displayed and recorded once a second for the rest of the ride,
/// fabricating a flat trace that never happened. Each field is therefore kept
/// with its arrival time and expires after [`SENSOR_TIMEOUT`].
#[derive(Debug, Default, Clone)]
pub struct ReadingsTracker {
    choice: SensorChoice,
    /// When the trainer last sent anything at all.
    trainer_heard: Option<Instant>,
    /// When the power meter's current, not yet believed, run of zeros began.
    meter_zero_since: Option<Instant>,
    /// The power meter's readings of the last [`SHOWN_POWER_WINDOW`], while it is the source.
    meter_recent: VecDeque<(Instant, u32)>,
    power: Option<Sample<u32>>,
    heart_rate: Option<Sample<u32>>,
    cadence: Option<Sample<u32>>,
    speed: Option<Sample<f32>>,
    resistance_target: Option<Sample<u32>>,
}

/// One sensor value, with when it arrived and which radio carried it.
#[derive(Debug, Clone, Copy)]
struct Sample<T> {
    value: T,
    at: Instant,
    source: ReadingSource,
    from_trainer: bool,
}

impl<T: Copy> Sample<T> {
    fn is_fresh(&self, now: Instant) -> bool {
        now.duration_since(self.at) < SENSOR_TIMEOUT
    }
}

/// Should an incoming reading replace what is already held for a field?
///
/// The source the rider prefers for the field outranks the other, on whatever radio either
/// is, for as long as it is live. That is the trainer unless Preferences says otherwise:
/// its power over the pedals', its cadence over a crank sensor's. The other source fills
/// only what the preferred one does not send, such as heart rate on the D500 or cadence on
/// the Drivo, and takes over if it goes quiet.
///
/// One exception sits upstream of this: on ANT+, the FE-C reader (`devices/ant.rs`) drops
/// the trainer's cadence once a crank sensor reports, so there the sensor's cadence wins.
/// That rule was written for the Drivo, which sends a cadence of 0; the D500 is ridden
/// over Bluetooth.
///
/// Between two alike, ANT+ always wins. A BLE reading is only taken when no ANT+ reading for that
/// field is still live, so a dual-band sensor is read over ANT+ while BLE quietly
/// takes over if ANT+ stops — and a sensor that only speaks BLE, such as the
/// cadence this trainer does not broadcast over ANT+, keeps working as before.
fn should_replace<T: Copy>(
    held: &Option<Sample<T>>,
    incoming: ReadingSource,
    from_trainer: bool,
    preferred: DataSource,
    now: Instant,
) -> bool {
    let Some(held) = held.filter(|held| held.is_fresh(now)) else {
        return true;
    };
    if held.from_trainer != from_trainer {
        return from_trainer == (preferred == DataSource::Trainer);
    }
    held.source != ReadingSource::Ant || incoming == ReadingSource::Ant
}

/// Store `value` in `field` if [`should_replace`] lets it. Says whether it did.
fn merge_field<T: Copy>(
    field: &mut Option<Sample<T>>,
    value: Option<T>,
    source: ReadingSource,
    from_trainer: bool,
    preferred: DataSource,
    now: Instant,
) -> bool {
    let Some(value) = value else {
        return false;
    };
    if !should_replace(field, source, from_trainer, preferred, now) {
        return false;
    }
    *field = Some(Sample {
        value,
        at: now,
        source,
        from_trainer,
    });
    true
}

impl ReadingsTracker {
    /// Take power and cadence from where the rider wants them, from the next reading on.
    /// Applies to a ride already under way.
    pub fn set_choice(&mut self, choice: SensorChoice) {
        self.choice = choice;
        self.meter_zero_since = None;
        self.meter_recent.clear();
    }

    /// Record whichever fields `incoming` carries, stamped with `now`, subject to
    /// the preferences in [`should_replace`].
    pub fn merge(&mut self, incoming: LiveReadings, now: Instant) {
        let source = incoming.source;
        let from_trainer = incoming.from_trainer;
        if from_trainer {
            self.trainer_heard = Some(now);
        }
        let choice = self.choice;
        let trainer = DataSource::Trainer;

        let before = self.power;
        if merge_field(
            &mut self.power,
            incoming.power_watts,
            source,
            from_trainer,
            choice.power,
            now,
        ) {
            self.settle_meter_power(before, now);
        }
        merge_field(
            &mut self.heart_rate,
            incoming.heart_rate_bpm,
            source,
            from_trainer,
            trainer,
            now,
        );
        merge_field(
            &mut self.cadence,
            incoming.cadence_rpm,
            source,
            from_trainer,
            choice.cadence,
            now,
        );
        merge_field(
            &mut self.speed,
            incoming.speed_kmh,
            source,
            from_trainer,
            trainer,
            now,
        );
        merge_field(
            &mut self.resistance_target,
            incoming.resistance_target_watts,
            source,
            from_trainer,
            trainer,
            now,
        );
    }

    /// Carry the last power over a lone 0 W from the power meter, and keep its recent
    /// readings for the on-screen average. Does nothing unless the meter is both the
    /// rider's choice and where the power just stored came from. `before` is what was held
    /// until then.
    fn settle_meter_power(&mut self, before: Option<Sample<u32>>, now: Instant) {
        let Some(held) = self.power.as_mut() else {
            return;
        };
        if self.choice.power == DataSource::Trainer || held.from_trainer {
            self.meter_zero_since = None;
            self.meter_recent.clear();
            return;
        }
        let last = before
            .filter(|b| !b.from_trainer && b.is_fresh(now) && b.value > 0)
            .map(|b| b.value);
        match last {
            Some(last) if held.value == 0 => {
                let since = *self.meter_zero_since.get_or_insert(now);
                if now.saturating_duration_since(since) < METER_ZERO_CONFIRM {
                    held.value = last;
                } else {
                    self.meter_zero_since = None;
                }
            }
            _ => self.meter_zero_since = None,
        }
        self.meter_recent.push_back((now, held.value));
        while self
            .meter_recent
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) >= SHOWN_POWER_WINDOW)
        {
            self.meter_recent.pop_front();
        }
    }

    /// The mean of the power meter's readings still inside [`SHOWN_POWER_WINDOW`].
    fn meter_average(&self, now: Instant) -> Option<u32> {
        let (sum, count) = self
            .meter_recent
            .iter()
            .filter(|(at, _)| now.saturating_duration_since(*at) < SHOWN_POWER_WINDOW)
            .fold((0u64, 0u64), |(sum, n), (_, w)| {
                (sum + u64::from(*w), n + 1)
            });
        // Rounded to the nearest watt; a mean of u32s fits a u32.
        (count > 0).then(|| ((sum + count / 2) / count) as u32)
    }

    /// The readings still considered live at `now`. Fields whose sensor has gone
    /// quiet come back as `None`, so they are neither shown nor recorded.
    pub fn current(&self, now: Instant) -> LiveReadings {
        fn fresh<T: Copy>(field: Option<Sample<T>>, now: Instant) -> Option<T> {
            field.filter(|s| s.is_fresh(now)).map(|s| s.value)
        }
        // A lone 0 W that nothing followed: the meter stopped with the rider.
        let gone_quiet_on_zero = self
            .meter_zero_since
            .is_some_and(|since| now.saturating_duration_since(since) >= METER_ZERO_SILENCE);
        let power = fresh(self.power, now);
        let (power_watts, averaged_power_watts) = if gone_quiet_on_zero {
            (power.map(|_| 0), None)
        } else {
            (power, power.and_then(|_| self.meter_average(now)))
        };
        LiveReadings {
            power_watts,
            averaged_power_watts,
            heart_rate_bpm: fresh(self.heart_rate, now),
            cadence_rpm: fresh(self.cadence, now),
            speed_kmh: fresh(self.speed, now),
            resistance_target_watts: fresh(self.resistance_target, now),
            // The merged view is a blend of whatever is live; the per-field source
            // has already done its work in `merge`.
            source: ReadingSource::default(),
            from_trainer: false,
        }
    }

    /// Names of the sensors that have a value but have gone quiet — for logging a
    /// dropout once, rather than silently showing a dash.
    ///
    /// A silent trainer is named as such, in place of the values it supplied: with pedals
    /// and a cadence sensor filling in, "speed" alone would hide that nothing controls the
    /// resistance any more.
    pub fn stale_sensors(&self, now: Instant) -> Vec<&'static str> {
        let trainer_lost = self
            .trainer_heard
            .is_some_and(|at| now.saturating_duration_since(at) >= SENSOR_TIMEOUT);
        fn state<T: Copy>(field: Option<Sample<T>>, now: Instant) -> (bool, bool) {
            field.map_or((false, false), |s| (!s.is_fresh(now), s.from_trainer))
        }
        let mut names = Vec::new();
        if trainer_lost {
            names.push("trainer");
        }
        for (name, (stale, from_trainer)) in [
            ("power", state(self.power, now)),
            ("heart rate", state(self.heart_rate, now)),
            ("cadence", state(self.cadence, now)),
            ("speed", state(self.speed, now)),
        ] {
            if stale && !(trainer_lost && from_trainer) {
                names.push(name);
            }
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── A lost trainer ──────────────────────────────────────────────────────

    fn trainer_row() -> LiveReadings {
        LiveReadings {
            power_watts: Some(175),
            cadence_rpm: Some(92),
            speed_kmh: Some(28.0),
            from_trainer: true,
            ..Default::default()
        }
    }

    #[test]
    fn should_name_the_trainer_when_pedals_and_a_cadence_sensor_fill_in_for_it() {
        // Session 30, 21 December 2026: the banner said only that speed had dropped out.
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(trainer_row(), start);
        let just_short = start + SENSOR_TIMEOUT - Duration::from_millis(1);
        assert!(t.stale_sensors(just_short).is_empty());
        let lost = start + SENSOR_TIMEOUT;
        t.merge(
            LiveReadings {
                power_watts: Some(170),
                cadence_rpm: Some(92),
                ..Default::default()
            },
            lost,
        );
        assert_eq!(t.stale_sensors(lost), vec!["trainer"]);
        t.merge(trainer_row(), lost);
        assert!(t.stale_sensors(lost).is_empty());
    }

    #[test]
    fn should_name_a_lost_strap_beside_a_lost_trainer() {
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(hr_only(140), start);
        t.merge(trainer_row(), start);
        assert_eq!(
            t.stale_sensors(start + SENSOR_TIMEOUT),
            vec!["trainer", "heart rate"]
        );
    }

    // ── Sensor staleness ────────────────────────────────────────────────────
    // Regression cover for a ride that recorded 94 bpm in all 5086 data points
    // because the strap sent one value and then went quiet.

    fn hr_only(bpm: u32) -> LiveReadings {
        LiveReadings {
            heart_rate_bpm: Some(bpm),
            ..Default::default()
        }
    }

    #[test]
    fn should_report_a_reading_that_just_arrived() {
        let now = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(hr_only(140), now);
        assert_eq!(t.current(now).heart_rate_bpm, Some(140));
    }

    #[test]
    fn should_drop_a_reading_once_its_sensor_goes_quiet() {
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(hr_only(94), start);

        let still_live = start + SENSOR_TIMEOUT - Duration::from_millis(1);
        assert_eq!(t.current(still_live).heart_rate_bpm, Some(94));

        let expired = start + SENSOR_TIMEOUT;
        assert_eq!(
            t.current(expired).heart_rate_bpm,
            None,
            "a silent strap must not keep reporting its last value"
        );
        assert_eq!(t.stale_sensors(expired), vec!["heart rate"]);
    }

    #[test]
    fn should_keep_live_fields_when_another_sensor_drops() {
        // The trainer keeps transmitting while the strap dies — power must survive.
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(hr_only(94), start);

        let later = start + SENSOR_TIMEOUT + Duration::from_secs(5);
        t.merge(
            LiveReadings {
                power_watts: Some(210),
                ..Default::default()
            },
            later,
        );

        let live = t.current(later);
        assert_eq!(live.power_watts, Some(210));
        assert_eq!(live.heart_rate_bpm, None);
    }

    #[test]
    fn should_revive_a_sensor_that_starts_reporting_again() {
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(hr_only(94), start);
        let gap = start + SENSOR_TIMEOUT + Duration::from_secs(30);
        assert_eq!(t.current(gap).heart_rate_bpm, None);

        t.merge(hr_only(132), gap);
        assert_eq!(t.current(gap).heart_rate_bpm, Some(132));
        assert!(t.stale_sensors(gap).is_empty());
    }

    // ── ANT+ preference ─────────────────────────────────────────────────────

    fn hr_from(bpm: u32, source: ReadingSource) -> LiveReadings {
        LiveReadings {
            heart_rate_bpm: Some(bpm),
            source,
            ..Default::default()
        }
    }

    #[test]
    fn should_prefer_ant_over_ble_for_the_same_sensor() {
        let now = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(hr_from(150, ReadingSource::Ant), now);
        t.merge(hr_from(94, ReadingSource::Ble), now);
        assert_eq!(
            t.current(now).heart_rate_bpm,
            Some(150),
            "a live ANT+ reading must not be overwritten by BLE"
        );
    }

    #[test]
    fn should_use_ble_when_ant_offers_nothing() {
        // The trainer broadcasts no cadence over ANT+, so BLE has to serve it.
        let now = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(
            LiveReadings {
                cadence_rpm: Some(88),
                source: ReadingSource::Ble,
                ..Default::default()
            },
            now,
        );
        assert_eq!(t.current(now).cadence_rpm, Some(88));
    }

    fn cadence_from(rpm: u32, source: ReadingSource, from_trainer: bool) -> LiveReadings {
        LiveReadings {
            cadence_rpm: Some(rpm),
            source,
            from_trainer,
            ..Default::default()
        }
    }

    #[test]
    fn should_prefer_the_trainers_cadence_over_a_crank_sensor() {
        // The rider's choice (2026-12-17): the trainer is the source of record.
        let now = Instant::now();
        for trainer_radio in [ReadingSource::Ble, ReadingSource::Ant] {
            let mut t = ReadingsTracker::default();
            t.merge(cadence_from(88, ReadingSource::Ble, false), now);
            assert_eq!(t.current(now).cadence_rpm, Some(88));
            t.merge(cadence_from(92, trainer_radio, true), now);
            assert_eq!(t.current(now).cadence_rpm, Some(92));
            t.merge(cadence_from(80, ReadingSource::Ble, false), now);
            assert_eq!(t.current(now).cadence_rpm, Some(92));
        }
    }

    #[test]
    fn should_prefer_the_trainers_power_over_the_pedals() {
        // Pedals beside the D500 made the power readout jump (2026-12-17).
        let power_from = |watts, from_trainer| LiveReadings {
            power_watts: Some(watts),
            from_trainer,
            ..Default::default()
        };
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(power_from(158, false), start);
        assert_eq!(t.current(start).power_watts, Some(158));
        t.merge(power_from(170, true), start);
        t.merge(power_from(158, false), start);
        assert_eq!(t.current(start).power_watts, Some(170));
        // The trainer at rest says 0, which is a reading, not silence.
        t.merge(power_from(0, true), start);
        t.merge(power_from(170, false), start);
        assert_eq!(t.current(start).power_watts, Some(0));
        // Trainer gone: the pedals' power is better than none.
        let after = start + SENSOR_TIMEOUT;
        t.merge(power_from(171, false), after);
        assert_eq!(t.current(after).power_watts, Some(171));
    }

    // ── The rider's choice of source ────────────────────────────────────────

    fn power_from(watts: u32, from_trainer: bool) -> LiveReadings {
        LiveReadings {
            power_watts: Some(watts),
            from_trainer,
            ..Default::default()
        }
    }

    /// A tracker taking power and cadence from the rider's own sensors.
    fn sensors_first() -> ReadingsTracker {
        let mut t = ReadingsTracker::default();
        t.set_choice(SensorChoice {
            power: DataSource::Sensor,
            cadence: DataSource::Sensor,
        });
        t
    }

    #[test]
    fn should_take_each_reading_from_the_source_chosen_for_it() {
        use DataSource::{Sensor, Trainer};
        let now = Instant::now();
        for (power, cadence, watts, rpm) in [
            (Trainer, Trainer, 170, 92),
            (Trainer, Sensor, 170, 80),
            (Sensor, Trainer, 158, 92),
            (Sensor, Sensor, 158, 80),
        ] {
            let trainer = LiveReadings {
                cadence_rpm: Some(92),
                ..power_from(170, true)
            };
            let pedals = LiveReadings {
                cadence_rpm: Some(80),
                ..power_from(158, false)
            };
            // Whichever speaks last, the choice holds.
            for order in [[&trainer, &pedals], [&pedals, &trainer]] {
                let mut t = ReadingsTracker::default();
                t.set_choice(SensorChoice { power, cadence });
                for r in order {
                    t.merge(r.clone(), now);
                }
                let live = t.current(now);
                assert_eq!(live.power_watts, Some(watts), "{power:?}/{cadence:?}");
                assert_eq!(live.cadence_rpm, Some(rpm), "{power:?}/{cadence:?}");
            }
        }
    }

    #[test]
    fn should_stand_the_trainer_in_only_while_the_chosen_meter_is_quiet() {
        let start = Instant::now();
        let mut t = sensors_first();
        t.merge(power_from(158, false), start);
        let before = start + SENSOR_TIMEOUT - Duration::from_millis(1);
        t.merge(power_from(170, true), before);
        assert_eq!(t.current(before).power_watts, Some(158));
        let after = start + SENSOR_TIMEOUT;
        t.merge(power_from(171, true), after);
        assert_eq!(t.current(after).power_watts, Some(171));
        // The trainer's own figure is shown as it is.
        assert_eq!(t.current(after).shown_power(), Some(171));
        // And the meter has it back with its first reading.
        t.merge(power_from(160, false), after);
        assert_eq!(t.current(after).power_watts, Some(160));
    }

    #[test]
    fn should_leave_heart_rate_and_speed_out_of_the_choice() {
        let now = Instant::now();
        let mut t = sensors_first();
        let reading = |bpm, kmh, from_trainer| LiveReadings {
            heart_rate_bpm: Some(bpm),
            speed_kmh: Some(kmh),
            from_trainer,
            ..Default::default()
        };
        t.merge(reading(140, 30.0, true), now);
        t.merge(reading(150, 40.0, false), now);
        assert_eq!(t.current(now).heart_rate_bpm, Some(140));
        assert_eq!(t.current(now).speed_kmh, Some(30.0));
    }

    #[test]
    fn should_carry_the_last_power_over_a_lone_zero_from_the_meter() {
        let start = Instant::now();
        let mut t = sensors_first();
        let mut recorded = Vec::new();
        for (s, watts) in [200, 0, 210, 0, 190].into_iter().enumerate() {
            let at = start + Duration::from_secs(s as u64);
            t.merge(power_from(watts, false), at);
            recorded.push(t.current(at).power_watts.unwrap());
        }
        assert_eq!(recorded, vec![200, 200, 210, 210, 190]);
    }

    #[test]
    fn should_believe_the_meters_zero_at_the_confirm_time_and_not_before() {
        let start = Instant::now();
        let mut t = sensors_first();
        t.merge(power_from(200, false), start);
        t.merge(power_from(0, false), start);
        let short = start + METER_ZERO_CONFIRM - Duration::from_millis(1);
        t.merge(power_from(0, false), short);
        assert_eq!(t.current(short).power_watts, Some(200));
        let confirmed = start + METER_ZERO_CONFIRM;
        t.merge(power_from(0, false), confirmed);
        assert_eq!(t.current(confirmed).power_watts, Some(0));
        // Once stopped, every further zero is a zero at once.
        let later = confirmed + Duration::from_secs(1);
        t.merge(power_from(0, false), later);
        assert_eq!(t.current(later).power_watts, Some(0));
    }

    #[test]
    fn should_read_zero_when_the_meter_goes_quiet_on_a_zero() {
        let start = Instant::now();
        let mut t = sensors_first();
        t.merge(power_from(200, false), start);
        t.merge(power_from(0, false), start);
        let before = start + METER_ZERO_SILENCE - Duration::from_millis(1);
        assert_eq!(t.current(before).power_watts, Some(200));
        let live = t.current(start + METER_ZERO_SILENCE);
        assert_eq!(live.power_watts, Some(0));
        assert_eq!(live.shown_power(), Some(0));
    }

    #[test]
    fn should_pass_a_lone_zero_through_while_the_trainer_is_the_choice() {
        let now = Instant::now();
        for from_trainer in [true, false] {
            let mut t = ReadingsTracker::default();
            t.merge(power_from(200, from_trainer), now);
            t.merge(power_from(0, from_trainer), now);
            assert_eq!(t.current(now).power_watts, Some(0));
            assert_eq!(t.current(now).averaged_power_watts, None);
        }
    }

    #[test]
    fn should_show_the_meters_three_second_average_and_record_each_second() {
        let start = Instant::now();
        let mut t = sensors_first();
        let at = |s| start + Duration::from_secs(s);
        for (s, watts) in [(0, 900), (1, 200), (2, 210), (3, 221)] {
            t.merge(power_from(watts, false), at(s));
        }
        // The 900 W is exactly three seconds old, so it no longer counts.
        let live = t.current(at(3));
        assert_eq!(live.power_watts, Some(221));
        assert_eq!(live.shown_power(), Some(210)); // 631 / 3 = 210.33
        t.merge(power_from(222, false), at(4));
        assert_eq!(t.current(at(4)).shown_power(), Some(218)); // 653 / 3 = 217.67
    }

    #[test]
    fn should_not_overflow_the_average_on_absurd_readings() {
        let now = Instant::now();
        let mut t = sensors_first();
        for _ in 0..3 {
            t.merge(power_from(u32::MAX, false), now);
        }
        assert_eq!(t.current(now).shown_power(), Some(u32::MAX));
    }

    #[test]
    fn should_switch_source_mid_ride_with_the_next_reading() {
        let now = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(power_from(170, true), now);
        t.set_choice(SensorChoice {
            power: DataSource::Sensor,
            ..Default::default()
        });
        assert_eq!(t.current(now).power_watts, Some(170));
        t.merge(power_from(158, false), now);
        assert_eq!(t.current(now).power_watts, Some(158));
        t.set_choice(SensorChoice::default());
        t.merge(power_from(171, true), now);
        assert_eq!(t.current(now).shown_power(), Some(171));
    }

    #[test]
    fn should_use_a_sensor_once_the_trainer_goes_quiet() {
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(cadence_from(90, ReadingSource::Ble, true), start);
        let before = start + SENSOR_TIMEOUT - Duration::from_millis(1);
        t.merge(cadence_from(95, ReadingSource::Ble, false), before);
        assert_eq!(t.current(before).cadence_rpm, Some(90));
        let after = start + SENSOR_TIMEOUT;
        t.merge(cadence_from(95, ReadingSource::Ble, false), after);
        assert_eq!(t.current(after).cadence_rpm, Some(95));
        // And the next sensor reading replaces the last one.
        t.merge(cadence_from(97, ReadingSource::Ble, false), after);
        assert_eq!(t.current(after).cadence_rpm, Some(97));
    }

    #[test]
    fn should_fill_heart_rate_from_a_strap_when_the_trainer_sends_none() {
        // The D500 relays no heart rate, so the strap's is used beside its power.
        let now = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(
            LiveReadings {
                power_watts: Some(170),
                cadence_rpm: Some(90),
                from_trainer: true,
                ..Default::default()
            },
            now,
        );
        t.merge(hr_from(140, ReadingSource::Ble), now);
        let live = t.current(now);
        assert_eq!(live.power_watts, Some(170));
        assert_eq!(live.heart_rate_bpm, Some(140));
    }

    #[test]
    fn should_fall_back_to_ble_once_ant_goes_quiet() {
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        t.merge(hr_from(150, ReadingSource::Ant), start);

        // While ANT+ is still live, BLE is ignored.
        let during = start + Duration::from_secs(5);
        t.merge(hr_from(94, ReadingSource::Ble), during);
        assert_eq!(t.current(during).heart_rate_bpm, Some(150));

        // Once ANT+ has gone quiet, BLE takes over rather than leaving a gap.
        let after = start + SENSOR_TIMEOUT + Duration::from_secs(1);
        t.merge(hr_from(96, ReadingSource::Ble), after);
        assert_eq!(t.current(after).heart_rate_bpm, Some(96));
    }

    #[test]
    fn should_return_to_ant_when_it_comes_back() {
        let start = Instant::now();
        let mut t = ReadingsTracker::default();
        let after = start + SENSOR_TIMEOUT + Duration::from_secs(1);
        t.merge(hr_from(96, ReadingSource::Ble), after);
        assert_eq!(t.current(after).heart_rate_bpm, Some(96));

        t.merge(hr_from(151, ReadingSource::Ant), after);
        assert_eq!(t.current(after).heart_rate_bpm, Some(151));
    }

    #[test]
    fn should_report_nothing_before_any_sensor_reports() {
        let now = Instant::now();
        let t = ReadingsTracker::default();
        let live = t.current(now);
        assert_eq!(live.heart_rate_bpm, None);
        assert_eq!(live.power_watts, None);
        // Nothing has ever reported, so nothing counts as having dropped out.
        assert!(t.stale_sensors(now).is_empty());
    }

    use crate::data::workout::Segment;

    fn dp(elapsed: u32, power: Option<u32>) -> DataPoint {
        DataPoint {
            elapsed_secs: elapsed,
            power_watts: power,
            target_watts: None,
            heart_rate_bpm: None,
            cadence_rpm: None,
            speed_kmh: None,
            lat: None,
            lng: None,
            altitude_m: None,
        }
    }

    /// Session with constant power at every second from 0..count.
    fn session_const_power(watts: u32, count: u32) -> Session {
        let mut s = Session::new(None);
        for i in 0..count {
            s.data_points.push(dp(i, Some(watts)));
        }
        s
    }

    // ── average_power ──────────────────────────────────────────────────────────

    #[test]
    fn average_power_is_none_with_no_power_data() {
        let mut s = Session::new(None);
        s.data_points.push(dp(0, None));
        assert!(s.average_power().is_none());
    }

    #[test]
    fn average_power_ignores_missing_readings() {
        let mut s = Session::new(None);
        s.data_points.push(dp(0, Some(100)));
        s.data_points.push(dp(1, None));
        s.data_points.push(dp(2, Some(300)));
        // Only the two present readings count: (100 + 300) / 2 = 200
        assert_eq!(s.average_power(), Some(200.0));
    }

    // ── normalised_power ────────────────────────────────────────────────────────

    #[test]
    fn normalised_power_requires_30_seconds_of_data() {
        let s = session_const_power(200, 29);
        assert!(s.normalised_power().is_none());
    }

    #[test]
    fn normalised_power_equals_average_for_constant_power() {
        // With constant power the 30s rolling average is flat, so NP == average power.
        let s = session_const_power(200, 60);
        let np = s.normalised_power().expect("60s of data yields NP");
        assert!((np - 200.0).abs() < 0.01, "NP was {np}");
    }

    // ── peak_power_for_duration ──────────────────────────────────────────────────

    #[test]
    fn peak_power_is_none_when_fewer_points_than_window() {
        let s = session_const_power(200, 5);
        assert!(s.peak_power_for_duration(10).is_none());
    }

    #[test]
    fn peak_power_finds_highest_rolling_window() {
        let mut s = Session::new(None);
        let powers = [100, 100, 400, 400, 100, 100];
        for (i, p) in powers.iter().enumerate() {
            s.data_points.push(dp(i as u32, Some(*p)));
        }
        // Best 2-point window is the two 400s → 400.
        assert_eq!(s.peak_power_for_duration(2), Some(400));
    }

    // ── tss ──────────────────────────────────────────────────────────────────────

    #[test]
    fn tss_is_none_without_enough_data_for_np() {
        let s = session_const_power(200, 10);
        assert!(s.tss(250).is_none());
    }

    #[test]
    fn tss_is_100_for_one_hour_at_ftp() {
        // One hour at exactly FTP → IF = 1.0 → TSS = 100.
        let mut s = session_const_power(250, 3600);
        s.started_at = Utc::now() - chrono::Duration::seconds(3600);
        s.ended_at = Some(Utc::now());
        let tss = s.tss(250).expect("3600s of data yields TSS");
        assert!((tss - 100.0).abs() < 1.0, "TSS was {tss}");
    }

    // ── stamped-FTP scoring (docs/ftp-detection.md §2) ───────────────────────────

    #[test]
    fn tss_scores_against_the_stamped_ftp_not_the_current_one() {
        // Ridden at 250 W FTP for an hour at exactly threshold → TSS 100. The
        // rider has since raised their FTP to 300; the ride must not re-score.
        let mut s = session_const_power(250, 3600);
        s.started_at = Utc::now() - chrono::Duration::seconds(3600);
        s.ended_at = Some(Utc::now());
        s.ftp_watts = Some(250);
        let tss = s.tss(300).expect("3600s of data yields TSS");
        assert!((tss - 100.0).abs() < 1.0, "TSS was {tss}, expected ~100");
    }

    #[test]
    fn tss_falls_back_to_the_passed_ftp_when_the_ride_is_unstamped() {
        // Pre-phase-1 rides carry no stamp and must still score, using the
        // caller's FTP rather than dropping out of history entirely.
        let mut s = session_const_power(250, 3600);
        s.started_at = Utc::now() - chrono::Duration::seconds(3600);
        s.ended_at = Some(Utc::now());
        assert_eq!(s.ftp_watts, None);
        let tss = s.tss(250).expect("3600s of data yields TSS");
        assert!((tss - 100.0).abs() < 1.0, "TSS was {tss}");
    }

    #[test]
    fn time_in_zones_uses_the_stamped_ftp() {
        // 250 W is threshold (Z4) at an FTP of 250, but only tempo (Z3) at 300.
        // The stamp must win, so the seconds land in Z4.
        let mut s = session_const_power(250, 10);
        s.ftp_watts = Some(250);
        let zones = s.time_in_zones(300);
        assert_eq!(zones[3], 10, "expected 10 s in Z4, got {zones:?}");
    }

    #[test]
    fn interval_targets_are_rebuilt_from_the_stamped_ftp() {
        // A 100 % FTP segment ridden at 200 W FTP asked for 200 W. Re-reading it
        // after the rider moves to 250 W must still report a 200 W target.
        let segments = vec![Segment::steady(60, 100.0, "Threshold")];
        let mut s = session_const_power(200, 60);
        s.ftp_watts = Some(200);
        let stats = s.interval_analysis(&segments, 250);
        assert_eq!(stats[0].target_watts, 200);
        // …and compliance is therefore 100 %, not a false miss.
        assert_eq!(s.compliance_pct(&segments, 250), Some(100));
    }

    // ── targets recorded by the ride win over reconstruction ─────────────────────

    /// A ride that recorded a target of `target` and held `power` for `secs`.
    fn session_with_targets(power: u32, target: u32, secs: u32) -> Session {
        let mut s = Session::new(None);
        for i in 0..secs {
            let mut point = dp(i, Some(power));
            point.target_watts = Some(target);
            s.data_points.push(point);
        }
        s
    }

    #[test]
    fn should_score_against_the_target_the_ride_recorded() {
        // A 100 % FTP segment at 200 W FTP, ridden with the dial at 90 %: the
        // trainer asked for 180 W and the rider held it. That is a hit, not the
        // 90 % miss that reconstructing the target from the plan would report.
        let segments = vec![Segment::steady(60, 100.0, "Threshold")];
        let mut s = session_with_targets(180, 180, 60);
        s.ftp_watts = Some(200);
        let stats = s.interval_analysis(&segments, 200);
        assert_eq!(stats[0].target_watts, 180);
        assert_eq!(s.compliance_pct(&segments, 200), Some(100));
    }

    #[test]
    fn should_still_count_a_dialled_down_hard_segment_as_active() {
        // Whether a segment is scored is a property of the plan, so dialling a
        // threshold interval down must not quietly drop it out of compliance.
        let segments = vec![Segment::steady(60, 100.0, "Threshold")];
        let mut s = session_with_targets(100, 180, 60);
        s.ftp_watts = Some(200);
        assert!(s.interval_analysis(&segments, 200)[0].is_active);
        assert_eq!(s.compliance_pct(&segments, 200), Some(0));
    }

    #[test]
    fn should_reconstruct_the_target_when_the_ride_recorded_none() {
        // Rides from before target capture shipped must score exactly as before.
        let segments = vec![Segment::steady(60, 100.0, "Threshold")];
        let mut s = session_const_power(200, 60);
        s.ftp_watts = Some(200);
        assert!(s.mean_recorded_target(0, 60).is_none());
        assert_eq!(s.interval_analysis(&segments, 200)[0].target_watts, 200);
    }

    #[test]
    fn should_read_the_target_only_from_inside_the_segment() {
        // Two segments, dialled differently: each must score against its own.
        let segments = vec![
            Segment::steady(3, 100.0, "A"),
            Segment::steady(3, 100.0, "B"),
        ];
        let mut s = Session::new(None);
        for i in 0..3 {
            let mut point = dp(i, Some(200));
            point.target_watts = Some(200);
            s.data_points.push(point);
        }
        for i in 3..6 {
            let mut point = dp(i, Some(150));
            point.target_watts = Some(150);
            s.data_points.push(point);
        }
        let stats = s.interval_analysis(&segments, 200);
        assert_eq!(stats[0].target_watts, 200);
        assert_eq!(stats[1].target_watts, 150);
    }

    // ── duration_secs / kilojoules ───────────────────────────────────────────────

    #[test]
    fn duration_uses_started_and_ended_timestamps() {
        let mut s = Session::new(None);
        s.started_at = Utc::now() - chrono::Duration::seconds(120);
        s.ended_at = Some(s.started_at + chrono::Duration::seconds(90));
        assert_eq!(s.duration_secs(), 90);
    }

    #[test]
    fn kilojoules_is_zero_without_power() {
        let mut s = Session::new(None);
        s.ended_at = Some(s.started_at + chrono::Duration::seconds(3600));
        assert_eq!(s.kilojoules(), 0.0);
    }

    // ── interval_analysis / compliance_pct ───────────────────────────────────────

    #[test]
    fn compliance_is_none_with_no_active_segments() {
        // A single recovery segment (≤55 % FTP) is not "active".
        let segments = vec![Segment::steady(60, 50.0, "Recovery")];
        let s = session_const_power(100, 60);
        assert!(s.compliance_pct(&segments, 200).is_none());
    }

    #[test]
    fn compliance_is_100_when_on_target_throughout() {
        // One 60s segment at 100 % FTP (200 W). Hold exactly 200 W the whole time.
        let segments = vec![Segment::steady(60, 100.0, "Effort")];
        let s = session_const_power(200, 60);
        assert_eq!(s.compliance_pct(&segments, 200), Some(100));
    }

    #[test]
    fn compliance_is_zero_when_far_off_target() {
        // Target 200 W ±10 % = [180, 220]; riding 100 W is outside the band.
        let segments = vec![Segment::steady(60, 100.0, "Effort")];
        let s = session_const_power(100, 60);
        assert_eq!(s.compliance_pct(&segments, 200), Some(0));
    }

    #[test]
    fn interval_analysis_computes_per_segment_average() {
        let segments = vec![
            Segment::steady(3, 100.0, "A"),
            Segment::steady(3, 50.0, "B"),
        ];
        let mut s = Session::new(None);
        // Segment A: seconds 0,1,2 at 200 W; Segment B: seconds 3,4,5 at 100 W.
        for i in 0..3 {
            s.data_points.push(dp(i, Some(200)));
        }
        for i in 3..6 {
            s.data_points.push(dp(i, Some(100)));
        }
        let stats = s.interval_analysis(&segments, 200);
        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0].avg_watts, Some(200.0));
        assert_eq!(stats[0].target_watts, 200);
        assert!(stats[0].is_active);
        assert_eq!(stats[1].avg_watts, Some(100.0));
        assert!(!stats[1].is_active); // 50 % FTP segment is not active
    }
}
