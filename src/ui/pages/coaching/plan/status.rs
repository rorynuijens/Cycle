//! Where the plan stands, and the change the rules suggest to it.

use adw::prelude::*;
use chrono::NaiveDate;
use std::rc::Rc;

use super::PlanCard;
use crate::data::db;
use crate::training::fitness::TsbBand;
use crate::training::program::{Adjustment, Phase, ProgramStatus};

impl PlanCard {
    /// "Week 3 of 12 · Build", or the date the plan ran out.
    ///
    /// A finished program used to go on reporting "Week 15 of 15 · Build" for
    /// ever, because [`crate::training::program::week_of`] clamps into the
    /// span. The clamp is right — a past session does belong to the final week
    /// — so the end is said here instead of unpicking it there.
    pub(super) fn describe(state: &ProgramStatus, ends: NaiveDate) -> String {
        if state.over {
            return format!(
                "{} weeks · finished {}",
                state.total_weeks,
                ends.format("%-d %B")
            );
        }
        format!(
            "Week {} of {} · {}",
            state.week,
            state.total_weeks,
            state.phase.label()
        )
    }

    pub(super) fn render_progress(
        self: &Rc<Self>,
        state: &ProgramStatus,
        tsb: f64,
        today: NaiveDate,
    ) {
        let row = adw::ActionRow::builder()
            .title(format!(
                "{} of {} sessions completed",
                state.completed, state.planned
            ))
            .subtitle(format!(
                "Form {tsb:+.0} — {}",
                TsbBand::of(tsb).status_text()
            ))
            .build();
        self.add_row(row);

        if let Some((title, subtitle)) = Self::missed_summary(state, today) {
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(subtitle)
                .subtitle_lines(3)
                .build();
            row.add_prefix(
                &gtk::Image::builder()
                    .icon_name("dialog-warning-symbolic")
                    .css_classes(["warning"])
                    .build(),
            );
            self.add_row(row);
            self.render_missed_sessions(state, today);
        }
    }

    pub(super) fn render_adjustments(
        self: &Rc<Self>,
        adjustments: &[Adjustment],
        state: &ProgramStatus,
    ) {
        self.render_already_eased(state);

        if adjustments.is_empty() {
            let (title, subtitle) = Self::nothing_to_change(state);
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(subtitle)
                .subtitle_lines(3)
                .build();
            self.add_row(row);
            return;
        }

        for adj in adjustments {
            let row = adw::ActionRow::builder()
                .title(format!(
                    "{}  {} → {}",
                    adj.date.format("%a %-d %b"),
                    adj.from_name,
                    adj.to_name
                ))
                .subtitle(adj.reason.text())
                .subtitle_lines(3)
                .build();
            row.add_prefix(
                &gtk::Image::builder()
                    .icon_name("view-refresh-symbolic")
                    .css_classes(["accent"])
                    .build(),
            );
            self.add_row(row);
        }
    }

    /// What to say when the rules propose nothing — which is most weeks, and
    /// should read as a verdict rather than as an absence.
    pub(super) fn nothing_to_change(state: &ProgramStatus) -> (&'static str, String) {
        if state.phase == Phase::Recovery {
            return (
                "Recovery week — nothing to change",
                "This week is already the easy one. Ride it as written.".to_string(),
            );
        }
        if state.upcoming.is_empty() {
            return (
                "No sessions left to adjust",
                "Every planned session has been ridden or has passed.".to_string(),
            );
        }
        // The recent ones only: a rider being told "you have missed sessions"
        // about a fortnight they trained through would rightly ignore the card.
        if !state.missed_recent.is_empty() {
            return (
                "The plan still fits",
                "You have missed sessions, but your form says you can take the next \
                 one as planned. Nothing is being added to catch up."
                    .to_string(),
            );
        }
        (
            "The plan still fits",
            "Your form, sleep and recent sessions all say to ride it as written.".to_string(),
        )
    }

