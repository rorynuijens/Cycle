# Working agreements

## The rider is the only user

There are no separate patch releases for bugs that only a new rider would hit. Fold the fix
into the release in progress. Still fix them: the debug build's `cycle-dev` data directory
behaves like a fresh install.

## UI work: propose, build, the rider reviews, then commit

- For large redesigns, propose first. Then build it and launch it for the rider.
- The rider reviews it in the running app, and the change is committed only after they
  confirm. Offscreen screenshots (the `screenshots` test, the `ui-reviewer` agent) can
  support a review but never replace it.
- For 3D look choices, show rendered trials (looping clips), not descriptions. Keep trial
  switches harness-only, and delete the losing options once the rider picks.
- The rider's feedback is short and positional ("the third pill"). If it's ambiguous, ask.
- The rider prefers deleting redundant UI to adding more, and wants rows that do what their
  label says.

## Tests must try to break the app

1. Write the regression test first and watch it fail.
2. Assert an exact value, on the boundary. Don't assert a range or `> 0`. Read the
   boundary off the constant, because f32 boundaries aren't where you'd expect.
3. Feed it what a human wouldn't: empty, zero, NaN, negative, `u32::MAX`, truncated input,
   multi-byte text on a byte boundary, 23:00 in a non-UTC zone.
4. At any boundary that takes bytes the app didn't write, use proptest. Assert that it
   never panics and that every output stays inside its documented range.
5. Let cargo-mutants grade the suite. A surviving mutant means the tests can't tell correct
   code from broken code.

## Proposing features

1. **Grep before calling anything missing.** The app is more complete than the roadmap
   suggests.
2. **Check [rejected-features.md](rejected-features.md)** first. When the rider turns
   something down, add it there with the angle that was tried.
3. **Prefer local rules to billed AI.** Local logic works without an API key, costs
   nothing, and can be unit-tested. Propose local rules as the floor and AI as an optional
   layer on the same seam.

## Docs upkeep

- If a change adds a top-level module, an outside service, a build step or a tool, or
  changes a path or key rule, edit `CLAUDE.md` in the same commit.
- At every release, read `README.md` and `CLAUDE.md` against
  `git log <previous tag>..HEAD` (CLAUDE.md §4.5).
- Keep `docs/ROADMAP.md` and these notes current in the same commit as the work.

## Publishing screenshots and exports

The rider's rule is that **the name comes out and the training data stays in.**

- Exclude any screen that shows the rider's name. The Dashboard's greeting, which did, went
  in 0.29.0; Preferences → Athlete still does.
- Wellness numbers, CTL/ATL/TSB and goals are fine to publish.
- Route maps are not location data. This is an indoor app, and a route map shows a GPX
  course ridden on the trainer.
- Name screenshot files for what they show, and keep them in `docs/screenshots/`.
