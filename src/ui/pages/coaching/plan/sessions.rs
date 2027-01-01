//! Single sessions on the card: the missed ones, and the ones already changed.

use adw::prelude::*;
use chrono::NaiveDate;
use std::rc::Rc;

use super::PlanCard;
use crate::data::db;
use crate::training::program::ProgramStatus;

/// How many missed sessions the card offers to close, at most.
///
/// The window in [`crate::training::program`] already keeps this to a fortnight;
/// this is the second bound, for the fortnight that went badly. The summary row
/// above them states the true count, so nothing is hidden — the rows are the
/// quick way to close the recent ones, not an inventory.
const MISSED_ROWS_SHOWN: usize = 5;

impl PlanCard {
    /// What to say about sessions the rider did not ride, or `None` when there
    /// is nothing to say.
    ///
    /// Reads [`ProgramStatus::missed_recent`], not `missed`: a program adopted
    /// with a start date in the past carries sessions that were never rideable,
    /// and a count including those can never come down however well the rider
    /// trains. Pure and separate from the row it fills so the wording — the most
    /// rider-visible sentence the card says — can be tested without GTK.
    pub(super) fn missed_summary(
        state: &ProgramStatus,
        today: NaiveDate,
    ) -> Option<(String, String)> {
        let last = state.missed_recent.last()?.date;
        let count = state.missed_recent.len();
        Some((
            format!(
                "{count} session{} missed in the last fortnight",
                if count == 1 { "" } else { "s" }
            ),
            // Saying so plainly, because the plan will not try to claw them
            // back and the rider should know that is deliberate.
            format!(
                "Most recently {} ({}). Missed sessions are not rescheduled — \
                 the plan carries on from here.",
                last.format("%-d %B"),
                days_ago(last, today)
            ),
        ))
    }

