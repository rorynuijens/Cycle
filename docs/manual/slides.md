---
title: The Tour du Salon guide
lang: en
theme: ulft
ratio: 16:9
footer: The Tour du Salon guide
---

# Welcome to Tour du Salon

Indoor cycling on your own trainer, from plan to ride to recovery

^^^

Tour du Salon is also known as Cycle. This guide goes through every part of it. Read the script under each slide for the details.

This draft describes version 0.29.2.

---

## What is in here

- Getting started
- Devices
- Riding a workout
- Riding a route
- After the ride

|||

- Library
- Planning
- Dashboard and coach
- Settings and data

^^^

Use the arrow keys to move through the guide, or jump to a section in the slide list.

---

# Getting started

Your profile, your devices and your way around

---

## First start

A short setup asks for:

- Your name and body weight
- FTP and maximum heart rate
- Intervals.icu (optional)
- An AI key for the coach (optional)

> [!tip]
> Everything here can be changed later in Preferences.

^^^

Setup takes about two minutes. FTP (Functional Threshold Power) sets every workout target and your power zones. Weight is used for watts per kilogram and for your speed on routes. Maximum heart rate sets your heart rate zones.

Both the Intervals.icu step and the AI step can be skipped. You can run the setup again from the Dashboard.

---

## Find your way around

![The Dashboard with the sidebar on the left](assets/dashboard.png){right contain}

- **Dashboard**: today
- **Plan**: the weeks ahead
- **Calendar**: days and rides
- **Library**: workouts and routes
- **Devices**: trainer and sensors

^^^

The menu button at the top right holds Fullscreen, Preferences and About. When a ride is running and you are on another page, a Resume button takes you back to it.

---

# Devices

Trainer, sensors and shifters

---

## Connect your devices

![The Devices page with saved trainer and sensors](assets/devices.png){right contain}

1. Choose Bluetooth or ANT+
2. Wake the device
3. Press **Scan**
4. Press **Connect**

^^^

A connected device is saved and reconnects at the next start. A Bluetooth device that drops out during a ride is searched for again, the trainer first.

Open a saved device's details to disconnect it or to forget it. The app uses one radio at a time, Bluetooth or ANT+. ANT+ needs a USB stick.

---

## What you can connect

| Device | What it gives |
|---|---|
| Smart trainer | Resistance control, power, speed |
| Power meter (Bluetooth) | Power |
| Heart rate strap | Heart rate |
| Speed or cadence sensor | Cadence |
| Shimano Di2 | Shifting virtual gears |

^^^

Bluetooth trainers must support the standard fitness machine service (FTMS). ANT+ trainers must support FE-C. Tested trainers are the Elite Drivo (ANT+) and the Van Rysel D500 (Bluetooth).

Trainers cannot be calibrated (spin-down) from this app. Use the maker's app for that.

---

## Which reading counts

- The **trainer** is the default source
- Or take power and cadence from your own sensors
- If a source goes quiet, the other takes over
- The trainer always sets the resistance

^^^

Choose this in Preferences, Training, Sensors.

On a Bluetooth trainer, cadence is worked out from its speed. After you change the front chainring it can be off for 10 to 15 seconds or more. When you stop pedalling, power and cadence drop to zero after a few seconds.

---

# Riding a workout

Structured intervals, with the trainer doing the work

---

## The workout screen

![The workout player during a warm-up](assets/workout-player.png){right contain}

- Target and live power
- Time left in this interval
- Zone bar
- Heart rate and cadence
- The whole workout as a graph

^^^

In ERG mode the app sends the target power and the trainer adjusts the resistance for you.

Along the bottom are average power, normalised power (NP), intensity factor (IF), training stress score (TSS) and energy in kilojoules.

---

## Control the workout

| Button or key | What it does |
|---|---|
| Pause | Pause or resume |
| Skip | Go to the next interval |
| `+` and `-` | Harder or easier, in steps of 5% |
| 3D | Ride it on a road that climbs with the intervals |
| `F10` | Compact window |
| `F11` | Fullscreen (`Esc` leaves) |
| End Workout | Stop and save |

^^^

The intensity buttons scale every power target. Ending early still saves what you have ridden.

---

## Help during the ride

- **Interval cues**: which rep, how many are left, how to ride it
- **Auto-pause**: stops after 10 seconds without pedalling
- **Ramp rate**: how fast the resistance changes

^^^

All three are in Preferences, Training. With auto-pause on, the ride carries on after 10 seconds of pedalling again.

---

## The compact window

- A small window with only what you need
- Ride while you watch a film
- Solid, semi-transparent or faint

> [!tip]
> Right-click its title bar and choose **Always on Top**.

^^^

