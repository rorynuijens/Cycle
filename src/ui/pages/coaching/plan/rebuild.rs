//! Replanning the remaining weeks with the AI coach.

use adw::prelude::*;
use chrono::{Datelike, Duration as CDuration, Local, NaiveDate};
use sqlx::SqlitePool;
use std::rc::Rc;

use super::PlanCard;
use crate::data::{athlete::AthleteProfile, db, workout::Workout};
use crate::training::program::{last_day, ProgramStatus};

impl PlanCard {
    /// Replan the remaining weeks with the AI coach.
    ///
    /// The only thing here that spends the rider's key, so it asks first. The reply replaces the plan from next
    /// Monday: the current week is left alone, because a plan that changes
    /// under a rider mid-week is worse than one that waits until Monday.
    fn rebuild(self: &Rc<Self>) {
        let pool = self.pool.clone();
        let rt_handle = self.rt_handle.clone();
        let on_toast = Rc::clone(&self.on_toast);
        let card = Rc::clone(self);
        let Some(program_id) = *card.program_id.borrow() else {
            return;
        };
        let api_key = match crate::data::keystore::get_secret(crate::data::keystore::KEY_ANTHROPIC)
        {
            Ok(Some(k)) if !k.trim().is_empty() => k,
            _ => {
                on_toast(
                    adw::Toast::builder()
                        .title(
                            "No AI provider key configured. Enter your API key in \
                                 Preferences → Integrations.",
                        )
                        .timeout(6)
                        .build(),
                );
                return;
            }
        };

        // Everything held behind a non-Send Rc is read here, on the main
        // thread, before any of it crosses to the runtime.
        let today = Local::now().date_naive();
        let profile = card.athlete.borrow().clone();
        let library: Vec<Workout> = (*card.workouts).clone();
        let state = card.last_state.borrow().clone();
        let Some(state) = state else { return };

        card.set_busy(true);
        on_toast(
            adw::Toast::builder()
                .title("Asking the coach to replan your remaining weeks…")
                .timeout(4)
                .build(),
        );

        let pool_task = pool.clone();
        let card_after = Rc::clone(&card);
        let on_toast = Rc::clone(&on_toast);

        crate::ui::spawn_to_main(
            &rt_handle,
            async move {
                rebuild_program(
                    pool_task, api_key, program_id, state, profile, library, today,
                )
                .await
            },
            move |result| {
                card_after.set_busy(false);
                let msg = match result {
                    // Said out loud: a rider who booked a holiday should see
                    // the plan respecting it, not just a smaller number.
                    Ok((count, off)) if off > 0 => format!(
                        "Remaining weeks replanned — {count} sessions · \
                             {off} skipped for time off"
                    ),
                    Ok((count, _)) => format!("Remaining weeks replanned — {count} sessions"),
                    Err(e) => {
                        tracing::error!("rebuilding the program: {e}");
                        if e.is::<crate::ai::coach::Declined>() {
                            "The AI Coach declined to replan — nothing was changed".to_string()
                        } else {
                            "Could not replan your weeks — nothing was changed".to_string()
                        }
                    }
                };
                on_toast(adw::Toast::builder().title(msg).timeout(6).build());
                card_after.reload();
            },
        );
    }