    pub(super) fn connect_apply(self: &Rc<Self>) {
        let pool = self.pool.clone();
        let rt_handle = self.rt_handle.clone();
        let on_toast = Rc::clone(&self.on_toast);
        let card = Rc::clone(self);
        self.apply_btn.connect_clicked(move |_| {
            let adjustments = card.pending.borrow().clone();
            if adjustments.is_empty() {
                return;
            }

            let pool_write = pool.clone();
            let card_after = Rc::clone(&card);
            let on_toast = Rc::clone(&on_toast);

            crate::ui::spawn_to_main(
                &rt_handle,
                async move {
                    let mut applied = 0u32;
                    for adj in &adjustments {
                        match db::apply_adjustment(&pool_write, adj.entry_id, adj.to_workout_id)
                            .await
                        {
                            Ok(true) => applied += 1,
                            Ok(false) => tracing::warn!(
                                "adjustment to {} changed nothing — already ridden or gone",
                                adj.entry_id
                            ),
                            Err(e) => {
                                tracing::error!("applying adjustment to {}: {e}", adj.entry_id)
                            }
                        }
                    }
                    (applied, adjustments.len() as u32)
                },
                move |(applied, total)| {
                    let msg = if applied == total {
                        format!(
                            "{applied} session{} adjusted",
                            if applied == 1 { "" } else { "s" }
                        )
                    } else {
                        format!("{applied} of {total} adjusted — see the log")
                    };
                    on_toast(adw::Toast::builder().title(msg).timeout(5).build());
                    card_after.reload();
                },
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{date, program, session};
    use super::*;
    use crate::training::program::{last_day, status};
    use chrono::Duration as CDuration;

    #[test]
    fn should_describe_the_week_and_phase() {
        let state = status(&program(), &[], date(2026, 8, 12));
        let ends = last_day(&program());
        assert_eq!(PlanCard::describe(&state, ends), "Week 2 of 12 · Build");
    }

    #[test]
    fn should_name_a_recovery_week_in_the_description() {
        let state = status(&program(), &[], date(2026, 8, 26));
        let ends = last_day(&program());
        assert_eq!(PlanCard::describe(&state, ends), "Week 4 of 12 · Recovery");
    }

    #[test]
    fn should_say_the_plan_has_finished_instead_of_freezing_on_the_final_week() {
        // The bug this release exists for: a program the rider has run past
        // used to describe itself as "Week 12 of 12" for ever.
        let ends = last_day(&program());
        let state = status(&program(), &[], ends + CDuration::days(1));
        assert!(state.over);
        assert_eq!(
            PlanCard::describe(&state, ends),
            "12 weeks · finished 25 October"
        );
    }

    #[test]
    fn should_explain_a_recovery_week_rather_than_showing_nothing() {
        let state = status(&program(), &[], date(2026, 8, 26));
        let (title, _) = PlanCard::nothing_to_change(&state);
        assert_eq!(title, "Recovery week — nothing to change");
    }

    #[test]
    fn should_say_the_plan_fits_when_there_is_work_left_and_no_reason_to_change() {
        let sessions = vec![session(1, date(2026, 8, 14), false)];
        let state = status(&program(), &sessions, date(2026, 8, 12));
        let (title, _) = PlanCard::nothing_to_change(&state);
        assert_eq!(title, "The plan still fits");
    }

    #[test]
    fn should_say_so_when_the_plan_has_run_out() {
        let sessions = vec![session(1, date(2026, 8, 5), true)];
        let state = status(&program(), &sessions, date(2026, 8, 12));
        let (title, _) = PlanCard::nothing_to_change(&state);
        assert_eq!(title, "No sessions left to adjust");
    }

    #[test]
    fn should_promise_not_to_claw_back_missed_work() {
        // A rider who has missed sessions must be told the plan is not
        // silently adding them back somewhere.
        let sessions = vec![
            session(1, date(2026, 8, 5), false),
            session(2, date(2026, 8, 14), false),
        ];
        let state = status(&program(), &sessions, date(2026, 8, 12));
        let (_, subtitle) = PlanCard::nothing_to_change(&state);
        assert!(subtitle.contains("Nothing is being added to catch up"));
    }
}
