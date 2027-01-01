# 0.29.0: one Dashboard

The build plan for combining the Dashboard and Fitness pages. Design chosen by the rider on
2026-12-31, from mockups. The schedule is in [ROADMAP.md](ROADMAP.md).

## What the rider asked for

- One Dashboard instead of a Dashboard and a Fitness page.
- Pictures that explain readiness and the numbers, instead of a wall of AI text.
- **Form in the centre.** It is the number that says whether to train, and how hard.
- It must be clear which session the coach suggests.
- No memory leaks.

## The page, top to bottom

The page stays clamped at 900 px and works at 936 px wide, the window's minimum.

1. **Form.** A half-circle gauge from "Rest first" to "Very fresh" with today's form large in
   the middle. A line marks now; an accent dot marks where the chosen session leaves the rider
   tonight. Beside it: the coach's verdict as the headline, one sentence of reason, the
   session picker, and a now/tonight table of form, fatigue and fitness.
2. **Recovery check.** HRV, resting heart rate and sleep score, each on a bar with a band 5 %
   either side of the rider's own average. Hours of sleep are left out: the sleep score covers
   them, and the app has no limit for them. Caption: "What the coach weighed alongside your
   form. Grey band: within 5% of your average."
3. **Today.** The workout graph, name, length and TSS, with Schedule and Start.
4. **Fitness, last 90 days.** The existing chart.
5. **Weekly load** and **time in zones**, side by side.
6. **Best power.**
7. **Coach.** Three rows: Morning brief (opens the full text), FTP check-in, Retrospective.

Fitness leaves the sidebar.

## Rules

**Form stays a pure training number.** It is fitness minus fatigue, both from training load.
Sleep and HRV never change it; they reach the rider through the coach's verdict. There is no
blended readiness score.

**The headline is the coach's verdict**, from the brief that is already written once a day. No
new AI call. With no brief for today (no key, offline, or failed) the headline comes from the
form band and the recovery readings, and nothing on the page is called the coach's.

**The first button** depends on who decides the day. The rule that the program picks the
session and the coach says only whether and how hard is unchanged.

| Situation | Label | Compare with |
|---|---|---|
| No program | Coach's pick: any workout, easy or hard, or rest | Rest and a harder or easier session |
| Program, go as planned | Planned today | Rest and a harder session, or an easier one when the plan is already hard |
| Program, ease off | Suggested: the lighter session | The planned session and rest |
| Program, room for more | Suggested: the harder session | The planned session and rest |
| Coach says rest | Coach's pick: Rest | The planned session, or an easy ride if none |

- The lighter and harder sessions come from `training::program::suggest`, and nothing else.
  Its limits stay as they are. If it offers nothing, the planned session stays first, even when
  the coach said ease; the sentence under the headline then says what the coach thought.
- Accepting one goes through `calendar::actions::apply_easing`, as on the Calendar and
  Coaching pages. Its toast says "Eased to" for a harder session too: fix that with it.
- Comparing changes the projection only, with one exception (rider, 2027-01-01, 0.29.2): while
  today's own planned workout is the one compared, the Today card shows it, with Do As Planned
  in Start's place. That starts it at once and leaves the calendar as it is. It is there for an
  easier suggestion, a harder one, and when the coach says rest.
