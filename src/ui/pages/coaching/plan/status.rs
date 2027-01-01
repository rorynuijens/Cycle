//! Where the plan stands, and the change the rules suggest to it.

use adw::prelude::*;
use chrono::NaiveDate;
use std::rc::Rc;

use super::super::sheet::picture;
use super::PlanCard;
use crate::data::{db, workout::Workout};
use crate::training::program::{Adjustment, Phase, PlannedSession, Program, ProgramStatus};

/// How wide the longer of the two workouts in a suggestion is drawn.
const PICTURE_WIDTH: u32 = 108;

/// The one change the rules suggest: what to ride instead, why, and both
/// workouts drawn on one scale.
pub(super) struct SuggestionCard {
    root: gtk::Box,
    day: gtk::Label,
    title: gtk::Label,
    why: gtk::Label,
    pictures: gtk::Box,
    pub(super) swap_btn: gtk::Button,
}

impl SuggestionCard {
    pub fn new() -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(18)
            .css_classes(["card", "plan-offer"])
            .visible(false)
            .build();
        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        let line = |classes: [&str; 2]| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .css_classes(classes)
                .build()
        };
        let day = line(["caption-heading", "accent"]);
        let title = line(["title-3", "plan-suggestion"]);
        let why = line(["dim-label", "body"]);
        words.append(&day);
        words.append(&title);
        words.append(&why);
        root.append(&words);
        let pictures = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .valign(gtk::Align::Center)
            .build();
        root.append(&pictures);
        let swap_btn = gtk::Button::builder()
            .label("Swap Session")
            .css_classes(["text-button", "suggested-action"])
            .valign(gtk::Align::Center)
            .build();
        root.append(&swap_btn);
        Self {
            root,
            day,
            title,
            why,
            pictures,
            swap_btn,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    fn show(&self, adj: &Adjustment, library: &[Workout], ftp_watts: u32) {
        self.day
            .set_label(&format!("Suggested for {}", adj.date.format("%A %-d %B")));
        self.title
            .set_label(&format!("Ride {} instead", adj.to_name));
        self.why.set_label(&adj.reason.text());
        self.swap_btn.set_tooltip_text(Some(&format!(
            "Ride {} in place of {}",
            adj.to_name, adj.from_name
        )));

        while let Some(old) = self.pictures.first_child() {
            self.pictures.remove(&old);
        }
        let find = |id: i64| library.iter().find(|w| w.id == id);
        let pair = find(adj.from_workout_id).zip(find(adj.to_workout_id));
        self.pictures.set_visible(pair.is_some());
        let Some((from, to)) = pair else { return };
        let longest = from.duration_secs.max(to.duration_secs).max(1);
        let drawn = |workout: &Workout, faded: bool| {
            let width =
                u64::from(PICTURE_WIDTH) * u64::from(workout.duration_secs) / u64::from(longest);
            let column = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(6)
                .build();
            column.append(&picture(workout, ftp_watts, width as i32, faded));
            let name = gtk::Label::builder()
                .label(&workout.name)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .width_chars(14)
                .max_width_chars(14)
                .tooltip_text(&workout.name)
                .css_classes(["caption"])
                .build();
            if faded {
                name.add_css_class("dim-label");
            }
            column.append(&name);
            column
        };
        self.pictures.append(&drawn(from, true));
        self.pictures.append(
            &gtk::Image::builder()
                .icon_name("go-next-symbolic")
                .css_classes(["dim-label"])
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build(),
        );
        self.pictures.append(&drawn(to, false));
    }
}

/// "All Eight Weeks", over the sheet.
pub(super) fn weeks_title(weeks: usize) -> String {
    const WORDS: [&str; 11] = [
        "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten", "Eleven", "Twelve",
    ];
    match weeks {
        0 | 1 => "The Week".to_string(),
        2 => "Both Weeks".to_string(),
        n => match WORDS.get(n - 2) {
            Some(word) => format!("All {word} Weeks"),
            None => format!("All {n} Weeks"),
        },
    }
}

impl PlanCard {
    /// "Week 3 of 12, build", or when the plan starts.
    fn describe(program: &Program, state: &ProgramStatus, today: NaiveDate) -> String {
        if today < program.start_monday {
            return format!("Starts {}", program.start_monday.format("%A %-d %B"));
        }
        format!(
            "Week {} of {}, {}",
            state.week,
            state.total_weeks,
            state.phase.label().to_lowercase()
        )
    }

    /// How far the rider has got, and where the plan ends.
    fn progress(state: &ProgramStatus, sessions: &[PlannedSession]) -> String {
        let Some(last) = sessions.iter().map(|s| s.date).max() else {
            return "This plan has no sessions.".to_string();
        };
        format!(
            "{} of {} session{} ridden. The last one is on {}.",
            state.completed,
            state.planned,
            if state.planned == 1 { "" } else { "s" },
            last.format("%A %-d %B")
        )
    }

