//! Single sessions on the sheet: the missed ones, and the ones already changed.

use chrono::NaiveDate;
use std::rc::Rc;

use super::super::sheet::Note;
use super::PlanCard;
use crate::data::db;
use crate::training::program::{week_of, PlannedSession, Program, ProgramStatus};

/// How many missed sessions the sheet offers to close, at most.
///
/// The window in [`crate::training::program`] already keeps this to a fortnight;
/// this is the second bound, for the fortnight that went badly. The heading
/// states the true count, so nothing is hidden.
const MISSED_ROWS_SHOWN: usize = 5;

impl PlanCard {
    /// What to say about sessions the rider did not ride, or `None` when there
    /// is nothing to say.
    ///
    /// Reads [`ProgramStatus::missed_recent`], not `missed`: a program adopted
    /// with a start date in the past carries sessions that were never rideable,
    /// and a count including those can never come down however well the rider
    /// trains.
    pub(super) fn missed_summary(state: &ProgramStatus, today: NaiveDate) -> Option<String> {
        let last = state.missed_recent.last()?.date;
        let count = state.missed_recent.len();
        // Saying so plainly, because the plan will not try to claw them back
        // and the rider should know that is deliberate.
        Some(if count == 1 {
            format!(
                "You missed a session {}. It is not made up: the plan carries on from here.",
                days_ago(last, today)
            )
        } else {
            format!(
                "You missed {count} sessions in the last fortnight, the latest {}. They are not \
                 made up: the plan carries on from here.",
                days_ago(last, today)
            )
        })
    }

    /// The lines under a week about its own sessions: one to settle each
    /// recently missed day, and one to take back each change.
    ///
    /// Most of this rider's training happens outdoors, so a session the program
    /// calls missed was often ridden — just not here. Without a way to say so
    /// the count stays wrong for a fortnight whatever the rider does.
    ///
    /// An adjustment the rider cannot reverse is a change made to them rather
    /// than for them, and they are the one who knows whether yesterday's
    /// reading was a bad night or the start of something.
    pub(super) fn session_notes(
        self: &Rc<Self>,
        program: &Program,
        state: &ProgramStatus,
        today: NaiveDate,
    ) -> Vec<Note> {
        // Weak, not strong: the buttons sit in a widget the card owns
        // (CLAUDE.md §2.4).
        let press = |act: fn(&Rc<Self>, i64), entry_id: i64| -> Box<dyn Fn()> {
            let card = Rc::downgrade(self);
            Box::new(move || {
                if let Some(card) = card.upgrade() {
                    act(&card, entry_id);
                }
            })
        };
        let day = |s: &PlannedSession| s.date.format("%a %-d %b").to_string();

        let missed = state.missed_recent.iter().rev().take(MISSED_ROWS_SHOWN);
        let mut notes: Vec<(NaiveDate, Note)> = missed
            .map(|s| {
                let note = Note {
                    week: week_of(program, s.date),
                    text: format!("{}: missed {}", day(s), days_ago(s.date, today)),
                    button: "Mark Done",
                    tooltip: format!("Mark {} done without riding it here", s.workout_name),
                    on_press: press(|card, id| card.set_done(id, true), s.entry_id),
                };
                (s.date, note)
            })
            .collect();
        for s in &state.upcoming {
            let Some(original) = &s.adjusted_from else {
                continue;
            };
            let previous = s.previous_step_name.as_deref();
            // One press, one rung. The line says where the plan started; the
            // tooltip says where the press lands.
            let note = Note {
                week: week_of(program, s.date),
                text: format!("{}: {}", day(s), easing_subtitle(original, previous)),
                button: "Undo",
                tooltip: format!("Put {} back on this day", previous.unwrap_or(original)),
                on_press: press(Self::undo, s.entry_id),
            };
            notes.push((s.date, note));
        }
        notes.sort_by_key(|(date, _)| *date);
        notes.into_iter().map(|(_, note)| note).collect()
    }

    /// Settle a missed session against the plan.
    ///
    /// Goes through the calendar's shared action so the toast, the logging and
    /// the reload read the same here as they do on the week list and in the day
    /// detail dialog. Only one direction from this card: the way back lives
    /// beside the session on the calendar, where the rider can see the day.
    fn set_done(self: &Rc<Self>, entry_id: i64, done: bool) {
        let card = Rc::clone(self);
        // Strong, and deliberately so: this closure is held by the pending task
        // and dropped with it, never by a widget the card owns.
        let reload: Rc<dyn Fn()> = Rc::new(move || card.reload());

        crate::ui::pages::calendar::actions::set_session_done(
            self.pool.clone(),
            &self.rt_handle.clone(),
            entry_id,
            done,
            Rc::clone(&self.on_toast),
            reload,
            // The reload rebuilds the card's rows from the database.
            None,
        );
    }