- A workout only on the calendar, with no program, is "Planned today" unless the coach swaps it.
- Days the table does not cover: a program's rest day (Rest first, nothing prescribed), time
  off, a recovery week, no plan and no word from the coach (Rest first, labelled "Nothing
  planned"), and today's session already ridden. Once it is ridden the picker goes and the gauge
  shows form as it is.

**The projection** must agree with tomorrow's real number, so it uses the app's own averages.

- Add the planned TSS to today's total and walk the days with `training::fitness`. Do not
  restate the formula: the app uses `1 − e^(−1/7)`, not `1/7`, and the mockup used the latter.
- "Now" already counts today as a day without the ride, so choosing Rest gives exactly the
  numbers shown as now.
- If the rider has ridden today, the session comes on top of that load.

**The 5 % band** is `ADVERSE_DEVIATION_PCT` in `ai/brief/prompt.rs`. Move it beside
`SignalReading` in `training/analytics.rs` and use it from both, so the picture and the prompt
cannot disagree. A signal with no reading today, or too few to average, says so and has no band.

## Memory

Today only a visit to Fitness reads every ride's samples. The Dashboard reloads at launch, on
every visit, after a ride and when a brief lands. Moving the sections across unchanged would
do the heaviest read in the app each time. Three separate risks:

**1. Reading too much, too often.**

- Split the load. The *light* load (summaries, load pairs, wellness, brief, program, today)
  draws items 1–5 except zones, on every reload. The *heavy* load (zones, best power,
  FTP evidence) follows it and fills those sections in when it arrives.
- Reduce the app's own rides one at a time off the GTK thread, as 0.27.3 did for synced ones.
  `load_session_records` still brings every ride's samples in at once, and the page then
  reduces them on the main thread. The heavy load returns totals only, never samples.
- Keep those totals and reuse them until the rides behind them change. The key is cheap to
  query and reads no samples: each ride's day, FTP, effort rating and planned length, the size
  of its samples or streams, which synced rides are shown, and the FTP history. The rider's FTP,
  maximum heart rate and today's date are applied when drawing, so they need no new load.
- One heavy load at a time. Reloads that arrive during it wait and share its result; if the key
  moved meanwhile, one more runs. An older light load never overwrites a newer one: that guard
  belongs to the page, in step 5.
- Not while a ride is under way, and only when the Dashboard is showing.

**2. Widgets that are never freed.**

- Build each section once and update it through setters, as the Fitness sections already do.
  The Dashboard now removes and rebuilds its cards on every reload.
- Handlers on the picker, rows and dialogs hold their own widgets weakly (CLAUDE.md §2.4).
- The gauge's and bars' draw functions hold plain data, never a widget or the page.
- `BriefStore::observe` has no way to unsubscribe: whatever it captures lives as long as the
  app. Only pages that live that long may call it. The Morning brief dialog must not; it shows
  the text it was opened with.
- A retrospective can finish after its dialog has closed. Its callback upgrades a weak
  reference and stops if the dialog is gone.

**3. The old page left behind.** Remove `FitnessPage` and its observers rather than hiding
them, or both pages load and redraw on every brief.

### How it is checked

- `src/ui/leak_tests.rs` gains the Morning brief, FTP check-in and Retrospective dialogs.
- A new display test reloads the Dashboard 20 times and checks that the number of live widgets
  is the same after the 2nd and the 20th.
- A unit test checks that a second heavy load with nothing changed reads no samples, and that
  each part of the key triggers a new one.
- Memory is measured on a **copy** of the rider's database, before and after, in the same kind
  of build: at launch, after 1 visit and after 20. The figures and the bar are below.

### Measured before the change (step 1, 2026-12-31)

`src/ui/window/memory.rs` opens the real window on a copy of the rider's database (35 rides,
1,635 synced activities with samples) and visits one page 20 times, by way of Devices. A release build of
0.28.0, drawn in software, with no API key and nothing syncing. "Held" is `RssAnon`.

| | Launch | Visit 1 | Visit 5 | Visit 10 | Visit 20 | Peak | Work per visit |
|---|---|---|---|---|---|---|---|
| Dashboard | 113 MB | 113 MB | 114 MB | 115 MB | 115 MB | 195 MB | 0.3 s |
| Fitness | 97 MB | 114 MB | 147 MB | 154 MB | 163 MB | 254 MB | 2.5 s |

Launch differs by about 15 MB between runs of the same code, so compare growth first. The
number of widgets in the window stayed at 2,502 on both. Fitness grew by 49 MB between its
first visit and its 20th; whether that is a leak or freed memory the allocator keeps was not
looked into, because the reused totals stop the repeated reading that goes with it.

**The bar for the new page:** growth from visit 1 to visit 20 like the Dashboard's now (2 MB),
0.3 s a visit when no ride has changed, and a launch no heavier than now.

### Measured after (step 8, 2026-12-31)

The same database and kind of build, the Fitness page gone, 60 visits. "In use" is what has
been allocated and not freed, so a leak would show there.

| | Launch | Visit 1 | Visit 10 | Visit 20 | Visit 30 | Visit 40 | Visit 60 |
|---|---|---|---|---|---|---|---|
| Held | 94 MB | 96 MB | 97 MB | 99 MB | 100 MB | 100 MB | 100 MB |
| In use | 36.6 MB | 37.2 MB | 38.2 MB | 39.3 MB | 39.8 MB | 39.9 MB | 39.9 MB |

