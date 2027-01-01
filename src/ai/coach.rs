use anyhow::{Context, Result};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::data::training_profile::{BlockPattern, TrainingProfile};
use crate::data::{athlete::AthleteProfile, db::AthleteGoal};

// ── Workout options (library → prompt) ───────────────────────────────────────

pub struct WorkoutOption {
    pub name: String,
    pub duration_mins: u32,
    pub tss: f32,
    pub category: String,
    /// One line on what the session is, from the workout's own description.
    /// Only the program prompts show it: "Aerobic Power" or "Fasted Simulation"
    /// mean nothing beside "Endurance 75" without it, so the coach kept picking
    /// the names that explain themselves.
    pub description: String,
}

/// Longest description line a program prompt carries for one workout.
const MAX_DESCRIPTION_CHARS: usize = 100;

/// A workout's description cut to its first sentence and at most
/// [`MAX_DESCRIPTION_CHARS`] characters, whitespace collapsed. Empty in, empty out.
pub fn short_description(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let sentence = match flat.find(". ") {
        Some(i) => &flat[..=i],
        None => flat.as_str(),
    };
    if sentence.chars().count() <= MAX_DESCRIPTION_CHARS {
        return sentence.to_string();
    }
    let cut: String = sentence.chars().take(MAX_DESCRIPTION_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The AVAILABLE WORKOUTS list both program prompts use.
fn program_workout_list(options: &[WorkoutOption]) -> String {
    options
        .iter()
        .map(|w| {
            let line = format!(
                "  - {} ({}, {} min, TSS {:.0})",
                w.name, w.category, w.duration_mins, w.tss
            );
            if w.description.is_empty() {
                line
            } else {
                format!("{line} — {}", w.description)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The variety rule both program prompts end their rules with. The write path
/// enforces it too (see `ai::context::diversify`); this is the request.
const VARIETY_RULE: &str =
    "- Vary the sessions. Never use the same workout twice within any three \
consecutive weeks unless AVAILABLE WORKOUTS has no other workout of that category and a similar \
length, and within a category mix formats — steady rides, progressions, intervals, openers, \
cadence work — rather than repeating the plainest name.";

// ── Wellness snapshot (shared by both Fitness and Coaching contexts) ──────────

pub struct WellnessSnapshot {
    pub date: String,
    pub hrv: Option<f32>,
    pub resting_hr: Option<u32>,
    pub sleep_hours: Option<f32>,
    pub sleep_score: Option<u32>,
    pub steps: Option<u32>,
    pub calories: Option<u32>,
}

// ── Recent training (shared by the brief and the program builder) ────────────

pub struct RecentSession {
    pub date: String,
    pub name: Option<String>,
    /// Normalised sport type, e.g. "Cycling", "Run", "Swim", "Walk", "Hike", "Strength Training".
    pub sport_type: String,
    pub duration_mins: u32,
    pub avg_power: Option<u32>,
    pub tss: Option<f32>,
    pub kj: f32,
    pub rpe: Option<u8>,
}

// ── Training program builder ──────────────────────────────────────────────────

pub struct ProgramContext {
    pub athlete: AthleteProfile,
    pub ctl: f64,
    pub tsb: f64,
    pub goals: Vec<AthleteGoal>,
    pub athlete_context: String,
    pub workout_options: Vec<WorkoutOption>,
    pub training_days: Vec<String>,
    /// None = generate at least 8 weeks.
    pub num_weeks: Option<u32>,
    /// The Monday week 1 of the reply lands on. Fixed before the request so the
    /// coach is answering about real dates rather than about an unknown future.
    pub start_monday: NaiveDate,
    /// Dates the rider has already said they will not be training. A plan laid
    /// over a fortnight they are away for is a plan they will miss.
    pub time_off: Vec<NaiveDate>,
    /// What the rider told the guided builder. `None` builds exactly the prompt
    /// used before the profile existed.
    pub profile: Option<TrainingProfile>,
}

#[derive(Debug, Clone)]
pub struct ProgramEntry {
    pub week: u32,
    pub day: String,
    pub workout_name: String,
}

/// Planned time off, written in the coordinates the coach answers in.
///
/// The reply is `(week, weekday)` pairs, so a bare ISO date is a rule the coach
/// cannot apply — nothing in the prompt tells it which week 2026-09-20 falls
/// in, and it would have to guess. Grouping by week against the known start
/// Monday turns the rule into one it can actually follow. Dates outside the
/// weeks being planned are dropped rather than listed: a 180-day lookahead
/// against an eight-week program would otherwise spend most of its lines on
/// weeks the coach is not being asked about.
fn time_off_section(start_monday: NaiveDate, dates: &[NaiveDate], weeks: u32) -> String {
    let mut by_week: BTreeMap<i64, Vec<NaiveDate>> = BTreeMap::new();
    for date in dates {
        let offset = (*date - start_monday).num_days();
        if offset < 0 {
            continue;
        }
        let week = offset / 7 + 1;
        if week > weeks.max(1) as i64 {
            continue;
        }
        by_week.entry(week).or_default().push(*date);
    }
    if by_week.is_empty() {
        return "  None planned.".to_string();
    }
    by_week
        .into_iter()
        .map(|(week, mut days)| {
            days.sort();
            days.dedup();
            let names = days
                .iter()
                .map(|d| d.format("%A").to_string().to_lowercase())
                .collect::<Vec<_>>()
                .join(", ");
            let iso = days
                .iter()
                .map(|d| d.format("%Y-%m-%d").to_string())
                .collect::<Vec<_>>()
                .join(", ");
            format!("  - Week {week}: {names} ({iso})")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The profile block and the block pattern a prompt plans with.
///
/// With no profile the section is empty and the pattern is the three-and-one
/// every program used before, so the prompt is unchanged.
fn profile_parts(
    profile: Option<&TrainingProfile>,
    start_monday: NaiveDate,
) -> (String, BlockPattern) {
    match profile {
        Some(p) => (p.prompt_section(start_monday), p.block_pattern()),
        None => (String::new(), BlockPattern::ThreeOne),
    }
}

pub fn build_program_prompt(ctx: &ProgramContext) -> String {
    let wkg = if ctx.athlete.weight_kg > 0.0 {
        format!(
            "{:.2}",
            ctx.athlete.ftp_watts as f32 / ctx.athlete.weight_kg
        )
    } else {
        "unknown".to_string()
    };

    let goals_text = if ctx.goals.is_empty() {
        "  No specific goals stated.".to_string()
    } else {
        ctx.goals
            .iter()
            .map(|g| format!("  - {}", g.description))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let context_section = if ctx.athlete_context.trim().is_empty() {
        String::new()
    } else {
        format!("ATHLETE BACKGROUND:\n{}\n\n", ctx.athlete_context.trim())
    };

    let workout_list = program_workout_list(&ctx.workout_options);

    let days_str = ctx.training_days.join(", ");
    let (duration_str, week_count) = match ctx.num_weeks {
        Some(w) => (format!("{} weeks", w), w),
        None => ("open-ended".to_string(), 8),
    };

    let time_off_text = time_off_section(ctx.start_monday, &ctx.time_off, week_count);
    let (profile_section, pattern) = profile_parts(ctx.profile.as_ref(), ctx.start_monday);
    // The default mix names sweet spot; a polarised rider has ruled it out, so
    // with a profile the mix defers to it instead of contradicting it.
    let build_mix = if ctx.profile.is_some() {
        "the TRAINING PROFILE above"
    } else {
        "mix of sweet spot, threshold, VO₂max depending on goals and current fitness"
    };

    format!(
        r#"You are an expert cycling coach building a structured training program.

{context_section}ATHLETE:
- FTP: {ftp} W · {weight:.1} kg · {wkg} W/kg
- Current CTL (fitness): {ctl:.0}
- Current TSB (form): {tsb:+.0}

GOALS:
{goals}

{profile_section}TRAINING SCHEDULE:
- Training days: {days}
- Program duration: {duration}
- Week 1 of your reply is the week beginning Monday {start}.

PLANNED TIME OFF — the rider is away or unavailable on these days:
{time_off}

AVAILABLE WORKOUTS:
{workouts}

Build a {weeks}-week training program. Apply progressive overload: {pattern}. Match intensity to phase (recovery weeks: recovery/endurance only; build weeks: {build_mix}).

Return ONLY a JSON array — no text before or after it — in exactly this format:
[
  {{"week": 1, "day": "monday", "workout": "Exact Workout Name"}},
  {{"week": 1, "day": "wednesday", "workout": "Exact Workout Name"}}
]

Rules:
- Use only workout names that appear exactly in the AVAILABLE WORKOUTS list above.
- Use only the days listed in TRAINING SCHEDULE.
- Never return a (week, day) pair listed under PLANNED TIME OFF. Move that session to another training day in the same week, or leave the week a session short — never push it into a different week.
- Day values must be lowercase full day names: monday, tuesday, wednesday, thursday, friday, saturday, sunday.
{variety}"#,
        context_section = context_section,
        ftp = ctx.athlete.ftp_watts,
        weight = ctx.athlete.weight_kg,
        wkg = wkg,
        ctl = ctx.ctl,
        tsb = ctx.tsb,
        goals = goals_text,
        days = days_str,
        duration = duration_str,
        start = ctx.start_monday.format("%-d %B %Y"),
        time_off = time_off_text,
        workouts = workout_list,
        weeks = week_count,
        profile_section = profile_section,
        pattern = pattern.build_sentence(),
        build_mix = build_mix,
        variety = VARIETY_RULE,
    )
}

// ── Program revision ──────────────────────────────────────────────────────────

/// What the coach needs to replan the rest of a program the rider is part way
/// through — the plan as built, and what has actually happened to it.
pub struct ProgramRevisionContext {
    pub athlete: AthleteProfile,
    pub ctl: f64,
    pub tsb: f64,
    pub goals: Vec<AthleteGoal>,
    pub athlete_context: String,
    pub workout_options: Vec<WorkoutOption>,
    pub training_days: Vec<String>,
    /// Which week of the original plan the rider is in now.
    pub current_week: u32,
    /// Weeks still to plan, counted from the week after this one.
    pub weeks_remaining: u32,
    pub completed: usize,
    /// Sessions missed in the last fortnight, not over the whole program.
    ///
    /// The window is deliberate: a program adopted with a start date in the past
    /// carries sessions that were never rideable, and an all-time count would
    /// have the coach plan around a rider who looks like they stopped training.
    /// The prompt says "in the last fortnight" out loud for the same reason.
    pub missed: usize,
    /// The most recently missed sessions, newest first: "Wed 5 Aug — Threshold".
    pub recent_missed: Vec<String>,
    pub wellness: Vec<WellnessSnapshot>,
    /// The Monday week 1 of the reply lands on — the week after the current one.
    pub start_monday: NaiveDate,
    /// Dates the rider has already said they will not be training.
    pub time_off: Vec<NaiveDate>,
    /// Which weeks of the reply recover, from
    /// [`crate::training::program::recovery_weeks_from`].
    pub recovery_weeks: Vec<u32>,
    /// The rider's guided-builder answers. A replan that forgot them would undo
    /// the approach the program was built on.
    pub profile: Option<TrainingProfile>,
}

/// Names a replan's recovery weeks in the reply's own numbering.
///
/// Named rather than "every fourth week": the coach counts from week 1 of its
/// reply, the plan from its first Monday, and the two agree only by luck.
fn recovery_sentence(weeks: &[u32]) -> String {
    let named = match weeks {
        [] => {
            return "None of these weeks is a recovery week.".to_string();
        }
        [only] => {
            return format!(
                "Week {only} of your reply is the only recovery week: recovery and endurance \
                 only, lighter workouts."
            )
        }
        [first @ .., last] => {
            let first: Vec<String> = first.iter().map(u32::to_string).collect();
            format!("{} and {last}", first.join(", "))
        }
    };
    format!(
        "Weeks {named} of your reply are the recovery weeks, and no others: recovery and \
         endurance only, lighter workouts."
    )
}

/// Ask the coach to replan the remainder of a program.
///
/// Deliberately separate from [`build_program_prompt`] rather than a flag on
/// it: this prompt has to argue against the plan it is replacing, and the two
/// sets of instructions pull in different directions.
pub fn build_program_revision_prompt(ctx: &ProgramRevisionContext) -> String {
    let goals_text = if ctx.goals.is_empty() {
        "  No specific goals stated.".to_string()
    } else {
        ctx.goals
            .iter()
            .map(|g| format!("  - {}", g.description))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let context_section = if ctx.athlete_context.trim().is_empty() {
        String::new()
    } else {
        format!("ATHLETE BACKGROUND:\n{}\n\n", ctx.athlete_context.trim())
    };

    let workout_list = program_workout_list(&ctx.workout_options);

    let missed_text = if ctx.recent_missed.is_empty() {
        "  None.".to_string()
    } else {
        ctx.recent_missed
            .iter()
            .map(|m| format!("  - {m}"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let wellness_text = if ctx.wellness.is_empty() {
        "  No recent readings.".to_string()
    } else {
        ctx.wellness
            .iter()
            .map(|w| {
                let rhr = w
                    .resting_hr
                    .map(|v| format!("resting HR {v}"))
                    .unwrap_or_else(|| "resting HR —".into());
                let sleep = w
                    .sleep_score
                    .map(|v| format!("sleep score {v}"))
                    .unwrap_or_else(|| "sleep score —".into());
                format!("  - {}: {rhr}, {sleep}", w.date)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let time_off_text =
        time_off_section(ctx.start_monday, &ctx.time_off, ctx.weeks_remaining.max(1));
    let (profile_section, _) = profile_parts(ctx.profile.as_ref(), ctx.start_monday);

    format!(
        r#"You are an expert cycling coach revising a training program already under way.

{context_section}ATHLETE:
- FTP: {ftp} W · {weight:.1} kg
- Current CTL (fitness): {ctl:.0}
- Current TSB (form): {tsb:+.0}

GOALS:
{goals}

{profile_section}THE PROGRAM SO FAR:
- The rider is in week {current_week}.
- Sessions completed: {completed}
- Sessions missed in the last fortnight: {missed}

RECENTLY MISSED SESSIONS:
{missed_list}

RECENT WELLNESS:
{wellness}

PLANNED TIME OFF — the rider is away or unavailable on these days:
{time_off}

TRAINING SCHEDULE:
- Training days: {days}

AVAILABLE WORKOUTS:
{workouts}

Replan the next {weeks} weeks, starting from next week. Week 1 of your reply is the week beginning Monday {start}.

Take the rider's actual training into account rather than the plan they were given:
- Missed sessions are gone. Do NOT try to make up lost work by adding volume or intensity.
- If form (TSB) is very negative, or wellness is trending badly, start easier and rebuild.
- If the rider has been consistent and form is good, progress normally.
- Keep applying progressive overload. {recovery}

Return ONLY a JSON array — no text before or after it — in exactly this format:
[
  {{"week": 1, "day": "monday", "workout": "Exact Workout Name"}},
  {{"week": 1, "day": "wednesday", "workout": "Exact Workout Name"}}
]

Rules:
- Use only workout names that appear exactly in the AVAILABLE WORKOUTS list above.
- Use only the days listed in TRAINING SCHEDULE.
- Never return a (week, day) pair listed under PLANNED TIME OFF. Move that session to another training day in the same week, or leave the week a session short — never push it into a different week.
- Day values must be lowercase full day names: monday, tuesday, wednesday, thursday, friday, saturday, sunday.
{variety}"#,
        context_section = context_section,
        ftp = ctx.athlete.ftp_watts,
        weight = ctx.athlete.weight_kg,
        ctl = ctx.ctl,
        tsb = ctx.tsb,
        goals = goals_text,
        current_week = ctx.current_week,
        completed = ctx.completed,
        missed = ctx.missed,
        missed_list = missed_text,
        wellness = wellness_text,
        time_off = time_off_text,
        start = ctx.start_monday.format("%-d %B %Y"),
        days = ctx.training_days.join(", "),
        workouts = workout_list,
        weeks = ctx.weeks_remaining.max(1),
        profile_section = profile_section,
        recovery = recovery_sentence(&ctx.recovery_weeks),
        variety = VARIETY_RULE,
    )
}

/// Extract `ProgramEntry` items from Claude's JSON response.
pub fn parse_program_response(text: &str) -> Vec<ProgramEntry> {
    let start = match text.find('[') {
        Some(i) => i,
        None => return vec![],
    };
    let end = match text.rfind(']') {
        Some(i) => i + 1,
        None => return vec![],
    };
    let json_str = &text[start..end];

    #[derive(Deserialize)]
    struct RawEntry {
        week: u32,
        day: String,
        workout: String,
    }

    match serde_json::from_str::<Vec<RawEntry>>(json_str) {
        Ok(raw) => raw
            .into_iter()
            .map(|r| ProgramEntry {
                week: r.week,
                day: r.day.to_lowercase(),
                workout_name: r.workout,
            })
            .collect(),
        Err(e) => {
            tracing::warn!("Failed to parse program JSON: {e}");
            vec![]
        }
    }
}

// ── HTTP client ───────────────────────────────────────────────────────────────

/// Which Claude model answers, and how it is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coach {
    /// The brief, the retrospective and the replan.
    Everyday,
    /// The program builder: one long plan that has to hang together.
    Planner,
}

/// The planner's token budget. It covers the thinking as well as the plan, and
/// thinking can't be turned off on this model. Only what is used is billed, and
/// a plan cut short is billed in full and useless.
const PLANNER_MAX_TOKENS: u32 = 16_000;

/// The API's fallback feature, still a beta: `fallbacks` is refused without it.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

impl Coach {
    fn model(self) -> &'static str {
        match self {
            Self::Everyday => "claude-sonnet-5-5",
            Self::Planner => "claude-opus-5-5",
        }
    }

    fn thinking(self) -> Thinking {
        match self {
            // No thinking before the answer. Left out, the model thinks and
            // spends `max_tokens` on it, and a reply budgeted for the answer
            // alone comes back cut short or empty. Only this model accepts it.
            Self::Everyday => Thinking {
                kind: "between_tools",
            },
            // Always on here: turning it off is an error.
            Self::Planner => Thinking { kind: "adaptive" },
        }
    }

    /// Sent even where it is the default, which differs by model.
    fn effort(self) -> &'static str {
        match self {
            Self::Everyday => "high",
            Self::Planner => "medium",
        }
    }

    /// The planner thinks first, so it needs longer.
    fn timeout(self) -> std::time::Duration {
        std::time::Duration::from_secs(match self {
            Self::Everyday => 90,
            Self::Planner => 300,
        })
    }
}

/// The coach read the request and declined to answer it. Nothing is wrong with
/// the rider's key, so this must not be reported as if there were.
#[derive(Debug, thiserror::Error)]
#[error("the model declined to answer (category: {})", .category.as_deref().unwrap_or("none"))]
pub struct Declined {
    category: Option<String>,
}

#[derive(Serialize)]
struct ClaudeRequest<'a> {
    model: &'a str,
    max_tokens: u32,
    thinking: Thinking,
    output_config: OutputConfig,
    /// Let another model answer when a safety check wrongly declines a request.
    fallbacks: &'a str,
    messages: Vec<ClaudeMessage<'a>>,
}

#[derive(Serialize)]
struct Thinking {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Serialize)]
struct OutputConfig {
    effort: &'static str,
}

#[derive(Serialize)]
struct ClaudeMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ClaudeResponse {
    #[serde(default)]
    model: String,
    #[serde(default)]
    content: Vec<ContentBlock>,
    stop_reason: Option<String>,
    stop_details: Option<StopDetails>,
    #[serde(default)]
    usage: Usage,
}

#[derive(Deserialize)]
struct ContentBlock {
    #[serde(rename = "type")]
    block_type: String,
    text: Option<String>,
}

#[derive(Deserialize)]
struct StopDetails {
    category: Option<String>,
}

#[derive(Deserialize, Default)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

fn request(coach: Coach, prompt: &str, max_tokens: u32) -> ClaudeRequest<'_> {
    ClaudeRequest {
        model: coach.model(),
        max_tokens,
        thinking: coach.thinking(),
        output_config: OutputConfig {
            effort: coach.effort(),
        },
        fallbacks: "default",
        messages: vec![ClaudeMessage {
            role: "user",
            content: prompt,
        }],
    }
}

/// The answer in a response, or [`Declined`] when the model gave none.
fn answer(response: ClaudeResponse) -> Result<String> {
    // Before the content: a refusal is a success as far as HTTP goes, and may
    // carry part of an answer.
    if response.stop_reason.as_deref() == Some("refusal") {
        return Err(Declined {
            category: response.stop_details.and_then(|d| d.category),
        }
        .into());
    }
    if response.stop_reason.as_deref() == Some("max_tokens") {
        tracing::warn!("The coach ran out of tokens, so its answer is cut short");
    }
    // By type, not position: thinking comes first when there is any.
    let text: String = response
        .content
        .into_iter()
        .filter(|b| b.block_type == "text")
        .filter_map(|b| b.text)
        .collect();
    anyhow::ensure!(!text.trim().is_empty(), "no text content in API response");
    Ok(text)
}

/// Ask the everyday coach, returning the text of its answer.
///
/// Fails with [`Declined`] when the model refuses, and otherwise when the
/// request could not be made or answered.
pub async fn get_suggestion(api_key: &str, prompt: &str, max_tokens: u32) -> Result<String> {
    ask(Coach::Everyday, api_key, prompt, max_tokens).await
}

/// Ask the planner to design a program, returning the text of its answer.
///
/// Fails as [`get_suggestion`] does. It may take a few minutes.
pub async fn design_program(api_key: &str, prompt: &str) -> Result<String> {
    ask(Coach::Planner, api_key, prompt, PLANNER_MAX_TOKENS).await
}

/// POST to the Claude API and return the text response.
async fn ask(coach: Coach, api_key: &str, prompt: &str, max_tokens: u32) -> Result<String> {
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(false)
        .timeout(coach.timeout())
        .build()
        .context("failed to build HTTP client")?;

    let response = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .header("anthropic-beta", FALLBACK_BETA)
        .json(&request(coach, prompt, max_tokens))
        .send()
        .await
        .context("API request failed")?;

    if !response.status().is_success() {
        let status = response.status();
        let body_text = response.text().await.unwrap_or_default();
        anyhow::bail!("API error {status}: {body_text}");
    }

    let parsed: ClaudeResponse = response
        .json()
        .await
        .context("failed to parse API response")?;
    // What the rider paid for, and which model answered.
    tracing::info!(
        "Coach answered: {} ({} tokens in, {} out)",
        parsed.model,
        parsed.usage.input_tokens,
        parsed.usage.output_tokens
    );
    answer(parsed)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // ── Request shape ────────────────────────────────────────────────────────

    fn request_json(coach: Coach) -> serde_json::Value {
        serde_json::to_value(request(coach, "hello", 1024)).expect("request serialises")
    }

    #[test]
    fn should_ask_the_everyday_coach_not_to_think() {
        // Both `disabled` and leaving it out are wrong here: the first is an
        // error, the second spends the answer's budget on thinking.
        let json = request_json(Coach::Everyday);
        assert_eq!(json["model"], "claude-sonnet-5-5");
        assert_eq!(
            json["thinking"],
            serde_json::json!({ "type": "between_tools" })
        );
        assert_eq!(json["output_config"]["effort"], "high");
    }

    #[test]
    fn should_let_the_planner_think() {
        let json = request_json(Coach::Planner);
        assert_eq!(json["model"], "claude-opus-5-5");
        assert_eq!(json["thinking"], serde_json::json!({ "type": "adaptive" }));
        assert_eq!(json["output_config"]["effort"], "medium");
    }

    #[test]
    fn should_ask_for_a_fallback_and_send_the_prompt_as_one_user_message() {
        for coach in [Coach::Everyday, Coach::Planner] {
            let json = request_json(coach);
            assert_eq!(json["fallbacks"], "default");
            assert_eq!(
                json["messages"],
                serde_json::json!([{ "role": "user", "content": "hello" }])
            );
        }
    }

    // ── Response ─────────────────────────────────────────────────────────────

    fn answer_to(json: serde_json::Value) -> Result<String> {
        answer(serde_json::from_value(json).expect("response parses"))
    }

    #[test]
    fn should_read_the_text_after_the_thinking() {
        let text = answer_to(serde_json::json!({
            "model": "claude-opus-5-5",
            "stop_reason": "end_turn",
            "content": [
                { "type": "thinking", "thinking": "", "signature": "x" },
                { "type": "text", "text": "Ride " },
                { "type": "text", "text": "easy." }
            ],
            "usage": { "input_tokens": 1, "output_tokens": 2 }
        }));
        assert_eq!(text.unwrap(), "Ride easy.");
    }

    #[test]
    fn should_report_a_refusal_as_declined_even_with_part_of_an_answer() {
        for details in [
            serde_json::json!({ "type": "refusal", "category": "bio" }),
            serde_json::json!(null),
        ] {
            let error = answer_to(serde_json::json!({
                "stop_reason": "refusal",
                "stop_details": details,
                "content": [{ "type": "text", "text": "Ride" }]
            }))
            .unwrap_err();
            assert!(error.is::<Declined>(), "{error}");
        }
    }

    #[test]
    fn should_fail_without_blaming_the_model_when_there_is_no_text() {
        let error = answer_to(serde_json::json!({
            "stop_reason": "max_tokens",
            "content": [{ "type": "thinking", "thinking": "" }]
        }))
        .unwrap_err();
        assert!(!error.is::<Declined>());
    }

    // ── Live ─────────────────────────────────────────────────────────────────

    /// The rider's key, for the live tests.
    pub(crate) fn live_key() -> String {
        use crate::data::keystore;
        let _ = tracing_subscriber::fmt()
            .with_env_filter("cycle=info")
            .try_init();
        keystore::live_secret(keystore::KEY_ANTHROPIC).expect("the rider's Anthropic key")
    }

    fn live_library() -> Vec<WorkoutOption> {
        [
            ("Endurance 60", "Endurance", 45.0),
            ("Endurance 90", "Endurance", 65.0),
            ("Recovery Spin", "Recovery", 25.0),
            ("Tempo 20", "Tempo", 60.0),
            ("Sweet Spot 2x20", "Sweet Spot", 70.0),
            ("Threshold 4x8", "Threshold", 75.0),
            ("VO2 5x4", "VO₂max", 75.0),
            ("Over-Unders", "Threshold", 80.0),
        ]
        .map(|(name, category, tss)| WorkoutOption {
            category: category.to_string(),
            tss,
            ..workout(name)
        })
        .into()
    }

    #[tokio::test]
    #[ignore = "makes a billed call to the Claude API with the rider's key"]
    async fn live_program_builder() {
        let mut ctx = program_ctx(Some(8));
        ctx.workout_options = live_library();
        let reply = design_program(&live_key(), &build_program_prompt(&ctx))
            .await
            .unwrap();
        println!("{reply}");
        assert!(parse_program_response(&reply).len() >= 12);
    }

    #[tokio::test]
    #[ignore = "makes a billed call to the Claude API with the rider's key"]
    async fn live_program_rebuild() {
        let mut ctx = revision_ctx();
        ctx.workout_options = live_library();
        let reply = get_suggestion(&live_key(), &build_program_revision_prompt(&ctx), 2800)
            .await
            .unwrap();
        println!("{reply}");
        let plan = parse_program_response(&reply);
        assert!(plan.len() >= 8);
        for week in 1..=ctx.weeks_remaining {
            let easy = plan.iter().filter(|e| e.week == week).all(|e| {
                ["Endurance", "Recovery"]
                    .iter()
                    .any(|name| e.workout_name.starts_with(name))
            });
            assert_eq!(easy, ctx.recovery_weeks.contains(&week), "week {week}");
        }
    }

    fn goal(desc: &str) -> AthleteGoal {
        AthleteGoal {
            id: 1,
            description: desc.to_string(),
        }
    }

    fn workout(name: &str) -> WorkoutOption {
        WorkoutOption {
            name: name.to_string(),
            duration_mins: 60,
            tss: 60.0,
            category: "Threshold".to_string(),
            description: String::new(),
        }
    }

    // ── parse_program_response ───────────────────────────────────────────────────

    #[test]
    fn parses_clean_json_array() {
        let text = r#"[
            {"week": 1, "day": "Monday", "workout": "Sweet Spot 2x20"},
            {"week": 1, "day": "WEDNESDAY", "workout": "VO2 5x3"}
        ]"#;
        let entries = parse_program_response(text);
        assert_eq!(entries.len(), 2);
        // Day names are normalised to lowercase.
        assert_eq!(entries[0].day, "monday");
        assert_eq!(entries[1].day, "wednesday");
        assert_eq!(entries[0].workout_name, "Sweet Spot 2x20");
    }

    #[test]
    fn extracts_json_embedded_in_prose() {
        // The model sometimes wraps the array in explanatory text.
        let text =
            "Here is your plan:\n[{\"week\": 2, \"day\": \"friday\", \"workout\": \"Endurance 90\"}]\nEnjoy!";
        let entries = parse_program_response(text);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].week, 2);
        assert_eq!(entries[0].workout_name, "Endurance 90");
    }

    #[test]
    fn returns_empty_when_no_array_present() {
        assert!(parse_program_response("Sorry, I cannot help with that.").is_empty());
    }

    #[test]
    fn returns_empty_on_malformed_json() {
        assert!(parse_program_response("[{\"week\": \"oops\"}]").is_empty());
    }

    // ── build_program_prompt ─────────────────────────────────────────────────────

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("hardcoded valid date")
    }

    /// Monday 7 September 2026 — week 1 of every program built in these tests.
    fn start() -> NaiveDate {
        date(2026, 9, 7)
    }

    fn program_ctx(num_weeks: Option<u32>) -> ProgramContext {
        ProgramContext {
            athlete: AthleteProfile::default(),
            ctl: 50.0,
            tsb: 5.0,
            goals: vec![goal("Ride a century")],
            athlete_context: String::new(),
            workout_options: vec![workout("Sweet Spot 2x20")],
            training_days: vec!["monday".into(), "wednesday".into()],
            num_weeks,
            start_monday: start(),
            time_off: Vec::new(),
            profile: None,
        }
    }

    fn revision_ctx() -> ProgramRevisionContext {
        ProgramRevisionContext {
            athlete: AthleteProfile::default(),
            ctl: 50.0,
            tsb: -5.0,
            goals: vec![goal("Ride a century")],
            athlete_context: String::new(),
            workout_options: vec![workout("Sweet Spot 2x20")],
            training_days: vec!["monday".into(), "wednesday".into()],
            current_week: 3,
            weeks_remaining: 5,
            completed: 6,
            missed: 1,
            recent_missed: vec!["Wed 2 Sep — Sweet Spot 2x20".into()],
            // Week 3 of a three-and-one plan: its weeks 4 and 8.
            recovery_weeks: vec![1, 5],
            wellness: Vec::new(),
            start_monday: start(),
            time_off: Vec::new(),
            profile: None,
        }
    }

    #[test]
    fn should_cut_a_description_to_its_first_sentence() {
        assert_eq!(
            short_description("Two 30-minute blocks.  Then a long\n cool-down."),
            "Two 30-minute blocks."
        );
        assert_eq!(short_description(""), "");
        assert_eq!(short_description("No full stop"), "No full stop");
    }

    #[test]
    fn should_cap_a_long_description_at_exactly_the_limit() {
        let at = "é".repeat(MAX_DESCRIPTION_CHARS);
        assert_eq!(
            short_description(&at),
            at,
            "exactly the limit is kept whole"
        );
        let over = "é".repeat(MAX_DESCRIPTION_CHARS + 1);
        let cut = short_description(&over);
        assert_eq!(cut.chars().count(), MAX_DESCRIPTION_CHARS);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn should_show_a_workouts_description_after_its_numbers() {
        let mut w = workout("Aerobic Power");
        w.description = "Long Z2 with short high-cadence lifts.".into();
        assert_eq!(
            program_workout_list(&[w]),
            "  - Aerobic Power (Threshold, 60 min, TSS 60) — Long Z2 with short high-cadence lifts."
        );
    }

    #[test]
    fn should_ask_for_variety_in_both_program_prompts() {
        assert!(build_program_prompt(&program_ctx(Some(8))).ends_with(VARIETY_RULE));
        assert!(build_program_revision_prompt(&revision_ctx()).ends_with(VARIETY_RULE));
    }

    fn polarised_new_rider() -> TrainingProfile {
        use crate::data::training_profile::{Approach, Experience};
        TrainingProfile {
            approach: Approach::Polarised,
            experience: Experience::New,
            ..TrainingProfile::default()
        }
    }

    #[test]
    fn should_build_todays_program_prompt_exactly_when_there_is_no_profile() {
        // Frozen before the profile existed: a rider who never opens the guided
        // builder must get the prompt the coach was tuned on, byte for byte.
        assert_eq!(
            build_program_prompt(&program_ctx(Some(8))),
            include_str!("testdata/program_prompt_no_profile.txt")
        );
    }

    #[test]
    fn should_build_todays_replan_prompt_exactly_when_there_is_no_profile() {
        assert_eq!(
            build_program_revision_prompt(&revision_ctx()),
            include_str!("testdata/revision_prompt_no_profile.txt")
        );
    }

    #[test]
    fn should_put_the_profile_between_goals_and_schedule() {
        let mut ctx = program_ctx(Some(8));
        ctx.profile = Some(polarised_new_rider());
        let prompt = build_program_prompt(&ctx);
        let goals = prompt.find("GOALS:").unwrap();
        let profile = prompt.find("TRAINING PROFILE").unwrap();
        let schedule = prompt.find("TRAINING SCHEDULE:").unwrap();
        assert!(goals < profile && profile < schedule, "{prompt}");
    }

    #[test]
    fn should_drop_the_three_and_one_cycle_for_a_two_and_one_rider() {
        let mut ctx = program_ctx(Some(8));
        ctx.profile = Some(polarised_new_rider());
        let prompt = build_program_prompt(&ctx);
        assert!(!prompt.contains("weeks 1–3 build load"), "{prompt}");
        assert!(prompt.contains(
            "Apply progressive overload: weeks 1–2 build load, week 3 is a recovery week"
        ));
    }

    #[test]
    fn should_not_suggest_sweet_spot_to_a_polarised_rider() {
        // The default build-week mix names sweet spot, which the polarised line
        // forbids; the prompt must not say both.
        let mut ctx = program_ctx(Some(8));
        ctx.profile = Some(polarised_new_rider());
        let prompt = build_program_prompt(&ctx);
        assert!(!prompt.contains("mix of sweet spot"), "{prompt}");
        assert!(prompt.contains("build weeks: the TRAINING PROFILE above"));
    }

    #[test]
    fn should_name_the_recovery_weeks_when_replanning() {
        for (weeks, sentence) in [
            (vec![], "None of these weeks is a recovery week."),
            (vec![2], "Week 2 of your reply is the only recovery week: "),
            (
                vec![1, 5],
                "Weeks 1 and 5 of your reply are the recovery weeks, and no others: ",
            ),
            (
                vec![2, 5, 8],
                "Weeks 2, 5 and 8 of your reply are the recovery weeks, and no others: ",
            ),
        ] {
            let named = recovery_sentence(&weeks);
            assert!(named.starts_with(sentence), "{named}");
            assert_eq!(named.contains("lighter workouts"), !weeks.is_empty());
        }
        // The plan's own cycle is what is named, whatever the answers say now.
        let mut ctx = revision_ctx();
        ctx.profile = Some(polarised_new_rider());
        let prompt = build_program_revision_prompt(&ctx);
        assert!(prompt.contains("Weeks 1 and 5 of your reply are the recovery weeks"));
        assert!(!prompt.contains("every third week"), "{prompt}");
        assert!(prompt.contains("- Approach: polarised."));
    }

    #[test]
    fn program_prompt_defaults_to_eight_weeks_when_open_ended() {
        let prompt = build_program_prompt(&program_ctx(None));
        assert!(prompt.contains("open-ended"));
        assert!(prompt.contains("Build a 8-week training program"));
    }

    #[test]
    fn program_prompt_honours_explicit_week_count() {
        let prompt = build_program_prompt(&program_ctx(Some(4)));
        assert!(prompt.contains("4 weeks"));
        assert!(prompt.contains("Build a 4-week training program"));
    }

    #[test]
    fn program_prompt_lists_goals_and_workouts() {
        let prompt = build_program_prompt(&program_ctx(Some(6)));
        assert!(prompt.contains("Ride a century"));
        assert!(prompt.contains("Sweet Spot 2x20"));
        assert!(prompt.contains("monday, wednesday"));
    }

    // ── time_off_section ─────────────────────────────────────────────────────

    #[test]
    fn should_say_none_planned_when_the_rider_is_never_away() {
        assert_eq!(time_off_section(start(), &[], 8), "  None planned.");
    }

    #[test]
    fn should_place_a_day_off_in_the_week_the_coach_will_number_it() {
        // Thursday 17 Sep is 10 days after Monday 7 Sep, so week 2.
        let text = time_off_section(start(), &[date(2026, 9, 17)], 8);
        assert_eq!(text, "  - Week 2: thursday (2026-09-17)");
    }

    #[test]
    fn should_group_a_holiday_by_week_rather_than_listing_bare_dates() {
        let away: Vec<NaiveDate> = (14..=20).map(|d| date(2026, 9, d)).collect();
        let text = time_off_section(start(), &away, 8);
        // The whole of week 2, named the way the reply names days.
        assert!(text.contains(
            "- Week 2: monday, tuesday, wednesday, thursday, friday, \
                               saturday, sunday"
        ));
        assert_eq!(text.lines().count(), 1);
    }

    #[test]
    fn should_split_a_holiday_that_straddles_two_weeks() {
        let away = vec![date(2026, 9, 12), date(2026, 9, 13), date(2026, 9, 14)];
        let text = time_off_section(start(), &away, 8);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("  - Week 1: saturday, sunday"));
        assert!(lines[1].starts_with("  - Week 2: monday"));
    }

    #[test]
    fn should_drop_time_off_before_the_program_starts() {
        // Already behind the rider — the plan is not being laid over it.
        assert_eq!(
            time_off_section(start(), &[date(2026, 9, 6)], 8),
            "  None planned."
        );
    }

    #[test]
    fn should_drop_time_off_beyond_the_weeks_being_planned() {
        // The lookahead runs 180 days; a 4-week program is not being asked
        // about week 12, and listing it would bury the weeks that matter.
        let text = time_off_section(start(), &[date(2026, 11, 26)], 4);
        assert_eq!(text, "  None planned.");
    }

    #[test]
    fn should_keep_time_off_in_the_final_week_of_the_program() {
        // Boundary: week 4 of a 4-week plan is still being planned.
        // Mon 28 Sep is 21 days after the start — the first day of week 4.
        let text = time_off_section(start(), &[date(2026, 9, 28)], 4);
        assert_eq!(text, "  - Week 4: monday (2026-09-28)");
    }

    #[test]
    fn program_prompt_pins_the_week_the_coach_is_planning_from() {
        let prompt = build_program_prompt(&program_ctx(Some(4)));
        assert!(
            prompt.contains("Week 1 of your reply is the week beginning Monday 7 September 2026")
        );
    }

    #[test]
    fn program_prompt_states_time_off_in_week_and_day_not_iso_dates() {
        let mut ctx = program_ctx(Some(4));
        ctx.time_off = vec![date(2026, 9, 16)];
        let prompt = build_program_prompt(&ctx);
        assert!(prompt.contains("Week 2: wednesday"));
        assert!(prompt.contains("Never return a (week, day) pair listed under PLANNED TIME OFF"));
    }
}
