//! A finished plan: what it delivered, and the next block from the rider's own
//! library.

use adw::glib;
use adw::prelude::*;
use chrono::{Datelike, Duration as CDuration, Local, NaiveDate};
use sqlx::SqlitePool;
use std::rc::Rc;

use super::PlanCard;
use crate::data::{db, workout::Workout};
use crate::training::program::{BlockSummary, Cycle, ProgramStatus};
use crate::training::rollover;

impl PlanCard {
    /// What to say about a block that is done with.
    ///
    /// Pure and separate from the row, like [`Self::missed_summary`]: this is
    /// the sentence that closes off fifteen weeks of a rider's training and it
    /// should be testable without a display.
    fn finished_summary(s: &BlockSummary) -> (String, String) {
        let title = format!(
            "{} weeks done — {} of {} session{} completed",
            s.weeks,
            s.completed,
            s.planned,
            if s.planned == 1 { "" } else { "s" }
        );
        let ridden = format!("{:.0} TSS from the sessions you rode as written.", s.tss);
        // Fitness needs a reading at both ends to be a change rather than a
        // number; a program older than the recorded history has neither.
        let subtitle = if s.ctl_start > 0.0 || s.ctl_end > 0.0 {
            format!(
                "{ridden} Fitness {:.0} → {:.0}.",
                s.ctl_start.round(),
                s.ctl_end.round()
            )
        } else {
            ridden
        };
        (title, subtitle)
    }

    /// The face shown once the plan has run out.
    pub(super) fn render_finished(self: &Rc<Self>, summary: &BlockSummary) {
        let (title, subtitle) = Self::finished_summary(summary);
        self.add_row(
            adw::ActionRow::builder()
                .title(title)
                .subtitle(subtitle)
                .subtitle_lines(3)
                .build(),
        );
    }

    /// Start the next block from the rider's own library, billing nothing.
    ///
    /// The counterpart to "Rebuild with AI", and the one offered first once a
    /// plan runs out: a rider whose program has ended should not have to pay a
    /// provider to carry on training.
    pub(super) fn connect_rollover(self: &Rc<Self>) {
        let card = Rc::clone(self);
        self.rollover_btn.connect_clicked(move |btn| {
            let (Some(program), Some(state)) = (
                card.last_program.borrow().clone(),
                card.last_state.borrow().clone(),
            ) else {
                return;
            };
            card.present_rollover_dialog(btn, program, state);
        });
    }