    /// Put an eased session back to what the program originally asked for.
    fn undo(self: &Rc<Self>, entry_id: i64) {
        let pool = self.pool.clone();
        let card = Rc::clone(self);
        let on_toast = Rc::clone(&self.on_toast);

        crate::ui::spawn_to_main(
            &self.rt_handle.clone(),
            async move { db::revert_adjustment(&pool, entry_id).await },
            move |result| {
                match result {
                    Ok(true) => card.reload(),
                    // The entry was ridden or removed since the row was drawn.
                    // Reloading is still right — it makes the stale row go away.
                    Ok(false) => {
                        tracing::warn!("adjustment {entry_id} was no longer revertible");
                        on_toast(
                            adw::Toast::builder()
                                .title("That session has already been ridden")
                                .timeout(5)
                                .build(),
                        );
                        card.reload();
                    }
                    Err(e) => {
                        tracing::error!("reverting adjustment {entry_id}: {e}");
                        on_toast(
                            adw::Toast::builder()
                                .title("Could not put that session back")
                                .timeout(5)
                                .build(),
                        );
                    }
                };
            },
        );
    }
}

/// What an adjusted session was: where the plan started, and where one Undo
/// lands when that is somewhere else.
///
/// After a single adjustment those are the same workout, and the line says it
/// once.
///
/// Worded neutrally because the stored state does not record which way the
/// session moved — only the name it moved from. Now that the program can step a
/// session *up* as well as down, "Eased from" was wrong half the time it
/// mattered. Saying "changed from" costs the common case a little precision
/// and never states the opposite of what happened.
fn easing_subtitle(original: &str, previous_step: Option<&str>) -> String {
    match previous_step {
        Some(step) if step != original => format!("changed from {original}, then from {step}"),
        _ => format!("changed from {original}"),
    }
}

/// A short label for how long ago a date was, for the missed-session line.
fn days_ago(date: NaiveDate, today: NaiveDate) -> String {
    match (today - date).num_days() {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        n if n < 7 => format!("{n} days ago"),
        n if n < 14 => "a week ago".to_string(),
        n => format!("{} weeks ago", n / 7),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{date, program, session};
    use super::*;
    use crate::training::program::status;

    #[test]
    fn should_count_only_recent_missed_sessions_in_the_missed_row() {
        // The live case this release exists for: a program adopted with a start
        // date in the past carries sessions that were never rideable, and the
        // card used to count them forever.
        let today = date(2026, 8, 12);
        let sessions = vec![
            session(1, date(2026, 6, 16), false), // predates the program
            session(2, date(2026, 8, 5), false),
            session(3, date(2026, 8, 10), false),
        ];
        let state = status(&program(), &sessions, today);

        assert_eq!(state.missed.len(), 3, "the full history is still there");
        let said = PlanCard::missed_summary(&state, today).expect("two were missed recently");
        assert!(
            said.starts_with("You missed 2 sessions in the last fortnight, the latest 2 days ago."),
            "{said}"
        );
    }

    #[test]
    fn should_say_session_singular_when_only_one_was_missed_recently() {
        let today = date(2026, 8, 12);
        let sessions = vec![session(1, date(2026, 8, 10), false)];
        let state = status(&program(), &sessions, today);

        let said = PlanCard::missed_summary(&state, today).expect("one was missed");
        assert!(
            said.starts_with("You missed a session 2 days ago."),
            "{said}"
        );
        // A rider who has missed sessions must be told the plan is not
        // silently adding them back somewhere.
        assert!(said.contains("not made up"), "{said}");
    }

    #[test]
    fn should_not_claim_missed_work_when_the_last_miss_was_a_month_ago() {
        let today = date(2026, 8, 12);
        let sessions = vec![
            session(1, date(2026, 7, 12), false), // a month ago
            session(2, date(2026, 8, 14), false), // still to come
        ];
        let state = status(&program(), &sessions, today);
        assert!(PlanCard::missed_summary(&state, today).is_none());
    }

    #[test]
    fn should_phrase_how_long_ago_a_session_was() {
        let today = date(2026, 8, 12);
        assert_eq!(days_ago(today, today), "today");
        assert_eq!(days_ago(date(2026, 8, 11), today), "yesterday");
        assert_eq!(days_ago(date(2026, 8, 9), today), "3 days ago");
        assert_eq!(days_ago(date(2026, 8, 6), today), "6 days ago");
        assert_eq!(days_ago(date(2026, 8, 5), today), "a week ago");
        assert_eq!(days_ago(date(2026, 7, 30), today), "a week ago");
        assert_eq!(days_ago(date(2026, 7, 29), today), "2 weeks ago");
    }

    #[test]
    fn should_name_the_step_below_in_the_badge_line() {
        assert_eq!(
            easing_subtitle("Endurance 60", Some("Recovery Ride")),
            "changed from Endurance 60, then from Recovery Ride"
        );
    }

    #[test]
    fn should_say_the_workout_once_when_one_press_goes_home() {
        assert_eq!(
            easing_subtitle("Endurance 60", Some("Endurance 60")),
            "changed from Endurance 60"
        );
        assert_eq!(
            easing_subtitle("Endurance 60", None),
            "changed from Endurance 60"
        );
    }
}
