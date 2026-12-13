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

## Elsewhere

- **Strava:** rides reach it through Garmin. A direct upload isn't scheduled.
- **Calendars:** Proton Calendar export was declined.
- **Explicitly deprioritised:** multiple AI providers, TrainingPeaks sync, direct Garmin
  ride upload.
