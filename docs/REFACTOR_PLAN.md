# Refactor plan — reduce code size without losing functionality

**Repo:** `rorynuijens/Cycle` (Tour du Salon) · **Written against:** 0.23.1 · **Rebased onto the
release plan:** 2026-11-30, at 0.24.0
**Goal:** remove duplication from non-test Rust with zero change in behaviour. The 10–20 % figure
(≈ 7,000–14,000 lines) is an estimate for Phase 0 to confirm or correct. Shorten test *setup*
where it repeats, but never reduce what the tests cover.

This plan does not get release slots of its own. It runs **inside the repair run already
scheduled** (0.33.0–0.43.0, 19 Feb → 30 Apr 2027). The repair run's own rule is that
de-duplication inside a release's territory rides along and does not use up a slot, so no
release date moves.

> **How to run this in Claude Code:** each refactor step belongs to a repair-run release (see
> the schedule below). When that release opens, say
> *"Do the refactor steps for 0.3x.0 in docs/REFACTOR_PLAN.md, then stop and show me."*
> The territory's repair findings and its refactor steps are done in the same week, the
> fixes and the refactors in separate commits.

---

## Schedule: where each phase lands

The territories, their order and their dates come from the release plan (live table in the
roadmap brief, 2026-11-06). The rider chose on 2026-11-30 to keep that order, including the
calendar in seventh place. All dates are latest-by Fridays.

| When | Release · territory | Refactor steps that land in it |
|---|---|---|
| 8–12 Feb 2027 | Re-sweep week (no release) | **Phase 0 — Measure**, run alongside the three re-sweep agents · **Phase 12** reproduce the double launch, API-floor decision, list of spliced sentences |
| 19 Feb | 0.33.0 · ride cockpit | **Phase 1** shared player plumbing · **Phase 2** player constructors |
| 26 Feb | 0.34.0 · 3D world | Phase 4: `ui/widgets/course_view.rs`, `ui/widgets/ride_hud.rs` |
| 5 Mar | 0.35.0 · numbers you trust (`data/session,workout,import`, `training/`) | **Phase 8** planning without AI · Phase 5 fixtures in `training/program.rs`, `training/ftp_detect.rs` |
| 12 Mar | 0.36.0 · data layer (`data/db/*`) | Phase 5 fixtures in `data/db/sessions.rs` · Phase 9 tests for Garmin-only / neither / both in `data/db/` · **Phase 12.1** startup order |
| 19 Mar | 0.37.0 · devices (**slack week**) | Phase 4: `ui/pages/devices.rs` · Phase 5 fixtures in `devices/ant.rs` · catch-up for anything that slipped from 0.33–0.36 · **Phase 12.4** device events without polling, weak `spawn_to_main` helper |
| 26 Mar | 0.38.0 · files we are handed | Phase 5 fixtures in `data/fit.rs` (test code only — encoding is stop-and-ask) |
| 2 Apr | 0.39.0 · calendar | **Phase 3** calendar pages · Phase 9: calendar detail without Intervals.icu |
| 9 Apr | 0.40.0 · `ai/*` | Phase 5 fixtures in `ai/garmin/sync/tests.rs` · Phase 9 AI-suggestion check · Phase 9 rename **proposal** · **Phase 12.6** Secret-portal spike (propose only) |
| 16 Apr | 0.41.0 · library + preferences + onboarding | Phase 4: `library/`, `preferences/` · **Phase 9 onboarding Garmin-first** · **Phase 12.2** `PreferencesDialog` · **12.4** onboarding `block_on` |
| 23 Apr | 0.42.0 · dashboard, fitness, coaching, summary | **Phase 7** Blueprint pilot on the summary page · Phase 4: `coaching/plan.rs`, `dashboard.rs` · Phase 9 "Upload to Garmin Connect…" · **Phase 12.3** pilot widened · **12.2** accent colour · **12.4** `plan.rs` `block_on` |
| 30 Apr | 0.43.0 · cross-cutting | **Phase 6** wrap-up and result · the Blueprint rollout decision (before i18n opens 28 May) · **Phase 12.4** remaining `spawn_to_main` sites · **12.7** counts |

Two weeks are heavy: 0.33.0 (both player phases) and 0.42.0 (Blueprint pilot plus two large UI
files). If either runs long, the refactor part moves to 0.37.0, the slack week, or is dropped
from this run and noted in Phase 6. A refactor never holds a release back.

**Phase 10** (the external review of 2026-12-03) adds a few small items that land in the same
releases; its own table says where. It does not add release slots.

**Phase 11** (the security review of 2026-12-03) does the same: its items land in the
releases whose territory owns the code, and it adds no release slots.

**Phase 12** (a GNOME-practice review, 2026-12-19) does the same, with one item before this
table starts: i18n stage 0 lands in **0.28.0** (12.5). Its items are proposals until the
rider confirms them.

### Why this order works for the plan's own concerns

- **The calendar stays seventh.** The rider's choice (2026-11-30). It gets read line by line
  and de-duplicated in the same week, which is safer than refactoring it before its repair read.
- **Planning without AI (Phase 8) is not urgent.** With no brief, `CoachVerdict` already defaults
  to `Proceed`, the verdict that changes nothing (`training/program.rs`, `#[default]`), and
  `suggest()` ignores the verdict for any day but today. What's left is tests and a manual check,
  and it lands with the territory that owns `training/`.
- **Blueprint before i18n.** The i18n run (0.47.0–0.50.0, 28 May → 18 Jun) assumes every string
  is a Rust literal. The pilot in 0.42.0 and the rollout decision in 0.43.0 both come before it,
  so strings are only extracted once, whichever way the rider decides.
- **The string sweep and `PageContext`** stay in 0.43.0 as the repair run planned. Phase 4's
  de-duplication must not pre-empt `PageContext`: a shared builder that takes the
  pool/handle/athlete/toast bundle should take it as separate arguments until 0.43.0 replaces
  them all at once.

---

## Ground rules (apply to every phase)

1. **CLAUDE.md wins.** Every change must still meet CLAUDE.md: HIG widgets, the 6 px grid,
   no colours in Rust, no `gtk`/`adw` in `data/`, `devices/`, `training/`, weak captures in
   dialog handlers (§2.4), no new `.unwrap()`, and GTK 4.12 / libadwaita 1.5 APIs only.
2. **No behaviour changes in a refactor commit.** No feature removed, no UI text changed, no
   layout changed, no change to the DB schema or on-disk formats, no change to BLE/ANT+ byte
   handling. If a dedup *would* change behaviour (even slightly), leave the code as it is and
   write it down. The repair run's fixes do change behaviour; they go in their own commits,
   never mixed with a refactor.
3. **Tests are a safety net, not padding.** Never delete or merge a test case. The `cargo test`
   case count must not go down (use the case-count check in Phase 0).
4. **One refactor per commit.** Each commit is small, compiles, passes the gate, and has a
   message like `refactor(player): share connected-device list between players (-62 lines)`.
5. **Gate after every commit:**
   ```bash
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```
   If the gate fails and the fix isn't obvious within two tries, revert that commit
   (`git reset --hard HEAD~1`), note it in the release's report, and move on.
6. **Commit only when the rider has approved,** as for any other work in the release. UI
   refactors are checked by the rider in the running app first (light and dark, 900 px and
   1400 px). Push and release only when asked.
7. **Don't game the count.** Don't join lines, strip doc comments, remove blank lines that
   `rustfmt` keeps, or move Rust into data files just to lower the number. The saving must come
   from code that no longer exists.