    /// The missed sessions themselves, each with a way to close it.
    ///
    /// Most of this rider's training happens outdoors, so a session the program
    /// calls missed was often ridden — just not here. Without these rows the
    /// card states a problem and offers no way out of it, and the count above
    /// stays wrong for a fortnight whatever the rider does.
    ///
    /// Most recent first, and capped: the summary row above carries the true
    /// count, so a bad fortnight does not push the adjustments off the card.
    pub(super) fn render_missed_sessions(self: &Rc<Self>, state: &ProgramStatus, today: NaiveDate) {
        for session in state.missed_recent.iter().rev().take(MISSED_ROWS_SHOWN) {
            let row = adw::ActionRow::builder()
                .title(format!(
                    "{}  {}",
                    session.date.format("%a %-d %b"),
                    session.workout_name
                ))
                .subtitle(days_ago(session.date, today))
                .build();
            let icon = gtk::Image::builder()
                .icon_name("media-playlist-consecutive-symbolic")
                .css_classes(["dim-label"])
                .build();
            icon.update_property(&[gtk::accessible::Property::Label("Not done yet")]);
            row.add_prefix(&icon);

            let done = gtk::Button::builder()
                .label("Mark Done")
                .css_classes(["flat"])
                .valign(gtk::Align::Center)
                .tooltip_text("Mark this session done without riding it here")
                .build();

            // Weak, not strong: this row is rebuilt on every reload, and a
            // strong capture would put the card inside a widget the card owns
            // (CLAUDE.md §2.4).
            let card = Rc::downgrade(self);
            let entry_id = session.entry_id;
            done.connect_clicked(move |_| {
                let Some(card) = card.upgrade() else { return };
                card.set_done(entry_id, true);
            });
            row.add_suffix(&done);

            self.add_row(row);
        }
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

    /// Upcoming sessions that have already been eased, each with a way back.
    ///
    /// An adjustment the rider cannot reverse is a change made to them rather
    /// than for them, and they are the one who knows whether yesterday's
    /// reading was a bad night or the start of something.
    pub(super) fn render_already_eased(self: &Rc<Self>, state: &ProgramStatus) {
        for session in state.upcoming.iter() {
            let Some(original) = session.adjusted_from.clone() else {
                continue;
            };

            let row = adw::ActionRow::builder()
                .title(format!(
                    "{}  {}",
                    session.date.format("%a %-d %b"),
                    session.workout_name
                ))
                .subtitle(easing_subtitle(
                    &original,
                    session.previous_step_name.as_deref(),
                ))
                .build();
            row.add_prefix(
                &gtk::Image::builder()
                    .icon_name("object-select-symbolic")
                    .css_classes(["success"])
                    .build(),
            );

            // One press, one rung. Where it lands is said in the subtitle, not
            // on the button: this row's title is already the session's own name
            // and date, and a button carrying a second workout name truncates.
            let back_to = session
                .previous_step_name
                .clone()
                .unwrap_or_else(|| original.clone());
            let undo = gtk::Button::builder()
                .label("Undo")
                .css_classes(["flat"])
                .valign(gtk::Align::Center)
                .tooltip_text(format!("Put {back_to} back on this day"))
                .build();

            // Weak, not strong: this row is rebuilt on every reload, and a
            // strong capture would put the card inside a widget the card owns
            // (CLAUDE.md §2.4).
            let card = Rc::downgrade(self);
            let entry_id = session.entry_id;
            undo.connect_clicked(move |_| {
                let Some(card) = card.upgrade() else { return };
                card.undo(entry_id);
            });
            row.add_suffix(&undo);

            self.add_row(row);
        }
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

/// The badge line for an adjusted session: where the plan started, and where
/// one Undo lands when that is somewhere else.
///
/// After a single adjustment those are the same workout, and the line says it
/// once.
///
/// Worded neutrally because the stored state does not record which way the
/// session moved — only the name it moved from. Now that the program can step a
/// session *up* as well as down, "Eased from" was wrong half the time it
/// mattered. Saying "Adjusted from" costs the common case a little precision
/// and never states the opposite of what happened.
fn easing_subtitle(original: &str, previous_step: Option<&str>) -> String {
    match previous_step {
        Some(step) if step != original => format!("Adjusted from {original} · back to {step}"),
        _ => format!("Adjusted from {original}"),
    }
}

/// A short label for how long ago a date was, for the missed-session line.
fn days_ago(date: NaiveDate, today: NaiveDate) -> String {
    match (today - date).num_days() {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        n if n < 7 => format!("{n} days ago"),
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
        let (title, subtitle) =
            PlanCard::missed_summary(&state, today).expect("two were missed recently");
        assert_eq!(title, "2 sessions missed in the last fortnight");
        assert!(subtitle.contains("Most recently 10 August (2 days ago)"));
    }

    #[test]
    fn should_say_session_singular_when_only_one_was_missed_recently() {
        let today = date(2026, 8, 12);
        let sessions = vec![session(1, date(2026, 8, 10), false)];
        let state = status(&program(), &sessions, today);

        let (title, _) = PlanCard::missed_summary(&state, today).expect("one was missed");
        assert_eq!(title, "1 session missed in the last fortnight");
    }

    #[test]
    fn should_not_claim_missed_work_when_the_last_miss_was_a_month_ago() {
        // The companion to `should_promise_not_to_claw_back_missed_work`, which
        // survives the window only because its miss is seven days back. Nothing
        // recent was missed here, so the card must say neither the missed row
        // nor the "you have missed sessions" verdict.
        let today = date(2026, 8, 12);
        let sessions = vec![
            session(1, date(2026, 7, 12), false), // a month ago
            session(2, date(2026, 8, 14), false), // still to come
        ];
        let state = status(&program(), &sessions, today);

        assert!(PlanCard::missed_summary(&state, today).is_none());
        let (_, subtitle) = PlanCard::nothing_to_change(&state);
        assert!(subtitle.contains("ride it as written"), "got: {subtitle}");
    }

    #[test]
    fn should_phrase_how_long_ago_a_session_was() {
        let today = date(2026, 8, 12);
        assert_eq!(days_ago(today, today), "today");
        assert_eq!(days_ago(date(2026, 8, 11), today), "yesterday");
        assert_eq!(days_ago(date(2026, 8, 9), today), "3 days ago");
        assert_eq!(days_ago(date(2026, 7, 29), today), "2 weeks ago");
    }

    #[test]
    fn should_name_the_step_below_in_the_badge_line() {
        assert_eq!(
            easing_subtitle("Endurance 60", Some("Recovery Ride")),
            "Adjusted from Endurance 60 · back to Recovery Ride"
        );
    }

    #[test]
    fn should_say_the_workout_once_when_one_press_goes_home() {
        assert_eq!(
            easing_subtitle("Endurance 60", Some("Endurance 60")),
            "Adjusted from Endurance 60"
        );
        assert_eq!(
            easing_subtitle("Endurance 60", None),
            "Adjusted from Endurance 60"
        );
    }
}
