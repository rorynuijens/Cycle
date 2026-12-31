# Calendar and planning

- **A planned route contributes estimated TSS** to CTL/ATL/TSB.
  `Route::estimated_load` models a steady effort at 0.70 × FTP, not a steady speed.
- **Drag and drop reschedules** in both the week and month views.
- **The picker shows** a workout's shape and numbers, a route's distance and climbing, and
  how it fits the program.
- **Marking a day done settles the plan only.** It adds no TSS and no CTL, and looks back
  over a 14-day window. All three calendar surfaces have the control.
- **Outdoor and Intervals.icu rides are matched to planned days automatically.** There is
  no manual "count it" step (see [rejected-features.md](rejected-features.md)).
- **A ridden plan shows as one row.** Riding a program session writes two records on
  purpose, the ticked calendar entry and the session, and both must stay in the database.
  Folding them into one row is display only.
- **History lives in the Calendar.** There is no History page. Past rides are read on the
  Calendar and the Dashboard.
- **Ride cards (PNG) are for workouts only.** They use a fixed dark look, are written next
  to the `.fit` file on single-ride export, and have no opt-in checkbox. GPX rides don't
  get one, because they have their map.
- **The Plan page** (rider, 2026-12-31, for 0.29.1) replaces Coaching. It manages the plan and
  the plan builder, and nothing else; today's advice belongs to the Dashboard. It sits right
  below the Dashboard in the sidebar. The interface says "plan", never "program"; code, database
  and settings keys keep their names. See [PLAN_PAGE.md](../PLAN_PAGE.md).
