//! Corrections for the Van Rysel D500, applied only to a trainer that announces itself as one.
//!
//! The D500 has no crank sensor and works power and cadence out from its flywheel. These
//! rules were fitted to rides on one unit and would spoil the readings of a trainer that
//! measures them properly.

use std::time::{Duration, Instant};

use super::TrainerEffort;
use crate::devices::ftms::{IndoorBikeData, MAX_PLAUSIBLE_CADENCE_RPM};

/// How long the trainer's cadence must have read 0 before its power is taken as coasting.
/// The D500 sends one packet a second, so this is its second zero in a row (jitter
/// allowed); a trainer sending four a second needs five zeros, so its one-second glitch
/// is not caught either.
pub const COAST_CONFIRM: Duration = Duration::from_millis(800);

/// How far speed must climb during a coast to mean the rider is pushing again. In the
/// D500's coasts it never rose at all; a push adds this much within half a second.
const PUSH_SPEED_RISE_KMH: f32 = 0.5;

/// The most power the D500 makes up while its flywheel spins down with nobody driving it.
const SPIN_DOWN_MAX_W: u32 = 55;
/// How long the flywheel must have been slowing under no more than that.
const SPIN_DOWN_CONFIRM: Duration = Duration::from_secs(3);
/// How fast it must have slowed over that time, in km/h per second. Coasts on the D500 lose
/// 0.5 to 1.3; a rider easing off to a lower target settles within a few seconds.
const SPIN_DOWN_RATE: f32 = 0.4;

/// Recognises a coast the trainer has not noticed: a flywheel that slows steadily with next
/// to no power behind it, whatever cadence is reported.
///
/// On 27 December 2026 (session 34) the rider stopped pedalling after an interval and the
/// D500 went on reporting a cadence for 15 seconds. [`CoastingPower`] waits for its 0, and
/// [`TrainerCadence`] turned the slowing flywheel into 80 falling to 40 rpm.
///
/// The power limit is absolute. One relative to the power before would also catch a rider
/// easing off to half the target after an interval, whose speed falls for 20 seconds.
#[derive(Debug, Default)]
struct SpinDown {
    run: Option<SpinDownRun>,
}

#[derive(Debug)]
struct SpinDownRun {
    since: Instant,
    first_speed_kmh: f32,
    lowest_speed_kmh: f32,
    confirmed: bool,
}

impl SpinDown {
    /// Whether the flywheel is spinning down by itself, given one packet's `power_watts` and
    /// `speed_kmh`, arriving at `now`. Once it is, it stays so until the rider pushes.
    pub fn update(
        &mut self,
        power_watts: Option<u32>,
        speed_kmh: Option<f32>,
        now: Instant,
    ) -> bool {
        let speed = match (power_watts, speed_kmh) {
            (Some(power), Some(speed)) if power <= SPIN_DOWN_MAX_W => speed,
            _ => {
                self.run = None;
                return false;
            }
        };
        let run = self
            .run
            .take()
            .filter(|run| speed - run.lowest_speed_kmh < PUSH_SPEED_RISE_KMH);
        let mut run = run.unwrap_or(SpinDownRun {
            since: now,
            first_speed_kmh: speed,
            lowest_speed_kmh: speed,
            confirmed: false,
        });
        run.lowest_speed_kmh = run.lowest_speed_kmh.min(speed);
        let lasted = now.saturating_duration_since(run.since);
        let slowed = run.first_speed_kmh - run.lowest_speed_kmh;
        run.confirmed |=
            lasted >= SPIN_DOWN_CONFIRM && slowed >= SPIN_DOWN_RATE * lasted.as_secs_f32();
        let confirmed = run.confirmed;
        self.run = Some(run);
        confirmed
    }
}

/// Zeroes a trainer's power once its cranks have stopped.
///
/// The Van Rysel D500 works its power out from the flywheel, so while the rider coasts and
/// the flywheel spins down it goes on reporting 30–55 W at 0 rpm (session 29, 18 December
/// 2026: 168 coasting seconds, 2 % of the ride's work). Its cadence also drops to 0 for a
/// single second now and then mid-effort, with real power alongside, so one zero is not
/// enough: the power is zeroed only once cadence has read 0 for [`COAST_CONFIRM`].
///
/// Only the trainer's own reported cadence counts, before [`TrainerCadence`] steadies it.
/// A trainer that reports no cadence has its power passed on untouched, and so does one that
/// has only ever reported 0 on this connection: that 0 is a placeholder, not a reading.
///
/// The D500 is slow to notice the rider pedalling again: it goes on saying 0 rpm for up to
/// six seconds with real power alongside (session 30, 21 December 2026: 25 seconds of the
/// ride). Its speed tells the two apart. A flywheel nobody drives only slows down, so once
/// speed has risen by [`PUSH_SPEED_RISE_KMH`] the power is real and is passed on, until a
/// cadence arrives or the power falls to 0, which is how the D500 opens every coast.
#[derive(Debug, Default)]
pub struct CoastingPower {
    /// The trainer has reported a cadence above 0, so its zeros mean stopped cranks.
    cadence_is_real: bool,
    /// When the current run of zero-cadence packets began.
    stopped_since: Option<Instant>,
    /// The lowest speed of this coast, which a push has to rise from.
    lowest_speed_kmh: Option<f32>,
    /// The flywheel has sped up since: the rider is pushing, whatever the cadence says.
    pushing: bool,
}

impl CoastingPower {
    /// Whether the rider is pedalling although the trainer reports 0 rpm, given the power
    /// passed on for the packet: more than a flywheel can make up by itself, or any at all
    /// once it has sped up.
    fn is_driven(&self, power_watts: Option<u32>) -> bool {
        self.cadence_is_real
            && power_watts.is_some_and(|w| w > SPIN_DOWN_MAX_W || (w > 0 && self.pushing))
    }

    /// The flywheel is spinning down again: a push has to be seen anew.
    fn end_push(&mut self) {
        self.pushing = false;
        self.lowest_speed_kmh = None;
    }