    /// Ask which days, then write the block.
    ///
    /// Everything `!Send` — the toggles, the library behind the `Rc` — is read
    /// on the main thread before the write is spawned, the same shape
    /// [`Self::connect_rebuild`] uses.
    fn present_rollover_dialog(
        self: &Rc<Self>,
        anchor: &gtk::Button,
        program: crate::training::program::Program,
        state: ProgramStatus,
    ) {
        let today = Local::now().date_naive();
        let guess = self.likely_days(&state);

        let time_off: std::collections::HashSet<NaiveDate> =
            self.time_off.borrow().iter().copied().collect();
        let days_for_start = if guess.is_empty() {
            crate::ui::widgets::day_toggles::DEFAULT_DAYS.to_vec()
        } else {
            guess.clone()
        };
        let start = match rollover::next_block_monday(&program, today, &days_for_start, &time_off) {
            Ok(d) => d,
            Err(e) => {
                (self.on_toast)(
                    adw::Toast::builder()
                        .title(e.to_string())
                        .timeout(6)
                        .build(),
                );
                return;
            }
        };

        // The cycle carries on, turned round when the block opens on its easy week.
        let cycle = program
            .cycle
            .opening_easy(rollover::opens_easy(&program, start, &time_off));
        let dialog = adw::AlertDialog::new(
            Some("Start the next block"),
            Some(&Self::rollover_body(
                start,
                cycle,
                &time_off,
                &days_for_start,
            )),
        );
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("start", "Start Block");
        dialog.set_response_appearance("start", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("start"));
        dialog.set_close_response("cancel");

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        content.append(
            &gtk::Label::builder()
                .label("Training Days")
                .halign(gtk::Align::Start)
                .css_classes(["caption-heading", "dim-label"])
                .build(),
        );
        let toggles = crate::ui::widgets::day_toggles::DayToggles::new(&days_for_start);
        content.append(toggles.widget());
        dialog.set_extra_child(Some(&content));

        // Weak, so the handler on a widget inside the dialog does not own it
        // (CLAUDE.md §2.4).
        toggles.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |n| dialog.set_response_enabled("start", n > 0)
        ));

        let card = Rc::clone(self);
        let toggles_for_response = toggles.clone();
        dialog.connect_response(None, move |_, response| {
            if response != "start" {
                return;
            }
            let days = toggles_for_response.selected();
            if days.is_empty() {
                return;
            }
            let training_days = toggles_for_response.selected_csv();
            card.write_next_block(program.clone(), days, training_days, start, cycle);
        });

        dialog.present(Some(anchor));
    }

    /// What the dialog says before the rider agrees to it.
    ///
    /// Names the cost (none), the shape, and — because it is the one surprise
    /// in this flow — any session the opening week will lose to time off.
    fn rollover_body(
        start: NaiveDate,
        cycle: Cycle,
        time_off: &std::collections::HashSet<NaiveDate>,
        days: &[chrono::Weekday],
    ) -> String {
        let (weeks, building) = match cycle.weeks() {
            3 => ("Three", "two"),
            _ => ("Four", "three"),
        };
        let shape = if cycle.is_easy_first() {
            format!("an easy week first, then {building} building ones")
        } else {
            format!("{building} building weeks, then an easy one")
        };
        let mut body = format!(
            "{weeks} weeks from {}, built from your own workout library — {shape}. \
             Nothing is sent to your AI provider.",
            start.format("%A %-d %B")
        );
        let lost: Vec<String> = days
            .iter()
            .map(|d| start + CDuration::days(d.num_days_from_monday() as i64))
            .filter(|d| time_off.contains(d))
            .map(|d| d.format("%A %-d %B").to_string())
            .collect();
        if !lost.is_empty() {
            body.push_str(&format!(
                "\n\n{} falls in your planned time off, so that session is skipped.",
                lost.join(" and ")
            ));
        }
        body
    }

    /// The days to tick before the rider is asked.
    ///
    /// The days they have actually *ridden* recently, not the days the plan put
    /// sessions on: fifteen weeks of dragging sessions around leaves the plan's
    /// own weekdays saying nothing — the live block's entries touch all seven,
    /// and offering that back would propose training daily.
    fn likely_days(&self, state: &ProgramStatus) -> Vec<chrono::Weekday> {
        let today = Local::now().date_naive();
        let since = today - CDuration::days(28);
        let mut days: Vec<chrono::Weekday> = self
            .trained
            .borrow()
            .iter()
            .filter(|d| **d >= since && **d <= today)
            .map(|d| d.weekday())
            .collect();
        days.sort_by_key(|d| d.num_days_from_monday());
        days.dedup();
        if days.len() < 2 {
            // One ride, or none, is not a pattern. Offer the standard week and
            // let the rider say otherwise.
            return crate::ui::widgets::day_toggles::DEFAULT_DAYS.to_vec();
        }
        let _ = state;
        days
    }

    /// Write the block, or write nothing at all.
    fn write_next_block(
        self: &Rc<Self>,
        program: crate::training::program::Program,
        days: Vec<chrono::Weekday>,
        training_days: String,
        start: NaiveDate,
        cycle: Cycle,
    ) {
        let pool = self.pool.clone();
        let on_toast = Rc::clone(&self.on_toast);
        let card = Rc::clone(self);
        let library: Vec<Workout> = (*self.workouts).clone();
        let ftp = self.athlete.borrow().ftp_watts;
        let sessions = card.last_sessions.borrow().clone();

        crate::ui::spawn_to_main(
            &self.rt_handle.clone(),
            async move {
                roll_over(
                    &pool,
                    &program,
                    &sessions,
                    &library,
                    days,
                    &training_days,
                    start,
                    cycle,
                    ftp,
                )
                .await
            },
            move |result| {
                match result {
                    Ok(written) => {
                        on_toast(
                            adw::Toast::builder()
                                .title(written.message())
                                .timeout(6)
                                .build(),
                        );
                        card.reload();
                    }
                    Err(e) => {
                        tracing::error!("starting the next block: {e}");
                        on_toast(
                            adw::Toast::builder()
                                .title("Could not start the next block")
                                .timeout(5)
                                .build(),
                        );
                    }
                };
            },
        );
    }
}

