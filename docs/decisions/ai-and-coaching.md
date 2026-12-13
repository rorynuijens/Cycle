# AI and coaching

## Models (decided 2026-12-01, ships in 0.26.0)

- **Sonnet 5.5 (`claude-sonnet-5-5`)** for the daily brief, the retrospective and program
  rebuild. **Opus 5.5 (`claude-opus-5-5`)** for the program builder only. Today
  `CLAUDE_MODEL` in `src/ai/coach.rs` is `claude-sonnet-5`.
- Both new models return HTTP 400 for `thinking: {type: "disabled"}`:
  - **Sonnet 5.5:** send `{type: "between_tools"}`. The app sends no tools, so it behaves
    as it does today.
  - **Opus 5.5:** thinking can't be turned off. Set `output_config.effort` explicitly and
    raise the builder's `max_tokens` (2800 today), because thinking shares that budget.
- Handle `stop_reason: "refusal"` with a clear message, not "check your API key". Enable
  the server-side fallbacks.
- Load the `claude-api` skill before changing anything model-related.
- Verify each feature with one live billed call. It runs on the rider's own key, so say so
  before spending.

## Billing

- Every key is the rider's own. **The only automatic billed call is the daily brief:** one
  per day, at launch, if none is cached for that day. `ai::brief::startup_action` decides
  this and is unit-tested.
- Everything else (retrospective, build program, rebuild with AI) runs only when the rider
  presses a button.

## The daily brief

Four decisions:

1. **Scope:** the brief replaced the morning briefing, the ride suggestion and the fitness
   insight. The retrospective and the two program calls stay separate.
2. **Precedence:** the *program* decides which session is scheduled. The brief decides only
   whether and how hard (`CoachVerdict::Proceed | Ease | Rest`). Free substitution is
   allowed only when no program is active.
3. **The brief never produces an `Adjustment` itself.** It enters `program::suggest` as
   `Reason::CoachAdvised` (severity 0), so the local rules stay the single easing authority.
4. **Cards:** the Dashboard shows the full prose. Fitness and Coaching show slices of it,
   with a shared line saying where it came from, and there is one shared Refresh. After
   the launch call, a card marks itself out of date when its inputs change and waits for a
   press.

## The adaptive program

- Rules run locally and for free. **Only "Rebuild with AI" bills.**
- **A missed session is gone.** Nothing is moved, stacked or made up.
- Adjustments go one step at a time and apply to the next session only, so at most one day
  carries a suggestion. Hardening (pushing harder) shipped in 0.7.1.
- When a program ends, a local rule rolls it over. An AI rebuild is optional.
- The guided program builder is choices only. Its training profile feeds the builder and
  the replan, not the daily brief.

## Interval cues

Cues come from local rules first. AI enrichment is a possible later layer, only if the
rider asks for it.