    /// The power to pass on for one packet, given the trainer's `reported_cadence`,
    /// `power_watts` and `speed_kmh`, arriving at `now`. Never invents a reading: `None` stays `None`.
    pub fn update(
        &mut self,
        reported_cadence: Option<u32>,
        power_watts: Option<u32>,
        speed_kmh: Option<f32>,
        now: Instant,
    ) -> Option<u32> {
        if reported_cadence.is_some_and(|rpm| rpm > 0) {
            self.cadence_is_real = true;
        }
        if reported_cadence != Some(0) || !self.cadence_is_real {
            self.stopped_since = None;
            self.lowest_speed_kmh = None;
            self.pushing = false;
            return power_watts;
        }
        let since = *self.stopped_since.get_or_insert(now);
        if power_watts == Some(0) {
            self.pushing = false;
            self.lowest_speed_kmh = speed_kmh;
        } else if let Some(speed) = speed_kmh {
            let lowest = self.lowest_speed_kmh.map_or(speed, |low| low.min(speed));
            self.lowest_speed_kmh = Some(lowest);
            self.pushing |= speed - lowest >= PUSH_SPEED_RISE_KMH;
        }
        if self.pushing {
            return power_watts;
        }
        if now.saturating_duration_since(since) >= COAST_CONFIRM {
            power_watts.map(|_| 0)
        } else {
            power_watts
        }
    }
}

/// Puts the rules for a trainer's own power and cadence together, for one connection.
#[derive(Debug, Default)]
pub struct EffortFilter {
    coasting: CoastingPower,
    spin_down: SpinDown,
}

impl EffortFilter {
    /// The effort to pass on for one packet arriving at `now`. `cadence` is what has been
    /// learnt about this trainer, which outlives the connection. A value the trainer did not
    /// send stays `None`.
    pub fn update(
        &mut self,
        data: &IndoorBikeData,
        cadence: &mut TrainerCadence,
        now: Instant,
    ) -> TrainerEffort {
        let spinning_down = self.spin_down.update(data.power_watts, data.speed_kmh, now);
        // A coast the trainer has not noticed is taken as the 0 rpm it should have sent.
        let reported = data
            .cadence_rpm
            .map(|rpm| if spinning_down { 0 } else { rpm });
        if spinning_down {
            self.coasting.end_push();
        }
        let power_watts = self
            .coasting
            .update(reported, data.power_watts, data.speed_kmh, now);
        let steadied = cadence.update(reported, data.speed_kmh, now);
        // And the 0 rpm it goes on sending while the rider pedals again is not one.
        let cadence_rpm = if reported == Some(0) && self.coasting.is_driven(power_watts) {
            cadence.at_speed(data.speed_kmh).or(steadied)
        } else {
            steadied
        };
        TrainerEffort {
            power_watts,
            cadence_rpm,
            spinning_down,
        }
    }
}

/// How far back [`TrainerCadence`] looks to learn the trainer's drivetrain ratio. Long enough
/// to hold good readings through the D500's worst stretches, which last minutes.
pub const RATIO_WINDOW: Duration = Duration::from_secs(300);
/// Least time between two readings that teach the ratio, so that the counts below are
/// seconds whatever the trainer's packet rate. The D500 sends about four packets a second
/// and repeats its cadence in them: counted one by one, six seconds of a held 4 rpm passed
/// for a change of gear (session 33, 26 December 2026). Just under a second, so that a
/// trainer that sends one packet a second has every one counted.
const RATIO_SAMPLE_INTERVAL: Duration = Duration::from_millis(900);
/// Readings that must agree, anywhere in the window, before their ratio is trusted.
pub const RATIO_MIN_AGREEING: usize = 12;
/// How far apart two readings may be and still count as agreeing on one ratio. On a fixed
/// gear the true ones sit within a few percent of each other; the wrong guesses are strewn.
const RATIO_AGREE_FRACTION: f32 = 0.06;
/// Consecutive readings that must agree before they are taken as the ratio of a new gear.
/// Longer than any wrong stretch could be steady for.
pub const GEAR_SAMPLES: usize = 20;
/// How far a reading in that run may sit from the run's median and still count as steady.
/// On a fixed gear the ratio sat within about 3 % on sessions 27 and 28; the doubled guesses
/// swing by 20 % or more from one second to the next.
const GEAR_STEADY_FRACTION: f32 = 0.06;
/// How far a steady run's ratio must move from the learnt one to be a change of gear.
/// One cog on an 11–34 cassette is 8–12 %; the chainrings are 30 % or more apart.
const GEAR_CHANGE_FRACTION: f32 = 0.06;
/// A chainring lower than the learnt ratio is taken when this many of the last
/// [`RING_WINDOW`] readings agree on it. They need not follow one another: the D500's guess
/// ran high every few seconds on the big ring, and twenty steady readings never came
/// (session 35, 30 December 2026). The guess seldom errs downwards, so fewer will do.
const RING_AGREEING: usize = 8;
const RING_WINDOW: usize = 12;
/// How far below the learnt ratio that must be. Changing ring moves it by about a third;
/// anything smaller waits for the twenty readings.
const RING_CHANGE_FRACTION: f32 = 0.2;
/// The same for going back up to the gear the rider just left. That ratio is known, so a
/// wrong guess has to land on it to be mistaken for it.
const RETURN_AGREEING: usize = 6;
const RETURN_WINDOW: usize = 8;
/// Below this speed the ratio is too coarse to learn from or to apply.
const RATIO_MIN_SPEED_KMH: f32 = 5.0;

/// A steady cadence for a trainer that has no crank sensor, worked out from its speed.
///
/// The Van Rysel D500 guesses cadence from the pedal strokes it feels through the flywheel,
/// and the guess can run to about double: 90 rpm ridden, 186 reported (sessions 27 and 28,
/// December 2026). Its speed is smooth, though, and on one gear the flywheel turns at a
/// fixed ratio to the cranks: cadence ÷ speed is 3.2–3.3 rpm per km/h on every ride so far.
/// So the trainer's own readings teach the ratio, and the cadence passed on is that ratio
/// times the speed.
///
/// The ratio is the one most readings in [`RATIO_WINDOW`] agree on, not their median: on
/// session 32 the guess was wrong for minutes on end and the true readings were the minority,
/// but they still sat together while the wrong ones were strewn. Against the cranks' own
/// cadence on four logged rides this was off by 1.6–3.2 rpm on average, the median that came
/// before it by 1.8–6.3. When two ratios have as many readings, the lower one wins, since
/// the guess mostly errs upwards.
///
/// Until [`RATIO_MIN_AGREEING`] readings agree, the trainer's own word is passed on. A change
/// of chainring (or of cog, on a trainer with a cassette) is followed once [`GEAR_SAMPLES`]
/// readings in a row agree on a new ratio: the older ones are dropped. A shift to a bigger
/// chainring, and the shift back, are followed sooner: see [`RING_AGREEING`] and
/// [`RETURN_AGREEING`].
///
/// A reported 0 passes straight through: the cranks have stopped while the flywheel coasts.
///
/// Keep one per trainer across reconnects. The gear is the same when the trainer comes back,
/// and its first guesses are its worst: 4 rpm for six seconds, then 62, 107 and 47, with the
/// rider at 90 (session 33).
#[derive(Debug, Default)]
pub struct TrainerCadence {
    ratios: std::collections::VecDeque<(Instant, f32)>,
    /// The ratio in use, once enough readings have agreed on one. It stays through a gear
    /// change, so the output does not drop back to the raw guess, and is forgotten only
    /// when the window empties.
    learnt: Option<f32>,
    /// The ratio in use before the last change of gear.
    left: Option<f32>,
}

