# Tour du Salon

This is my hobby project. I am not a coder, so all the code is written by Claude. Yes, I am one of those disliked vibe coders :-). That said, this app serves my needs and has been developed according to the hardware that I have available. If you would like to use this app you are of course free to do so. If you have any issues with the app, or if your hardware isn't supported or if you have any feature request, you are free to let me know.

---

Tour du Salon is a native GNOME application for indoor cycling training, built in Rust with GTK4 and libadwaita. It connects to smart trainers and sensors over Bluetooth LE and ANT+, executes structured workouts with automatic resistance control (ERG), records sessions, and integrates with Intervals.icu, Garmin Connect and the Anthropic Claude API for training analysis and AI-assisted coaching.

The application targets GNOME desktop environments and is distributed as a Flatpak.

---

## Screenshots

<table>
  <tr>
    <td width="50%" valign="top">
      <b>3D route ride</b> — a GPX course ridden in the low-poly 3D world, full screen, with power, speed, heart rate, gear and the elevation profile on the HUD.<br><br>
      <img src="docs/screenshots/3d-ride.png" alt="3D route ride" width="100%">
    </td>
    <td width="50%" valign="top">
      <b>Route cockpit</b> — the same ride in the window: live gradient and power, the next climb called out, virtual gears, and the 3D view above the look-ahead profile.<br><br>
      <img src="docs/screenshots/route-ride-3d.png" alt="Route cockpit with 3D view" width="100%">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <b>Workout player</b> — a structured workout under way in ERG: target and live power, the zone bar, interval countdown, and the colour-coded workout graph.<br><br>
      <img src="docs/screenshots/workout-player.png" alt="Workout player" width="100%">
    </td>
    <td width="50%" valign="top">
      <b>Route ride on the map</b> — the cockpit with the 3D view switched off: the map follows the rider along the course.<br><br>
      <img src="docs/screenshots/route-ride-map.png" alt="Route ride on the map" width="100%">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <b>Route preview</b> — distance, climbing, elevation profile and map, and the 3D world's scenery, time of day and weather, before committing to the ride.<br><br>
      <img src="docs/screenshots/route-details.png" alt="Route preview" width="100%">
    </td>
    <td width="50%" valign="top">
      <b>Dashboard</b> — your form in the centre, what today's session would do to it, the coach's pick, and how HRV, resting heart rate and sleep compare with your own average.<br><br>
      <img src="docs/screenshots/dashboard.png" alt="Dashboard" width="100%">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <b>Workout library</b> — saved GPX routes and structured workouts grouped by training category, each with duration, TSS and a shape preview.<br><br>
      <img src="docs/screenshots/library.png" alt="Workout library" width="100%">
    </td>
    <td width="50%" valign="top">
      <b>Training calendar</b> — the week view: what was ridden, what is scheduled, and rest days to fill.<br><br>
      <img src="docs/screenshots/calendar-week.png" alt="Training calendar" width="100%">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <b>Fitness</b> — further down the Dashboard: fitness, fatigue and form over 90 days, weekly load, time in zones and best power.<br><br>
      <img src="docs/screenshots/fitness.png" alt="Dashboard, the fitness part" width="100%">
    </td>
    <td width="50%" valign="top">
      <b>Plan</b> — the whole training plan, one row per week: what was ridden, what is coming up, and the session the coach would swap.<br><br>
      <img src="docs/screenshots/coaching.png" alt="Plan" width="100%">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <b>Devices</b> — your setup at a glance, saved trainers and sensors over Bluetooth LE and ANT+, and automatic reconnection.<br><br>
      <img src="docs/screenshots/devices.png" alt="Devices" width="100%">
    </td>
    <td width="50%" valign="top">
      <b>Preferences</b> — ride options: interval cues, auto-pause, ERG ramp rate, SIM difficulty, and the 3D world's scenery and conditions.<br><br>
      <img src="docs/screenshots/preferences.png" alt="Preferences" width="100%">
    </td>
  </tr>
</table>

---

## Install

Tour du Salon is not on Flathub. It is published from its own Flatpak repository instead, which works exactly the same way — you just have to tell your computer about it once.

**What is a Flatpak?** It is a way of installing Linux apps that keeps each app and everything it needs in its own box. Nothing it installs can break the rest of your system, and removing it leaves nothing behind. Most Linux systems already have Flatpak; if yours does not, install the `flatpak` package from your distribution.

