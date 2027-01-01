# 0.29.1: the Plan page

The build plan for turning the Coaching page into a page for the plan and the plan builder.
Decided by the rider on 2026-12-31, from mockups. The schedule is in [ROADMAP.md](ROADMAP.md).

## What the rider decided

- The page manages the plan and does nothing else. It follows the GNOME HIG.
- **Layout:** the "training sheet", with the builder's settings and live outline behind
  **New Plan**.
- **Name:** Plan. "Program" becomes "plan" everywhere in the interface.
- **Sidebar order:** Dashboard, Plan, Calendar, Library, Devices.
- **Release:** 0.29.1, before 0.30.0, by 15 January 2027.
- **`coaching/plan.rs` is split now,** not in 0.42.0.

## The page, top to bottom

Clamped at 900 px, and it works at 936 px wide, the window's minimum. The header bar has New
Plan at the start.

1. **Where you are.** "Week 3 of 8, build" as the title; sessions ridden and the date of the
   last one under it. A menu button beside it holds Rebuild Remaining Weeks… and End Plan….
2. **Suggested change,** only when there is one: what to ride instead, why, both workouts drawn,
   and Swap Session, the page's one suggested action. After it, the session says what it was
   changed from, with Undo.
3. **The sheet.** One row per week: week, date and "Recovery" at the start, its sessions side by
   side, its load at the end. Every workout is drawn on one scale, so wider is longer and taller
   is harder. Name, day and state sit under each. This week is tinted. Pressing a session opens
   the Calendar's details dialog.
4. **Goals and training profile,** in one list. The edit button opens the builder.

Missed days keep their Mark Done control for the 14 days they have it now. Names that do not fit
are shortened, with the full name in the tooltip and for screen readers.

## The builder, behind New Plan

A page pushed over the plan, with a back button.

- **Settings:** the wizard's questions as rows on one page: goal, event date or length, start
  week, training days, approach, the day after a hard session, two hard days in a row,
  experience. Choices only.
- **The start week is a Monday chosen here,** not on the draft. The coach plans the taper and time
  off around fixed dates, so moving a finished draft would put the taper after the event.
- **Outline:** weeks against days, drawn at once from local rules: how many weeks and rides, which
  weeks are recovery, planned time off, and the taper before an event. It shows no workouts,
  because the coach picks those.
- **Build Plan** says it uses the AI key once.
- **The draft** is drawn as the sheet, with Use This Plan and Discard. Nothing changes until Use
  This Plan. When it replaces a plan, it says that rides already done are kept. Going back keeps
  the draft, because it was paid for; only Discard throws it away.
- **When a plan is finished,** the page offers the next block from the rider's own library, or New
  Plan, which opens the builder with the last answers. That replaces the AI rebuild there.

At 936 px the outline goes under the settings.

## What leaves

- The Today card: the Dashboard has the verdict, Start, Schedule, the brief and Refresh.
- The three pill buttons, the draft as text, and the typed start date.
- The eight-step wizard dialog, once the builder covers every question in it. First-run setup
  does not use it; check that again before deleting.

## Rules that do not change

- Easing and hardening come from `training::program::suggest` and `plan_view` only, one session
  at a time. The page draws the answer and never works one out.
- The brief's verdict still reaches those rules, although the page no longer shows the brief.
- A missed session is gone. The page has no way to move it or make it up.
- Only Build Plan and Rebuild use the AI key.
- Moving a session to another day stays in the Calendar. Riding starts from the Dashboard,
  Calendar or Library.

## Found while planning: recovery weeks can be wrong

The builder asks for recovery every **third** week when the rider is new or needs two or more easy
days (`BlockPattern::TwoOne`). `program::phase_of` always counts every **fourth**. Such a plan is
told week 3 is a build week and week 4 recovery, and the suggestions follow that. The current plan
is 3:1, so it is right today, but the sheet labels every week and the outline shows the pattern.

Fixed in step 2, together with a second case of the same fault: a next block that opens on its easy
week was still read as recovering in week 4, so its labels were the wrong way round and the block
after it skipped the easy week it owed. `programs` now stores `block_weeks` and `easy_first` (schema
v11), and `training::program::Cycle` is the one rule that `status`, `suggest` and the roll-over read.
Existing plans keep 4 and not easy first, because what they were built with was not stored. A next
block is one cycle long, so a 2:1 plan is followed by three weeks.

