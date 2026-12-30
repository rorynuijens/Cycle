# 3D world

Load the `stylized-route` skill before touching any of this. CLAUDE.md §1.6 covers the
colour rules.

## Look and data

- **The world is made up.** It is procedural and seeded from the GPX file, in a low-poly
  cartoon style. It uses no OpenStreetMap data, no terrain tiles, no route downloads and no
  satellite imagery. The 2D route map still uses OSM tiles. Never prefetch from
  tile.openstreetmap.org.
- **The GPX file is the spine.** The distance and elevation the physics uses are exact. The
  road sits at the raw GPX elevation, visuals never smooth elevation, and the drawn road is
  as long as the ride.
- **The road layout is made up too.** It's a fixed game track that cornering doesn't make
  look strange.
- **Painted light, no outlines of any kind.** Light lives in `palette::LIGHT`.
- **Chase camera**, from behind the rider.

## Scenery from the route's location (built 2026-12-30, awaiting review)

- A **Match Location** choice in a route's scenery picks one biome from the GPX
  coordinates and median height (`data::biome::local_biome`). It uses a few rough boxes on
  the globe, so the no-map-data rule above still holds. Workouts don't offer it.
- Coast is a guess: a Mediterranean route whose median height is under 10 m.

## Ride HUD and fullscreen

- In fullscreen, the 3D view fills the screen. **The HUD is drawn inside the GL view** in
  the world's cartoon style, so CLAUDE.md §1.6's world exemption covers it. The controls
  slide up when the mouse moves.
- A finish arch and a "FINISHED!" card appear. There's no Close button: the summary waits
  for the rider's button.

## Workouts in 3D

- The scenery for workouts is **one Preferences setting**, not a picker on every start.
- **In a workout, the hills follow the intervals.** The road climbs in hard intervals and
  levels out in recoveries. It's visual only: ERG still holds the target. The rider moves
  by the workout clock.
- In-world cues: a gantry over the road for efforts and a verge board for rest. The labels
  are REP n/N, LAST REP, EASY, COOL-DOWN and GO. Panels are in the interval's zone colour,
  with no watt figures.

## Ghost rider

- The ghost is the **fastest finished, rider-driven ride** of the route. Beat it and you
  become the new ghost.
- ERG-emulated rides (a flat 25 km/h) never become ghosts.
- It's drawn see-through in the other lane, with a gap readout and map and profile markers.

## Weather and time of day

- Conditions are chosen per route, next to the scenery, plus one Preferences setting for
  all workouts. The default is a clear day, and conditions are fixed for the ride.
- There is no rain sound. A clear night has a moon and stars.

## Your own rider (0.25.0)

- Choose colours, a band across the jersey, and short hair or a ponytail. There's no
  male or female build.
- One ComboRow per part, under Preferences → Training → Your Rider, with a small preview
  from behind.
- Settings store swatch names, and an unknown name falls back to the default.
- The ghost keeps its pale colours but takes the rider's hair style.

## Map data for Match Location (2026-12-30, awaiting review)

The rider saw trial renders and asked for this to be built, which reverses the 15 October
"no map data" decision **for Match Location only**. Every other scenery stays map-free.

- The coastline and building outlines come from OpenStreetMap through Overpass, fetched
  once per route and kept in `<data dir>/maps/`. Only boxes round the route are sent,
  rounded outwards to 0.001°.
- Buildings are low-poly, in the world's own style (`data/buildings.rs`). A height the map
  does not give is made up. The sea lies on the side the real coast does.
- Scenery only: road, distance, elevation and resistance are untouched.
- Credit "© OpenStreetMap contributors" in the About dialog and on the scenery row.
- tile.openstreetmap.org is still never prefetched.

### Islands and the vapur (added 2026-12-30, awaiting review)

- Islands from the map's coastline (the Princes' Islands off Maltepe) are part of the
  horizon, not of the land: their real shapes, on their own side of the road, sized as they
  look from the route. Ones too far round to be seen are turned forward, and the mountains
  behind them are lowered, so they are not where a compass would put them.
- Finding them takes one wider coastline query, about 10 km round the route.
- Routes that start in Istanbul get vapur ferries sailing on the sea. They are scenery and
  not in their real places or timetables.