impl TrainerCadence {
    /// The cadence to pass on for one Indoor Bike Data packet, given what the trainer
    /// `reported` and the `speed_kmh` it gave alongside, arriving at `now`. `None` when the
    /// trainer said nothing about cadence: a reading is never invented.
    pub fn update(
        &mut self,
        reported: Option<u32>,
        speed_kmh: Option<f32>,
        now: Instant,
    ) -> Option<u32> {
        let reported = reported?;
        while self
            .ratios
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > RATIO_WINDOW)
        {
            self.ratios.pop_front();
        }
        if self.ratios.is_empty() {
            self.learnt = None;
            self.left = None;
        }
        let speed = match speed_kmh {
            Some(s) if reported > 0 && s >= RATIO_MIN_SPEED_KMH => s,
            _ => return Some(reported),
        };
        let due = self
            .ratios
            .back()
            .is_none_or(|(at, _)| now.saturating_duration_since(*at) >= RATIO_SAMPLE_INTERVAL);
        if due {
            self.ratios.push_back((now, reported as f32 / speed));
            self.drop_the_old_gear();
            let (ratio, agreeing) = most_agreed(self.ratios.iter().map(|(_, r)| *r).collect());
            if self.learnt.is_some() || agreeing >= RATIO_MIN_AGREEING {
                self.learnt = Some(ratio);
            }
        }
        self.at_speed(speed_kmh).or(Some(reported))
    }

    /// The cadence that turns the flywheel at `speed_kmh`, or `None` while the ratio is not
    /// known. Only for a rider known to be pedalling: a coasting flywheel turns no cranks.
    fn at_speed(&self, speed_kmh: Option<f32>) -> Option<u32> {
        let speed = speed_kmh.filter(|s| *s >= RATIO_MIN_SPEED_KMH)?;
        Some(((self.learnt? * speed).round() as u32).min(MAX_PLAUSIBLE_CADENCE_RPM))
    }

    /// When the latest ratios show that the gear has changed, drop the older ones so the new
    /// gear is followed at once.
    fn drop_the_old_gear(&mut self) {
        let new_gear = self
            .steady_run()
            .or_else(|| self.bigger_ring())
            .or_else(|| self.back_to_the_gear_left());
        if let Some(from) = new_gear {
            self.ratios.drain(..from);
            self.left = self.learnt;
        }
    }

    /// Where the last [`GEAR_SAMPLES`] ratios start, when they all agree with one another and
    /// have moved off the ratio before them.
    fn steady_run(&self) -> Option<usize> {
        let split = self.ratios.len().checked_sub(GEAR_SAMPLES)?;
        if split == 0 {
            return None;
        }
        let recent: Vec<f32> = self.ratios.iter().skip(split).map(|(_, r)| *r).collect();
        let run = lower_median(recent.clone());
        if recent
            .iter()
            .any(|r| (r - run).abs() > GEAR_STEADY_FRACTION * run)
        {
            return None;
        }
        let (before, _) = most_agreed(self.ratios.iter().take(split).map(|(_, r)| *r).collect());
        ((run - before).abs() > GEAR_CHANGE_FRACTION * before).then_some(split)
    }

    /// Where the readings of a bigger chainring start, when enough of the latest agree on one.
    fn bigger_ring(&self) -> Option<usize> {
        let learnt = self.learnt?;
        let (ratio, from) = self.agreed_lately(RING_WINDOW, RING_AGREEING)?;
        (ratio < learnt * (1.0 - RING_CHANGE_FRACTION)).then_some(from)
    }

    /// Where the readings of the gear the rider left start, when enough of the latest are back
    /// on it. Only for a return to a smaller chainring: [`Self::bigger_ring`] does the other.
    fn back_to_the_gear_left(&self) -> Option<usize> {
        let (learnt, left) = (self.learnt?, self.left?);
        if learnt >= left * (1.0 - RING_CHANGE_FRACTION) {
            return None;
        }
        let (ratio, from) = self.agreed_lately(RETURN_WINDOW, RETURN_AGREEING)?;
        ((ratio - left).abs() <= RATIO_AGREE_FRACTION * left).then_some(from)
    }

    /// The ratio at least `needed` of the last `window` readings agree on, and where the first
    /// of those that do sits. `None` until there are older readings than these.
    fn agreed_lately(&self, window: usize, needed: usize) -> Option<(f32, usize)> {
        let split = self.ratios.len().checked_sub(window).filter(|s| *s > 0)?;
        let recent: Vec<f32> = self.ratios.iter().skip(split).map(|(_, r)| *r).collect();
        let (ratio, agreeing) = most_agreed(recent.clone());
        if agreeing < needed {
            return None;
        }
        let first = recent
            .iter()
            .position(|r| (r - ratio).abs() <= RATIO_AGREE_FRACTION * ratio)?;
        Some((ratio, split + first))
    }
}

/// The ratio most of `values` agree on, within [`RATIO_AGREE_FRACTION`], and how many do.
/// The lower one when two have as many. Never empty when called.
fn most_agreed(mut values: Vec<f32>) -> (f32, usize) {
    values.sort_by(f32::total_cmp);
    let mut best = 0..0;
    let mut end = 0;
    for (start, lowest) in values.iter().enumerate() {
        while end < values.len() && values[end] <= lowest * (1.0 + RATIO_AGREE_FRACTION) {
            end += 1;
        }
        if end - start > best.len() {
            best = start..end;
        }
    }
    let agreeing = best.len();
    (lower_median(values[best].to_vec()), agreeing)
}

