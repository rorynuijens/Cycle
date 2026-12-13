# Repair run (0.33.0 – 0.43.0)

The territory order and dates are in [../ROADMAP.md](../ROADMAP.md).

## The four rules

1. **Ship everything the read finds.** "Three major and three minor" is a floor, not a cap.
   The rider explicitly rejected a capped option, so releases are uneven in size on
   purpose.
2. **Quality work rides along unbudgeted.** Comment rewrites, dead-code deletion, renames
   and de-duplication inside the territory don't take a slot. Only behaviour changes count
   as items.
3. **Skip the holiday Fridays.**
4. **Numbering stays `0.x.0`.** The 1.0 decision waits.

## The refactor plan (`docs/REFACTOR_PLAN.md`), decided 2026-11-30

- The refactor runs inside the repair run, in the matching territory.
- **The calendar stays seventh** (0.39.0). It isn't pulled forward.
- **Blueprint:** a pilot on SummaryPage in 0.42.0. Whether to roll it out is decided in
  0.43.0, before i18n starts. A rollout would need its own slots.
- **Tests: shared fixtures only.** Don't merge test cases into table-driven tests, so each
  case keeps its own name.

## Already audited clean (as of 0.10.0)

Don't re-sweep these unless the code has changed since:

- FTMS parsing (bounds-checked cursor, clamping at the parse site, property tests).
- ANT+ framing.
- ERG clamping on all five write paths.
- SQL injection: none found.
- Dialog reference-cycle leaks: none found.
- fitparser's truncated-file panic is guarded by `validate_fit_header`.
