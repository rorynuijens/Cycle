# AI and coaching

## Models (decided 2026-12-01, ships in 0.26.0)

- **Sonnet 5.5 (`claude-sonnet-5-5`)** for the daily brief, the retrospective and program
  rebuild. **Opus 5.5 (`claude-opus-5-5`)** for the program builder only. `Coach` in
  `src/ai/coach.rs` holds each model's settings.
- **Sonnet 5.5 answers without thinking first** (`between_tools`; `disabled` is an error), so
  each caller's `max_tokens` is all answer.
- **Opus 5.5 always thinks.** It runs at `medium` effort with a 16,000 token budget, which
  covers the thinking as well as the plan.
- **A refusal has its own message,** never "check your API key". Server-side fallbacks are on
  (a beta feature), so another Claude model may answer when a safety check wrongly declines.
- Load the `claude-api` skill before changing anything model-related.
- Verify each feature with one live billed call. It runs on the rider's own key, so say so
  before spending.

## Billing

- Every key is the rider's own. **The only automatic billed call is the daily brief:** one
  per day, at launch, if none is cached for that day. `ai::brief::startup_action` decides
  this and is unit-tested.
- Everything else (retrospective, Build Plan, Rebuild Remaining Weeks) runs only when the rider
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
4. **Cards:** the Dashboard shows the verdict as its headline and opens the full prose in a
   dialog, from the Morning Brief row (0.29.0). Coaching shows none of it since 0.29.1,
   but its verdict still reaches the plan's suggestions. The cards have a shared
   line saying where it came from, and there is one shared Refresh. After
   the launch call, a card marks itself out of date when its inputs change and waits for a
   press.

## The adaptive program

- Rules run locally and for free. **Only "Rebuild Remaining Weeks" bills.**
- **A missed session is gone.** Nothing is moved, stacked or made up.
- Adjustments go one step at a time and apply to the next session only, so at most one day
  carries a suggestion. Hardening (pushing harder) shipped in 0.7.1.
- An eased session must carry at least 20 % less load (TSS) than the one it replaces, not only
  be a lower type (rider, 2026-12-31; the 20 % on 2027-01-01, because one point less changed
  nothing). When the next type down has nothing lighter, the search goes on
  down; when nothing is lighter, the plan stands.
- When a program ends, a local rule rolls it over. An AI rebuild is optional.
- The guided program builder is choices only. Its training profile feeds the builder and
  the replan, not the daily brief.

## Interval cues

Cues come from local rules first. AI enrichment is a possible later layer, only if the
rider asks for it.