    /// The face of a plan being followed.
    pub(super) fn render_status(
        &self,
        program: &Program,
        sessions: &[PlannedSession],
        state: &ProgramStatus,
        adjustments: &[Adjustment],
        today: NaiveDate,
    ) {
        self.title.set_label(&Self::describe(program, state, today));
        self.subtitle.set_label(&Self::progress(state, sessions));

        let mut remark: Vec<String> = Vec::new();
        remark.extend(Self::missed_summary(state, today));
        match adjustments.first() {
            Some(adj) => {
                let ftp = self.athlete.borrow().ftp_watts;
                self.suggestion.show(adj, &self.workouts, ftp);
            }
            None => remark.push(Self::nothing_to_change(state)),
        }
        self.remark.set_visible(!remark.is_empty());
        self.remark.set_label(&remark.join(" "));
    }

    /// What to say when the rules propose nothing — which is most weeks, and
    /// should read as a verdict rather than as an absence.
    fn nothing_to_change(state: &ProgramStatus) -> String {
        if state.phase == Phase::Recovery {
            return "This is the easy week. Ride it as written.".to_string();
        }
        if state.upcoming.is_empty() {
            return "Every planned session has been ridden or has passed.".to_string();
        }
        // The recent ones only: a rider being told "you have missed sessions"
        // about a fortnight they trained through would rightly ignore it.
        if !state.missed_recent.is_empty() {
            return "Your form says you can take the next one as planned.".to_string();
        }
        "The plan still fits: your form, sleep and recent sessions all say to ride it as written."
            .to_string()
    }

    pub(super) fn connect_apply(self: &Rc<Self>) {
        let pool = self.pool.clone();
        let rt_handle = self.rt_handle.clone();
        let on_toast = Rc::clone(&self.on_toast);
        // Weak: the card holds this button (CLAUDE.md §2.4).
        let card = Rc::downgrade(self);
        self.suggestion.swap_btn.connect_clicked(move |_| {
            let Some(card) = card.upgrade() else { return };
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
                    let msg = match (applied, total) {
                        (1, 1) => "Session swapped".to_string(),
                        (0, _) => "That session could not be changed".to_string(),
                        _ => format!("{applied} of {total} sessions swapped"),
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

    fn title(today: NaiveDate) -> String {
        PlanCard::describe(&program(), &status(&program(), &[], today), today)
    }

    #[test]
    fn should_describe_the_week_and_phase() {
        assert_eq!(title(date(2026, 8, 12)), "Week 2 of 12, build");
    }

    #[test]
    fn should_name_a_recovery_week_in_the_description() {
        assert_eq!(title(date(2026, 8, 26)), "Week 4 of 12, recovery");
    }

    #[test]
    fn should_say_when_a_plan_starts_until_it_has() {
        assert_eq!(title(date(2026, 8, 2)), "Starts Monday 3 August");
        assert_eq!(title(date(2026, 8, 3)), "Week 1 of 12, build");
    }

    #[test]
    fn should_call_a_plan_over_the_day_after_its_last_week() {
        // The bug 0.9.0 was for: a program the rider has run past used to
        // describe itself as "Week 12 of 12" for ever.
        let ends = last_day(&program());
        assert!(!status(&program(), &[], ends).over);
        assert!(status(&program(), &[], ends + CDuration::days(1)).over);
    }

    #[test]
    fn should_say_how_far_the_rider_has_got() {
        let today = date(2026, 8, 12);
        let sessions = [
            session(1, date(2026, 8, 5), true),
            session(2, date(2026, 8, 14), false),
        ];
        let said = |s: &[PlannedSession]| PlanCard::progress(&status(&program(), s, today), s);
        assert_eq!(
            said(&sessions),
            "1 of 2 sessions ridden. The last one is on Friday 14 August."
        );
        assert!(said(&sessions[..1]).starts_with("1 of 1 session ridden."));
        assert_eq!(said(&[]), "This plan has no sessions.");
    }

    #[test]
    fn should_count_the_weeks_in_words_while_they_are_few() {
        for (weeks, title) in [
            (1, "The Week"),
            (2, "Both Weeks"),
            (3, "All Three Weeks"),
            (8, "All Eight Weeks"),
            (12, "All Twelve Weeks"),
            (13, "All 13 Weeks"),
        ] {
            assert_eq!(weeks_title(weeks), title);
        }
    }

    #[test]
    fn should_explain_a_recovery_week_rather_than_showing_nothing() {
        let state = status(&program(), &[], date(2026, 8, 26));
        assert!(PlanCard::nothing_to_change(&state).contains("the easy week"));
    }

    #[test]
    fn should_say_the_plan_fits_when_there_is_work_left_and_no_reason_to_change() {
        let sessions = vec![session(1, date(2026, 8, 14), false)];
        let state = status(&program(), &sessions, date(2026, 8, 12));
        assert!(PlanCard::nothing_to_change(&state).starts_with("The plan still fits"));
    }

    #[test]
    fn should_say_so_when_the_plan_has_run_out() {
        let sessions = vec![session(1, date(2026, 8, 5), true)];
        let state = status(&program(), &sessions, date(2026, 8, 12));
        assert!(PlanCard::nothing_to_change(&state).starts_with("Every planned session"));
    }
}