    /// Say what a rebuild does and costs, then do it.
    pub(super) fn ask_to_rebuild(self: &Rc<Self>) {
        let Some(over) = self.last_state.borrow().as_ref().map(|s| s.over) else {
            return;
        };
        let from = next_monday(Local::now().date_naive()).format("%A %-d %B");
        let (title, text) = if over {
            (
                "Plan the next weeks?",
                format!("The coach plans at least four more weeks, from {from}."),
            )
        } else {
            (
                "Rebuild the remaining weeks?",
                format!(
                    "The coach plans your weeks again from {from}, around what you have \
                     ridden. This week stays as it is."
                ),
            )
        };
        let dialog = adw::AlertDialog::new(
            Some(title),
            Some(&format!("{text} This uses your AI key once.")),
        );
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("rebuild", if over { "Plan" } else { "Rebuild" });
        dialog.set_response_appearance("rebuild", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        let card = Rc::downgrade(self);
        dialog.connect_response(Some("rebuild"), move |_, _| {
            if let Some(card) = card.upgrade() {
                card.rebuild();
            }
        });
        dialog.present(Some(&self.root));
    }

    /// Grey the actions out while a rebuild is in flight, so the plan cannot be
    /// adjusted from underneath a reply that is about to replace it.
    fn set_busy(&self, busy: bool) {
        self.root.set_sensitive(!busy);
    }
}

/// Whole weeks from `start` through `end`, and never fewer than a block.
///
/// The floor is what makes a replan of a *finished* program mean something: its
/// span has run out, so the honest answer is zero, and asking the coach for zero
/// weeks would return nothing at all. A block is the smallest plan worth
/// building.
fn weeks_between(start: NaiveDate, end: NaiveDate) -> u32 {
    let days = (end - start).num_days();
    if days < 0 {
        return crate::training::program::BLOCK_WEEKS;
    }
    ((days / 7) as u32 + 1).max(crate::training::program::BLOCK_WEEKS)
}

/// Weeks a replan covers: the program's remaining span, cut at the event.
///
/// Never past the event — a program stretched beyond it by an old span, or an
/// event the rider has since moved earlier, would plan through race day and put
/// the taper in the wrong place.
fn replan_weeks(span_left: u32, event_week: Option<u32>) -> u32 {
    match event_week {
        Some(event_week) => span_left.min(event_week),
        None => span_left,
    }
}

/// The Monday after `date` — where a replanned program picks up.
fn next_monday(date: NaiveDate) -> NaiveDate {
    let ahead = 7 - date.weekday().num_days_from_monday() as i64;
    date + CDuration::days(ahead)
}

/// Ask the coach for revised weeks and write them to the calendar.
///
/// Runs entirely on the tokio runtime. Nothing is deleted until a usable reply
/// is in hand: a failed request, or one that parses to nothing, must leave the
/// rider with the plan they already had.
async fn rebuild_program(
    pool: SqlitePool,
    api_key: String,
    program_id: i64,
    state: ProgramStatus,
    profile: AthleteProfile,
    library: Vec<Workout>,
    today: NaiveDate,
) -> anyhow::Result<(usize, usize)> {
    use crate::ai::coach::{
        build_program_revision_prompt, get_suggestion, parse_program_response,
        ProgramRevisionContext,
    };
    use crate::ai::context::{
        drop_time_off_days, entry_date, wellness_snapshots, workouts_as_options,
    };

    // Week 1 of the reply is this Monday, and the coach is told so — a
    // (week, day) answer can only dodge a date if the dates are pinned first.
    let start = next_monday(today);
    let program = db::active_program(&pool)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the program ended while it was being replanned"))?;

    // Read off the program's span, not off `state.week`. `week_of` clamps into
    // the span, so `total_weeks - week` was *always one* on a program the rider
    // had run past — the coach was asked to replan a single week on exactly the
    // programs most in need of replanning, and the same number clipped the
    // time-off window below, hiding the rider's holidays from it too.
    let span_left = weeks_between(start, last_day(&program));
    let data = crate::ui::pages::coaching::data::load_program_prompt_data(
        &pool,
        today,
        start + CDuration::days(span_left as i64 * 7),
    )
    .await?;
    // Reading time off over the longer span above is harmless — the prompt
    // clips it to the weeks it plans.
    let event_week = data
        .training_profile
        .as_ref()
        .and_then(|p| p.week_holding_event(start));
    let weeks_left = replan_weeks(span_left, event_week);

    let metrics = crate::training::fitness::compute_load_metrics(
        &data.records,
        &data.intervals_pairs,
        profile.ftp_watts,
        today,
    );

    // The training days the program was built around; a program adopted from a
    // bare calendar has none recorded, so the days it actually uses stand in.
    //
    // The one place that reads the *whole* missed history rather than the recent
    // fortnight, and it must stay that way: this is inferring which weekdays the
    // rider trains on, and a fortnight of dates would hand the coach a training
    // week built from two data points.
    let training_days: Vec<String> = if program.training_days.trim().is_empty() {
        let mut days: Vec<String> = state
            .upcoming
            .iter()
            .chain(state.missed.iter())
            .map(|s| s.date.format("%A").to_string().to_lowercase())
            .collect();
        days.sort();
        days.dedup();
        if days.is_empty() {
            vec!["monday".into(), "wednesday".into(), "friday".into()]
        } else {
            days
        }
    } else {
        program
            .training_days
            .split(',')
            .map(|d| d.trim().to_lowercase())
            .filter(|d| !d.is_empty())
            .collect()
    };

    // The fortnight, not the whole history: the coach is being asked what to do
    // next, and a list reaching back to sessions that predate the program would
    // have it plan around a rider who stopped training months ago.
    let recent_missed: Vec<String> = state
        .missed_recent
        .iter()
        .rev()
        .take(6)
        .map(|s| format!("{} — {}", s.date.format("%a %-d %b"), s.workout_name))
        .collect();

    let off_days: std::collections::HashSet<NaiveDate> =
        data.time_off.iter().map(|t| t.date).collect();

    let ctx = ProgramRevisionContext {
        athlete: profile,
        ctl: metrics.ctl,
        tsb: metrics.tsb(),
        goals: data.goals,
        athlete_context: data.athlete_ctx,
        workout_options: workouts_as_options(&library, &data.icu_workouts),
        training_days,
        current_week: state.week,
        // The same count the time-off window above was read for: the prompt
        // clips time off to the weeks it is planning, so a second expression
        // here could silently load a date the prompt then throws away.
        weeks_remaining: weeks_left,
        recovery_weeks: crate::training::program::recovery_weeks_from(&program, start, weeks_left),
        completed: state.completed,
        missed: state.missed_recent.len(),
        recent_missed,
        wellness: wellness_snapshots(&data.wellness),
        start_monday: start,
        time_off: off_days.iter().copied().collect(),
        profile: data.training_profile,
    };

    let reply = get_suggestion(&api_key, &build_program_revision_prompt(&ctx), 2800).await?;
    let mut entries = parse_program_response(&reply);
    // The prompt says to plan nothing after the event; this enforces it.
    if event_week.is_some() {
        entries.retain(|e| e.week <= weeks_left);
    }
    // The prompt asks for variety; this guarantees it.
    let swapped = crate::ai::context::diversify(&mut entries, &library);
    if swapped > 0 {
        tracing::info!("Swapped {swapped} repeated workouts for variety");
    }
    anyhow::ensure!(
        !entries.is_empty(),
        "the coach's reply held no sessions we could read"
    );

    // Resolve names before touching the calendar, so an unusable reply cannot
    // leave the rider with a hole where their plan was.
    let mut to_schedule: Vec<(i64, NaiveDate)> = Vec::new();
    for entry in &entries {
        let date = entry_date(start, entry);
        match library
            .iter()
            .find(|w| crate::ai::naming::names_match(&w.name, &entry.workout_name))
        {
            Some(w) => to_schedule.push((w.id, date)),
            None => tracing::warn!("Workout '{}' not in library — skipped", entry.workout_name),
        }
    }
    anyhow::ensure!(
        !to_schedule.is_empty(),
        "none of the coach's sessions matched a workout in your library"
    );

    // The prompt asks for this; this enforces it.
    let dropped = drop_time_off_days(&mut to_schedule, &off_days);
    anyhow::ensure!(
        !to_schedule.is_empty(),
        "every session the coach returned fell on a day you are away"
    );

    db::clear_future_sessions(&pool, program_id, start).await?;
    let mut written = 0usize;
    for (workout_id, date) in to_schedule {
        let date = date.format("%Y-%m-%d").to_string();
        match db::schedule_workout(&pool, workout_id, &date, Some(program_id)).await {
            Ok(_) => written += 1,
            Err(e) => tracing::error!("scheduling {workout_id} on {date}: {e}"),
        }
    }

    // The plan now reaches further than the row says it does. Without this the
    // program goes on claiming a span its own sessions sit outside, `week_of`
    // stays pinned to the final week, and a rebuild can never move a finished
    // program off "Week 15 of 15" however many times it is run.
    let reaches = start + CDuration::days(weeks_left as i64 * 7 - 1);
    let span = weeks_between(program.start_monday, reaches);
    db::update_program_span(&pool, program_id, span).await?;

    Ok((written, dropped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_never_replan_past_an_event_five_weeks_out() {
        assert_eq!(replan_weeks(12, Some(5)), 5);
    }

    #[test]
    fn should_replan_the_whole_span_when_it_ends_before_the_event() {
        assert_eq!(replan_weeks(4, Some(5)), 4);
    }

    #[test]
    fn should_replan_the_whole_span_with_no_event() {
        assert_eq!(replan_weeks(12, None), 12);
    }
}
