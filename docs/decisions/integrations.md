# Integrations

## Garmin first, with Intervals.icu for the library (decided 2026-10-24, shipped 0.22.0)

- **Garmin Connect** supplies activities, files and wellness. Training load is computed
  locally.
- **Rides reach Garmin when the rider uploads the FIT file to Garmin Connect by hand,** not
  through Intervals.icu. An uploaded app ride comes back through the Garmin sync and must
  link to its session.
- **The Intervals.icu workout library stays,** along with the optional upload switch.
- **FTP history:** use the app's own `ftp_history` where it has one, and Garmin's set FTP
  for each ride before that. Drop 200, which is Garmin's unset default. Power-based FTP
  estimates were rejected: they read 5–15 % low.
- Garmin Connect ignores Firstbeat training-load fields in files whose `file_id` says
  manufacturer 255 (development). Don't try to get around that by claiming a registered
  manufacturer ID (see [rejected-features.md](rejected-features.md)).

## Planned workouts on the phone (decided 2026-12-19 for 0.27.2, awaiting review)

- **The planned workouts are copied to the rider's Intervals.icu calendar, one way.** The
  calendar in this app stays the plan; Intervals.icu only shows it, so the rider can see
  the coming workouts on a phone. Nothing is read back. Off by default: Preferences →
  Integrations → Intervals.icu → Publish planned workouts.
- Only events whose `external_id` starts with `cycle-` are ever created, changed or
  deleted. Anything else in that calendar is left alone.
- A workout stays on the Intervals.icu calendar once it is ridden, as a missed one does. Only
  taking it off the calendar in this app removes it there.
- Not chosen: a public `.ics` feed (the repository and its Pages site are public, and the
  Proton export was declined for the same reason), and pushing to the Garmin Connect
  calendar (the Garmin personal API the app uses is read-only).

## Elsewhere

- **Strava:** rides reach it through Garmin. A direct upload isn't scheduled.
- **Calendars:** Proton Calendar export was declined.
- **Explicitly deprioritised:** multiple AI providers, TrainingPeaks sync, direct Garmin
  ride upload.