/// What a roll-over managed to write.
enum Written {
    /// The block is on the calendar. `dropped` fell on time off; `thin` names
    /// the weeks that got no session the FTP check-in will ever count.
    Block {
        sessions: usize,
        dropped: usize,
        thin: usize,
    },
    /// Nothing was written, and the old program is still the rider's.
    Nothing,
}

impl Written {
    fn message(&self) -> String {
        match self {
            Self::Nothing => {
                "Nothing scheduled — every session fell on your planned time off".into()
            }
            Self::Block {
                sessions,
                dropped,
                thin,
            } => {
                let mut m = format!("Next block started — {sessions} sessions");
                if *dropped > 0 {
                    m.push_str(&format!(" · {dropped} skipped for time off"));
                }
                if *thin > 0 {
                    // Said out loud: a block with no session hard enough to
                    // measure is the whole reason the FTP check-in stays dark,
                    // and a rider would otherwise never learn why.
                    m.push_str(" · no workout in your library is hard enough to test your FTP");
                }
                m
            }
        }
    }
}

/// Build and write the next block, or write nothing at all.
///
/// Runs entirely on the tokio runtime. The order matters: the new program is
/// written and populated *before* the old one is stood down, so a failure part
/// way leaves the rider with a working plan rather than with none.
#[allow(clippy::too_many_arguments)]
async fn roll_over(
    pool: &SqlitePool,
    program: &crate::training::program::Program,
    sessions: &[crate::training::program::PlannedSession],
    library: &[Workout],
    days: Vec<chrono::Weekday>,
    training_days: &str,
    start: NaiveDate,
    cycle: Cycle,
    ftp: u32,
) -> anyhow::Result<Written> {
    let block = rollover::next_block(sessions, library, start, &days, ftp, cycle)?;

    // Re-read rather than trusting what the card was drawn from: the rider may
    // have booked a trip between opening the dialog and pressing the button,
    // and this is the check that actually holds (the dialog's warning is only
    // a courtesy).
    let last = start + CDuration::days(block.weeks as i64 * 7 - 1);
    let off: std::collections::HashSet<NaiveDate> = db::load_time_off_between(
        pool,
        &start.format("%Y-%m-%d").to_string(),
        &last.format("%Y-%m-%d").to_string(),
    )
    .await?
    .into_iter()
    .map(|t| t.date)
    .collect();

    let mut planned = block.sessions;
    let dropped = crate::ai::context::drop_time_off_days(&mut planned, &off);
    if planned.is_empty() {
        // Nothing has been written yet, so nothing is lost — the rider keeps
        // the program they had rather than having it retired and replaced by an
        // empty one.
        return Ok(Written::Nothing);
    }

    let new_id = db::save_program(pool, start, block.weeks, training_days, block.cycle).await?;
    let mut written = 0usize;
    for (workout_id, date) in &planned {
        match db::schedule_workout(
            pool,
            *workout_id,
            &date.format("%Y-%m-%d").to_string(),
            Some(new_id),
        )
        .await
        {
            Ok(_) => written += 1,
            Err(e) => tracing::error!("scheduling {workout_id} on {date}: {e}"),
        }
    }
    if written == 0 {
        // The only point at which an empty program can exist. Stand it back
        // down rather than leaving the rider following nothing.
        db::deactivate_program(pool, new_id).await?;
        return Ok(Written::Nothing);
    }

    // The old plan may have sessions of its own past this Monday — a rebuild
    // writes beyond the span it claims — and two plans on the same days is not
    // a calendar anybody can read.
    db::clear_future_sessions(pool, program.id, start).await?;
    db::deactivate_program(pool, program.id).await?;

    Ok(Written::Block {
        sessions: written,
        dropped,
        thin: block.weeks_without_hard_evidence.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::date;
    use super::*;
    use crate::data::workout::WorkoutCategory;

    #[test]
    fn should_say_which_weeks_of_the_next_block_are_easy() {
        let monday = date(2027, 2, 8);
        let none = std::collections::HashSet::new();
        for (cycle, says) in [
            (
                Cycle::default(),
                "Four weeks from Monday 8 February, built from your own workout library — \
                 three building weeks, then an easy one.",
            ),
            (
                Cycle::new(3).opening_easy(true),
                "Three weeks from Monday 8 February, built from your own workout library — \
                 an easy week first, then two building ones.",
            ),
        ] {
            let body = PlanCard::rollover_body(monday, cycle, &none, &[]);
            assert!(body.starts_with(says), "{body}");
        }
    }

    /// The block that is written and the plan that is saved must agree on which
    /// weeks are easy, or the page calls the easy week a building one.
    #[tokio::test]
    async fn should_save_the_cycle_the_next_block_was_built_on() {
        let pool = db::testing::test_pool().await;
        // An endurance ride, so that every week has something to put on a day.
        let mut ride = Workout {
            category: WorkoutCategory::Endurance,
            ..db::testing::sample_workout()
        };
        ride.id = db::save_workout(&pool, &ride)
            .await
            .expect("the library workout saves");
        let cycle = Cycle::new(3).opening_easy(true);
        db::save_program(&pool, date(2026, 12, 14), 8, "monday", Cycle::default())
            .await
            .expect("the finished plan saves");
        let old = db::active_program(&pool)
            .await
            .expect("the finished plan reads back")
            .expect("it is the one being followed");

        let written = roll_over(
            &pool,
            &old,
            &[],
            &[ride],
            vec![chrono::Weekday::Mon],
            "monday",
            date(2027, 2, 8),
            cycle,
            200,
        )
        .await
        .expect("the block is written");
        assert!(matches!(written, Written::Block { .. }));

        let saved = db::active_program(&pool)
            .await
            .expect("the plan reads back")
            .expect("a plan is being followed");
        assert_eq!((saved.num_weeks, saved.cycle), (3, cycle));
    }

    #[test]
    fn should_name_what_the_block_delivered() {
        let summary = BlockSummary {
            weeks: 15,
            completed: 5,
            planned: 26,
            tss: 1840.0,
            ctl_start: 42.0,
            ctl_end: 51.0,
        };
        let (title, subtitle) = PlanCard::finished_summary(&summary);
        assert_eq!(title, "15 weeks done — 5 of 26 sessions completed");
        assert_eq!(
            subtitle,
            "1840 TSS from the sessions you rode as written. Fitness 42 → 51."
        );
    }

    #[test]
    fn should_leave_the_fitness_out_when_there_is_no_ride_history_to_read_it_from() {
        let summary = BlockSummary {
            weeks: 4,
            completed: 0,
            planned: 12,
            tss: 0.0,
            ctl_start: 0.0,
            ctl_end: 0.0,
        };
        let (_, subtitle) = PlanCard::finished_summary(&summary);
        assert_eq!(subtitle, "0 TSS from the sessions you rode as written.");
    }
}
