# Roadmap

The release schedule for Tour du Salon, to July 2027. Until now it lived in Claude Code's
local project memory. This file is now the copy that counts: when a date or a release's
contents change, change it here in the same commit.

Releases are weekly, on Fridays. Each date is a **latest-by** date: a release ships early
when it is ready. No releases on 25 Dec or 1 Jan. Version numbers stay `0.x.0`; whether
there will be a 1.0 has not been decided.

The rider accepted this schedule on 2026-11-06. 0.26.0's contents were settled on
2026-12-01.

## Status (2027-01-01)

- **Shipped:** 0.26.0 and 0.26.1, both on 2026-12-16. 0.26.1 holds the rider's own sounds,
  which just missed 0.26.0. 0.27.0, virtual shifting with the Di2 hood buttons, and 0.27.1,
  the trainer as the source of all data, both on 2026-12-17. 0.27.1 went out before its
  first ride on the D500 (rider, 2026-12-17). 0.27.2, gear presets, sensor choice and
  Bluetooth recovery, on 2026-12-26. 0.27.3, the Fitness page's memory and the cadence
  after a reconnect, on 2026-12-26, before a ride with it (rider, 2026-12-26). 0.27.4, a
  lost trainer and unnoticed coasting, on 2026-12-27, before a ride with it (rider,
  2026-12-27). 0.27.5 and 0.27.6 together, as 0.27.6, on 2026-12-30, after a ride with them.
  0.27.7, the cadence after a change of chainring, also on 2026-12-30, before a ride with it
  (rider, 2026-12-30). 0.27.8, the 3D view's battery use, the same day, after the rider's
  review in the app. 0.28.0, passing animals, speed wind and the FTP check-in, on
  2026-12-31, before a ride with it (rider, 2026-12-31). 0.29.0, one Dashboard in place of
  Dashboard and Fitness, the same day, after the rider's review in the app.
  0.29.1, the Plan page in place of Coaching, on 2027-01-01, after the rider's review in
  the app. 0.29.2, Do As Planned and a suggestion that is really easier, the same day,
  after the rider's review in the app.
- **Next:** 0.30.0, spin-down and FIT/TCX course import.
- **Hardware:** the Van Rysel D500 arrived on 2026-12-16 and is the live trainer, over
  Bluetooth. See [decisions/hardware.md](decisions/hardware.md).

## Schedule

