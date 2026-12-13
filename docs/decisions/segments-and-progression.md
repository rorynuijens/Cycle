# Segment records and progression levels

## Segment records (0.44.0 – 0.46.0)

- **A podium card and a star burst, together.** The cue box becomes a podium card whose
  stars fill from left to right. A Cairo burst throws about 25 zone-coloured particles from
  behind the power number.
- **Bundled OGG sound,** not the system sound theme.
- **Sprints are in scope,** not just climbs.
- The whole-cockpit takeover was rejected.
- **Segments are materialised when a route is saved,** not derived for each ride.
  Otherwise, changing a detector constant would orphan every stored time.
- **A sprint is not a stretch of terrain.** A flat stretch (within ±1 %) hosts a fixed
  200 m sprint at its end, and only if the flat is at least 1 km long. Descents are never
  timed, because a fast descent rewards not braking.
- **Below three attempts nothing is claimed** ("baseline set"), and a tie doesn't take the
  place.
- **Only rider-driven distance is timed:** SIM mode, or ERG with a real speed sensor. ERG
  emulation advances at a flat 25 km/h, which would fill the board with ties.
- It's all local rules, with no AI.

## Progression levels (0.51.0 – 0.52.0)

- These come after translation. The rider decided that a further translation deferral
  would mean it never ships.
- A five-option post-ride survey replaces plain RPE. Every library workout gets a
  difficulty level.
- Per-zone levels move on pass or fail, judged on power compliance only, and the program
  picks workouts by level.
- It's all local rules, with no AI. A change of FTP resets or rescales the levels.
- Not worth copying from other apps: population machine learning, a huge library, and free
  ride.
