# Translation (i18n)

The dates are in [../ROADMAP.md](../ROADMAP.md): 0.47.0 – 0.50.0, 28 May → 18 Jun 2027.

## The five decisions

1. **Scope:** the app's chrome, the bundled workout library and the AI coach's prose. **The
   store listing (`.desktop`, metainfo) is out of scope.** Its release notes alone would
   always be out of date.
2. **Infrastructure only:** ship English, and prove the machinery with a pseudo-locale.
3. **The coach follows the app's language.** There's no separate setting.
4. **Real `ngettext`**, not English `"s"` suffixes.
5. **Workout descriptions and segment labels are translated. Workout names are not.** A
   name is the seed key, the AI matching key and a database column.

Also decided: **the test suite is built in the first stage**, and nothing merges without it.

## Stage 0 and new code (proposed 2026-12-19, rider to confirm)

The five decisions above stand. Two things move earlier, and nothing is deferred by them:

- **Stage 0 lands in 0.28.0:** the `i18n` module, the named-placeholder mechanism, `po/`,
  meson `i18n`, the pseudo-locale and the test harness. No existing string changes.
- **From then on, new user-visible strings are written through gettext.** The strings that
  exist today are still wrapped after 0.43.0's sweep, so each is extracted once.

Whether to wrap the existing strings sooner is the rider's call. Re-extracting is cheap while
no `.po` file exists; the cost is review load and the Blueprint decision. See
`docs/REFACTOR_PLAN.md`, Phase 12.5.

## Rules

- **Keys stay in English. Only what the rider reads gets translated.** Split strings that
  do double duty before wrapping them. Known cases:
  - `data/sport.rs`, where `"Cycling"` is both compared and displayed.
  - `data/workout.rs`, `label()` against `id()`.
  - Workout names.
  - The AI protocol tokens.
  - The lowercase English weekday names in `ai/context.rs`. An unknown weekday silently
    piles the whole week onto Monday.
- Calling `gettext` inside `data/`, `devices/` or `training/` doesn't break CLAUDE.md §2.6:
  gettext is not GTK.
- The Flatpak `.Locale` extension already exists, so the manifest needs no change.

## Traps

- `gettext()` returns a runtime `String`, but `format!` needs a literal. Choose a runtime
  interpolation mechanism **with named placeholders** before touching any call site.
  Translators reorder sentences, and bare `{}` placeholders would silently swap values.
- `setlocale` is process-global and not thread-safe. Tests that switch locale need a shared
  mutex or `--test-threads=1`.
- The Turkish case-folding defences in name matching (`ai/naming.rs`, ride progression)
  must survive untouched.
