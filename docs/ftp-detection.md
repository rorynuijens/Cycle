# FTP Detection — "FTP check-in" specification

Status: **shipped in 0.18.0** (check-in card; the ramp test shipped in 0.11.0) · Author: 2026-07-23

Automatically suggest FTP adjustments by monitoring workout completions,
in the spirit of TrainerRoad's AI FTP Detection — but deterministic,
explainable, and local. The app **never changes FTP silently**: every
adjustment is a suggestion with visible evidence and a one-tap Accept.

---

## 1. Why power curves are not enough

Classic FTP estimation (Intervals.icu eFTP, Golden Cheetah) fits a power
curve over best recent maximal efforts. ERG mode invalidates this for
indoor-only riders: the trainer caps power at the prescribed target, so
the recorded power curve reflects what workouts *asked for*, not what the
rider *could do*. Detection must therefore lean on **completion quality**:
compliance, struggle events, RPE, and heart-rate response — signals Cycle
already records or can start recording.

## 2. Data model changes (all additive)

| Change | Purpose |
|---|---|
| `DataPoint.target_watts: Option<u32>` (`#[serde(default)]`) | The target in force at each recorded second, written by the workout player from the engine. Old JSON deserialises with `None`; route/SIM rides have no target and are excluded from compliance analysis automatically. |
| `sessions.ftp_watts INTEGER` (additive `ALTER`) | FTP at ride time. Required to interpret compliance/zones after FTP changes. |
| New table `ftp_history(id, date, ftp_watts, source, note)` | Audit trail and cooldown bookkeeping. `source ∈ {'manual','suggestion','ramp_test'}`. Preferences edits also insert rows. |

**Phase-1 consequence:** the detector can only read sessions recorded
*after* target capture ships. Ship capture early so evidence accumulates
from the first ride back.

## 3. Evidence extraction (`training/ftp_detect.rs`, pure Rust)

Analysis window: the last **28 days** of sessions that have targets.
Per session, derive a `SessionEvidence`:

- **Hard segments** — contiguous runs of seconds with
  `target ≥ 0.91 × session_ftp` (threshold and above; the 91% boundary
  matches the app's zone model).
- **Compliance** per hard segment: `mean(power) / mean(target)`.
- **Struggle flag** (the ERG "spiral of death"): within a hard segment, a
  run of ≥ 10 s where `cadence < 0.8 × session median cadence` **and**
  `power < 0.95 × target` → segment *failed*. A session ended before 90%
  of planned duration whose last segment was hard also counts as a
  failure.
- **Power shortfall** (amended 2026-09-06): a run of ≥ 30 s where
  `power < 0.90 × target` fails the segment on power alone. Deliberately
  further from target, and held longer, than the cadence rule — with no
  cadence to corroborate it the evidence has to be unambiguous. Without
  this rule a ride with no cadence sensor can never fail a segment at
  all: an absent sensor reports a flat zero, `0 < 0.8 × 0` is false for
  every second, and `fail_rate` is pinned at 0 for the whole window. The
  median is taken over pedalling seconds only (cadence > 0), which is
  what makes "no sensor" distinguishable from "coasting".
- A second with **no power reading** breaks both runs rather than
  extending them: a dropout is missing evidence, not evidence of failure.
- **RPE** (1–10, if recorded).
- **HR drift** for steady hard segments ≥ 8 min:
  `mean(HR second half) / mean(HR first half)` — a proxy for aerobic
  decoupling; falling drift across weeks indicates rising fitness.
- A session is a **hard-evidence session** if it contains ≥ 10 min total
  of hard-segment time. Other rides contribute only HR-drift trend.

## 4. Suggestion rules (deterministic, first match wins)

Window summary: `n_hard` (hard-evidence sessions), `fail_rate`
(failed / total hard segments), `avg_compliance` (duration-weighted),
`avg_rpe_hard` (mean RPE over hard sessions, needs ≥ 2 values),
`drift_trend` (this window vs previous window).

Preconditions: `n_hard ≥ 3`, cooldown satisfied (§5). Then:

1. **Down** if `fail_rate ≥ 0.25`, or `avg_rpe_hard ≥ 8.5` with
   `fail_rate ≥ 0.10`.
   Magnitude: `clamp(2 + 10 × fail_rate, 2, 5)` %.
2. **Up** if `fail_rate = 0` and `avg_compliance ≥ 0.98` and
   `avg_rpe_hard ≤ 6.0`.
   Magnitude: 2%, +1% if `avg_rpe_hard ≤ 5.0`, +1% if drift improved by
   ≥ 2 percentage points; cap 5%.
3. **Up (cross-check)** if `avg_rpe_hard ≤ 6.5` and a synced
   Intervals.icu eFTP ≥ `1.03 × ftp`: suggest `min(eFTP, 1.05 × ftp)` —
   covers outdoor rides where real maximal efforts exist.
4. Otherwise: **"FTP looks right"** — the check-in still renders, with
   evidence, so the monthly rhythm is visible.

**No rise without cadence** (amended 2026-09-06): rules 2 and 3 are
skipped entirely, falling through to rule 4, unless at least one
hard-evidence session in the window recorded cadence. The power-shortfall
rule above lets the detector see *a* failure without cadence, but not the
sharpest one — in ERG the cadence goes first and power follows — so a
window with no cadence anywhere can still miss a rider coming apart.
A detector that is half blind may ease FTP and may hold it, never raise
it. The check-in says so in as many words, rather than going quiet.
Every session recorded up to 2026-09-06 is in exactly this state: no
cadence sensor is feeding the app yet.

**No rise on echoed power** (amended 2026-12-17): the trainer is now the
source of power, and in ERG the Van Rysel D500 reports the target as the
rider's power, to the watt, in 87 % of seconds. That was with its power
smoothing on; the rider turned it off (and updated the firmware) on
2026-12-17, which may end the echo. The rule stays either way. A hard segment whose power
equals its target in at least half its seconds is *echoed*: it cannot fail
on power (a ride stopped inside it still fails it), and it is left out of
the failure share and of compliance. While any echoed segment is in the
window, rules 2 and 3 are skipped and the check-in holds, saying why. Easing
on measured segments still works beside echoed ones.

Output: `FtpSuggestion { new_ftp, delta_pct, direction, evidence: Vec<String> }`
where each evidence string is a human sentence
("4 of 4 threshold sessions completed at average RPE 5").

## 5. Guard rails

- |Δ| capped at **5% per suggestion**; suggested FTP clamped to 50–500 W
  (never trust stored data blindly — CLAUDE.md §5.2).
- Cooldown: no *up* suggestion within 21 days of any `ftp_history` entry;
  *down* allowed after 7 days (overtraining protection beats rhythm).
- Dismissing a check-in snoozes it 14 days (settings key
  `ftp.check_in_snooze`, cleared by a data reset). **As built, the snooze
  hides only a verdict pointing the same way**: a snooze set on "looks
  right" or on a rise never hides a drop, and the card returns at once when
  the verdict turns. Accepting a change also sets a "looks right" snooze, so
  the cooldown that follows does not show a card with nothing to say.
- A move the caps round back to the current FTP (a rider at the 500 W
  ceiling) is shown as a hold, never as a button that sets FTP to itself.
- Accept updates the athlete profile, inserts `ftp_history`, shows a
  toast. Nothing is ever changed without the tap.

## 6. Surfaces

- **Dashboard — "FTP Check-in" row** under Coach, which opens a dialog, with
  a verdict whenever the window holds ≥ 3 hard sessions and no snooze hides it:
  suggested value, delta, evidence lines, `Set FTP to <N> W`
  (suggested-action) / `Not now`, or `Got it` on a hold. Built
  (0.18.0) in `ui/pages/dashboard/ftp_check_in.rs`; the verdict is
  `ftp_detect::check_in`. Accepting goes through `ui::ftp_change::accept`,
  shared with the ramp test, and logs source `suggestion`.
- **While it waits** (0.28.0): with fewer than three hard rides the same
  dialog counts them ("2 of 3 hard rides") and names the lowest target that
  counts, in watts. While the 21-day cooldown runs it names the first day an
  increase is possible, on a hold too. A verdict the rider set aside is
  still said, with "Check in again on 10 January" (0.29.0; it was hidden before); the snooze that accepting a change stores does not hide the date.
  `ftp_detect::card` decides which is shown; the rules are unchanged.
- **The post-ride toast offering 95 % of the best 20 minutes is gone**
  (0.18.0): in ERG that number is what the workout asked for, and it
  could contradict the check-in.
- **Preferences → Athlete**: FTP row subtitle becomes
  "Last updated <date> · <source>"; manual edits log to `ftp_history`.
  Built in 0.18.0.

## 7. Ramp test (phase 3) — SHIPPED 0.11.0

Built-in "Ramp Test" workout for when heuristics disagree or the user
wants ground truth. `FTP = 0.75 × best rolling 60 s power`, presented via
the same accept flow (`source = 'ramp_test'`). The player runs it in test
mode: step count instead of remaining time, and an end button that reads
as finishing the test rather than abandoning a session.

**As shipped, this section differs from what was specced here.** Two
changes, both deliberate (rider's call, 2026-09-23):

* **10 min warm-up, then +8% of FTP per minute, for 20 steps** — not the
  5 min / +6% written above. The workout already existed in the library
  on those terms, and keeping them meant riders who had seen it got the
  test they expected. What did change is the *length*: it ran 12 steps to
  148% of stored FTP, which a rider whose FTP is set much too low can ride
  clean off the end of. The ladder now reaches 212%, because running out
  of steps caps the result at the wrong answer for exactly the rider the
  test exists to catch.
* **The rider ends the test; the struggle detector does not.** Every
  session recorded so far reports cadence 0 for every second, so the
  detector is blind — the same gap that forced the two departures in §5.
  A power-only auto-end was considered and rejected: in ERG the trainer
  holds the power, so a sag is as likely to be a dropout as a rider
  failing, and ending a test on a dropout throws away a test that cannot
  be resumed.

The best minute is read over **elapsed seconds, not recorded points**:
sixty points spanning five minutes of a stuttering trainer are not a
minute's effort. Seconds with no reading count as zero, so a gap pulls the
window down — the safe direction for a number about to become the rider's
FTP. A result implying an FTP outside 50–500 W is refused rather than
clamped (§5.1): clamping would put a number in front of the rider that
nothing in their ride supports.

Test rides are flagged on the ride itself (`sessions.is_ftp_test`, schema
v7) and skipped by `session_evidence`. A ramp test is built to end in
failure, so counted as training it reads as a hard session that came
apart — and passing one would argue for easing the very number it was
ridden to establish.

## 8. Module layout & threading

- `training/ftp_detect.rs` — evidence extraction, window summary,
  suggestion rules. Zero GTK, zero async; fully unit-testable.
- `data/db.rs` — `ftp_history` CRUD; windowed session query returning
  `(id, ftp_watts, rpe, data_points_json)`.
- Analysis runs on the tokio runtime via `spawn_to_main` (session JSON
  can be megabytes; never parse on the GTK main thread).
- `ui/pages/player.rs` — one-line change: stamp `target_watts` into each
  recorded `DataPoint`.

## 9. Testing

Synthetic-session builder (targets + power/cadence/HR traces + RPE), then:

- perfect compliance + RPE 5 → up suggestion, magnitude 3–4%
- one spiral-of-death segment in three → down suggestion
- `n_hard < 3` → no suggestion regardless of quality
- cooldown and snooze guards hold
- pre-capture sessions (no targets) are ignored
- magnitude caps at 5% even for extreme inputs
- zone boundary: target at exactly 90% vs 91% of FTP classifies
  correctly (boundary tests per CLAUDE.md §3)

## 10. Phasing

1. **Capture** (ship first, invisible): `target_watts` in DataPoint,
   `sessions.ftp_watts`, `ftp_history` + Preferences logging.
2. **Detector** — `training/ftp_detect.rs`, built 2026-09-06 with the two
   amendments above; 33 unit tests, no caller yet.
   **Check-in card** — shipped in 0.18.0. It needs ≥ 3 hard sessions of
   new-format data before it can say anything: on 2026-09-06 the window
   held exactly one (the 4×4, 16 min at 115 % FTP, compliance 0.99), and
   nothing scheduled before the program expires on 2026-09-27 reaches
   91 % FTP — the sweet-spot sessions sit at exactly 90 %. By 2026-10-23
   the window held three (two 4×4s and a 5×3: 13 of 13 intervals at 99 %,
   RPE 4.3), and the verdict was a hold only because none recorded cadence;
   the first cadence sensor reached the app in 0.17.0.
3. **Ramp test** workout + test mode.
4. **Polish**: Intervals.icu eFTP cross-check, optional Claude-written
   explanation prose on the check-in card (facts stay deterministic).