It climbs for 30 visits and then stays put, so it is caches filling and not a leak. The growth
to visit 20 is 3 MB held, against the bar's 2. A visit takes 0.1 to 0.3 s, launch is lighter,
and the peak is 162 MB, from 195. The window's widgets stayed at 2,436.

## Build order

Each step leaves the app working, with its tests, and is its own commit.

1. **Measure** the current version, so there is something to compare with: done, above.
2. **Rules, no interface.** In `training/`: the projection, the shared 5 % limit, and one
   function that turns program, suggestion, verdict and calendar into the first button, its
   label and the comparisons. Tests cover every table row and the uncovered days above, form on
   each band edge, rest equal to now, no rides at all, and a ride already done today.
   Done: `training/today.rs`, `LoadMetrics::after` and `analytics::ADVERSE_DEVIATION_PCT`.
3. **Loading.** The light and heavy loads, the reused totals and their key. Prove the totals
   equal today's Fitness page on a copy of the real database before anything uses them.
   Done: `data/ride_totals.rs` (heavy, reused) and `ui/pages/dashboard/day.rs` (light). On a copy
   of the rider's database the totals match the Fitness page's figures exactly, and asking again
   takes 43 ms instead of 7 s in a debug build. The Fitness page already uses them, until step 7.
   Over ten visits it now grows by 10 MB instead of 40, with 0.5 s of work a visit instead of
   2.5 s. It still reads every run for the pace bests on each visit, which the new page does not.
4. **Widgets.** The form gauge and the recovery bar in `ui/widgets/`, drawn with Cairo in theme
   and accent colours, with accessible labels that say the numbers in words. Render both themes.
   Built: `form_gauge.rs`, `recovery_check.rs` and `chart_text.rs`. `readiness_screenshots` draws
   them in every state, in both themes.
5. **The page.** Split `ui/pages/dashboard.rs` into `ui/pages/dashboard/`, one file per section.
   Move the Fitness sections that stay. The first-run screen and missing-key banner keep working.
   Built, one file per section, with the words at the top in `words.rs`. On the copy of the
   rider's database it holds 105 MB after one visit and 108 MB after 20, at 0.3 s a visit, with
   the number of widgets unchanged; launch is 108 MB. `dashboard_screenshots` draws the page in
   six situations. Until step 6 the morning brief's text is on the page itself. Found on the
   way: weekly load counted rides recorded here twice, once as their synced copy, here and in
   the coach's prompt. Fixed.
6. **Dialogs.** Morning brief with its Refresh and out-of-date notice, FTP check-in, and
   Retrospective. A check-in with a decision to make must be noticeable on its row.
   Built. The three rows are in `coach.rs`, and the leak test opens each dialog from its row
   and finds nothing left once it closes. A retrospective belongs to the page, not to its
   dialog: closing the dialog neither loses the answer nor lets a second request be sent.
7. **Remove Fitness** from the sidebar, the stack and the code. The screenshot harness picks
   sidebar rows by number, so its later rows move up one.
   Built. Runs' detailed data is still downloaded, because the Calendar shows it.
   Launch now holds 93 MB, and the Dashboard 95 MB after one visit and 98 MB after 20.
8. **Leaks.** The checks above, then `ui-reviewer` at 936 and 1400 px in light and dark.
9. **The rider reviews it in the running app.** Nothing is merged before that.
10. **Docs, with the release.** `decisions/ai-and-coaching.md` (item 4 says the Dashboard shows
    the full prose), CLAUDE.md where a name or path changed, README, metainfo, both screenshots,
    `ftp-detection.md`, and `REFACTOR_PLAN.md`, whose 0.42.0 split of `dashboard.rs` is then done.

GTK 4.12 and libadwaita 1.5 are the floor: the picker is linked `gtk::ToggleButton`s, not
`adw::ToggleGroup` (1.7).

## What goes and what stays

Decided by the rider on 2026-12-31.

- **Goes:** the greeting and date; the last ride, which is in the Calendar; steps and calories,
  which are still synced and still sent to the coach; running pace bests.
- **Stays:** heart rate zones, under the power zones. Zones cover all rides, as now, and say so.

Without the pace bests, the page never reads a run's samples. Remove the loading and the
calculation behind them too (`RunFigures`, `compute_pace_curve` and what only they use). Runs
still count towards fitness, fatigue and form.

## Not in this release

A blended readiness score, new AI calls, changes to when the program eases or pushes (what it
eases *to* did change: see `decisions/ai-and-coaching.md`), and a
session picker on the Calendar.