Open it with F10 or the button beside Fullscreen. GNOME does not let an app keep itself on top, which is why you do this yourself. Maximise the film instead of making it fullscreen.

---

## Find your FTP

- **Ramp Test**: harder every minute, until you cannot
- **20-Minute FTP Test**: one long hard effort
- **FTP Check-in**: suggests a new FTP from your hard rides

^^^

In the Ramp Test you ride ten minutes easy, then the target rises by 8% of FTP each minute. Press "I'm Done" when you cannot hold it. The app reads your FTP from your best minute and offers you the number.

The check-in is on the Dashboard. Nothing changes until you accept it.

---

# Riding a route

Real climbs from a GPX file

---

## Add a route

1. Open **Library**
2. Choose **Open GPX Route**
3. Check the distance, climbing and map
4. Press **Ride this Route**

^^^

Saved routes stay in the Library under Routes, where you can rename or remove them.

---

## Before you ride

![Route preview with statistics, elevation profile and map](assets/route-details.png){right contain}

- Distance and climbing
- Elevation profile and map
- Scenery, time of day, weather
- **Race Your Best**: a ghost of your fastest ride

^^^

The ghost appears once you have finished the route under your own power. It rides beside you in the left lane.

Scenery, time and weather change only what you see. They never change the road or the resistance.

---

## On the road

![A route ride with the 3D view and elevation profile](assets/route-ride-3d.png){right contain}

- Gradient, power and speed
- The next climb, announced
- Gear and metres climbed
- Distance remaining

^^^

In SIM mode the trainer's resistance follows the gradient. Your speed comes from your power, so easing off on a climb makes it take longer.

Without a trainer that can be controlled, the app falls back to power targets worked out from the gradient.

---

## Map or 3D

![A route ride with the map in place of the 3D view](assets/route-ride-map.png){right contain}

- The **3D** button switches view
- The map follows you
- `+` and `-` change how hard the road feels

^^^

Preferences, Training, SIM Mode has two more settings. Trainer Difficulty is the share of the real gradient sent to the trainer. Maximum Gradient caps the steepest climbs. Neither changes the route itself.

---

## Shift virtual gears

| You use | Harder | Easier |
|---|---|---|
| Di2 hood buttons | Right | Left |
| Keyboard | `]` | `[` |
| Presentation clicker | Page Down | Page Up |

Set chainring, cassette and trainer cog in **Preferences → Training**

^^^

This copies a 12-speed road bike on a trainer with a single sprocket, such as a Zwift Cog. The defaults are 36 teeth, an 11-34 cassette and a 14-tooth cog. The cassette can also be 11-30. Every ride starts in the gear that matches the cog. Holding a Di2 button keeps shifting.

For Di2, pair the rear derailleur in GNOME Settings, Bluetooth, and set the hood buttons to D-Fly channels 1 (left) and 2 (right) in E-TUBE. The first press after connecting is ignored.

Virtual gears work on route rides only, not in ERG workouts.

---

## The 3D world

![The 3D view in full screen with the ride display](assets/3d-ride.png){right contain}

- Your road in a cartoon landscape
- Countryside, desert, coast, mountains or a mix
- Day or night, clear or rain
- A rider you can dress yourself

^^^

Ride in the morning, by day, in the evening or at night, under a clear or overcast sky or in rain. Animals can be switched off.

Your rider's jersey, helmet, shorts, bike, skin and hair are set in Preferences, Training, Your Rider.

---

## Sound

- Wind that rises with your speed
- Birds and animals of the land around you
- Volume, or off, in **Preferences → Training**

^^^

You can use your own sounds: put 48 kHz Ogg Vorbis files in the app's sounds folder, named like the bundled ones.

---

# After the ride

Rate it, check it, keep it

---

## Finish and review

- Rate the effort from 1 (very easy) to 6 (maximum)
- Power, heart rate and time in zones
- How closely you followed each interval
- **Export FIT File** for Garmin or Strava

^^^

You can skip the rating. The summary and every earlier ride can be opened again from the Calendar, where a ride with a map position shows its route.

---

## A ride is not lost

- The ride is saved while you go
- After a crash or a quit, the app offers to recover it
- Closing the window mid-ride asks first

^^^

Starting another ride while one is running also asks first. Ending the current one saves it.

---

# Library

Your workouts and routes

---

## Find a workout

![The Library with workouts grouped by category](assets/library.png){right contain}

- Eight categories, Recovery to Custom
- Search with `Ctrl+F`
- Start it, or schedule it for a day

^^^

The categories are Recovery, Endurance, Tempo, Sweet Spot, Threshold, VO₂ Max, Anaerobic and Custom. Each workout shows its length, training stress and shape.

---

## Make your own