| Version | Latest by | Contents |
|---|---|---|
| 0.23.0 | 13 Nov 2026 | Audio and ambient beds; README fixes 0a–0c (**shipped**, plus 0.23.1) |
| 0.24.0 | 27 Nov 2026 | Weather and time of day (**shipped**) |
| 0.25.0 | 4 Dec 2026 | Your own rider (**shipped** 1 Dec) |
| 0.26.0 | 11 Dec 2026 | FTMS Control Point responses and status (1a, 1b); Claude model move; GNOME 51 runtime (**shipped** 16 Dec, plus 0.26.1: the rider's own sounds and night sounds) |
| 0.27.0 | 8 Jan 2027 | Virtual shifting with the Di2 hood buttons: `sim_parameters()`, gears, D-Fly, keyboard and clicker, HUD (**shipped** 17 Dec) |
| 0.27.1 | 8 Jan 2027 | The trainer as the source of all data, with a steadied D500 cadence (**shipped** 17 Dec, before its first ride) |
| 0.27.2 | 8 Jan 2027 | Gear presets: chainring, cassette and reference gear in Preferences → Training (moved from 0.27.0, then from 0.27.1, rider 2026-12-17); publish planned workouts to the Intervals.icu calendar (rider, 2026-12-19); sensor choice and Bluetooth recovery (**shipped** 26 Dec) |
| 0.27.3 | after 0.27.2 | The Fitness page's memory: read synced rides one at a time and hand the memory back (rider, 2026-12-21); the trainer's cadence after a reconnect (rider, 2026-12-26) (**shipped** 26 Dec) |
| 0.27.4 | after 0.27.3 | A lost trainer comes back during the ride, whatever else is connecting; coasting the trainer does not notice (rider, 2026-12-27) (**shipped** 27 Dec) |
| 0.27.5 | after 0.27.4 | Smaller memory savings: the 3D world after a ride, silent sound loops, matching synced rides (rider, 2026-12-21); cadence as soon as the rider pedals after a coast (rider, 2026-12-27) (**shipped** 30 Dec, in 0.27.6) |
| 0.27.6 | after 0.27.5 | Dialogs that stayed in memory; API keys read only when needed; one timer per ride; a question before a new ride replaces one under way (rider, 2026-12-27) (**shipped** 30 Dec) |
| 0.27.7 | after 0.27.6 | The trainer's cadence after a change of chainring (rider, 2026-12-30) (**shipped** 30 Dec) |
| 0.27.8 | after 0.27.7 | The 3D view's battery use (rider, 2026-12-30; moved from 0.27.7 the same day) (**shipped** 30 Dec) |
| 0.28.0 | 15 Jan 2027 | Sounds of passing animals, with distance, pan and Doppler; wind that follows riding speed; the FTP check-in says what it is waiting for (rider, 2026-12-26) (**shipped** 31 Dec) |
| 0.29.0 | 15 Jan 2027 | One Dashboard: form in the centre, what each session does to it, the coach's pick, and the Fitness page folded in (rider, 2026-12-31) (**shipped** 31 Dec). The number was free: its first contents went into 0.27.0 |
| 0.29.1 | 15 Jan 2027 | The Plan page in place of Coaching: the whole plan as a sheet, a builder with a live outline, and "plan" for "program" everywhere (rider, 2026-12-31) (**shipped** 1 Jan) |
| 0.29.2 | after 0.29.1 | Do As Planned: start the original workout from the Dashboard when something else is suggested; an easier suggestion that really lowers the load (rider, 2027-01-01) (**shipped** 1 Jan) |
| 0.30.0 | 22 Jan 2027 | Spin-down (1c), FIT/TCX course import (3d); power match (1d) dropped (rider, 2026-12-17) |
| 0.31.0 | 29 Jan 2027 | W′ balance |
| 0.32.0 | 5 Feb 2027 | Route generator |
| — | 8–12 Feb 2027 | Re-sweep week, no release |
| 0.33.0–0.43.0 | 19 Feb → 30 Apr 2027 | Repair run (11 releases) |
| 0.44.0–0.46.0 | 7, 14, 21 May 2027 | Route segment records |
| 0.47.0–0.50.0 | 28 May → 18 Jun 2027 | Translation (i18n) |
| 0.51.0–0.52.0 | 25 Jun, 2 Jul 2027 | Progression levels |

The item codes (1a, 1b, 1c, 1d, 3d, 0a–0c) come from an outside roadmap brief that is not
in the repository. The brief's rules still apply: one item per branch or PR, README and
metainfo updated with each item, and the `stylized-route` skill loaded for anything that
touches the 3D route or ride physics.

New features land before the re-sweep. That way the re-sweep and the repair run's string
sweep cover their code and strings.

## The manual, with every release

The manual is a Presence deck, [manual/slides.md](manual/slides.md). Each release asks one
question: does it change anything a rider sees or does? That means a new or removed feature, a
changed button, key, setting or limit, or a screen that looks different. If so, the manual and
its screenshots are updated in the same release. If not, it stays as it is (rider, 2027-01-01).
The checklist is in `CLAUDE.md` §4.6, and
`scripts/preflight.sh` refuses a release until the deck is stamped for its version.

## Release by release

### 0.26.0 and 0.26.1: FTMS control, model move, GNOME 51, sounds (shipped 16 Dec 2026)

1. **FTMS Control Point responses and status (1a, 1b): built.** The app listens for the
   trainer's answers, takes control back when it is lost, and says so when it is refused
   (`devices/ftms_control.rs`). Riding the D500 added three fixes: a sensor outranks the
   trainer's own power and cadence, connecting no longer holds up the trainer, and the 3D
   world is silent while hidden.
   Still open: the pedals report 0 W for single seconds mid-effort. The raw packet is logged.
2. **Claude model move: built.** Sonnet 5.5 everywhere, Opus 5.5 for the program builder.
   See [decisions/ai-and-coaching.md](decisions/ai-and-coaching.md).
3. **GNOME 51 runtime: built.** The rider checked it in the running app. That turned up an
   older fault: the workout page's numbers kept the window 1004 px wide, so at half a screen
   the menu and close buttons were cut off. Fixed in the same change.
4. **The rider's own sounds: shipped in 0.26.1.** Sounds in the app's data folder play in place of the
   bundled ones, and each biome has its own night sounds. The rider's set is made with
   ElevenLabs and never ships. See [decisions/audio.md](decisions/audio.md).
   Still open: hear it in the installed Flatpak, with the rider's sounds and without them.

### 0.27.0 – 0.32.0: trainer features

Virtual shifting and the Di2 buttons moved to the front on 2026-12-16: the D500 has a single
Zwift Cog, so a route can't be ridden properly without them. The FE-C pages 0x32 and 0x37
that 0.27.0 used to hold are dropped with the Drivo, the only ANT+ trainer.

Traps already found while reviewing the brief:

- FE-C caps Crr at 0.0127, so it clamps above k≈3.2. The brief's 0.0255 applies to FTMS
  only.
- FTMS sends Cw 0.51, but the app's physics uses ½·1.22·0.32 ≈ 0.195. The two must match.
  Even when they do, Cw clamps above k≈2.36.
- FTMS opcode 0x11 has no weight field, so only FE-C page 0x37 can match the app's mass.
- **Shifting on a flat road lags.** `route_player.rs` sends SIM only on a grade change of
  at least 0.1 % or on the 5 s keepalive. At 0 % grade, a shift changes neither. Send on
  any parameter change.
- Apply the gear factor *after* the 1 %/s slew in `trainer_grade_percent`. Otherwise a
  shift ramps in instead of biting.
- The power identity `F_trainer·v = F(k·v)·k·v` holds only at 100 % difficulty, with no
  max-grade limit, no 55 km/h limit and no bend braking. Test that case only.
- The D-Fly protocol comes from an open-source app and hasn't been verified on hardware.
  Use facts from it, not code: one of the projects has no licence.
- `fitparser` panics on truncated FIT files. Guard FIT course import the way `fit.rs`
  already guards activity import (`validate_fit_header`).
- Routes have no surface data, whatever the brief says.
- Power match (1d) is dropped (rider, 2026-12-17): the trainer is the source of all data,
  so there is no pedal power to steer it by. See
  [decisions/rejected-features.md](decisions/rejected-features.md).
- Leave room in `sim_parameters()` for wind. It's wanted later as a game element, not as a
  realism setting.

#### 0.27.0: build status

1. **Core: built on `feat/virtual-shifting-core`, compiled and passing the CI gate.**
   `training/gearing.rs` (12-speed road gearing, shift up/down, factor), `sim_parameters()`
   and `sim_needs_sending()` in `route_engine.rs`, and `SimParameters` through to the FTMS
   command. The gear factor is applied after the slew; SIM goes out on any change of the road,
   which fixes the flat-road lag. Cw now matches the app's physics (0.195, sent as 0.20 in the
   field's 0.01 step) instead of 0.51, so resistance in the reference gear is lighter than
   before. Gear factor is held at 1.0 until the inputs exist.
2. **Di2 hood buttons: built, not yet ridden.** The packet format was read from the rider's
   derailleur on 2026-12-17 (`devices/dfly.rs` holds it, with tests on the real bytes). The
   derailleur is a fourth card on the Devices page; a shift goes to the trainer at once, not
   at the next tick. `[` / `]` shift too. The gear is a reading beside cadence (the rider's
   choice: no mouse buttons for it).
   Presses come as kind 1 and kind 4; counters survive a reconnect, so the first message on
   a link only sets the starting point (the first press after a connect is lost).
3. **Gear in the 3D HUD: built.** A Gear tile under Cadence, with a ladder of one bar per gear
   lit up to the one in use; the Ghost tile moves down a slot.
4. **Clicker: built, not tried on a clicker.** Page Down shifts harder and Page Up easier,
   beside `]` and `[`.
5. **README and metainfo: done** for 0.27.0.
6. **Gear presets: moved to 0.27.1, then to 0.27.2** (rider, 2026-12-17), built as the brief asks: chainring
   and cassette presets in Preferences → Training, and the reference gear that matches the
   real Cog. With two hood buttons there is no front shift; settled 2026-12-19: the front ring
   is shifted on the bike (see 0.27.2's build status).

#### 0.27.1: build status

Gear presets moved out to 0.27.2 (rider, 2026-12-17), so 0.27.1 holds this one item.

1. **The trainer is the source of all data** (rider, 2026-12-17): it outranks the pedals
   and cadence sensors, reversing the 0.26.0 fix. The D500's cadence, which runs to double
   for seconds at a time, is worked out from its speed (`devices::ftms::TrainerCadence`).
   Built on `fix/trainer-source-of-data`, PR #14, with the review's fixes: the FTP
   check-in ignores intervals whose power echoes the ERG target and holds rather than
   raising FTP while any are in its window; a relayed 0 bpm is no heart rate; the cadence
   steadier waits for 45 readings and follows a chainring change. Awaiting a ride on the
   D500 (2026-12-18), in ERG and on a route, with its power smoothing now turned off.
   **Shipped 2026-12-17**, before that ride, at the rider's call. If the ride finds a
   problem, the fix goes into 0.27.2.

#### 0.27.2: build status

1. **Gear presets: built**, on `feat/gear-presets`. The rider rode a route with them on
   2026-12-21: they worked. Preferences → Training → Drivetrain holds the chainring ridden,
   the cassette (Ultegra 11–34 or 11–30) and the trainer's cog. A combination the trainer
   cannot take is not stored, and the row says why. The rider's bike is the default; its
   front ring is shifted on the bike, never by the app (`docs/decisions/hardware.md`).
2. **No power while coasting: built**, on `fix/coasting-power` (from the 18 Dec ride).
   The D500 works its power out from the flywheel, so at 0 rpm it went on reporting
   30–55 W while the flywheel spun down: 168 coasting seconds, 2 % of the ride's work
   (session 29). `devices::ftms::CoastingPower` zeroes the trainer's power once its cadence
   has read 0 for 0.8 s, which on the D500 is the second zero in a row. One zero is not
   enough: its cadence also drops to 0 for a single second mid-effort, with real power in
   it, and that power is kept. Replayed on session 29: 125 seconds zeroed, average power
   121.4 → 119.0 W. A trainer whose cadence has only ever read 0 on the connection keeps its
   power: that 0 is a placeholder. Ridden on 21 December (session 30): it worked, but the
   D500 went on saying 0 rpm for up to six seconds after the rider pushed off again, and
   real power was zeroed in about 25 seconds of the ride. A rise in speed of 0.5 km/h now
   counts as pushing. Confirmed on session 32 (2026-12-22).
3. **Choose where power and cadence come from: built**, on `fix/coasting-power` (rider,
   2026-12-18). Preferences → Training → Sensors: Power is the trainer's or the power
   meter's, Cadence the trainer's or a sensor's, the trainer by default for both. The other
   source stands in while the chosen one is quiet. A power meter shows as a 3-second average
   and is recorded every second, with a lone 0 W between two readings carried over. The rider
   approved the setting on 2026-12-22; its wording is part of the plain-language work in
   0.41.0. On session 30 the pedals read 1–4 % under the trainer at 175 W.
4. **A lost Bluetooth link: built**, on `fix/coasting-power` (rider, 2026-12-21). On
   session 30 the D500's link dropped in the second sweet spot block. The app never noticed:
   the trainer held 175 W into the recovery, and the banner said only that speed had dropped
   out. The device manager now acts on BlueZ's disconnect for every Bluetooth device, so the
   toast, the reconnect scans and the row on the Devices page follow, and the trainer is
   given its last target again when it returns. The banner names the trainer. Why the link
   dropped is not known. Tested on 2026-12-26 (session 33): the rider cut the trainer's
   power twice in an ERG ride. It was connected again 14 s and 11 s after the loss was
   noticed, and held its target afterwards.
5. **A Bluetooth adapter that crashes: built**, on `fix/coasting-power` (rider, 2026-12-22).
   On session 32 the laptop's own Bluetooth failed four times. Once it came back as `hci1`
   while the app went on asking `hci0`, so nothing reconnected until a restart, and every
   sensor was then saved a second time under the new name. The device manager now checks the
   adapter every two seconds, moves to the one that is there and says so in a toast. Devices
   keep one address on any adapter, and the doubled rows are folded together at launch. In a
   ride, a device that was connected is searched for until it is back; the shifters and
   devices not seen that session get five scans. A first forced reset failed: the adapter
   came back as `hci0`, and a reconnect already under way was cancelled without the Devices
   page hearing of it. Fixed, with connections now dropped the moment the adapter goes and
   only devices the scan has heard connected. A second forced reset on
   2026-12-22 passed: trainer, pedals and cadence sensor were all back 9 s after the
   adapter. The full ERG ride on 2026-12-26 had no adapter error, with Wi-Fi off. That was
   the last hardware check for 0.27.2.
6. **Planned workouts on Intervals.icu: built**, on `feat/publish-planned-workouts`. The
   rider checked it on 2026-12-22: planned workouts show up in their calendar, and so does a
   workout moved to another date. One way and off by default, with a switch in Preferences →
   Integrations → Intervals.icu. A ridden workout stays on that calendar. Intervals.icu works
   out its own load, so its figure can differ from the app's (72 against 78 for a sample).

**Shipped 2026-12-26**, all six together (PR #17).

#### 0.27.3: build status

**Shipped 2026-12-26**, at the rider's call without a test ride first. A problem found on the next
ride goes into 0.27.4.

1. **The Fitness page's memory: built** (2026-12-26). Every visit loaded the cached streams of all synced rides and runs at
   once: about 344 MB of text for 982 rides and 361 runs. Measured again on 2026-12-21, in a debug build and for the loading code
   alone, without the window: 48 MB before, 766 MB after one load, 773 MB after two and
   1,469 MB after three. An earlier measurement that day had it level off at about 1,150 MB
   after two; it does not reliably level off there. `malloc_trim` brought it back to 78 MB,
   so it is freed memory the allocator keeps, not a leak.
   Now each activity is read on its own, added to small totals
   (`training::analytics::SyncedFigures` and `RunFigures`) and let go. The adding up also
   moved off the GTK thread. On a copy of the rider's database, in a debug build and without
   the window, the page's data went from about 715 MB held after every visit to 94 MB after
   three. The zones, heart rate, power curve and pace curve came out identical to the old
   code's at every FTP, maximum heart rate and date tried. `malloc_trim` is not needed.
2. **The trainer's cadence after a reconnect: built** (rider, 2026-12-26). Still to check on
   a ride, together with 0.27.4. Once the trainer was back mid-ride, its cadence could
   be recorded far too low: on 2026-12-26 it read 0–4 rpm for about 15 seconds while the pedals read about 90. Power and ERG were not
   affected. The cause: `devices::ftms::TrainerCadence` counted packets as seconds, and the
   D500 sends four a second, so six seconds of a held 4 rpm passed for a change of gear. It
   now counts one reading a second, keeps what it learnt when the trainer reconnects, and
   takes the ratio most readings agree on instead of their median. Replayed on the four
   logs with a crank cadence beside the trainer's, the average error went from 2.9, 6.3,
   1.8 and 2.3 rpm to 1.8, 3.2, 1.6 and 1.6.

#### 0.27.4: build status

**Shipped 2026-12-27**, at the rider's call without a test ride first.

**1. A lost trainer comes back during the ride.** On 27 December the D500's power was cut for at most
6 seconds during a ride on 0.27.3, and it was not back when the rider gave up 71 seconds
later.

- **The first 33 seconds:** a cadence sensor had started connecting a second earlier.
  Connections take turns, so nothing looked for the trainer.
- **The next 39 seconds:** two scans ran and never led to a connection. Why is not known,
  and the log did not say whether they heard the trainer. One lead, not proven: it was found
  2 seconds after the app's own sound to the Bluetooth headphones stopped.

**Built:** the app connects straight to the lost trainer, calling
off any other connection, and alternates that with short scans until it is back. Other
sensors wait until then. The log now says whether each scan heard the trainer.
Replayed on a simulated BlueZ with a sensor that took 18 seconds to connect: the trainer
was connected 1 second after it was on the air again, against 10 seconds the old way.

**2. Coasting the trainer does not notice.** On the same day's ride (session 34) the rider
stopped pedalling after the second interval, and the D500 went on reporting a cadence for 15
seconds: 0–49 W was recorded, with 80 falling to 40 rpm worked out from the slowing
flywheel. `devices::ftms::SpinDown` now takes a flywheel that slows steadily for 3 seconds
under no more than 55 W as a coast. On that ride it would have cut in after about 4 seconds.
Checked against the recorded D500 workouts. The trainer's raw readings are now logged once a
second, so the rule can be checked against them.

**Still to check on a ride**, with the headphones playing: several power cuts, one of them
while the cadence sensor is connecting, and a long coast after a hard effort. This also
checks the cadence fix of 0.27.3.

**Not fixed:** the opposite error. After a coast the D500 goes on saying 0 rpm for seconds
while the rider pushes (86 seconds of session 34 have power at 0 rpm). The power is kept. Goes into 0.27.5.

#### 0.27.5: build status

**Shipped 2026-12-30** in 0.27.6, with no release of its own. The memory savings (1–3) moved here from
0.27.4 on 2026-12-27; they were found on 2026-12-21. The cadence fix (4) was added on
2026-12-27.

1. **The 3D world after a ride: built** (2026-12-27). `CourseView` kept the last world until
   another ride was opened, and the workout page and the route page each hold their own.
   `CourseView::leave` now drops it, on the graphics card too, once the ride is over and
   another page is showing (`chrome::ride_is_left`). A world still being built is dropped as
   well.
   Measured on a long route (6,980 points) in a debug build, the 3D view alone: 354 MB while
   riding, 210 MB after leaving, where all of it used to stay. The view started at 138 MB.
   What is left above that is freed memory the allocator keeps: a second world built and
   dropped adds almost nothing.
   Leaving fullscreen now stays on the page that is showing. It used to go back to the page
   fullscreen was entered on, which after a finished ride would now be an empty road.
2. **Silent sound loops: built** (2026-12-27). Each decoded loop of the rider's own set takes
   5 MB, and silent ones were freed only once the whole mix had rested for a minute. Each is
   now timed on its own and freed after a minute of silence (`Mixer::forget_silent`), then
   decoded again when next wanted. The beds playing when a ride was left were never freed at
   all; they now are. Tested on the mixer, not measured in a ride. A ride through every biome
   could hold about 55 MB before (worked out, not measured).
3. **Matching synced rides: built** (2026-12-27). `reconcile_icu_links_within`
   (`data/db/sessions.rs`) loaded every sample of every recorded ride, even when one needed
   matching. It now loads only the unmatched rides, one at a time. Measured on a copy of the
   rider's database, 34 rides with 2 unmatched, in a debug build: the peak went from 28.5 MB
   to 5.4 MB, and the time from 0.34 s to 0.07 s.
4. **Cadence after a coast: built** (rider, 2026-12-27), and seen to work on the ride of
   2026-12-30: it was back within about a second of pedalling. The D500 goes on
   saying 0 rpm for up to seven seconds once the rider pedals again. More than 55 W at 0 rpm,
   or any power once the flywheel has sped up, is now taken as pedalling, and the cadence is
   worked out from the flywheel's speed like the rest of the ride. A one-second 0 in the
   middle of an effort is bridged the same way. `devices::ftms::EffortFilter` holds the
   trainer's power and cadence rules together, so they are tested as one.
5. **A finished route ride is always saved: built** (rider, 2026-12-27). With the 3D view
   showing, a route ride was only saved when "See Ride Summary" was pressed. Going to another
   page left no way back to that button, and the next ride was then written over the
   unfinished one's checkpoint. Leaving the page now does what the button does: the ride is
   saved and its summary shown. Closing the app with the card up still relies on the recovery
   offer at the next start, which can miss the last 30 seconds.

#### 0.27.6: build status

**Shipped 2026-12-30**, together with 0.27.5. All four were built on 2026-12-27, and the
rider checked them in the app on 2026-12-30.

**The ride of 2026-12-30** (80 minutes, a route, Wi-Fi off), on this code: a script dropped the trainer's
Bluetooth link three times, and it was back in 5 to 7 seconds each time. The ride was saved whole.
**Still not tested:** a trainer without power for some seconds, as on 27 December, since the
rider can't cut it while riding; and a drop while the cadence sensor is connecting.

1. **Dialogs that stayed in memory.** Eight dialogs and windows were never freed after they
   closed, because a handler inside them held its own widget: effort rating (about 19 MB a
   time, in a debug build), schedule (about 7 MB), the workout editor, Preferences, time off,
   the program builder, the first-run wizard and a planned session's details.
   `src/ui/leak_tests.rs` opens and closes each one and checks that nothing is left. It needs
   a display, so CI does not run it.
2. **API keys.** Preferences kept a copy of each key for as long as the app ran. A key is now
   read when Preferences describes it and again when Edit is pressed. A key that could not be
   saved now says so; it used to say "API key saved". It stays in the field and can be saved
   again. The save tick only shows for a key the rider typed.
3. **One timer per ride.** Loading a second workout without cancelling the first left both
   one-second timers running, so the ride recorded two points a second. `ui::RideTurn` ends
   the earlier ride's timer. Routes had the same fault and use the same fix.
4. **One ride at a time.** Starting a ride while another was under way replaced it without a
   word, and the new one was written over its checkpoint. The rider is now asked, and can end
   the current ride, which saves it and shows its summary; the new ride is then started by
   hand. A workout loaded but never started is let go when another ride starts: pedalling used
   to start it beside a route, and the route was not saved. `window::ride_guard`, tested in
   the real window (needs a display).

#### 0.27.7: cadence after a change of chainring

**Shipped 2026-12-30**, not yet ridden. Found on the ride of that day, in code older than 0.27.5. The rider shifted to
the big ring, and the recorded cadence was about 40 % too high (some 145 rpm for a real 105)
for some three minutes in all. `devices::ftms::TrainerCadence` works cadence out from the
trainer's speed and the gear it has learnt. It took a new gear only after 20 readings in a
row that agree within 6 %, and the D500's own cadence is seldom that steady. The ratio went
from about 3.27 to 2.3 rpm per km/h, the size of a chainring change.

Built: a bigger chainring is taken when 8 of the last 12 readings agree on it, and the ring the
rider left is taken again when 6 of the last 8 are back on it. Any other change still needs the
20 in a row. Replayed on the logs, the average error on that ride goes from 2.3 to 0.9 rpm
(measured against gears worked out afterwards, as no crank sensor was logged). The shift takes
some 10 to 15 seconds to follow, longer when the guesses are wild. The ride of 2026-12-22 did have
a crank sensor: it shows 2.2 on the big ring and 3.25 on the small one. The other three logged
rides come out the same as before.

#### 0.27.8: the 3D view's battery use

Found on the ride of 2026-12-30. **Shipped 2026-12-30**, reviewed by the rider in the
app and measured on battery. The laptop drew a steady 21–22 W during the ride, against
about 9 W shortly before it, and the battery went from about 69 % to 17 % in 80 minutes. The
3D view is the likely cause, not a proven one: the graphics chip's load was not recorded.

- It drew 3840×2400 pixels on a 2560×1600 screen at 133 % scaling, 2.25 times what the
  screen can show.
- It asks for a frame at every refresh, and the screen runs at 144 Hz.

Measured on the laptop's own graphics chip, on a private display like its screen, with
`measure_the_3d_views_load` (`ui/widgets/course_view.rs`): the 3D view kept the chip 85 % busy
at its top speed and still reached only 124 to 132 of the 144 frames. Drawing the scene itself
was the smaller part: at next to no pixels the view still took 59 %.

1. **The screen's own pixels: built.** `ui/widgets/screen_pixels.rs` lays the view out so that
   one of its pixels is one of the screen's, the finishing pass and the HUD included. The
   oversized picture used to soften the edges; four samples in each pixel now do that, for
   one to three points more of the chip.
2. **About 60 frames a second: built.** A frame stays up for a whole number of refreshes, so a
   144 Hz screen gets an even 72. GTK stops following the screen when a refresh has nothing to
   draw, and frames were then up for one to five refreshes; one faint pixel drawn on those
   refreshes keeps it in step (851 of 858 frames up for exactly two).
3. **Flickering birch bands and cow patches: fixed.** The rider saw both on 2026-12-30, in
   review. They were older faults that the softer picture partly hid. A birch's bands were
   rings around the trunk that bent differently from it in the wind, so the trunk showed
   through; they are now lengths of the trunk. Depths were worked out from the route's start,
   and kilometres away the rounding put a cow's patch behind its flank; they are now worked
   out from the eye, for everything in the scene.

With all three, the chip is 42 to 47 % busy. On battery, fullscreen, old and new
in turn twice: 21.6 and 19.9 W before, 14.5 and 13.4 W now, about a third less. The laptop
at rest drew about 8 W. Not measured on a real ride yet. The rider
found it as smooth and sharp as before, and the flicker gone (2026-12-30).

#### 0.28.0: passing animals, speed wind and the FTP check-in (15 Jan 2027)

Three items. If the week gets tight, the wind is the one to drop.

1. **Passing animals:** each encounter has its own sound, placed by distance and direction,
   with Doppler as the rider passes. `DOPPLER_SCALE` starts at 1.0 (real physics); the rider
   tunes it by ear. The takes are made, but must be softened like the other sounds first.
2. **Wind that follows riding speed.** It must not work against the calm the sounds are for.
3. **Say why the FTP check-in is quiet** (rider, 2026-12-26). The card on the Fitness page
   is hidden until three rides in 28 days have at least 10 minutes at 91 % of FTP or more,
   and no rise is offered within 21 days of an FTP change. Nothing tells the rider either
   rule is what they are waiting on. Show the progress instead, along the lines of "2 of 3
   hard rides, next increase possible from 7 January". Only the display changes, not the
   rules (`training/ftp_detect.rs`); update `docs/ftp-detection.md` with it.

**Shipped 2026-12-31**, not yet ridden. The sounds are approved by ear, with the Doppler
shift at three times the real one.

Also fixed: crossings a slow rider never met. They started 25 to 30 m ahead, but counted as
too late from 33 m, so below 8 to 20 km/h, by kind, the deer, squirrel, rabbits, snake, frogs
and tumbleweed were skipped.

#### 0.29.0: one Dashboard (15 Jan 2027)

The Dashboard and Fitness pages become one, with form in the centre and pictures in place of
most of the AI text. Decided by the rider on 2026-12-31, and to ship before 0.30.0. The
design, the rules, the memory limits and the build order are in
[DASHBOARD_PLAN.md](DASHBOARD_PLAN.md).

The main risk was memory: the Fitness page read every ride's samples, and the Dashboard
reloads far more often than Fitness was opened. The samples are now read once and kept as
totals. Over 60 visits the memory in use levels off, and the peak is lower than in 0.28.0.

**Shipped 2026-12-31**, after the rider's review in the app.

Also fixed: easing could pick a session no lighter than the planned one, and the weekly load
counted some synced rides twice.

#### 0.29.1: the Plan page (15 Jan 2027)

The Coaching page becomes the Plan page: the plan and the plan builder, and nothing else. Decided
by the rider on 2026-12-31, to ship before 0.30.0. The design, the rules and the build order are
in [PLAN_PAGE.md](PLAN_PAGE.md).

It brings two things forward: the split of `coaching/plan.rs` from 0.42.0, and a fix for plans
with recovery every third week, whose recovery weeks were labelled wrong.

**Shipped 2027-01-01**, after the rider's review in the app.

### Re-sweep (8–12 Feb 2027)

The findings from the 0.10.0-era audit are out of date. Run the three sweeps again against
main and diff the results against the old snapshot:

1. UI/HIG against CLAUDE.md §1.
2. Dead code, duplication, comments and test gaps.
3. Bugs and security against CLAUDE.md §2.2–2.4 and §5.

Every claim in a sweep must quote a line. Phase 0 of `docs/REFACTOR_PLAN.md` (measure)
runs in this week too.

### Repair run (0.33.0 – 0.43.0, 19 Feb → 30 Apr 2027)

Eleven releases with no new features. Each release owns a *territory* and reads every line
in it. Refactor steps from `docs/REFACTOR_PLAN.md` ride along in the matching territory.

| Version | Date | Territory | Refactor plan steps |
|---|---|---|---|
| 0.33.0 | 19 Feb | Ride cockpit | Phases 1 and 2 (players) |
| 0.34.0 | 26 Feb | 3D world (everything 0.20–0.25 added) | `course_view`, `ride_hud` |
| 0.35.0 | 5 Mar | Numbers you trust (`data/session`, `workout`, `import`, `training/`) | Phase 8 (no-AI tests) |
| 0.36.0 | 12 Mar | Data layer (`data/db/*`) | db fixtures, Garmin tests |
| 0.37.0 | 19 Mar | Devices, the light release kept as slack | `devices.rs`, ANT fixtures, spill-over |
| 0.38.0 | 26 Mar | Files we're handed (import, fit, route, transfer) | FIT fixtures |
| 0.39.0 | 2 Apr | Calendar | Phase 3 (calendar) |
| 0.40.0 | 9 Apr | `ai/*` | ai fixtures, rename proposal |
| 0.41.0 | 16 Apr | Library, preferences, onboarding; plain language in the last two | Garmin-first onboarding |
| 0.42.0 | 23 Apr | Dashboard, coaching, summary | Blueprint pilot on SummaryPage |
| 0.43.0 | 30 Apr | Cross-cutting, including the string sweep i18n needs | Wrap-up; decide on Blueprint rollout |

**Phase 10 of `docs/REFACTOR_PLAN.md`** (an outside review, checked against the code on
2026-12-03) adds these to the same releases:

| Version | Phase 10 item |
|---|---|
| 0.34.0 | Split `course_view.rs` (propose only; needs the rider's go-ahead) |
| 0.36.0 | Migration coverage map (tests only; the rider sees the list first) |
| 0.37.0 | `--device=all`: document it in `docs/publishing.md`, and spike the USB portal. Propose an `ant.rs` split. |
| 0.40.0 | `proptest` for the AI and cloud parsers (`ai/brief/parse.rs`, `ai/garmin.rs`, `ai/intervals.rs`) |
| 0.42.0 | Shrink the RPE thumbnails (the `coaching/plan.rs` split moved to 0.29.1) |
| 0.43.0 | Trim `tokio` and `sqlx` features; slim `CLAUDE.md` (keep every section number); dependency notes |

Item 10.1, the licence, is done (see
[decisions/platform-and-packaging.md](decisions/platform-and-packaging.md)).

Bugs already known to be open: `fs_exit_btn` is shown only when its header is hidden
(`ui/window/chrome.rs`), and `main.rs` sets `cycle=debug` logging unconditionally.

**Plain language, in 0.41.0** (rider, 2026-12-22). The wording in Preferences and the
first-run setup assumes a rider who already knows the terms. Rewrite both for a novice:
design the wording first, for the rider to review, then build it. It has to land before
translation starts (0.47.0), or the same strings are extracted twice.

### Route segment records (0.44.0 – 0.46.0, 7 → 21 May 2027)

Climbs and sprints on a GPX route get timed, with a podium card and a star burst. The first
step (`sessions.route_id`) shipped early, in 0.19.0. The remaining three steps:

- **0.44.0:** segments are materialised when a route is saved, and timed (new schema).
- **0.45.0:** live delta in the cockpit, and the podium card.
- **0.46.0:** the star burst and the sound.

See [decisions/segments-and-progression.md](decisions/segments-and-progression.md).

### Translation (0.47.0 – 0.50.0, 28 May → 18 Jun 2027)

This makes the app translatable. It ships in English and proves the machinery with a
pseudo-locale.

| Version | Date | Milestone |
|---|---|---|
| 0.47.0 | 28 May 2027 | i18n release 1 of 4 |
| 0.48.0 | 4 Jun 2027 | i18n release 2 of 4 |
| 0.49.0 | 11 Jun 2027 | i18n release 3 of 4 |
| 0.50.0 | 18 Jun 2027 | i18n release 4 of 4 |

**Four releases is an estimate.** No per-release split has been written down. The detailed
plan file it came from is gone, so plan the split when the work starts. What is fixed:

- **It can't start before 0.43.0.** That release's string sweep rewrites capitalisation,
  fixes backwards ellipses and merges three "no API key" banners. Extracting msgids before
  it would mean extracting them twice.
- **The test suite comes first**, in the first stage, and nothing merges without it. The
  existing tests run in the `C` locale, where `gettext()` returns its input unchanged. They
  pass whether a string was wrapped right, wrapped wrong or not wrapped at all.
- **Scale:** about 1,000 msgids across about 60 files. 750–850 are in `src/ui/`, including
  129 with placeholders, 47 dialog buttons and 26 accessibility labels. Another 150–200 are
  in `training/`, `data/` and `devices/`, and 60–80 are workout descriptions and segment
  labels. Start with `calendar/detail.rs` (plain labels). `coaching/plan.rs` holds every
  plural hack and the worst sentence-splicing.
- **Before the coach-prose stage**, check that the old prose scan in `ai/brief/parse.rs` is
  really gone. A translated app depends on that fix.
- This is translation's **sixth deferral**. Each one was the rider's call. If someone
  proposes a seventh, say so plainly first.

Scope and rules: [decisions/translation.md](decisions/translation.md).

### Progression levels (0.51.0 – 0.52.0, 25 Jun → 2 Jul 2027)

1. **0.51.0:** a five-option post-ride survey (Easy … All Out) with a "why" on struggles,
   replacing plain RPE. Every library workout gets a difficulty level.
2. **0.52.0:** per-zone levels that move on pass or fail (power compliance only), and the
   program picks workouts by level, on top of the no-repeat rule.

All local rules, no AI. FTP changes must reset or rescale levels.

## Not scheduled

These are wanted but have no slot:

- **Wind as a game element on routes:** a sudden gust, "protect your power" or similar.
  It's not a plain SIM parameter.
- **Rider-chosen swaps** (easier, harder, shorter) on a planned day.
- **Structured workout FIT copied to a Garmin Edge** over USB. Not verified on a device.
- **AI enrichment of interval cues** on top of the local rules. Don't start it until the
  rider has ridden with the local cues and asked for more.
- **Strava upload.** Rides already reach Strava through Garmin.
- **Small follow-ups:** move the ride detail dialog's inline map onto
  `ui/widgets/route_map.rs`; a search box for routes; delete `db::backfill_icu_links`,
  `dedupe::is_same_activity_legacy` and the `dedupe.legacy_backfill_done` setting once
  they've run everywhere.

**Deprioritised on purpose:** macOS and Windows ports, multiple AI providers,
TrainingPeaks sync. Rejected ideas are listed in
[decisions/rejected-features.md](decisions/rejected-features.md).