/// The lower of the two middle values, or the middle one: never empty when called.
fn lower_median(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values[(values.len() - 1) / 2]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed `TrainerCadence` one packet a second, as the D500 sends them, from `start`.
    fn feed(tc: &mut TrainerCadence, start: Instant, from_s: u64, rows: &[(u32, f32)]) -> Vec<u32> {
        rows.iter()
            .enumerate()
            .map(|(i, &(cad, speed))| {
                let at = start + Duration::from_secs(from_s + i as u64);
                tc.update(Some(cad), Some(speed), at).unwrap()
            })
            .collect()
    }

    /// Thirty seconds of steady riding at 90 rpm and 27.5 km/h: 3.27 rpm per km/h.
    fn warm(tc: &mut TrainerCadence, start: Instant) {
        feed(tc, start, 0, &[(90, 27.5); 30]);
    }

    #[test]
    fn should_follow_the_speed_through_the_d500s_doubled_cadence() {
        // Session 27, seconds 313–331: ridden at about 92 rpm, the trainer said this.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        warm(&mut tc, start);
        let doubled = DOUBLED;
        let out = feed(&mut tc, start, 30, &doubled);
        for (rpm, &(_, speed)) in out.iter().zip(&doubled) {
            let expected = (90.0 / 27.5 * speed).round() as u32;
            assert_eq!(*rpm, expected, "at {speed} km/h");
        }
        assert!(out.iter().all(|&rpm| (92..=96).contains(&rpm)), "{out:?}");
    }

    /// Session 27's doubled guesses, at the speeds that came with them.
    const DOUBLED: [(u32, f32); 11] = [
        (125, 28.9),
        (145, 28.96),
        (145, 28.73),
        (113, 28.45),
        (136, 28.63),
        (165, 29.1),
        (168, 28.96),
        (189, 28.79),
        (139, 28.77),
        (184, 28.37),
        (160, 28.67),
    ];

    /// `n` doubled guesses, cycling through [`DOUBLED`].
    fn doubled(n: usize) -> Vec<(u32, f32)> {
        DOUBLED.iter().copied().cycle().take(n).collect()
    }

    #[test]
    fn should_pass_the_reported_cadence_until_the_ratio_is_learnt() {
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        // Every other reading is a wild one, no two of those alike, so the true ones reach
        // the count on the 23rd.
        let ragged: Vec<(u32, f32)> = (0..2 * RATIO_MIN_AGREEING as u32 - 2)
            .map(|i| {
                if i % 2 == 0 {
                    (90, 27.5)
                } else {
                    (100 + 7 * i, 27.5)
                }
            })
            .collect();
        let out = feed(&mut tc, start, 0, &ragged);
        assert_eq!(out, ragged.iter().map(|&(c, _)| c).collect::<Vec<_>>());
        // One more true reading is the twelfth, and a wild one after it is steadied.
        assert_eq!(
            feed(
                &mut tc,
                start,
                ragged.len() as u64,
                &[(90, 27.5), (186, 27.5)]
            ),
            vec![90, 90]
        );
    }

    #[test]
    fn should_lean_to_the_lower_ratio_when_the_readings_split_evenly() {
        // Half true, half high, alternating so no run is steady: the guess only errs up,
        // so a tie goes to the lower ratio, whichever came last.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        let split: Vec<(u32, f32)> = [(90, 27.5), (120, 27.5)]
            .iter()
            .copied()
            .cycle()
            .take(2 * RATIO_MIN_AGREEING)
            .collect();
        let out = feed(&mut tc, start, 0, &split);
        assert_eq!(out.last(), Some(&90), "{out:?}");
    }

    #[test]
    fn should_not_learn_the_doubled_ratio_when_a_ride_starts_on_one() {
        // Twenty seconds of doubled guesses, then the rider's true 90 rpm.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &doubled(20));
        let out = feed(&mut tc, start, 20, &[(90, 27.5); 40]);
        assert!(out.iter().all(|&rpm| rpm == 90), "{out:?}");
        // Learnt now, and learnt right: a spike is steadied to the true ratio.
        assert_eq!(feed(&mut tc, start, 60, &[(186, 27.5)]), vec![90]);
    }

    #[test]
    fn should_follow_a_change_of_chainring_after_twenty_steady_readings() {
        // A minute on the big ring, then the small one: the same 90 rpm, slower flywheel.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(90, 27.5); 60]);
        let out = feed(&mut tc, start, 60, &[(90, 18.7); GEAR_SAMPLES]);
        assert_eq!(out.last(), Some(&90), "{out:?}");
        // And it stays on the new ratio, spikes included.
        assert_eq!(feed(&mut tc, start, 80, &[(150, 18.7)]), vec![90]);
    }

    /// Session 35, 30 December 2026: the rider shifts to the big ring, which takes the ratio
    /// from about 3.25 to 2.2, and the D500's guess runs high for spells of up to 17 seconds.
    /// One packet a second, as (reported rpm, km/h). No 20 readings in a row agree.
    #[rustfmt::skip]
    const TO_THE_BIG_RING: [(u32, f32); 47] = [
        (108, 34.96), (77, 36.76), (82, 37.54), (84, 38.3), (87, 38.79), (88, 39.36),
        (87, 39.07), (88, 38.83), (88, 38.16), (88, 37.31), (85, 35.62), (80, 33.87),
        (79, 31.82), (75, 32.86), (70, 35.19), (77, 36.77), (78, 38.75), (87, 39.82),
        (133, 40.55), (157, 41.19), (161, 41.54), (185, 41.98), (186, 42.3), (188, 42.82),
        (171, 43.25), (173, 43.59), (153, 43.81), (150, 44.11), (98, 44.6), (107, 45.02),
        (108, 45.52), (110, 45.85), (110, 45.3), (110, 43.92), (22, 42.83), (94, 42.03),
        (95, 41.47), (92, 40.74), (92, 39.69), (88, 40.3), (89, 41.09), (89, 41.4),
        (89, 41.8), (92, 42.55), (103, 43.14), (97, 44.03), (97, 44.61),
    ];

    /// The same ride: back on the small ring, with the ratio at 3.25 again.
    #[rustfmt::skip]
    const TO_THE_SMALL_RING: [(u32, f32); 9] = [
        (57, 31.39), (113, 31.27), (110, 31.26), (95, 31.23), (96, 31.61), (103, 32.05),
        (104, 32.9), (107, 33.5), (109, 33.93),
    ];

    #[test]
    fn should_follow_the_big_ring_through_the_d500s_wrong_guesses() {
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(105, 32.4); 60]);
        let out = feed(&mut tc, start, 60, &TO_THE_BIG_RING);
        // It read about 145 rpm here, for a real 100, until the rider shifted back.
        for (i, (rpm, &(_, speed))) in out.iter().zip(&TO_THE_BIG_RING).enumerate().skip(13) {
            let ratio = *rpm as f32 / speed;
            assert!((2.1..=2.4).contains(&ratio), "second {i}: {rpm} at {speed}");
        }
        // Back on the small ring, the gear it already knows needs only six readings.
        let out = feed(&mut tc, start, 107, &TO_THE_SMALL_RING);
        let last = *out.last().unwrap();
        assert!((105..=112).contains(&last), "{out:?}");
    }

    /// Readings at 41 km/h: `true` is 90 rpm on the big ring (2.195), `false` a wild guess,
    /// no two of them alike.
    fn on_the_big_ring(good: &[bool]) -> Vec<(u32, f32)> {
        good.iter()
            .enumerate()
            .map(|(i, &good)| (if good { 90 } else { 140 + 12 * i as u32 }, 41.0))
            .collect()
    }

    #[test]
    fn should_take_a_lower_gear_at_the_eighth_agreeing_reading_of_twelve() {
        let (y, n) = (true, false);
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(90, 27.5); 60]);
        let rows = on_the_big_ring(&[y, y, n, y, y, n, y, n, y, n, y, y]);
        let out = feed(&mut tc, start, 60, &rows);
        assert_eq!(out[..11], [134; 11], "seven are not enough");
        assert_eq!(out[11], 90);
    }

    #[test]
    fn should_not_take_a_lower_gear_when_eight_agree_over_thirteen_readings() {
        let (y, n) = (true, false);
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(90, 27.5); 60]);
        let rows = on_the_big_ring(&[y, n, y, y, n, y, n, y, n, y, y, n, y]);
        assert_eq!(feed(&mut tc, start, 60, &rows), vec![134; 13]);
    }

    #[test]
    fn should_not_take_a_ratio_a_little_lower_for_a_chainring() {
        // 15 % lower: less than any pair of chainrings, so it takes the twenty readings.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(100, 30.0); 60]);
        let out = feed(&mut tc, start, 60, &[(85, 30.0); GEAR_SAMPLES]);
        assert_eq!(out[..GEAR_SAMPLES - 1], [100; GEAR_SAMPLES - 1]);
        assert_eq!(out[GEAR_SAMPLES - 1], 85);
    }

    #[test]
    fn should_go_back_to_the_gear_it_left_at_the_sixth_agreeing_reading() {
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(90, 27.5); 60]);
        feed(&mut tc, start, 60, &[(90, 41.0); 30]);
        let out = feed(&mut tc, start, 90, &[(90, 27.5); 6]);
        assert_eq!(out, vec![60, 60, 60, 60, 60, 90]);
    }

    #[test]
    fn should_not_take_a_high_guess_for_a_gear_it_never_had() {
        // The guess errs upwards, so a higher ratio that was not ridden before still needs
        // the twenty readings: 120 rpm at 27.5 km/h is a third over the small ring.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(90, 27.5); 60]);
        feed(&mut tc, start, 60, &[(90, 41.0); 30]);
        let out = feed(&mut tc, start, 90, &[(120, 27.5); GEAR_SAMPLES - 1]);
        assert_eq!(out, vec![60; GEAR_SAMPLES - 1]);
    }

    #[test]
    fn should_not_take_a_long_doubled_stretch_for_a_change_of_gear() {
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(90, 27.5); 60]);
        let stretch = doubled(GEAR_SAMPLES + 5);
        let out = feed(&mut tc, start, 60, &stretch);
        assert!(out.iter().all(|&rpm| (92..=96).contains(&rpm)), "{out:?}");
        assert_eq!(feed(&mut tc, start, 85, &[(90, 27.5)]), vec![90]);
    }

    /// Session 33, 26 December 2026: what the D500 sent after its power was cut mid-ride and
    /// it reconnected, as (ms, reported rpm, km/h). It says 4 rpm for six seconds while the
    /// rider turns about 90, and sends about four packets a second, not one.
    #[rustfmt::skip]
    const AFTER_RECONNECT: [(u64, u32, f32); 80] = [
        (0, 0, 22.98), (315, 4, 24.37), (539, 4, 25.33), (811, 4, 26.03), (1034, 4, 26.78),
        (1305, 4, 27.49), (1529, 4, 28.37), (1799, 4, 28.7), (2025, 4, 28.46), (2294, 4, 28.09),
        (2519, 4, 27.56), (2789, 4, 27.15), (3014, 4, 26.75), (3284, 4, 26.49), (3554, 4, 26.59),
        (3780, 4, 26.8), (4049, 4, 27.21), (4274, 4, 27.56), (4545, 4, 28.06), (4769, 4, 28.58),
        (5039, 4, 28.93), (5309, 4, 29.08), (5534, 4, 29.19), (5804, 4, 29.3), (6030, 4, 29.37),
        (6299, 4, 29.34), (6570, 62, 29.3), (6795, 62, 29.38), (7065, 107, 29.43),
        (7289, 107, 29.32), (7560, 107, 29.05), (7784, 107, 28.65), (8054, 107, 28.44),
        (8324, 47, 28.22), (8550, 47, 28.18), (8819, 47, 27.82), (9044, 47, 27.41),
        (9314, 47, 26.97), (9539, 47, 26.39), (9809, 47, 25.94), (10080, 47, 25.48),
        (10304, 47, 25.11), (10575, 0, 24.88), (10799, 0, 24.69), (11069, 0, 24.51),
        (11385, 0, 24.33), (11564, 0, 24.23), (11834, 0, 24.54), (12059, 0, 25.08),
        (12329, 0, 25.79), (12554, 0, 26.3), (12824, 0, 26.71), (13095, 0, 27.09),
        (13319, 88, 27.37), (13589, 88, 27.63), (13814, 88, 27.74), (14085, 88, 27.79),
        (14309, 88, 27.75), (14579, 88, 27.84), (14849, 88, 27.96), (15074, 88, 27.97),
        (15345, 88, 27.73), (15569, 88, 27.45), (15839, 88, 27.2), (16064, 88, 27.14),
        (16334, 88, 27.09), (16604, 88, 27.1), (16829, 58, 27.14), (17100, 58, 27.16),
        (17324, 49, 27.21), (17594, 78, 27.27), (17864, 88, 27.32), (18089, 88, 27.35),
        (18359, 88, 27.38), (18629, 89, 27.49), (18900, 89, 27.58), (19079, 89, 27.63),
        (19349, 89, 27.65), (19619, 89, 27.72), (19844, 89, 27.76),
    ];

    /// Feed the packets of [`AFTER_RECONNECT`], the first of them at `at`.
    fn feed_reconnect(tc: &mut TrainerCadence, at: Instant) -> Vec<u32> {
        AFTER_RECONNECT
            .iter()
            .map(|&(ms, cad, speed)| {
                tc.update(Some(cad), Some(speed), at + Duration::from_millis(ms))
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn should_not_take_a_few_held_seconds_for_a_gear_when_packets_come_fast() {
        // With nothing learnt yet, the trainer's own word is passed on, right or wrong. The
        // six seconds of 4 rpm must not become the ratio that every later reading is put to.
        let out = feed_reconnect(&mut TrainerCadence::default(), Instant::now());
        for (rpm, &(ms, reported, _)) in out.iter().zip(&AFTER_RECONNECT) {
            assert_eq!(*rpm, reported, "at {ms} ms");
        }
    }

    #[test]
    fn should_keep_the_learnt_ratio_when_the_trainer_comes_back() {
        // The same steadier, carried over the fourteen seconds the trainer was away.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(90, 27.5); 60]);
        let out = feed_reconnect(&mut tc, start + Duration::from_secs(74));
        for (rpm, &(ms, reported, speed)) in out.iter().zip(&AFTER_RECONNECT) {
            let expected = if reported == 0 {
                0
            } else {
                (90.0 / 27.5 * speed).round() as u32
            };
            assert_eq!(*rpm, expected, "at {ms} ms");
        }
    }

    #[test]
    fn should_find_the_true_ratio_when_most_readings_are_wrong() {
        // Session 32: for minutes on end only about a third of the readings were right. The
        // wrong ones are strewn, so the true ones are still the largest group.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        let mut rows = Vec::new();
        for wrong in doubled(80).chunks(2) {
            rows.push((90, 27.5));
            rows.extend_from_slice(wrong);
        }
        let out = feed(&mut tc, start, 0, &rows);
        let settled = &out[60..];
        assert!(settled.iter().all(|rpm| (90..=96).contains(rpm)), "{out:?}");
    }

    #[test]
    fn should_learn_one_ratio_a_second_however_fast_the_packets_come() {
        // Ten packets a second: the steady run is twenty seconds, not two.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        feed(&mut tc, start, 0, &[(90, 27.5); 60]);
        let small_ring = |tc: &mut TrainerCadence, tenth: u64| {
            tc.update(
                Some(90),
                Some(18.7),
                start + Duration::from_millis(60_000 + tenth * 100),
            )
        };
        let old_ratio = (90.0_f32 / 27.5 * 18.7).round() as u32;
        for tenth in 0..150 {
            assert_eq!(small_ring(&mut tc, tenth), Some(old_ratio), "at {tenth}");
        }
        let last = (150..210).map(|t| small_ring(&mut tc, t)).last().flatten();
        assert_eq!(last, Some(90));
    }

    /// Feed `CoastingPower` (cadence, power) packets `step_ms` apart, from `start`.
    fn coast(
        cp: &mut CoastingPower,
        start: Instant,
        step_ms: u64,
        rows: &[(u32, u32)],
    ) -> Vec<u32> {
        rows.iter()
            .enumerate()
            .map(|(i, &(cad, power))| {
                let at = start + Duration::from_millis(step_ms * i as u64);
                cp.update(Some(cad), Some(power), None, at).unwrap()
            })
            .collect()
    }

    /// A `CoastingPower` whose trainer has already shown that its cadence is real.
    fn pedalled(at: Instant) -> CoastingPower {
        let mut cp = CoastingPower::default();
        cp.update(Some(90), Some(150), None, at);
        cp
    }

    #[test]
    fn should_keep_the_power_of_a_trainer_whose_cadence_is_always_zero() {
        // Such a 0 is a placeholder, as the Drivo's is over ANT+. Taken as a reading it
        // would zero the power of the whole ride.
        let mut cp = CoastingPower::default();
        let rows = [(0, 200); 60];
        assert_eq!(coast(&mut cp, Instant::now(), 1000, &rows), vec![200; 60]);
    }

    #[test]
    fn should_trust_a_zero_once_the_trainer_has_reported_one_rpm() {
        // The boundary: the smallest cadence that proves the field is measured.
        let mut cp = CoastingPower::default();
        let rows = [(0, 200), (0, 200), (1, 50), (0, 45), (0, 40)];
        assert_eq!(
            coast(&mut cp, Instant::now(), 1000, &rows),
            vec![200, 200, 50, 45, 0]
        );
    }

    #[test]
    fn should_zero_the_d500s_power_from_the_second_second_of_a_coast() {
        // Session 29, seconds 1231–1242: the rider stopped pedalling for nine seconds and
        // the D500 went on reporting up to 53 W.
        let ride = [
            (100, 129),
            (0, 0),
            (0, 31),
            (0, 46),
            (0, 51),
            (0, 50),
            (0, 0),
            (0, 37),
            (0, 37),
            (0, 53),
            (72, 84),
            (75, 90),
        ];
        let mut cp = CoastingPower::default();
        assert_eq!(
            coast(&mut cp, Instant::now(), 1000, &ride),
            vec![129, 0, 0, 0, 0, 0, 0, 0, 0, 0, 84, 90]
        );
    }

    #[test]
    fn should_keep_the_power_of_a_single_second_cadence_drop() {
        // Session 29, seconds 257–259: cadence read 0 for one second at 109 rpm, with
        // 115 W of real effort in it.
        let mut cp = CoastingPower::default();
        assert_eq!(
            coast(
                &mut cp,
                Instant::now(),
                1000,
                &[(104, 32), (0, 115), (109, 61)]
            ),
            vec![32, 115, 61]
        );
    }

    #[test]
    fn should_keep_a_one_second_drop_on_a_trainer_sending_four_packets_a_second() {
        let mut rows = vec![(90, 200)];
        rows.extend([(0, 200); 4]);
        rows.push((90, 200));
        let mut cp = CoastingPower::default();
        assert_eq!(coast(&mut cp, Instant::now(), 250, &rows), vec![200; 6]);
    }

    #[test]
    fn should_zero_power_on_the_packet_that_reaches_the_confirm_time() {
        // The boundary: 799 ms of zeros is still a glitch, 800 ms is a coast.
        let start = Instant::now();
        let mut cp = pedalled(start);
        assert_eq!(cp.update(Some(0), Some(40), None, start), Some(40));
        let just_short = start + COAST_CONFIRM - Duration::from_millis(1);
        assert_eq!(cp.update(Some(0), Some(40), None, just_short), Some(40));
        assert_eq!(
            cp.update(Some(0), Some(40), None, start + COAST_CONFIRM),
            Some(0)
        );
    }

    #[test]
    fn should_restart_the_coast_clock_after_the_rider_pedals_again() {
        let start = Instant::now();
        let mut cp = pedalled(start);
        let rows = [(0, 0), (0, 40), (85, 90), (0, 70), (0, 40)];
        assert_eq!(coast(&mut cp, start, 1000, &rows), vec![0, 0, 90, 70, 0]);
    }

    #[test]
    fn should_pass_power_untouched_when_the_trainer_reports_no_cadence() {
        let start = Instant::now();
        let mut cp = pedalled(start);
        for s in 0..5 {
            let at = start + Duration::from_secs(s);
            assert_eq!(cp.update(None, Some(150), None, at), Some(150));
        }
        // And a missing cadence breaks a run of zeros.
        cp.update(Some(0), Some(40), None, start + Duration::from_secs(5));
        cp.update(None, Some(40), None, start + Duration::from_secs(6));
        assert_eq!(
            cp.update(Some(0), Some(40), None, start + Duration::from_secs(7)),
            Some(40)
        );
    }

    #[test]
    fn should_not_invent_a_power_reading_while_coasting() {
        let start = Instant::now();
        let mut cp = pedalled(start);
        cp.update(Some(0), None, None, start);
        assert_eq!(
            cp.update(Some(0), None, None, start + Duration::from_secs(1)),
            None
        );
    }

    /// Feed the whole filter (reported cadence, power, speed) once a second, after a warm-up
    /// at 3.28 rpm per km/h, and return the (power, cadence) passed on.
    fn effort(rows: &[(u32, u32, f32)]) -> Vec<(u32, u32)> {
        let start = Instant::now();
        let mut filter = EffortFilter::default();
        let mut cadence = TrainerCadence::default();
        let warm_up = [(82, 97, 25.0); 20];
        warm_up
            .iter()
            .chain(rows)
            .enumerate()
            .map(|(i, &(rpm, power, speed))| {
                let data = IndoorBikeData {
                    cadence_rpm: Some(rpm),
                    power_watts: Some(power),
                    speed_kmh: Some(speed),
                    ..Default::default()
                };
                let at = start + Duration::from_secs(i as u64);
                let out = filter.update(&data, &mut cadence, at);
                (out.power_watts.unwrap(), out.cadence_rpm.unwrap())
            })
            .skip(warm_up.len())
            .collect()
    }

    #[test]
    fn should_give_a_cadence_as_soon_as_the_rider_pedals_after_a_coast() {
        // Session 34, seconds 2119–2129: the D500 said 0 rpm for seven seconds of pedalling.
        let push = [
            (0, 0, 9.18),
            (0, 0, 7.72),
            (0, 0, 6.07),
            (0, 63, 10.52),
            (0, 136, 15.62),
            (0, 111, 18.23),
            (0, 79, 18.80),
            (0, 100, 18.87),
            (0, 96, 19.22),
            (0, 99, 19.75),
            (70, 146, 21.43),
        ];
        assert_eq!(
            effort(&push),
            [
                (0, 0),
                (0, 0),
                (0, 0),
                (63, 35),
                (136, 51),
                (111, 60),
                (79, 62),
                (100, 62),
                (96, 63),
                (99, 65),
                (146, 70)
            ]
        );
    }

    #[test]
    fn should_give_no_cadence_for_phantom_power_during_a_coast() {
        let coast = [
            (0, 55, 24.0),
            (0, 55, 23.4),
            (0, 48, 22.8),
            (0, 55, 22.2),
            (0, 50, 21.6),
        ];
        assert!(effort(&coast).iter().all(|&(_, rpm)| rpm == 0));
        // One watt more than a flywheel makes up is the rider.
        assert_eq!(effort(&[(0, 56, 25.0)]), [(56, 82)]);
    }

    #[test]
    fn should_bridge_a_second_of_no_cadence_in_the_middle_of_an_effort() {
        // Session 29, second 258, with 115 W in it.
        let ride = [(82, 97, 25.0), (0, 115, 25.0), (82, 97, 25.0)];
        assert_eq!(effort(&ride), [(97, 82), (115, 82), (97, 82)]);
    }

    #[test]
    fn should_read_zero_again_when_a_push_ends_in_a_coast_nobody_noticed() {
        // The trainer never sends the 0 W that ends a push: only the slowing flywheel does.
        let ride = [
            (0, 0, 20.0),
            (0, 90, 22.0),
            (0, 40, 21.5),
            (0, 40, 20.5),
            (0, 40, 19.5),
            (0, 40, 18.5),
            (0, 40, 17.5),
        ];
        let out = effort(&ride);
        assert_eq!(out[1], (90, 72));
        assert_eq!(out[5..], [(0, 0), (0, 0)]);
    }

    #[test]
    fn should_not_invent_a_cadence_for_a_trainer_that_only_ever_sends_zero() {
        let mut filter = EffortFilter::default();
        let mut cadence = TrainerCadence::default();
        let start = Instant::now();
        for s in 0..30 {
            let data = IndoorBikeData {
                cadence_rpm: Some(0),
                power_watts: Some(200),
                speed_kmh: Some(30.0),
                ..Default::default()
            };
            let out = filter.update(&data, &mut cadence, start + Duration::from_secs(s));
            assert_eq!((out.power_watts, out.cadence_rpm), (Some(200), Some(0)));
        }
    }

    /// Feed `SpinDown` (power, speed) once a second and return what it said each time.
    fn spin_down(rows: &[(u32, f32)]) -> Vec<bool> {
        let start = Instant::now();
        let mut sd = SpinDown::default();
        rows.iter()
            .enumerate()
            .map(|(i, &(power, speed))| {
                let at = start + Duration::from_secs(i as u64);
                sd.update(Some(power), Some(speed), at)
            })
            .collect()
    }

    #[test]
    fn should_notice_the_coast_the_d500_missed_for_fifteen_seconds() {
        // Session 34, seconds 2100–2115 and the push at 2122.
        let coast = [
            (193, 28.01),
            (73, 25.95),
            (16, 24.48),
            (39, 23.81),
            (40, 23.18),
            (38, 22.21),
            (0, 20.91),
            (31, 20.26),
            (32, 19.61),
            (49, 18.62),
            (0, 17.27),
            (25, 16.52),
            (24, 15.91),
            (38, 15.08),
            (30, 13.73),
            (0, 12.29),
            (63, 13.52),
        ];
        let mut expected = vec![false; 5];
        expected.extend([true; 11]);
        expected.push(false);
        assert_eq!(spin_down(&coast), expected);
    }

    #[test]
    fn should_leave_a_rider_easing_off_to_a_lower_target_alone() {
        // Session 33, seconds 781–793: 223 W down to 95 W, slowing all the while.
        let eased = [
            (223, 30.62),
            (106, 29.15),
            (89, 28.71),
            (93, 28.14),
            (94, 27.56),
            (94, 27.06),
            (94, 26.54),
            (95, 26.33),
            (96, 26.23),
            (96, 26.06),
            (96, 25.86),
        ];
        assert_eq!(spin_down(&eased), vec![false; eased.len()]);
    }

    #[test]
    fn should_leave_light_pedalling_at_a_steady_speed_alone() {
        assert_eq!(spin_down(&[(50, 20.0); 30]), vec![false; 30]);
    }

    #[test]
    fn should_take_the_most_phantom_power_as_a_spin_down_and_no_more() {
        for (power, expected) in [(SPIN_DOWN_MAX_W, true), (SPIN_DOWN_MAX_W + 1, false)] {
            let rows = [(power, 24.0), (power, 23.0), (power, 22.0), (power, 21.0)];
            assert_eq!(spin_down(&rows)[3], expected, "{power} W");
        }
    }

    #[test]
    fn should_confirm_a_spin_down_at_exactly_three_seconds() {
        let start = Instant::now();
        for (early, expected) in [(Duration::from_millis(1), false), (Duration::ZERO, true)] {
            let mut sd = SpinDown::default();
            sd.update(Some(30), Some(24.0), start);
            let at = start + SPIN_DOWN_CONFIRM - early;
            assert_eq!(sd.update(Some(30), Some(20.0), at), expected);
        }
    }

    #[test]
    fn should_end_a_spin_down_when_the_flywheel_speeds_up() {
        let rows = [(0, 24.0), (0, 23.0), (0, 22.0), (0, 21.0), (40, 21.5)];
        assert_eq!(spin_down(&rows), [false, false, false, true, false]);
    }

    /// One second of the D500's packets as logged on 21 December 2026 (session 30), four a
    /// second: (power, speed), every one of them at 0 rpm.
    fn coast_with_speed(cp: &mut CoastingPower, start: Instant, rows: &[(u32, f32)]) -> Vec<u32> {
        rows.iter()
            .enumerate()
            .map(|(i, &(power, speed))| {
                let at = start + Duration::from_millis(250 * i as u64);
                cp.update(Some(0), Some(power), Some(speed), at).unwrap()
            })
            .collect()
    }

    #[test]
    fn should_pass_power_once_the_flywheel_speeds_up_before_cadence_returns() {
        // The rider pushes off again; the trainer goes on saying 0 rpm for four seconds.
        let start = Instant::now();
        let mut cp = pedalled(start);
        let rows = [
            (0, 23.65),
            (0, 23.44),
            (0, 23.23),
            (0, 23.02),
            (0, 22.80),
            (12, 22.70),
            (24, 22.97),
            (66, 23.99),
            (103, 24.73),
            (141, 25.48),
        ];
        assert_eq!(
            coast_with_speed(&mut cp, start, &rows),
            vec![0, 0, 0, 0, 0, 0, 0, 66, 103, 141]
        );
    }

    #[test]
    fn should_keep_passing_power_while_erg_slows_a_rider_whose_cadence_still_reads_zero() {
        // After the reconnect: speed falls from 25 to 22.6 km/h as ERG loads up, with the
        // rider pedalling at 170 W and the trainer still at 0 rpm.
        let start = Instant::now();
        let mut cp = pedalled(start);
        let rows = [
            (0, 3.85),
            (0, 3.85),
            (0, 3.85),
            (0, 4.89),
            (11, 7.73),
            (307, 20.25),
            (261, 25.29),
            (19, 23.70),
            (113, 23.57),
            (175, 22.55),
        ];
        assert_eq!(
            coast_with_speed(&mut cp, start, &rows),
            vec![0, 0, 0, 0, 11, 307, 261, 19, 113, 175]
        );
    }

    #[test]
    fn should_zero_phantom_power_again_when_a_short_push_ends_in_another_coast() {
        let start = Instant::now();
        let mut cp = pedalled(start);
        let rows = [
            (0, 22.95),
            (36, 22.58),
            (36, 22.40),
            (36, 22.27),
            (36, 22.08),
            (87, 24.35),
            (240, 26.87),
            (27, 24.68),
            (0, 24.27),
            (36, 23.88),
            (36, 23.61),
        ];
        assert_eq!(
            coast_with_speed(&mut cp, start, &rows),
            vec![0, 36, 36, 36, 0, 87, 240, 27, 0, 0, 0]
        );
    }

    #[test]
    fn should_take_the_rider_as_pushing_at_exactly_the_speed_rise() {
        // The boundary, in values f32 holds exactly.
        for (rise, expected) in [(PUSH_SPEED_RISE_KMH - 0.0625, 0), (PUSH_SPEED_RISE_KMH, 40)] {
            let start = Instant::now();
            let mut cp = pedalled(start);
            cp.update(Some(0), Some(0), Some(20.0), start);
            assert_eq!(
                cp.update(Some(0), Some(40), Some(20.0 + rise), start + COAST_CONFIRM),
                Some(expected)
            );
        }
    }

    #[test]
    fn should_pass_zero_through_while_the_flywheel_coasts() {
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        warm(&mut tc, start);
        assert_eq!(feed(&mut tc, start, 30, &[(0, 23.0)]), vec![0]);
        // And the coasting second teaches the ratio nothing.
        assert_eq!(feed(&mut tc, start, 31, &[(90, 27.5)]), vec![90]);
    }

    #[test]
    fn should_report_nothing_when_the_trainer_reports_no_cadence() {
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        warm(&mut tc, start);
        assert_eq!(
            tc.update(None, Some(27.5), start + Duration::from_secs(30)),
            None
        );
    }

    #[test]
    fn should_pass_the_reported_cadence_without_a_usable_speed() {
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        warm(&mut tc, start);
        let at = start + Duration::from_secs(30);
        assert_eq!(tc.update(Some(40), None, at), Some(40));
        assert_eq!(tc.update(Some(40), Some(4.9), at), Some(40));
    }

    #[test]
    fn should_learn_a_new_chainring_within_the_window() {
        // On the small ring the same 90 rpm turns the flywheel slower.
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        warm(&mut tc, start);
        feed(&mut tc, start, 30, &[(90, 18.7); 90]);
        // Thirty seconds of the old ratio have aged out by second 150.
        assert_eq!(feed(&mut tc, start, 150, &[(90, 18.7)]), vec![90]);
    }

    #[test]
    fn should_forget_ratios_older_than_the_window() {
        let start = Instant::now();
        let mut tc = TrainerCadence::default();
        warm(&mut tc, start);
        // A long stop: the old ratio is gone, so the warm-up starts again.
        let back = 30 + RATIO_WINDOW.as_secs() + 1;
        assert_eq!(feed(&mut tc, start, back, &[(186, 27.5)]), vec![186]);
    }
}