**Rebuild Remaining Weeks, fixed too** (the rider agreed on 2027-01-01). Its prompt asked for
recovery "every fourth week" of the coach's answer, while the page counts from the start of the
plan. It now names the recovery weeks, from the plan's own cycle
(`training::program::recovery_weeks_from`). The prompt's fixture changed with it.

## Words

- **Changes:** everything the rider reads on the Plan page, Calendar, Dashboard, the first-run
  setup and the README. "Your program suggests" becomes "Your plan suggests".
- **The brief too.** Its prompt says "training program", so its text says "your program" back to
  the rider. The brief prompt changes to "training plan". The two builder prompts stay as they
  are: the rider never reads their answers as text, and their fixtures are frozen. (The rebuild
  prompt changed once, for its recovery weeks.)
- **Stays:** "coach", for the one who writes the brief and builds plans; the Coaching group in
  Preferences → Athlete, which is about that coach; old release notes; and every name in code, the
  database and settings keys (`program`, `coaching.*`).
- One word, one meaning: check that "plan" for the whole and "planned" for a day read clearly
  together, above all in the Calendar.

## States that must survive

Following a plan; recovery week; nothing to change; already changed, and changed with another
suggestion waiting (both show); missed days; plan finished, with the next block or an AI rebuild;
no plan; workouts on the calendar that belong to no plan (follow them as one); workouts left by an
ended plan; time off; building; draft ready; no API key; the coach declined or failed; the plan
could not be read.

## Build order

Each step is its own commit, and the app works after each.

1. **Mockups for the rest. Done, agreed on 2027-01-01.** The builder, the draft, no plan, and plan
   finished.
2. **Recovery weeks. Done.** The migration and `block_weeks`. Tests first: a 2:1 plan has recovery in
   weeks 3 and 6, an existing plan in 4 and 8. Try the migration on a copy of the database.
3. **The outline rules. Done.** Without GTK, in `training/plan_outline.rs`: a plan's weeks with phase,
   load and session state; and a new plan's shape from the training profile. Tests: week edges, 1
   and 96 weeks, a week with no sessions, sessions outside the training days, an event week, time
   off over a whole week.
4. **Split `coaching/plan.rs`. Done:** it is now `coaching/plan/`. Moving code only: status and suggestion, missed and changed
   sessions, ending and clearing up, the next block, the AI rebuild. The tests move with their code
   and pass unchanged.
5. **Take out the Today card. Done,** and `suggestion.rs` with it. First a test that the brief's verdict
   still reaches the plan's suggestions. Remove what only the card used.
6. **The sheet. Done.** One drawing area per week, not one per session: a plan can run to 96 weeks. The
   sessions over it are real buttons, for the keyboard and screen readers. Rows are reused on a
   reload.
7. **Opening a session. Done.** Both pages go through
   `calendar/opener.rs`, which loads the day for the plan page and opens the same dialog.
8. **The builder and the draft. Done.** The outline first, then the build, then the draft on the sheet
   from step 6. Then delete the wizard.
9. **Name, place and words. Done,** except the README, which is step 13. Sidebar order and icon, page title, the Calendar banner's button, the
   tooltips, and the strings above. The page's internal name stays `coaching`.
10. **Leak checks. Done.** 20 reloads of the page, and the builder and the draft opened and closed.
    The test is in `coaching/mod.rs`, next to the helpers it uses.
11. **Screenshots. Done.** `ui-reviewer` in light and dark at 936 and 1400 px. The harness finds sidebar
    pages by position, so the new order must go into `window/screenshots.rs` too.
12. **The rider's review. Done,** in the running app, a release build on a copy of the database.
13. **Release 0.29.1:** version, metainfo and its captions, README and its Coaching screenshot,
    `CLAUDE.md`, ROADMAP, and `docs/decisions/ai-and-coaching.md` (it says Coaching shows a slice
    of the brief).

## AI calls on the rider's key

- One real plan build in step 8, and one brief after its prompt changes in step 9. The daily brief
  can serve as that one. Ask before the build.
- Everything else is tested against saved answers.

## Risks

- **Losing a rare state.** The list above is the check, one by one, in steps 4 and 6.
- **The builder is the biggest step.** If it runs late, steps 1–7 and 9 can ship with the wizard
  still behind New Plan. That is the rider's call.
- **Two pages for sessions.** The Calendar shows every day and moves sessions; the plan shows only
  the plan, week by week, and changes it as a whole. Keep moving out of the sheet.
- **Merge with 0.30.0.** `feat/spin-down` edits ROADMAP in the same place.

Left out: the fitness forecast from the "stage profile" mockup. It was not chosen.