- **New Workout**: build it segment by segment
- Steady blocks and ramps, as % of FTP
- Drag to reorder
- Import `.zwo`, `.erg` and `.mrc` files

^^^

Existing workouts open in the same editor. You can also delete them.

---

# Planning

From one day to a whole season

---

## Calendar

![The calendar in week view](assets/calendar-week.png){right contain}

- Week or month view
- Schedule workouts and routes
- Drag to move a session
- Mark time off
- Import FIT files

^^^

Past days show what you rode. If you trained without doing the planned session, you can mark the day as trained. When two entries are the same ride, they are shown once, and you can separate them with Unlink.

---

## Make a plan

1. Press **New Plan**
2. Give your goal, training days and time
3. Read the draft
4. Put it on your calendar

> [!note]
> The coach needs your own Anthropic API key to build it.

^^^

The weeks are sketched while you answer. Nothing goes on your calendar until you choose to use the draft.

---

## Follow your plan

![The Plan page with one row per week](assets/coaching.png){right contain}

- One row per week
- Wider is longer, taller is harder
- Ridden, missed and recovery weeks
- Rebuild or end the plan

^^^

When your form or recovery calls for it, the page suggests a lighter or harder next session, and you can undo it. These suggestions come from rules in the app and cost nothing. A missed session is never moved to a later week.

---

# Dashboard and coach

How you are, and what to ride today

---

## Today

![The Dashboard with form gauge, suggestion and recovery check](assets/dashboard.png){right contain}

- Your form, from Rest first to Very fresh
- A suggested session
- Compare it with other choices
- HRV, resting heart rate, sleep

^^^

Pick another session to see where it would leave your form, fatigue and fitness tonight. If the suggestion is not your planned workout, you can still choose Do As Planned.

The recovery check compares last night with your own average. It needs wellness data from Intervals.icu or Garmin.

---

## Your trend

![Fitness, fatigue and form over 90 days](assets/fitness.png){right contain}

- **Fitness**: load over 42 days
- **Fatigue**: load over 7 days
- **Form**: fitness minus fatigue
- Weekly load, zones, best power

^^^

Weekly load covers six weeks. Best power runs from 5 seconds to an hour.

---

## The AI coach

- **Morning brief**: ride, change or rest
- **Retrospective**: your last week or month
- **Plans**: built toward your goal

> [!warning]
> Sends training and wellness data to Anthropic, billed to your own key.

^^^

Without a key, nothing is sent, and the daily advice comes from your form and recovery readings. In Preferences, Athlete, Training Context you can tell the coach about yourself. It reads that with every request.

---

# Settings and data

Accounts, options and backups

---

## Preferences

![The Training page of Preferences](assets/preferences.png){right contain}

- **Athlete**: FTP, weight, heart rate
- **Training**: ride, sensors, 3D, sound
- **Integrations**: accounts and AI key
- **Data**: export and import

^^^

Passwords and keys are kept in the GNOME keyring. The Athlete page also has a Danger Zone to delete your profile. API keys are not affected by that.

---

## Intervals.icu and Garmin

| | Intervals.icu | Garmin Connect |
|---|---|---|
| Brings in rides and wellness | Yes | Yes |
| Sends your rides out | If you turn it on | No |
| Shows planned workouts on your phone | If you turn it on | No |
| Brings in workouts | Yes | No |

^^^

Garmin uses a personal API key with an expiry date. You can also import your whole Garmin history.

If uploading a ride to Intervals.icu fails, it is not tried again. There is no direct link with Strava: export the FIT file and upload it.

---

## Back up your data

- **Export History**: everything in one file
- **Export Every Ride**: one FIT file per ride
- **Import History**: replaces what is there

> [!warning]
> There is no automatic backup. Keep a copy outside your computer.

^^^

You find these in Preferences, Data, which also shows where the database is.

---

## All the keys

| Key | What it does |
|---|---|
| `+` `-` | Intensity, during a ride |
| `]` `[` | Harder or easier gear, on a route |
| `Ctrl+F` | Search the Library |
| `F10` | Compact window |
| `F11` `Esc` | Fullscreen, and leave it |
| `Ctrl+W` `Ctrl+Q` | Close, quit |

---

## If something is wrong

| Problem | Try this |
|---|---|
| No trainer found | Wake it, check Bluetooth or ANT+, scan again |
| Shifters keep dropping | Pair the derailleur in GNOME Settings |
| No coach text | Check the API key in Integrations |
| No recovery check | Sync Intervals.icu or Garmin |
| 3D view does not start | Ride with the map |

^^^

Close other apps that may be holding the trainer, such as the maker's app on your phone.

<!-- manual-reviewed-for: 0.29.2 -->
