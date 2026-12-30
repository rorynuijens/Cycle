# Rejected features

The rider has turned all of these down. Don't propose them again, including under a
different justification. Each entry gives the date and, where one was given, the reason.

## Riding and training

- **Free ride / unstructured open ride** (2026-08-11). Every ride starts from a structured
  workout or a GPX route, on purpose. It was also pitched as "capturing missing volume for
  CTL" and turned down.
- **Manually counting outdoor rides against planned days** (2026-08-31). It was built,
  reviewed and rejected as confusing. The app already holds the ride and matches it
  without being asked.
- **Drafting behind the ghost** (2026-11-06). The ghost is the rider's own past ride, and
  drafting would make times against it less comparable.
- **Surface / rolling resistance by road type** (2026-11-06). Routes have no surface data,
  and it would change the virtual speed.
- **Changing CdA or Crr for virtual speed** (2026-08-09). The rider says the speed isn't
  optimistic. Leave CdA 0.32 and Crr 0.004 in `data/route.rs` alone.
- **Power match (1d): steering ERG by the pedals' power** (2026-12-17). The trainer is the
  source of all data (see [hardware.md](hardware.md)), so the pedals have no part in a ride
  beside it.
- **Ramp test changes:** rebuilding it to a 5 min / +6 %/min protocol, an absolute-watts
  protocol, auto-detecting the end, or a `WorkoutCategory::RampTest` variant. See
  [ride-data-integrity.md](ride-data-integrity.md).

## AI

- **A local LLM in place of Claude** (2026-09-04). Gemma 3 270M, 1B and 4B were measured on
  a real brief prompt. All of them misread the wellness trend, and Claude was faster than
  the local 4B. Don't re-propose it without new evidence.
- **An MCP server or free-text "coaching knowledge" file** of sport-science articles for the
  program builder (2026-10-09). It bills every request. The coach's past failures came from
  how data was laid out, not from missing knowledge.

## 3D world

- **Real-world map data for the 3D world** (except Match Location since 2026-12-30, see
  3d-world.md)**:** OpenStreetMap, terrain tiles, satellite photos
  (2026-10-15). The world is made up, seeded from the GPX file.
- **Outlines of any kind** on the 3D world (2026-10-22). The black ones were "jarring".
- **Mist** as a weather type (2026-11-07).
- **Canal boats** in the polder biome.
- **Other riders and traffic** in the world. Not picked, and the urban biome was removed.
- **Sideways separation of roads ridden twice.** It makes a lap longer and breaks the rule
  that the drawn road is exactly as long as the ride.
- **Retuning the morning light for "more land change."** The land has no reason to change
  in the morning.

## Sound

- **Bike sounds** (tyre hum, freewheel) (2026-11-07, "not needed"). The farmland cow moo
  was rejected with them, then asked for again on 2026-12-13, now that ElevenLabs can make
  one (`audio.md`).
- **The brook / stream layer.**
- **Event sounds** (finish, ghost) for the 3D run. Not picked.
- **Synthesised ambience** in place of recordings (2026-11-30). "The synth wind does not
  sound better."

## Celebrations

- **The whole-cockpit takeover** for a segment record (hero pulses, chart flashes, a banner
  sweep). It hides the numbers the rider paces on.

## Integrations and platform

- **Calendar export to Proton Calendar (.ics)** (2026-09-06, "no, drop it"). Proton has no
  CalDAV and no write API. The only route would be a public feed URL.
- **A deferred database import** (staging the import, then applying it on restart)
  (2026-11-30). The import stays as an immediate swap followed by a quit.
- **A window that keeps itself on top of other windows** for the ride overlay. GNOME on
  Wayland offers no way to do it: GTK4 removed keep-above, Mutter doesn't implement
  layer-shell, and no portal provides it. The rider pins the window themselves
  (Super + right-click → Always on Top).
- **Claiming a registered Garmin manufacturer ID** in exported FIT files. It misrepresents
  the recording device. Never do this without an explicit instruction.

## Build and dependencies (outside review, checked 2026-12-03)

Each of these was checked against the code. The evidence is in `docs/REFACTOR_PLAN.md`
§10.10.

- **Walking every file in `build.rs`** instead of watching directories. Cargo already scans
  a watched directory.
- **Removing MySQL/Postgres from sqlx.** They aren't compiled; they only appear in
  `Cargo.lock`.
- **Upgrading to `thiserror` 2 to unify versions.** `pulseaudio` still pulls in 1.x.
  Revisit when it moves.
- **Confining `chrono` to `fit.rs`, or moving to `jiff`/`time`.** It's used in 75 files and
  `fitparser` needs it anyway.
- **Moving the `.ogg` beds to `$datadir`.** They're `include_bytes!`, not in the gresource,
  and are paged in only when used.
- **A separate `RELEASE_CHECKLIST.md`.** CLAUDE.md §4.5 is short enough.
- **Splitting `training/program.rs`.** It's mostly tests.

## Tooling

- **Extra Claude agents** `code-reviewer`, `security-reviewer`, `release-manager` and
  `world-builder` (2026-11-30). Built-in commands and skills cover them. Only `ui-reviewer`
  stays.