8. **Stop and ask** before: touching `devices/` byte parsers, `data/db/` migrations,
   `data/fit.rs` encoding, or anything in the 3D scene that affects GPX elevation or ride
   physics (see the `stylized-route` skill's hard rules).
9. **Read before deleting "dead" code.** `PowerZone`/`HrZone` and `latest_ftp_entry` look dead
   and are not. Date anything with `git log -S"fn <name>" -- src/` and check `docs/` first.
10. **Carve, don't retype.** Move code with `sed` at exact line boundaries and `diff` it against
    `HEAD`. For UI code with no tests, that diff is the only proof the move was safe.

---

## Phase 0 — Measure (re-sweep week, 8–12 Feb; no code changes)

Make a baseline that every later step is measured against. Run it on `main` as it stands after
0.32.0, not at 0.23.1: seven feature releases land in between.

1. Install the tooling inside the `Cycle` toolbox (it isn't needed in CI):
   ```bash
   cargo install tokei        # line counts
   npm i -g jscpd             # copy-paste detection
   ```
2. Record the baseline in `docs/refactor/baseline.md`:
   - `tokei src` (code / comments / blanks)
   - non-test lines vs test lines per file. Write `scripts/loc_split.py` to count as test
     code: (a) the brace-matched body of every `#[cfg(test)] mod … { … }` block, (b) every
     file named `tests.rs` or under a `tests/` directory, and (c) every file whose `mod`
     declaration is itself marked `#[cfg(test)]` (e.g. `ui/pages/calendar/screenshots.rs`).
     Print `non_test test file`, sorted by non-test lines. Don't count from the first
     `#[cfg(test)]` to the end of the file: some files put `#[cfg(test)]` on single items
     near the top (`data/course3d.rs` does), and that undercounts their app code by thousands
     of lines.
   - number of test cases: `cargo test -- --list 2>/dev/null | grep -c ': test$'`
   - the Phase 12.7 counts, per file under `src/ui/`
   - jscpd report:
     `jscpd src --format rust --min-lines 8 --min-tokens 60 --reporters json,console --output docs/refactor/jscpd`
3. From the jscpd output, list the **top 25 file pairs by duplicated lines**, and for each
   pair, list the specific clones (file:line ranges). Leave out `calendar/screenshots.rs` and
   other test-only files: they are not refactor targets.
4. Write a **ranked refactor list** in `docs/refactor/targets.md`. For each target, give:
   the files, the estimated lines saved, the risk (low/med/high), and **the repair-run release
   whose territory owns it**. Merge in the known hotspots below and confirm or reject each one
   with numbers. A target that spans two territories goes to the later one.
5. Feed the clone list to the re-sweep's duplication agent, so its findings and this list don't
   overlap.
6. **Stop.** Show the rider the baseline totals and the ranked list. They may reorder or drop
   targets before 0.33.0 opens.

### Known hotspots (measured at 0.23.1 and 0.24.0, verify in Phase 0)

| Area | Evidence | Likely saving |
|---|---|---|
| `ui/pages/player.rs` ↔ `ui/pages/route_player.rs` | Same-name methods ~95–100 % identical: `add_connected_device`, `remove_connected_device`, `set_stale_sensors`, `set_readings`, `widget`, `overlay_is_open`, `close_overlay`, `toggle_overlay`. `attach_overlay` 70 %, `add_intensity_shortcuts` 77 %. `new` ~45 % similar. `start_timer` only 17 % — **leave it alone**. | 300–700 |
| `ui/pages/calendar/{detail,dialogs,week}.rs` | ~3,960 lines of app code (1,641 + 1,378 + 943 at 0.24.0), no tests. 12 dialog/row builders each in `detail.rs` and `dialogs.rs`. `screenshots.rs` (1,396) is `#[cfg(test)]` — the screenshot harness, not a target. | 400–1,200 |
| Large test modules | `training/program.rs` (1,563 test lines), `devices/ant.rs` (1,013), `training/ftp_detect.rs` (896), `ai/garmin/sync/tests.rs` (850), `data/db/sessions.rs` (824), `data/fit.rs` (685) | setup only — see Phase 5 |
| Biggest UI files | `ui/widgets/course_view.rs` (2,486), `ui/pages/coaching/plan.rs` (1,675), `ui/pages/devices.rs` (1,351), `ui/widgets/ride_hud.rs` (1,272), `ui/pages/dashboard.rs` (1,219) | find in Phase 0 |
| `summary.rs:390 metric_column` | A fourth copy of the shared metric column, without its digit-width reservation (repair-run finding) | small, but fix in 0.42.0 |

---

## Phase 1 — Shared player plumbing (0.33.0, low risk)

Target: the identical methods in the two players.

1. Make a new module `src/ui/pages/player_common.rs` (or `ui/widgets/ride_chrome.rs` if it
   reads better). Put in it a struct, e.g. `RideChrome`, that owns the pieces both players build
   the same way: connected-device list, stale-sensor banner, readings sink, overlay/toast
   handling, and intensity keyboard shortcuts.
2. Both `PlayerPage` and `RoutePlayerPage` hold a `RideChrome` and forward to it, or they expose
   it directly if callers in `ui/window/` can be updated simply.
3. `add_intensity_shortcuts` differs between the two (one takes two callbacks, the other takes
   a dial closure). Unify it on the dial form (`Fn(i32)`) and adapt the workout player's
   up/down callbacks to it.
4. `attach_overlay`: pull out the shared 65–76 lines and pass what differs in as a parameter.
5. Keep `start_timer` and `update_cue` separate in each player; they really are different.
6. **Manual check (rider):** start a structured workout and a route ride, connect and
   disconnect a sensor, let a sensor go stale, open/close the overlay, and use the intensity
   shortcuts. Check in light and dark mode.

## Phase 2 — Player constructors (0.33.0, medium risk)

Target: the ~45 %-similar `new()` functions.

1. Diff the two `new()` bodies block by block. Pull out shared *builders* (header bar,
   HUD layout, metric columns, the breakpoint/compact layout, fullscreen handling) as free
   functions or `RideChrome` methods that return widgets.
2. Don't build a generic "player trait". Plain shared functions are enough; traits here tend
   to add lines rather than remove them.
3. Keep every weak capture weak (CLAUDE.md §2.4). Search the diff for any new strong clone
   of a window/dialog captured inside a child's handler.
4. The cockpit layout rules hold: readouts reserve their width, units sit in captions.
5. Manual check as in Phase 1, plus: resize to 900 px and 1400 px, check the compact
   breakpoint, and go in and out of fullscreen.

If Phase 2 doesn't fit in the week, it moves to 0.37.0.

## Phase 3 — Calendar pages (0.39.0, medium risk)

Target: `ui/pages/calendar/` app code (not `screenshots.rs`).

1. Use Phase 0's jscpd clones for these files to list repeated shapes: dialog scaffolding,
   `adw::ActionRow` groups, date/duration rows, confirm-delete alerts.
2. Put shared builders in `ui/widgets/dialog.rs` (it already exists; extend it) or a new
   `ui/pages/calendar/rows.rs`.
3. The long functions (`show_session_detail`, `show_intervals_detail`, the calendar's `new`,
   `build_week_view`) are split with the fitness-page recipe: each section owns its widgets and
   exposes a small setter. `build_week_view` was left alone in August 2026 because nothing can
   test it; carve it with `sed` + `diff` only, and have the rider check it in the app.
4. `plan_view` stays the single authority for program marks.
5. Every destructive confirmation keeps `destructive-action` styling and its wording.
6. Manual check (rider): open every calendar dialog, edit and delete a session, switch
   week/month, click a day in the month view, and plan a week.

## Phase 4 — Rest of the UI (several releases, medium risk)

Each file is done in the release whose territory owns it (see the schedule). Only take clones
of **≥ 15 lines**; smaller ones usually aren't worth the extra indirection.

- `course_view.rs`, `ride_hud.rs` (0.34.0): follow the `stylized-route` skill and don't touch
  geometry, elevation, or physics code. Colours stay in `data/palette.rs` / `data/biomes.json`.
- `devices.rs` (0.37.0), `library/`, `preferences/` (0.41.0), `coaching/plan.rs`,
  `dashboard.rs` (0.42.0).
- Reuse the shared widgets that exist before writing a new one: `ZoneBar`, `Sparkline`,
  `ApiKeyBanner`, `ApiKeyRow`, `ReloadHolder`, `spawn_to_main`.

## Phase 5 — Shared test fixtures (several releases, low risk)

The rider decided on 2026-11-30: **move repeated setup into helpers, but don't merge test
cases into table-driven tests.** Each test keeps its own `should_<behaviour>_when_<condition>`
name, so a failure still names the case.

1. Before the first module, save the full case list:
   `cargo test -- --list > docs/refactor/tests_before.txt`.
2. In each large test module, move repeated fixture setup (pools, athletes, sessions, packets,
   fake sources) into helpers in that module, or a `testutil` module under `#[cfg(test)]`.
3. Don't touch property tests (`proptest`) or `proptest-regressions/`.
4. After each module, `cargo test -- --list` must match `tests_before.txt` exactly.
5. The modules land with their territories: `training/` 0.35.0, `data/db/` 0.36.0,
   `devices/ant.rs` 0.37.0, `data/fit.rs` 0.38.0, `ai/garmin/sync/tests.rs` 0.40.0.

## Phase 6 — Wrap-up (0.43.0)

1. Re-run all of Phase 0's measurements and write `docs/refactor/result.md` with
   before/after for: total lines, non-test lines, test lines, test cases, jscpd duplication %, and the Phase 12.7 counts.
2. `cargo audit` and `cargo deny check` (CLAUDE.md §5.5) run as part of the release anyway.
3. README: 0.43.0 is a release, so CLAUDE.md §4.5 applies as usual.
4. List what was considered and left alone, and what slipped from its release, with the reason
   for each. Start from Phase 10.10 (the review points that were checked and rejected).
5. Put the Blueprint rollout decision (Phase 7.4) to the rider.

---

## Phase 7 — Blueprint pilot: `SummaryPage` (0.42.0)

**Why:** every page is built by hand in Rust. There are no `.ui`/`.blp` files and no GObject
subclasses, and `ui/` has ~1,040 `.clone()` calls (714 of them a plain `.clone();`) and ~266
`RefCell`s to move state into closures. That is where the dialog leak bugs CLAUDE.md §2.4
warns about come from. With templates, properties and template callbacks, most of that goes away.

**Why `summary.rs`:** it's self-contained (~800 non-test lines). It has one constructor
(`SummaryPage::new(on_done)`), a handful of `show_*`/`update` methods, three button handlers,
and a few `Rc<RefCell<>>` fields. The app builds it in one place (`ui/window/mod.rs`);
`ui/window/session.rs` calls its methods, and `calendar/screenshots.rs` builds it twice for
screenshots. It has no BLE, physics, or 3D code. It is in 0.42.0's territory, so its repair
read and the pilot happen in the same week.

This is a **pilot**: prove the pattern and measure it. Don't convert other pages.

### 7.1 Toolchain (decided: Blueprint, 2026-11-30)

- Add `blueprint-compiler` as a module in `io.github.rorynuijens.Cycle.yml` (built before
  `cycle`; it is **not** in `org.gnome.Sdk`), and install it in the `Cycle` toolbox
  (`dnf install blueprint-compiler`).
- In `build.rs`, run `blueprint-compiler batch-compile` on `data/ui/*.blp` into `$OUT_DIR/ui/`
  *before* `glib_build_tools::compile_resources`, and add that output dir as a resource source.
  Add `cargo:rerun-if-changed=data/ui/`.
- Use only widgets/properties available in GTK 4.12 / libadwaita 1.5. Check any property the
  compiler warns about.
- `scripts/preflight.sh` and the release recipe must still pass with the new build step.

### 7.2 Convert

1. Create `data/ui/summary-page.blp` describing the whole static layout: header bar, metric
   columns, zone swatches container, compliance group, export banner (`adw::Banner`), export
   and done buttons. Keep every CSS class, spacing value (6 px grid), tooltip, and accessible
   label exactly as they are now. Mark every user-visible string translatable (`_("…")`) so
   the i18n run can extract it. Register it in `data/cycle.gresource.xml` under
   `/io/github/rorynuijens/Cycle/ui/summary-page.ui`.
2. Make `src/ui/pages/summary/` a module with `mod.rs` (public wrapper) and `imp.rs`
   (subclass):
   - `#[derive(Default, gtk::CompositeTemplate, glib::Properties)]`
     `#[template(resource = "/io/github/rorynuijens/Cycle/ui/summary-page.ui")]`
   - `#[template_child]` for every widget the code updates (labels, rows, banner, buttons).
   - Plain `RefCell<…>` fields in `imp` replace the `Rc<RefCell<…>>` fields
     (`last_session`, `last_athlete`, `compliance_rows`, export folder URI).
   - Button handlers become `#[template_callbacks]` methods, wired with `on_clicked` in the
     template, so they get `&self` and capture nothing.
   - Subclass `adw::Bin` (or `gtk::Box`, whichever matches the current root widget's layout
     behaviour) so `widget()` can return `self.upcast_ref()` and callers still work.
3. Replace the `on_done: impl Fn()` constructor argument with a custom signal `done`. Keep a
   thin `SummaryPage::new(on_done)` that creates the object and connects the closure, so the
   call sites don't change. Inside `on_done`, capture any window **weakly** (CLAUDE.md §2.4).
4. Use the shared metric column rather than `summary.rs`'s own copy (the repair-run finding),
   or keep `metric_column` and `zone_swatch` in Rust if they're created dynamically. Zone
   colours still come from `ui/widgets/zone_color.rs`, never from the template or CSS.
5. Keep `segments_the_ride_reached` and its six tests unchanged.
6. Every public method (`show_progression`, `show_integrity`, `show_ftp_test_result`,
   `show_rpe_icon`, `update`, `widget`) keeps its signature.
7. Two companions to the pilot, **7.2b**, are in Phase 12.3: `ZoneBar` as a widget and the
   RPE dialog as a dialog template.

### 7.3 Verify

- Gate as usual, plus one Flatpak build (`flatpak-builder`) to prove `blueprint-compiler`
  resolves there.
- **Screenshot check:** render the summary with `calendar/screenshots.rs` before and after
  (light and dark, 900 px and 1400 px) and compare. They should match apart from anti-aliasing.
- **Manual check (rider):** finish a workout and a route ride; check the numbers, zones,
  compliance rows, progression card, integrity notice, FTP test result, and RPE icon. Test both
  export paths (banner button and export button) and *Done*.
- **Leak check:** open and close the summary 20 times with `GTK_DEBUG=interactive`. In GTK
  Inspector → Objects, the `SummaryPage` instance count shouldn't grow.

### 7.4 Report, then the rider decides (0.43.0)

Write `docs/refactor/blueprint-pilot.md` with:
- Rust lines before/after for `summary`, plus `.blp` lines (counted separately and honestly)
- `.clone()` and `RefCell` counts before/after in the module
- build-time impact, and any GTK 4.12 / adw 1.5 snags
- what Blueprint means for the i18n run: how `.blp` strings reach the `.pot` file
- a recommendation: continue or stop.

If the rider continues, the rollout needs **its own release slots**: it is a new project, not
repair-run quality work. Proposed order: the calendar pages, then `coaching/` and
`dashboard.rs`, then `onboarding.rs`, `library/`, `preferences/`, the players last (see 12.3). The rider
then also decides whether the rollout goes before i18n (strings extracted once, i18n slips
again) or after it (i18n stays on 28 May, converted pages move their strings a second time).

---

## Phase 8 — Planning works without AI (0.35.0; tests, fixes only if a test fails)

**Why:** the rider plans training in this app. AI may *add* to a plan; it must never be needed
to *have* one. The core already holds: no brief means `CoachVerdict::Proceed`, and `suggest()`
only applies the verdict to today's session. This phase proves it with tests and checks the
edges.

**Rules:** a behaviour change is allowed only where a test shows the app failing or degrading
without AI. Each such change gets its own commit, its test, and a line in the release notes.

1. **Map it.** List every place planning code reads AI output: `CoachVerdict`, `BriefStore`,
   `ai_cache`, `ai::coach`, `ai::naming`. For each one, write what happens when the value is
   missing, stale, or an error. Start with `training/program.rs` (`plan_view`, `suggest`),
   `training/rollover.rs`, `ui/pages/calendar/mod.rs` (the reload passes `verdict.get()` into
   `plan_view`), `ui/pages/coaching/`, and `ui/pages/dashboard.rs`.
2. **Write the tests** in `training/` (pure, no GTK): for each planning rule, assert that the
   result with `CoachVerdict::default()` matches the no-AI behaviour. Name them
   `should_<…>_when_no_brief`. Cover building a block, rollover, matching a ride to a planned
   day, and adjusting after missed or extra load. Some may exist already; don't duplicate them.
3. **Fix only what fails.** Never block a calendar reload on the brief; keep a refused or
   expired key's error to one `adw::Toast` or `adw::Banner`, never an empty planning page.
4. **Manual check (rider):** with the debug build and a copy of the database, remove the
   Anthropic key, restart, and use the calendar, coaching page, and dashboard. Then again with
   a deliberately wrong key. Nothing should be empty, stuck, or blocked. (A launch with a
   valid key bills a brief; with no key or a wrong one, this check costs nothing.)

## Phase 9 — What is left of "Garmin first" (spread over 0.36.0–0.42.0)

**Most of this shipped in 0.22.0 (25 Oct 2026):** Garmin Connect sync for activities, FIT files
and wellness, history import, load computed locally, Intervals.icu twins folded into the Garmin
rows, the key-expiry date with a week's warning (`garmin::sync::expiry_notice`), and the
Intervals.icu group reworded to library and upload.

**Rider decisions from 2026-10-24 that this phase must keep:**
- Rides reach Garmin Connect because the rider **uploads the FIT by hand**. No automated path.
- **The Intervals.icu workout library stays.** It is not demoted or made harder to reach.
- The optional Intervals.icu upload switch stays as it is.
- **Never delete local history**, whatever happens to Intervals.icu's API.
- **No schema change without asking.** Renaming tables or columns needs a migration and a
  backup (`data/backup.rs`).

What is left:

1. **Tests (0.36.0 `data/db/`, 0.40.0 `ai/`):** Garmin only; neither service; both, where Garmin
   wins and Intervals.icu copies fold in. Check `ai/garmin/sync/tests.rs` first — much of this
   exists.
2. **Calendar detail without Intervals.icu (0.39.0):** where `fetch_combined_activity_data` fills
   in extras, check that a Garmin activity uses its FIT file or `garmin::sync::fetch_streams_json`,
   and that with neither available the extras are hidden quietly — no error toast, no empty card.
3. **AI suggestions (0.40.0):** check that they still work when the Intervals.icu library is
   empty or not set up. The library stays an input when it is there.
4. **Onboarding (0.41.0):** it still offers Intervals.icu as step 2
   (`ui/pages/onboarding.rs`). Offer Garmin Connect first, then Intervals.icu for the workout
   library and optional upload. Show the changed strings to the rider before committing.
5. **"Upload to Garmin Connect…" (0.42.0):** on the summary page, a secondary action that saves
   the FIT (if it isn't saved yet) and opens Garmin Connect's manual import page in the browser
   (`gtk::UriLauncher`, GTK 4.10+). It only opens the page: no attach, no automated upload.
   Verify the current import page URL before hard-coding it, and keep it in one constant.
6. **Rename proposal (0.40.0, propose only):** `IntervalsActivity`, `load_intervals_*` and
   `icu_*` now describe outside activities from any source. Propose a Rust-only rename (e.g.
   `ExternalActivity`, `load_external_*`) that keeps table and column names, with the number of
   files it touches. **Don't start it without the rider's go-ahead.** If approved, it goes in
   0.43.0's cross-cutting week, alongside `PageContext`, never in the middle of another
   territory's refactor.
7. README: update the integrations section and "Current limitations" in the release that
   changes them (CLAUDE.md §4.5).

---

## Phase 10 — Findings from an external review (Gemini, 2026-12-03)

Gemini reviewed the repository layout and configuration files and sent eleven recommendations.
Each was checked against the code at 0.25.0 (`cargo tree` for the dependency claims, `wc`/`grep`
for sizes and tests, a measurement for the assets). Eight hold up in whole or in part and are
below. The others, and the wrong halves of two of the eight, are in 10.10 with the evidence,
so nobody has to check them again.
One more (the `player.rs` / `route_player.rs` split) is already Phases 1–2.

| # | Item | Lands in | Risk |
|---|---|---|---|
| 10.1 | Licence contradiction: **rider decides** | before the next release | none |
| 10.2 | Trim `tokio` and `sqlx` features | 0.43.0 | low |
| 10.3 | Shrink the RPE thumbnails | 0.42.0 (summary week) | low |
| 10.4 | `proptest` for the AI/cloud parsers | 0.40.0 | low |
| 10.5 | Migration coverage map | 0.36.0 | low |
| 10.6 | Module splits (propose only) | with Phase 4 | medium |
| 10.7 | Slim `CLAUDE.md` | 0.43.0 | low |
| 10.8 | `--device=all`: document and spike | 0.37.0 | none |
| 10.9 | Dependency notes kept in `docs/` | 0.43.0 | none |

### 10.1 Licence contradiction — decided 2026-12-03: GPL-3.0-or-later

**Done:** `Cargo.toml`, `meson.build`, the metainfo, the README and `LICENSE` now agree, and
`scripts/preflight.sh` checks it. The analysis below is kept for the record.

`LICENSE` is the GPL-3.0 text. `meson.build` says `license: 'MIT'`, the metainfo says
`<project_license>MIT</project_license>`, `Cargo.toml` has no `license` field, and the README
does not state one. Three files disagree with the fourth, and the metainfo licence is what a
software store shows.

This is not a refactor and **not a choice for Claude to make**: it decides what others may do
with the code. Put the question to the rider first, with these facts:

- Keeping GPL-3.0-or-later fits the `LICENSE` file already in the repo and the permissive
  dependency allow-list in `deny.toml` (MIT, Apache-2.0, MPL-2.0 and the rest can all be
  linked into a GPL-3 program). Choosing MIT means replacing the `LICENSE` file.
- Check the bundled assets against the choice: `data/sounds/CREDITS.md` and `sources.json`
  (the ambient sounds), the Fredoka font, and `data/icons/symbolic/README.md` (the GNOME icon
  kit, CC0). None is expected to block either choice, but the rider has not had them listed
  against a licence before.

Once decided, one commit: set `meson.build`, the metainfo, a `license = "<SPDX>"` line in
`Cargo.toml`, and a line in the README; then add a check to `scripts/preflight.sh` that the four
agree, so it cannot drift again.

**Keep `private = { ignore = true }` in `deny.toml`**, contrary to the review's step 3. With a
`license` field and no ignore, cargo-deny would test the app's own licence against the
dependency allow-list; GPL is not on it, and adding GPL there would also admit GPL
dependencies. The ignore is correct for an unpublished binary crate; only its comment needs
updating.

### 10.2 `tokio` and `sqlx` features (0.43.0, low risk)

Verified with `cargo tree` on a trial edit (reverted):

- **`tokio = { features = ["full"] }`:** the app itself uses `rt-multi-thread`, `sync`, `time`,
  `fs` (eight `tokio::fs` calls), `macros` (`#[tokio::test]`, `select!`) and `spawn_blocking`.
  With exactly `["rt-multi-thread", "sync", "time", "fs", "macros"]`, `process`, `signal` and
  `io-std` drop out of the tree; `net` and `io-util` stay because dependencies request them.
  **Do not copy the review's list:** it omits `fs`, and the build would break.
- **`sqlx`:** with `default-features = false, features = ["sqlite", "runtime-tokio", "macros"]`
  the `any` and `json` features drop out (nothing in `src/` uses `AnyPool`, `sqlx::types::Json`,
  `sqlx::migrate` or the `query!` macros). Do **not** add `migrate`: the app has its own
  migrator in `data/migrate.rs`.
- **The review's main claim is wrong:** `sqlx-mysql` and `sqlx-postgres` are not compiled.
  `cargo tree -i sqlx-postgres` and `-i sqlx-mysql` print nothing. They appear in `Cargo.lock`
  only because of how sqlx declares its optional crates. So there is no driver bloat to remove.

The gain is real but small. Do it in the cross-cutting week: change both lines, regenerate
`Cargo.lock` and `build-aux/cargo-sources.json` (preflight checks this), run the gate, and
compare `cargo build --timings` and the Flatpak size before and after. Keep the change only if
it builds clean and `cargo test` still lists the same cases.

### 10.3 RPE thumbnails (0.42.0, with the summary page)

`data/thumbnails/rpe_1..6.png` total 2.75 MB, compiled into the binary through
`cycle.gresource`. Two facts the review missed:

- **They are 1024×1024 JPEGs with a `.png` extension**, so `oxipng`/`pngquant` (the review's
  suggestion) cannot process them.
- **They are shown at 48 px** (`pixel_size(48)` in `summary.rs`, `calendar/detail.rs` and
  `widgets/rpe_dialog.rs`): about 10× more pixels than the largest screen scale needs.

Measured: re-encoded as real PNGs, 256×256 comes to ~0.40 MB and 192×192 to ~0.25 MB (from
2.75 MB). Keep the file names and resource paths so `ui/resources.rs` does not change
(GdkPixbuf sniffs the content, not the extension). Use 256 px unless the rider prefers
192. **Visual check (rider):** the RPE dialog, summary page and calendar detail at 1× and 2×
scale, light and dark. Keep the 1024 px originals outside `data/` (or in git history) in case a
larger use appears.

### 10.4 `proptest` for the AI and cloud parsers (0.40.0, low risk)

CLAUDE.md §5.4 says every network response is untrusted. `proptest` today covers BLE/ANT+, GPX,
FIT and streams (`data/` and `devices/`); `src/ai/` has none, even though `brief/parse.rs`
(27 tests) reads model output, the least predictable input in the app, and `garmin.rs` (18) and
`intervals.rs` (18) read third-party JSON. The example tests are good; they cover the cases
someone thought of.

Add to `ai/brief/parse.rs`, `ai/garmin.rs` (plus `garmin/sync`) and `ai/intervals.rs`:

1. A property that any string or arbitrary JSON value fed to the parser never panics and gives
   an `Err` or a degraded value.
2. A property that a known-good fixture cut at any byte offset (on a char boundary) does the same.
3. Multi-byte text in every text field, because of the byte-slice panic CLAUDE.md warns about.

Tests only. If a property finds a panic, the fix is its own commit, and the seed goes into
`proptest-regressions/`.

### 10.5 Migration coverage map (0.36.0, tests only)

The review described migrations as "25 minor versions" and proposed snapshotting `0.10.0`,
`0.16.0` and so on. That mixes up two numbers: the **schema** is versioned by SQLite's
`user_version` (baseline 1, about nine migration entries), not by the app version. The suite
already has a v1→current chain, pre-versioning adoption, before-v7/v8/v9/v10 cases, the v4 table
rebuild, a newer-database refusal and failed-step-not-recorded. So the request is mostly met.

The residual is small: for each migration entry, name the test that runs it against a database
holding real rows, and add the ones that are missing. `data/migrate.rs` is a stop-and-ask area
(ground rule 8), so this is tests only and the rider sees the list before any test is added.

### 10.6 Splitting large files — propose only

The review's sizes count tests. At 0.25.0:

| File | Lines | Of which tests | App code |
|---|---|---|---|
| `data/course3d.rs` | 3,729 | ~1,660 | ~2,070 |
| `devices/ant.rs` | 2,238 | ~1,010 | ~1,225 |
| `training/program.rs` | 2,420 | ~1,560 | ~860 |
| `ui/widgets/course_view.rs` | 2,486 | — | 2,486 |
| `ui/pages/coaching/plan.rs` | 1,675 | — | 1,675 |

(Phase 0 replaces these with exact counts.) `program.rs` is mostly tests, so it is not a
split candidate. Moving code into submodules saves no lines, so this does not serve the plan's
goal. Do it only where Phase 4 already has the file open, with the carve-and-diff method
(ground rule 10), and only if the rider asks for it:

- `course_view.rs` (0.34.0): separate the GL state, the camera/render loop and the HUD overlay
  glue. Stop-and-ask applies to anything touching elevation or physics.
- `coaching/plan.rs` (0.42.0): the section-per-module recipe already used for the fitness page.
- `devices/ant.rs`: its seams are visible in the file (USB stick transport `AntStick`, framing
  and `checksum`, the page parsers, the `AntLink` state machine, `run`). A split would also
  let tests sit beside the code they cover. It is a `devices/` byte path, so it needs the
  rider's explicit go-ahead and a pure-move diff as proof. Propose it in 0.37.0; do not start it.

### 10.7 Slim `CLAUDE.md` (0.43.0, low risk)

Confirmed: 858 lines, 33.5 KB, read at the start of every session. Move the long worked
examples (the §3 test samples, the §6 prompt patterns, the longer snippets in §2.4 and §5) to
`docs/CONTRIBUTING.md`, and keep the rules, tables and checklists in `CLAUDE.md`.

Constraints: **keep every section number**. This plan, `scripts/preflight.sh` and comments in
the code cite §2.3, §2.4, §4.5, §5.2 and §5.5. Keep §4.5 (the pre-release reading) in place, since the
release process reads it there. It is the rider's standing instruction file, so show the diff
before committing. The review's suggestion of a separate `RELEASE_CHECKLIST.md` is not needed:
the release checklist is already short.

### 10.8 `--device=all` (0.37.0, document and spike; no change to the manifest)

The manifest already explains why in a comment, and the rider has already dealt with GNOME
Software's risk label once (the `gvfsd` entry). Flathub is not a target (it does not accept AI-written projects), so the review's
"Flathub audit" point does not apply. What is missing is a note in `docs/publishing.md`; it has
none (checked). Add three lines there: why `--device=all`, what it exposes, and the condition
for dropping it.

There is a real path: xdg-desktop-portal now has a USB portal
(`org.freedesktop.portal.Usb`), and Flatpak 1.17+ accepts conditional permissions
(`--device-if=…:has-usb-portal`). Whether this app can use it is **unverified**. In the
devices week, a read-only spike answers three questions and writes the result into
`docs/publishing.md`:

1. Does the GNOME 50 runtime's Flatpak support `--device-if` and the USB portal?
2. Can `rusb`/libusb open a device from a portal-supplied file descriptor
   (`libusb_wrap_sys_device`)? That means a change in the `AntStick` transport.
3. What does the rider see: a per-device permission prompt for the ANT+ stick?

The answer decides whether to do it. It touches `devices/ant.rs`, so it needs the rider's
go-ahead.

### 10.9 Dependency notes

- `chrono`: the advisory ignore in `deny.toml` already records why and when to revisit. At each
  release, when `cargo deny check` runs, note whether `fitparser` has a release that drops
  `chrono`, and whether `RUSTSEC-2026-0543` changed. Nothing else.
- `thiserror`: see 10.10. Revisit only when `pulseaudio` moves to `thiserror` 2.

### 10.10 Checked and rejected

| Claim | Finding |
|---|---|
| `build.rs` directory watches are unreliable; walk the files | Cargo scans a directory named in `rerun-if-changed` for changes to anything inside it. All files in `cycle.gresource.xml` sit under the three watched directories. Phase 7.1 already adds `data/ui/`. Nothing to change. |
| `sqlx` compiles MySQL/Postgres | They are in `Cargo.lock` only; `cargo tree -i` shows they are not built. See 10.2 for the smaller real point. |
| Upgrade `thiserror` to 2 to unify | `pulseaudio 0.3.2` still depends on `thiserror 1.0.69`, so both versions stay. Only three files use `thiserror` directly. No benefit; revisit when `pulseaudio` moves. |
| Confine `chrono` to `fit.rs` and move to `jiff`/`time` | `chrono` appears in 75 files and `fitparser` needs it anyway. Confining it is a cross-cutting rewrite with nothing gained while `fitparser` keeps it. `deny.toml` already records the revisit conditions (10.9). |
| Move the `.ogg` beds out of `cycle.gresource` into `$datadir` | They are **not** in the gresource; they are `include_bytes!` in `audio/beds.rs`. Data embedded this way is read-only and paged in when used, so it costs little startup memory. Loading from `$datadir` would add a path lookup (`data::paths`, Flatpak and debug builds) and a new failure mode, for about 1.9 MB. |

---

## Phase 11 — Security hardening (security review, 2026-12-03)

A review of the repository at 0.25.0 looked for ways to make the app harder to attack. It read
the manifests, the Flatpak sandbox, both workflows, `data/keystore.rs`, the three HTTP clients,
the Garmin zip path, the import code, `ui/markdown.rs` and the device parsers. It did **not**
run `cargo audit` or `cargo deny`, and did not read all of `src/`.

The app is already in good shape: keys live in the keyring, TLS is rustls, imports and the
Garmin zip are size-capped, AI text is XML-escaped before Pango, ERG targets are clamped to
1,000 W on both the BLE and ANT+ paths, and `deny.toml` bans unknown sources. What follows is the
part that is not covered by CLAUDE.md §5, Phase 10 or `preflight.sh`.

This phase adds no release slots. Every item lands in a release whose territory already owns the
code. Rules from the top of this plan apply, with these additions:

- **Each fix is its own commit with its own test**, named `should_<…>_when_<…>`. None rides
  inside a refactor commit.
- **Nothing here touches `devices/` byte parsers or `data/migrate.rs`.** If an item turns out to,
  stop and ask (ground rule 8).
- **Manual checks are the rider's**, listed per item. A change that stops a sync, a ride or an
  import from working is a failed change, whatever the tests say.

| # | Item | Lands in | Risk |
|---|---|---|---|
| 11.1 | Byte-slice panic and body logging in `ai/intervals.rs` | 0.40.0 | low |
| 11.2 | One hardened HTTP client, capped response reads | 0.40.0 | medium |
| 11.3 | Validate IDs before they go into URLs | 0.40.0 | low |
| 11.4 | Treat text from outside as untrusted in AI prompts | 0.40.0 | medium |
| 11.5 | Hostile database import: schema allow-list | 0.36.0 | medium |
| 11.6 | File permissions on the data directory | 0.36.0 | low |
| 11.7 | ANT udev rule: drop `MODE="0666"` (**rider decides**) | 0.37.0 | low |
| 11.8 | Keyring failure leaves a plaintext key | 0.40.0 | low |
| 11.9 | Release profile, `--locked`, CI and `release.yml` | 0.43.0 | medium |
| 11.10 | Contain `unsafe` | 0.34.0 / 0.42.0 | medium |
| 11.11 | `SECURITY.md`, SBOM, repository settings | 0.43.0 | none |

### 11.1 Byte-slice panic and body logging (0.40.0, low risk)

`ai/intervals.rs:404` logs `&body[..body.len().min(200)]`. CLAUDE.md §5.4 forbids exactly this:
slicing a `&str` by byte count panics when byte 200 falls inside a multi-byte character. It only
runs with debug logging on, but it does run, and a non-ASCII response body is enough. The same
file logs whole response bodies and URLs at debug level (`ai/intervals.rs:344` and `:394`), which
includes GPS data and conflicts with §5.6.

1. Truncate on a character boundary (`chars().take(200)`, or a small helper next to the
   existing `insight_preview`).
2. Log status, length and endpoint name instead of bodies and URLs. If a body is still needed for
   debugging, behind a `CYCLE_LOG_BODIES` environment variable that is off by default.
3. Test with multi-byte text across byte 200. Phase 10.4's property tests may find the panic
   first; if so this is that fix, in its own commit.

### 11.2 One hardened HTTP client, capped reads (0.40.0, medium risk)

`ai/coach.rs`, `ai/garmin.rs` and `ai/intervals.rs` each build their own `reqwest::Client`. None
sets `https_only` or a redirect policy. Only `fetch_activity_fit` checks a size, and it does so
after `.bytes()` has buffered the body, so a chunked response without `Content-Length` is read
in full first. The Intervals `.text()` calls, the Anthropic `.json()` call and every error body
(`anyhow::bail!("API error {status}: {body_text}")`) have no cap.

1. Add one `ai::http` module: a client builder with the timeout, `https_only(true)` and a
   redirect policy of none (all three base URLs are fixed), and a `read_capped(response, max)`
   helper that streams with `chunk()` and fails when the cap is passed. Remove
   `danger_accept_invalid_certs(false)` while there; it is the default and does nothing.
2. Move all three clients onto it. This also removes three copies of the builder.
3. **Pick the caps from real responses, not from this plan.** Measure the largest response each
   endpoint gives on the rider's own account (activity list, wellness range, streams) and set the
   cap with generous headroom. Error bodies get a small cap and are truncated on a character
   boundary (11.1).
4. Tests: a response larger than the cap is refused; a chunked body with no length is refused;
   an HTTP (not HTTPS) URL is refused; the happy path is unchanged.
5. **Manual check:** a full Garmin sync, an Intervals.icu sync, a coach brief and a FIT upload.

### 11.3 Validate IDs before they go into URLs (0.40.0, low risk)

`athlete_id` is typed into Preferences and interpolated into
`{BASE_URL}/athlete/{athlete_id}/…`; `activity_id` comes from a response and goes into
`/activity/{activity_id}/…` and Garmin's download path. A value containing `/`, `?` or `#`
changes which endpoint the key is sent to. The host is fixed, so this is hardening, not an open
hole.

1. Build the path with `Url::path_segments_mut()` (or percent-encode the segment) in `ai::http`.
2. Validate `athlete_id` when it is saved in `preferences/integrations.rs`, with an inline
   error on the row. Intervals.icu IDs look like `i12345`; **check the formats the service
   accepts before choosing the pattern**, and test it against the rider's own ID.
3. Tests: IDs with `/`, `..`, `?`, `#` and whitespace are refused or encoded; the real formats
   pass.

### 11.4 Text from outside is untrusted in AI prompts (0.40.0, medium risk)

Activity names, notes and similar free text from Garmin and Intervals.icu go into the prompts
(`ai/brief/prompt.rs`, `ai/coach.rs`), and the reply drives what the app recommends. There are
no tools or automatic actions, so the blast radius is small, but it is an input path nothing
covers. Phase 8's "map it" step lists where planning **reads** AI output; this extends the same
map to where outside text goes **in**.

1. List every free-text field that reaches a prompt.
2. Cap its length and strip control characters in one function, and put outside text inside
   clearly delimited blocks that the instructions describe as data.
3. Check that AI output that becomes a program or workout goes through the same bounds as
   `data/import.rs` (power % up to `MAX_SEGMENT_POWER_PCT`, segment and workout durations)
   before it is saved or sent to a trainer. If it already does, this step is a test; if not,
   it is a fix in its own commit.
4. `src/ai/testdata/*_prompt_no_profile.txt` are golden prompts: if the delimiters change the
   text, update them in the same commit and say so.
5. Tests for the sanitiser itself (control characters, very long text, text that looks like an
   instruction). They cannot test the model, and the plan should not claim they do.

### 11.5 Hostile database import: schema allow-list (0.36.0, medium risk)

`data/transfer.rs` opens a file the rider did not write, runs `PRAGMA integrity_check` and checks
for the four required tables, and `replace_with` then makes it the live database (after a
snapshot, which protects the history but does not stop anything the file does once it is live).
It does not look at triggers, views or virtual tables, and the live pool does not set
`trusted_schema=OFF`. A crafted file can carry a trigger that fires on the app's own writes.

1. In a fresh database built by the migrations, list `SELECT type, name FROM sqlite_master`. That
   list is the allow-list. If the app itself creates triggers or views, name them explicitly.
2. `inspect` refuses any `trigger`, `view` or virtual table not on the list, with a message the
   rider can read.
3. Set `PRAGMA trusted_schema = OFF` on the inspect connection and on the live pool
   (`data/db/mod.rs`).
4. `data/migrate.rs` is not touched (ground rule 8). Tests: a candidate with a trigger is refused;
   a candidate with a view is refused; every export the app makes itself still imports.
5. **Manual check:** export, then import into a copy (`CYCLE_DATA_HOME`), and look at the history.

### 11.6 File permissions (0.36.0, low risk)

`data/db/mod.rs` creates the database with the process umask, and no code sets permissions on
the data directory, the WAL files, the snapshots from `data/backup.rs` or the exports. In the
Flatpak these sit under `~/.var/app/…`, so the gain depends on how private the rider's home
directory is, but the files hold wellness data and GPS routes.

1. One helper in `data/paths.rs`, the place that already decides every location: create the
   data directory as `0700`, and files the app creates inside it (database, `-wal`/`-shm`,
   snapshots, saved routes) as `0600`. One-time `chmod` of what already exists, at startup.
2. Leave files written to a folder the rider chose (exports through the file chooser) alone.
3. Tests with a temporary directory (`paths::testing`): modes after create, after snapshot, after
   a re-open.

### 11.7 ANT udev rule: drop `MODE="0666"` (0.37.0, rider decides)

`data/udev/99-ant-usb.rules` gives `TAG+="uaccess"` and `MODE="0666"`. The first already grants
the logged-in user access; the second lets every local user and every process open the stick.
Its comment says the second exists so access works from a toolbox container, which is the
rider's own development setup (CLAUDE.md §2.1), so removing it can break `cargo run` against the
real stick.

Proposal: keep `99-ant-usb.rules` with `uaccess` only, and move the 0666 variant to a separate
opt-in file, `data/udev/99-ant-usb-toolbox.rules`, with the install command in its comment.
**Manual check:** replug the stick, ride with ANT+ from the Flatpak, then from the toolbox with
the second file installed. This is the udev file only, not a `devices/` byte path.

### 11.8 Keyring failure leaves a plaintext key (0.40.0, low risk)

`migrate_secrets_to_keyring` (`data/db/mod.rs`) keeps a key in the settings table when the
keyring write fails, and only logs a warning. This is the legacy path for keys saved before the
keyring existed, so it should be rare. CLAUDE.md §5.2 says never to store credentials in plaintext.

1. On failure, show one `adw::Banner` ("a key could not be moved to the keyring"), and retry on the
   next start.
2. **Propose only:** wrapping in-memory keys in `secrecy::SecretString` touches every `ai/*`
   call that takes `api_key: &str`. That is a cross-cutting change with a new dependency; if the
   rider wants it, it goes in 0.43.0 next to `PageContext`.

### 11.9 Release profile, `--locked`, CI and `release.yml` (0.43.0, medium risk)

1. **`[profile.release]`** (none exists): `lto`, `codegen-units = 1`, `strip`. Compare
   `cargo build --timings` and the Flatpak size before and after, as in 10.2.
2. **`overflow-checks = true` is a behaviour change.** In release builds, arithmetic overflow
   currently wraps; with the check it panics. Run the whole suite and a long ride with the
   setting on before deciding, and keep it in its own commit. The rider decides.
3. **`--locked`** in `build-aux/cargo-build.sh`, so a lock file that disagrees with the manifest
   fails the build instead of being rewritten.
4. **CI:** run the `cargo-sources.json` against `Cargo.lock` comparison from `preflight.sh` on
   every pull request (today only the release gate runs it), and pin every action in
   `ci.yml`, `release.yml` and `mutants.yml` by commit SHA, with Dependabot for
   `github-actions`.
5. **`release.yml`:** pass `${{ inputs.version }}` through `env:` instead of into the script;
   move `contents: write` from the workflow to the release job; use `http.extraheader` instead of
   putting the token in the remote URL; keep the signing key out of steps that do not sign.
6. **A failed release run costs the whole release.** Change `release.yml` on a branch, check it
   with `actionlint`, and keep `preflight.sh` in step: it copies the version gate from
   `release.yml:68-81` and greps the workflow for the six OSTree directories. Land the change in
   a release the rider is comfortable using as the test.

### 11.10 Contain `unsafe` (0.34.0 and 0.42.0, medium risk)

All but one `unsafe` use is GL code in `ui/widgets/course_view.rs` (the count belongs in Phase 0's
baseline: `grep -c unsafe`). The exception is `window.set_data("plan-card", card)` in
`ui/pages/coaching/plan.rs`. `libloading` opens `libEGL.so.1` by soname there.

1. With 10.6's proposed split of `course_view.rs` (0.34.0), put the GL state in one module and mark
   only that module `#[allow(unsafe_code)]`.
2. Add `#![warn(unsafe_code)]` to `main.rs` first, and raise it to `deny` once it is quiet. **The
   Phase 7 subclass macros expand to unsafe code**; check that they do not trip the lint before
   making it `deny`, or the pilot breaks the build.
3. Replace the `set_data` call when 0.42.0 has `coaching/plan.rs` open (Phase 4): keep the card
   in a field instead of an untyped object data slot.
4. Stop and ask before touching anything that affects GPX elevation or ride physics (ground rule 8).

### 11.11 `SECURITY.md`, SBOM and repository settings (0.43.0, no code risk)

1. `SECURITY.md` with a contact and the supported versions, and GitHub private vulnerability
   reporting turned on.
2. An SBOM (`cargo-cyclonedx`) attached to each GitHub release, which is a `release.yml` change
   and goes with 11.9.
3. Rider's own GitHub settings, which this plan cannot check: branch protection on `main`, secret
   scanning with push protection, signed tags, two-factor on the account, and an expiry date and
   backup for the Flatpak signing key (`docs/publishing.md` already says to back it up).

### 11.12 Checked and not proposed

| Idea | Finding |
|---|---|
| Cap ERG targets relative to FTP | An absolute 1,000 W cap already applies on both paths (`manager.rs`, `ant.rs`) with property tests, and the ramp rate is a setting. A second, FTP-relative cap would change what a strong rider can ride. Not proposed. |
| `cargo-fuzz` targets for FIT, GPX, ZWO and the BLE/ANT+ parsers | Cycle is a binary-only crate (`[[bin]]` in `Cargo.toml`, no library target), and a fuzz target cannot import from a binary. It would need a library crate, which is a restructure with no other reason behind it. The weekly 20k-case property job in `mutants.yml` already searches these parsers. Revisit only if a library target appears for another reason. |
| Remove `danger_accept_invalid_certs(false)` as a security fix | It is the default; removing it changes nothing. It goes with 11.2 as a clean-up. |
| Narrow `--device=all` now | Already 10.8 (0.37.0): a spike on the USB portal and `--device-if`. This phase adds nothing. The target state to record there is `--device=dri` plus USB scoped to the ANT stick. |
| `tokio` and `sqlx` features | Already 10.2. |

---

## Phase 12 — Findings from a GNOME-practice review (2026-12-19)

A review of the repository at 0.27.1 from the point of view of a GNOME application developer
read this plan, `main.rs`, `ui/window/`, both players, `course_view.rs`, `data/keystore.rs`,
the Flatpak manifest and the build files. It was a static read: nothing was built or run, and
the counts below come from `grep`. What it found that is *good* is not listed: `GLArea` is
used properly, screen wake goes through `gtk_application_inhibit`, files go through the
portal chooser, and the sandbox has no `--filesystem` hole.

Seven items. **They are proposals until the rider confirms them.** They add no release slots.
Every behaviour change is its own commit, never inside a refactor commit. The ground rules at
the top apply, including stop-and-ask (rule 8).

| # | Item | Lands in | Risk |
|---|---|---|---|
| 12.1 | Startup order and the single-instance handoff | verify in the re-sweep, fix in 0.36.0 | medium |
| 12.2 | API floor (rider decides); `PreferencesDialog`; accent colour | re-sweep; 0.41.0; 0.42.0 | low |
| 12.3 | Widen the Blueprint pilot; `RideChrome` as a widget later | 0.42.0; the rollout | low |
| 12.4 | Device events without polling; weak `spawn_to_main`; last `block_on`s | 0.37.0, then each territory | medium |
| 12.5 | i18n stage 0, the new-code rule, a list of spliced sentences | 0.28.0; re-sweep | low |
| 12.6 | Secret portal instead of the Secret Service permission (propose only) | 0.40.0 | none |
| 12.7 | Count what this plan is for | re-sweep; 0.43.0 | none |

### 12.1 Startup order and the single-instance handoff

`main()` opens the database (which runs the migrations), moves keys to the keyring, seeds the
workouts, loads the athlete and starts the device manager, and only then calls `app.run()`.
GApplication registers, and hands a second launch to the running instance, inside `run()`. So
a second launch appears to do all of that first, against a database the first instance has
open. `seed_workouts` and `load_or_create_athlete` also use `.expect()`, so a failure there
panics instead of reaching `ui::startup_error`, which only `db::open()` uses. And
`ui/window/mod.rs:117` and `:130` read settings with `block_on` while the window is built.

1. **Re-sweep week:** reproduce it. Two launches against a copy of the database
   (`CYCLE_DATA_HOME`), logging which process opens the database and runs migrations. If the
   second process does touch the live database, the fix moves to the next release.
2. **0.36.0:** one startup function that returns `Result`, run only in the instance that
   stays (`connect_startup`, or at the top of `activate`): database, keyring move, seeding,
   the athlete, workouts, saved devices, the window and sound settings, the device manager.
   Its failures go to `startup_error`. The window gets its settings from that load, which
   removes the two `block_on` calls.
3. `data/migrate.rs` is not touched (rule 8). Only where it is called from moves.
4. **Manual check (rider):** launch the Flatpak twice quickly, against a copy; the second
   launch exits without a migration line in the log. Break the seed (an unreadable copy) and
   check that the startup-error window appears, not a panic.

### 12.2 API floor

CLAUDE.md and rule 1 limit the code to GTK 4.12 and libadwaita 1.5, but the Flatpak runs
GNOME 51 (0.26.0). The floor matters only for the toolbox and the CI container. The cost of
keeping it is workarounds, such as `Sparkline` reading `widget.color()` from an `accent`
class because 1.5 has no accent API.

1. **Re-sweep week, rider decides:** keep the floor, or raise it to what the runtime, the
   `Cycle` toolbox and the CI container all provide (check the installed versions first). A
   raise changes the `gtk`/`adw` feature flags in `Cargo.toml`, CLAUDE.md §0 and rule 1, and
   `ci.yml`.
2. **0.41.0:** `adw::PreferencesWindow` (19 uses, `ui/preferences/` and the screenshot
   harness) becomes `adw::PreferencesDialog`. It exists at 1.5, so this needs no floor
   change. It also gives the dialog the adaptive behaviour the other `adw::Dialog`s have, and
   the "rebuilt on every open" leak note in CLAUDE.md §2.4 shrinks.
3. **0.42.0, only if the floor was raised:** `Sparkline` reads the accent from the API.

### 12.3 Widen the pilot; `RideChrome` as a widget later

The summary page is mostly static layout. The leaks and callback plumbing CLAUDE.md §2.4
warns about live in dialogs and in widgets that hold live state, so the pilot should also
touch those. **7.2b**, in 0.42.0 beside Phase 7:

1. `ZoneBar` becomes a small widget subclass with a property for its seconds, drawn with
   `snapshot`. Its colours still come from where they come from now.
2. `widgets/rpe_dialog.rs` becomes an `adw::Dialog` template subclass.
3. The leak check of 7.3 also covers the dialog: open and close it 20 times and the instance
   count must not grow.
4. 7.4's report counts these two next to `summary`. If 0.42.0 runs long, 7.2b moves to
   0.43.0.

Phase 1 stays as written: a plain `RideChrome` struct, because it lands before the pilot's
evidence exists. If the rider continues after the pilot, the players come last in the rollout
and then `RideChrome` becomes a composite widget: connected devices and stale sensors as
properties, an intensity change as a signal, and the `ButtonCb` fields as `GAction`s. That
also retires `add_intensity_shortcuts`.

### 12.4 Device events without polling; weak `spawn_to_main`; last `block_on`s

1. **0.37.0:** `ui/window/events.rs` drains the device channel with a 50 ms
   `timeout_add_local` and `try_recv`. Replace it with a `glib::spawn_future_local` loop
   that awaits `recv()`, with the same handler body. After Phase 1, so `set_readings` already
   forwards to `RideChrome`. It touches no byte parser. The 200 ms `try_recv` poll in
   `calendar/detail.rs` goes the same way in 0.39.0. **Manual check (rider):** a ride with a
   sensor connected, disconnected and gone stale; readings no later than before.
2. **0.37.0, the helper:** `spawn_to_main` (97 call sites) takes `on_done: 'static`, so a
   closure that captures a page strongly keeps it alive until the future ends. Add
   `spawn_to_main_weak(rt, &widget, fut, |widget, value| …)`, which holds the widget weakly
   and drops the result if it is gone. Convert call sites as each territory opens (0.39.0 –
   0.42.0) and the rest in 0.43.0. Keep passing the `PageContext` bundle as separate
   arguments until 0.43.0, as the schedule note above says.
3. **Remaining `block_on` on the GTK thread:** `onboarding.rs` (0.41.0) and
   `coaching/plan.rs` (0.42.0). The ones in `ui/window/mod.rs` go with 12.1.

### 12.5 i18n: stage 0 now, the sweep where it is

`ui/` has no `gettext` call at all. The decisions in `docs/decisions/translation.md` stand,
including that the existing strings are wrapped after 0.43.0's sweep. What moves earlier is
the machinery and the habit.

1. **0.28.0, stage 0:** `src/i18n.rs` with `gettext`, `ngettext` and named-placeholder
   interpolation (decided before any call site, as the Traps in `translation.md` require),
   a `po/` skeleton, meson `i18n`, the pseudo-locale, and the test harness with its locale
   mutex. No existing string changes; English output is byte-identical.
2. **From 0.28.0:** every new user-visible string is written through it. Proposed for
   CLAUDE.md §2.7; the rider sees the diff first.
3. **Re-sweep week, read-only:** list every sentence spliced with `format!` and every English
   `"s"` plural, with file and line. 0.43.0's sweep and the translation run work from it.
4. **Unchanged:** wrapping the roughly 1,000 existing strings stays after 0.43.0. Pulling it
   earlier is the rider's call. Re-extracting costs little while there is no `.po` file; what
   costs is reviewing about 60 files in a few weeks, and the Blueprint decision, which puts
   strings in `.blp` files and lands in 0.43.0.

### 12.6 Secret portal (0.40.0, propose only)

`data/keystore.rs` uses the `keyring` crate over the Secret Service, so the manifest carries
`--talk-name=org.freedesktop.secrets`. The sandbox-native route is the Secret portal (for
example the `oo7` crate), which would let that permission go. As far as the review could
tell, the portal keeps its own keyring per app, so existing keys would not be visible to it.
That makes it a two-step change: read the old entry, write the new one, drop the permission
a release later.

A spike in 0.40.0, beside 11.8 (the same file), answers three questions and writes the
result into `docs/publishing.md`: does it work in the Flatpak and in a plain `cargo run`;
how does an existing key move; what does GNOME Software show afterwards. The rider decides.
If approved, it goes into 0.43.0 beside the `secrecy` proposal.

### 12.7 Count what this plan is for

Subclassing adds lines (`imp.rs`, macros), so a plan judged only by line count would score
its own pilot as a loss. Phase 0 adds these counts to the baseline, per file under `src/ui/`,
and Phase 6 reports them next to the line counts: `.clone()`, `Rc<RefCell`, `unsafe`,
`block_on` outside tests and screenshots, `timeout_add_local`, `spawn_to_main`.

Reference counts at 0.27.1 (all of `src/`, `grep`): `.clone()` 1,182 · `Rc<RefCell` 115 ·
`RefCell<` 140 · `unsafe` 41 (39 in `course_view.rs`) · `spawn_to_main` 97 ·
`timeout_add_local` 12 · `block_on` 31 (8 in `main.rs`, 11 in screenshot harnesses, 12 in the UI). Phase 0 replaces them.

---

## Expected result

Measured again in Phase 0; these are the 0.23.1 figures.

| | Baseline (0.23.1) | Realistic target (after 0.43.0) |
|---|---|---|
| Total Rust lines | 109,620 (111,008 at 0.24.0) | Phase 0 sets it, plus whatever 0.25.0–0.32.0 add |
| Non-test lines | ~72,900 | an estimated 8–12 % fewer than the Phase 0 figure |
| Test lines | ~36,900 | a little fewer, same cases |
| Test cases | — | **not one fewer** |
| Features | all | all |

A 75 % cut is not reachable without removing features or tests; this plan doesn't try to.