### Step 1 — add the repository (once)

A "repository" is just an address your computer checks for the app and its updates. Open a terminal and paste:

```bash
flatpak remote-add --if-not-exists cycle https://rorynuijens.github.io/Cycle/cycle.flatpakrepo
```

Nothing is installed yet — this only saves the address.

### Step 2 — install the app

```bash
flatpak install cycle io.github.rorynuijens.Cycle
```

The first install also downloads the GNOME runtime (the shared set of libraries every GNOME Flatpak uses), so it may take a few minutes and a few hundred megabytes. Later updates are much smaller. Tour du Salon then appears in your applications menu like any other app.

### Step 3 — keep it up to date

```bash
flatpak update
```

Run this whenever you like. It updates Tour du Salon along with everything else you installed through Flatpak. There is nothing else to configure.

### Alternative: install a single file

Every [release](https://github.com/rorynuijens/Cycle/releases) also has a `.flatpak` file attached. Download it and run:

```bash
flatpak install ./cycle-0.29.2.flatpak
```

This is handy for a machine that cannot reach the repository, but it is a one-off: `flatpak update` will not find new versions, so you have to repeat the download for each release. The repository in step 1 is the better option if it works for you.

### Uninstalling

```bash
flatpak uninstall io.github.rorynuijens.Cycle
flatpak remote-delete cycle
```

Your training data lives outside the app and is not deleted by this. To remove that too, delete `~/.var/app/io.github.rorynuijens.Cycle`.

### If something goes wrong

- **"No remote refs found"** — the repository address could not be reached. Check that `https://rorynuijens.github.io/Cycle/` opens in a browser.
- **"GPG signatures found, but none are in trusted keyring"** — the remote was added incorrectly. Remove it with `flatpak remote-delete cycle` and redo step 1 using the full `.flatpakrepo` URL above, which carries the signing key with it.
- **The app starts but finds no trainer** — that is a Bluetooth or ANT+ matter, not an installation one; see [Requirements](#requirements) below.

---

## Features

### Device connectivity

Tour du Salon communicates with BLE devices using standard GATT profiles:

- **Smart trainers** — Fitness Machine Service (FTMS). ERG mode for structured workouts (the app sends a target power and the trainer adjusts resistance automatically) and SIM mode for route rides (the app sends the road gradient and the trainer sets resistance to match). If the trainer refuses control or stops following, the app says so, and it takes control back when it is lost.
- **Power meters** — Cycling Power Service (CPS). Read-only; power data is recorded but the meter cannot be commanded.
- **Heart rate monitors** — Heart Rate Service (HRS). Supports both 8-bit and 16-bit HR measurement formats.
- **Cadence sensors** — Cycling Speed and Cadence Service (CSC), crank revolution data.
- **Shimano Di2 shifters** — the hood buttons, read from the rear derailleur's own Bluetooth (D-Fly), shift the virtual gears. Pair the derailleur in GNOME Settings → Bluetooth first, and assign the hood buttons to D-Fly channels 1 (left) and 2 (right) in Shimano's E-TUBE app.

The trainer is the source of record unless you choose otherwise: Preferences → Training → Sensors can take power, cadence or both from your own sensors, with the trainer standing in if they go quiet. By default, while the trainer reports power or cadence, those readings are used, and a power meter or cadence sensor only fills in what the trainer doesn't send, such as heart rate from a strap, or stands in if the trainer goes quiet. Over ANT+, a cadence sensor's cadence is still used instead of the trainer's.

A Bluetooth trainer that announces itself as a Van Rysel D500 gets corrections of its own, because it guesses power and cadence from its flywheel. Its cadence is worked out from its speed, and when the flywheel is only spinning down, power and cadence read 0 after a few seconds, even if the trainer still reports some. Both come back as soon as you pedal again. The readings of every other Bluetooth trainer are passed on as the trainer reports them.

Trainers that expose no usable BLE interface are supported over **ANT+**: with a USB ANT+ stick, Tour du Salon drives FE-C trainers with full ERG and SIM control plus power and speed readings.

Devices paired in a previous session are remembered and reconnected automatically on the next launch. A Bluetooth device that drops out during a ride is searched for and reconnected. A lost trainer comes first: other sensors wait until it is back, and it gets its target again. The same happens if the computer's Bluetooth adapter itself fails and returns.

### Tested trainers

| Trainer | Connection |
|---|---|
| Elite Drivo | ANT+ FE-C |
| Van Rysel D500 | Bluetooth FTMS |

Other trainers that follow the FTMS (Bluetooth) or FE-C (ANT+) standard should work, but have not been tested. If yours gives you trouble, [open an issue](https://github.com/rorynuijens/Cycle/issues) with its make and model, or send a pull request. Code for one model goes in its own module under `src/devices/trainers/`.

### Workout player

Structured workouts are executed segment by segment. Each segment specifies a target power as a percentage of the athlete's FTP. Ramp segments interpolate linearly between two power values. During execution the player displays elapsed and remaining time, target power in watts, live power, cadence, and heart rate from connected devices, and a colour-coded workout graph with a position cursor.

Workouts can be paused and resumed. Ending a workout early saves the recorded portion as a complete session. At the end of a session the athlete is prompted to record a Rate of Perceived Exertion (RPE) on a 1–6 scale. Starting another ride while one is under way asks first; ending the current one saves it.

### Route rides (SIM mode)

GPX routes can be ridden in simulation mode: the trainer's resistance follows the route's gradient, and the rider's measured power is converted to a virtual speed through a road-cycling physics model — ease off on a climb and the climb takes longer. The route player shows live gradient, virtual speed, position on the elevation profile, and distance remaining. Without a controllable trainer, route rides fall back to ERG emulation: power targets computed from the gradient at a fixed assumed speed.

**Virtual shifting.** On a trainer with a single sprocket, such as a Zwift Cog, the app emulates a 12-speed road drivetrain by changing what it tells the trainer about the road. Set your chainring, cassette (11–34 or 11–30) and the trainer's own cog in Preferences → Training → Drivetrain; the defaults are 36 teeth, 11–34 and 14. The gear that matches the trainer's cog feels like plain SIM; easier and harder gears change the resistance at the same speed as they would on a real bike, so you can hold your cadence up a climb or push on along the flat. Shift with the Di2 hood buttons (right harder, left easier; holding one keeps shifting, a gear a second), with `]` and `[`, or with a presentation clicker's Page Down and Page Up. The gear shows beside cadence on the route page and on the 3D view's display, and every ride starts in the gear that matches the trainer's cog.

### 3D view and ambient sound

Rides can be shown in a stylised 3D world built around the road, with a choice of scenery from countryside to desert, coast and mountains, or a mix of them. The road follows the route's real elevation, while everything beside it is made up and never affects the ride's numbers. A ghost can ride the same route alongside you, based on an earlier ride.

The cyclist in the 3D world can look like you: pick the jersey and a band across it, the helmet, shorts, bike frame, skin tone, hair colour, and short hair or a ponytail in Preferences → Training → Your Rider, with a preview of the rider from behind. The look is the same on every route and workout, and the ghost takes your hair style in its own pale colours.

Each route can also be ridden in the morning, by day, in the evening or at night, under a clear sky, overcast or in rain; workouts take one choice for all of them, in Preferences → Training → 3D World. A clear night has a moon and stars, and the bike carries a red rear lamp and a white front lamp that lights the road ahead. Weather and time of day change only the light: rain never slows you down and the resistance stays the same.

Each kind of scenery has its own ambient sound: wind, cicadas or wind in the trees, with birds and animals calling over it. It is on by default and can be turned down or off in Preferences → Training → Sound. The recordings are public domain or CC0, and are credited in the About dialog. You can use your own sounds instead: put 48 kHz Ogg Vorbis files in `~/.var/app/io.github.rorynuijens.Cycle/data/cycle/sounds/`, named like those in `data/sounds/`. Any that is missing or won't play falls back to the bundled one.

The wind picks up as you ride faster, and the animals you pass are heard from where they are: from their side, louder as you near them, dropping in pitch as you leave them behind. The bundled recordings cover the goat, gulls, eagle, geese and frogs; the other animals stay silent until you add sounds of your own.

### Workout library

The library holds structured workouts across eight training categories: Recovery, Endurance, Tempo, Sweet Spot, Threshold, VO₂ Max, Anaerobic, and Custom. A built-in workout creator edits workouts segment by segment — steady blocks and ramps with FTP-percentage targets, reorderable by drag and drop — and existing workouts can be opened in the same editor. Workouts can also be imported from `.zwo` files (Zwift XML format) or `.erg` and `.mrc` files, scheduled to a calendar date, or deleted. GPX files can be loaded to preview a route's elevation profile and ride it in the route player.

### Training calendar

A weekly or monthly calendar shows scheduled workouts, completed sessions, and marked time-off periods. FIT files recorded on external devices can be imported directly from the calendar. Time off can be marked for individual dates or date ranges.

### Training plan

The Plan page shows a whole training plan at once, one row per week. Every session is drawn as its shape: wider is longer, taller is harder. Rows show which sessions were ridden or missed, which weeks are for recovery, and each week's load. Opening a session shows its details and lets you ride it or change it.

When your form or recovery readings call for it, the page suggests swapping the next session for a lighter or harder one, and you can undo the swap. A lighter one always carries at least 20% less load. These suggestions come from rules in the app and cost nothing. A missed session is never added to a later week.

New Plan asks about your goal, your training days and the time you have, and sketches the weeks while you answer. The coach then builds the plan, which needs an Anthropic API key. You see the result as a draft first: nothing goes on your calendar until you choose to use it.

### Session history

All sessions are stored locally in SQLite. The history view shows duration, average power, normalised power, average cadence, average heart rate, power zone distribution, kilojoules, and Training Stress Score. A route map rendered from OpenStreetMap tiles is shown when GPS data is present in the source FIT file. Sessions can be deleted individually. If you turn it on, each ride is uploaded to Intervals.icu as a FIT file when it ends; a ride that could not be uploaded then is not retried.

### Dashboard

The Dashboard opens with your form on a gauge, from "Rest first" to "Very fresh". Beside it are the coach's verdict for today and the session it suggests: the planned one, a lighter or harder one, or rest. Pick another session to compare, and a second mark shows where it would leave your form, fatigue and fitness tonight. When something other than your planned workout is suggested, pick the planned one there and press Do As Planned to ride it anyway; your plan stays as it is. Without an Anthropic API key, the advice comes from your form and recovery readings instead.

A recovery check shows last night's HRV, resting heart rate and sleep score against your own average. These never change the form number itself, which comes from training load alone.

Further down the page are:

- **CTL** (Chronic Training Load) — 42-day exponentially weighted average of daily TSS
- **ATL** (Acute Training Load) — 7-day exponentially weighted average of daily TSS
- **TSB** (Training Stress Balance) — CTL minus ATL, shown as form
- Weekly TSS for the last six weeks, time in power and heart rate zones, and your best power from 5 seconds to an hour

An FTP check-in under Coach suggests a new FTP when recent threshold work supports one. Until then it says what it is waiting for: how many hard rides are in, and when the next increase is possible.

These metrics are derived from both locally recorded sessions and activities synced from Intervals.icu or Garmin Connect.

### Intervals.icu integration

Connecting an Intervals.icu account enables syncing activity history (training load, power, HR, cadence, distance), syncing wellness data (HRV, resting HR, sleep, steps, calories), uploading locally recorded sessions as FIT files, importing structured workouts from the Intervals.icu workout library, and, if you turn it on, publishing your planned workouts to your Intervals.icu calendar so you can read them on your phone (one way: the calendar in this app stays the plan). Credentials are stored in the GNOME Secret Service keyring.

### Garmin Connect integration

Connecting a Garmin account brings activities, activity files and wellness data in through Garmin's Personal API. It is read-only: rides do not go back out to Garmin (see [Current limitations](#current-limitations)).

### AI coaching

Tour du Salon integrates with the Anthropic Claude API to provide:

- **Morning brief** — a daily readiness assessment based on current CTL, ATL, TSB, wellness data, scheduled workouts, and upcoming time off. The briefing concludes with a recommendation to proceed, modify the planned workout, or rest, and suggests a workout from your library on days without a plan.
- **Retrospective analysis** — a written review of the past week or month of training, incorporating session data and wellness trends.
- **Training plans** — builds a plan of several weeks toward your goal from the workouts in your library, and can rebuild the remaining weeks of a plan that is under way.

The briefing, the review and changes to a running plan use Claude Sonnet 5.5; new plans are designed by Claude Opus 5.5. The calls are billed to your own Anthropic API key, which is stored in the GNOME Secret Service keyring. They send the training and wellness data needed for the answer to Anthropic. Without a key, nothing is sent.

---

## Target audience

Tour du Salon is intended for cyclists who train indoors on a smart trainer and want a self-contained GNOME application for session execution and training load management. It is most useful to athletes who already use Intervals.icu to track training history and wellness, prefer a native Linux desktop application over a browser-based or proprietary platform, and want AI-assisted training guidance on their own Anthropic API key rather than a coaching subscription.

The application assumes familiarity with power-based training concepts: FTP, TSS, CTL, ATL, and power zones.

---

## Requirements

- Linux with a GNOME desktop environment
- Bluetooth adapter supporting Bluetooth LE (4.0 or later)
- Optional: a USB ANT+ stick for ANT+ FE-C trainers and sensors
- BlueZ accessible via D-Bus (standard on Fedora, Ubuntu, Arch, and most common distributions)
- Optional: PipeWire or PulseAudio for the ambient sound; the app records nothing
- GNOME Secret Service daemon (gnome-keyring or equivalent) for credential storage
- Network access for Garmin Connect and Intervals.icu sync, AI features, and map tile rendering

---

## Current limitations

### Device connectivity

- **One radio at a time.** The app connects over either Bluetooth or ANT+, chosen on the Devices page, never both at once.
- ANT+ covers FE-C trainers, heart rate straps, speed and cadence sensors, and cadence sensors. ANT+ power meters are not supported; use their BLE mode instead. Running the ANT+ stick outside Flatpak may require a udev rule granting USB access.
- After you change chainring on the bike, the cadence worked out for a Van Rysel D500 can be well off until the app has learnt the new gear: usually some 10 to 15 seconds, sometimes longer.
- Trainers cannot be calibrated (spin-down) from the app; use the manufacturer's app.

### Simulation

- The virtual gears come from the chainring, cassette and trainer cog set in Preferences → Training. Only the rear is shifted, with the hood buttons; the front ring is shifted on the bike.
- Virtual shifting works in route rides with a controllable trainer only, not in ERG workouts or the ERG fallback.
- After the shifters connect, the first press of a hood button is not acted on: the derailleur keeps its button counters across connections, so the first message can't say which press is new.
- The Di2 hood buttons need the derailleur paired with this computer; the app asks you to pair it when it keeps dropping the connection, but does not pair it itself.
- The SIM physics model is simplified: fixed air density, rolling resistance, and drag area, with no wind, drafting, or surface changes. Rider weight comes from the athlete profile.

### AI integration

- The Anthropic Claude API is the only supported AI provider. The API endpoint is hardcoded to `api.anthropic.com`.
- Coaching suggestions, the morning brief and AI-built plans require a paid Anthropic API account. Interval cues and the local plan adjustments work without one.

### External platform integrations

- Intervals.icu and Garmin Connect are the only supported external training platforms. There is no Strava, TrainingPeaks, or Wahoo integration.
- Garmin Connect is read-only, through its Personal API: activities, activity files and wellness come in, but rides do not go out. To put a ride on Garmin Connect or Strava, export its FIT file and upload it by hand.
- FIT files from other sources must be transferred manually and imported via the calendar.

### Platform

- The window needs at least 936 pixels of width.
- Linux only. There are no macOS or Windows builds.
- Distributed as a Flatpak targeting the GNOME Platform runtime. Running outside a Flatpak environment requires manual dependency resolution.
- The application has not been tested on non-GNOME desktop environments (KDE, Sway, etc.).

### Data portability

- Session data is stored in a local SQLite database (`~/.var/app/io.github.rorynuijens.Cycle/data/cycle/cycle.db` in the Flatpak sandbox). A snapshot is taken automatically before a schema upgrade, but there is no scheduled backup or cloud sync. Copies outside your computer are made by hand, from Preferences → Data: **Export History** saves everything to one file, and **Export Every Ride** writes one FIT file per ride.

## Licence

Tour du Salon is free software, released under the
[GNU General Public License, version 3 or (at your option) any later version](LICENSE)
(`GPL-3.0-or-later`).

Bundled assets keep their own terms, all of which allow this: the ambient sounds are CC0 or
public domain (`data/sounds/CREDITS.md`), the Fredoka font is under the SIL Open Font License 1.1
(`data/fonts/`), and the GNOME icon kit icons are CC0 (`data/icons/symbolic/README.md`).

<!-- readme-reviewed-for: 0.29.2 -->
