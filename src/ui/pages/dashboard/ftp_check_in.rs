//! The FTP check-in: what the last four weeks of threshold work say about the
//! rider's FTP.
//!
//! Accept-only, like the ramp test's card (`ui/widgets/ftp_result.rs`): FTP is
//! the number every target, zone and load figure is scaled to, so it moves when
//! the rider presses the button and not before. The verdict is reached in
//! [`crate::training::ftp_detect::card`]; this only says what it found.

use adw::prelude::*;
use chrono::NaiveDate;
use std::rc::Rc;

use crate::training::ftp_detect::{
    CheckIn, Direction, FtpSuggestion, Snooze, Waiting, MIN_HARD_SECONDS, MIN_HARD_SESSIONS,
};

/// Said before the rider accepts: nothing has changed yet.
const OFFERED: &str = "From your threshold work over the last four weeks. Nothing has \
                       changed yet — accepting sets your FTP and records it in your history.";
/// Said once they have.
const ACCEPTED: &str = "Your FTP is updated, and this check-in is in your FTP history.";
/// Said over a verdict that leaves the number where it is.
const HOLDING: &str = "From your threshold work over the last four weeks.";

/// Said while there is no verdict yet.
const WAITING: &str = "Suggests a new FTP once your threshold work shows it should change.";

/// What the rider's answer does.
#[derive(Clone)]
pub struct Answers {
    /// Handed the new FTP; it is what actually changes anything.
    pub on_accept: Rc<dyn Fn(u32)>,
    /// Handed the snooze to store when the rider sets the check-in aside.
    pub on_snooze: Rc<dyn Fn(Snooze)>,
}

/// Open `check_in` over `parent`. `today` dates the snooze if the rider sets it aside.
pub fn open(
    parent: &impl IsA<gtk::Widget>,
    check_in: &CheckIn,
    current_ftp: u32,
    today: NaiveDate,
    answers: Answers,
) -> adw::Dialog {
    let content = super::dialog_content();
    content.append(&match check_in {
        CheckIn::Waiting(waiting) => build_waiting(waiting),
        CheckIn::Verdict(suggestion) => build(suggestion, current_ftp, today, None, answers),
        CheckIn::SetAside(suggestion, again) => {
            build(suggestion, current_ftp, today, Some(*again), answers)
        }
    });
    let dialog = super::dialog("FTP Check-in", &content, None);
    dialog.present(Some(parent));
    dialog
}

/// The row on the page: a line that says where the check-in stands, and whether it asks the
/// rider to decide something.
pub fn summary(check_in: &CheckIn, current_ftp: u32) -> (String, bool) {
    match check_in {
        CheckIn::Verdict(s) => (verdict_line(s, current_ftp), offers_change(s.direction)),
        CheckIn::SetAside(s, again) => {
            let verdict = verdict_line(s, current_ftp);
            let stop = if verdict.ends_with('.') { "" } else { "." };
            (format!("{verdict}{stop} {}", again_on(*again)), false)
        }
        CheckIn::Waiting(w) => {
            let rows = waiting_rows(w);
            let line = match (w.hard_rides < MIN_HARD_SESSIONS, rows.first()) {
                (true, Some((title, _))) => format!("{title} in the last four weeks"),
                (false, Some((title, _))) => title.clone(),
                (_, None) => WAITING.to_string(),
            };
            (line, false)
        }
    }
}

/// The verdict on one line.
fn verdict_line(suggestion: &FtpSuggestion, current_ftp: u32) -> String {
    if offers_change(suggestion.direction) {
        let change = change_sentence(suggestion, current_ftp);
        format!("Suggests {} W. {change}", suggestion.new_ftp)
    } else {
        headline(suggestion)
    }
}

/// When a verdict that was set aside asks again.
fn again_on(day: NaiveDate) -> String {
    format!("Check in again on {}.", day.format("%-d %B"))
}

/// The card while the check-in has nothing to suggest: what it waits for.
fn build_waiting(waiting: &Waiting) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .description(WAITING)
        .build();
    for (title, subtitle) in waiting_rows(waiting) {
        group.add(
            &adw::ActionRow::builder()
                .title(title)
                .subtitle(subtitle)
                .title_lines(0)
                .subtitle_lines(0)
                .use_markup(false)
                .build(),
        );
    }
    group
}

/// What the check-in waits for, a title and a sentence each: the hard rides
/// while there are too few, and the day an increase is possible again.
fn waiting_rows(waiting: &Waiting) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    if waiting.hard_rides < MIN_HARD_SESSIONS {
        rows.push((
            format!("{} of {MIN_HARD_SESSIONS} hard rides", waiting.hard_rides),
            format!(
                "In the last four weeks. A ride counts with at least {} minutes at a target of \
                 {} W or more.",
                MIN_HARD_SECONDS / 60,
                waiting.hard_watts
            ),
        ));
    }
    if let Some(day) = waiting.next_increase {
        rows.push((
            format!("Next increase possible from {}", day.format("%-d %B")),
            "Your FTP changed recently, and a new one needs three weeks to settle.".to_string(),
        ));
    }
    rows
}

/// The verdict and its reasons. `again` is the day it asks again when the rider has set it
/// aside, and then there is nothing left to set aside.
fn build(
    suggestion: &FtpSuggestion,
    current_ftp: u32,
    today: NaiveDate,
    again: Option<NaiveDate>,
    Answers {
        on_accept,
        on_snooze,
    }: Answers,
) -> adw::PreferencesGroup {
    let moves = offers_change(suggestion.direction);
    let group = adw::PreferencesGroup::builder()
        .description(if moves { OFFERED } else { HOLDING })
        .build();
    if let Some(day) = again {
        group.set_description(Some(&format!("{HOLDING} {}", again_on(day))));
    }

    group.add(
        &adw::ActionRow::builder()
            .title(headline(suggestion))
            .subtitle(change_sentence(suggestion, current_ftp))
            .title_lines(0)
            .subtitle_lines(0)
            .use_markup(false)
            .build(),
    );
    for line in &suggestion.evidence {
        group.add(
            &adw::ActionRow::builder()
                .title(line.as_str())
                .title_lines(0)
                .use_markup(false)
                .css_classes(["property"])
                .build(),
        );
    }

    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk::Align::End)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();

    let actions = adw::PreferencesRow::builder()
        .activatable(false)
        .focusable(false)
        .child(&buttons)
        .build();

    // "Not Now" on a change, "Got It" on a hold: either way it stops asking
    // for two weeks, and asks sooner only if the verdict turns.
    let snooze_btn = gtk::Button::builder()
        .label(snooze_label(suggestion.direction))
        .css_classes(["pill"])
        .tooltip_text("Set this aside for two weeks")
        .build();
    let direction = suggestion.direction;
    let on_snooze_accept = Rc::clone(&on_snooze);
    snooze_btn.connect_clicked(move |button| {
        on_snooze(Snooze::starting(today, direction));
        let dialog = button
            .ancestor(adw::Dialog::static_type())
            .and_downcast::<adw::Dialog>();
        if let Some(dialog) = dialog {
            dialog.close();
        }
    });
    snooze_btn.set_visible(again.is_none());
    buttons.append(&snooze_btn);

    if moves {
        let new_ftp = suggestion.new_ftp;
        let accept_btn = gtk::Button::builder()
            .label(format!("Set FTP to {new_ftp} W"))
            .css_classes(["suggested-action", "pill"])
            .tooltip_text("Use this as your FTP from now on")
            .build();
        // Updated in place rather than rebuilt: the handler runs on a widget
        // this group owns (CLAUDE.md §2.4).
        accept_btn.connect_clicked(glib::clone!(
            #[weak]
            group,
            #[weak]
            actions,
            move |_| {
                actions.set_visible(false);
                group.set_description(Some(ACCEPTED));
                on_accept(new_ftp);
                // The change starts the cooldown, and a card saying "looks
                // right" the next time the page loads would tell the rider
                // nothing. A drop still comes through: it points the other way.
                on_snooze_accept(Snooze::starting(today, Direction::Hold));
            }
        ));
        buttons.append(&accept_btn);
    }
    actions.set_visible(moves || again.is_none());
    group.add(&actions);
    group
}

/// Whether the card offers to set a new FTP. A hold offers only "Got It": a
/// button that sets FTP to the number it already is would do nothing.
fn offers_change(direction: Direction) -> bool {
    direction != Direction::Hold
}

/// "Not Now" on a change, "Got It" on a hold.
fn snooze_label(direction: Direction) -> &'static str {
    if offers_change(direction) {
        "Not Now"
    } else {
        "Got It"
    }
}

/// The number, and whether it is a change.
fn headline(suggestion: &FtpSuggestion) -> String {
    match suggestion.direction {
        Direction::Hold => format!("FTP {} W looks right", suggestion.new_ftp),
        Direction::Up | Direction::Down => format!("FTP {} W", suggestion.new_ftp),
    }
}

fn change_sentence(suggestion: &FtpSuggestion, current_ftp: u32) -> String {
    match suggestion.direction {
        Direction::Hold => "No change suggested.".to_string(),
        Direction::Up => format!(
            "Up {}% from {current_ftp} W.",
            percent(suggestion.delta_pct)
        ),
        Direction::Down => format!(
            "Down {}% from {current_ftp} W.",
            percent(suggestion.delta_pct)
        ),
    }
}

/// A change as the rider reads it: "3", or "4.5" when it is not whole. Never
/// signed — the sentence says which way.
fn percent(delta_pct: f32) -> String {
    let tenths = (delta_pct.abs() * 10.0).round() as u32;
    if tenths.is_multiple_of(10) {
        format!("{}", tenths / 10)
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggestion(new_ftp: u32, delta_pct: f32, direction: Direction) -> FtpSuggestion {
        FtpSuggestion {
            new_ftp,
            delta_pct,
            direction,
            evidence: vec![],
        }
    }

    #[test]
    fn should_say_only_what_is_still_being_waited_for() {
        let day = NaiveDate::from_ymd_opt(2027, 1, 7);
        let titles = |hard_rides, next_increase| -> Vec<String> {
            waiting_rows(&Waiting {
                hard_rides,
                hard_watts: 182,
                next_increase,
            })
            .into_iter()
            .map(|(title, _)| title)
            .collect()
        };
        assert_eq!(titles(2, None), ["2 of 3 hard rides"]);
        assert_eq!(
            titles(0, day),
            ["0 of 3 hard rides", "Next increase possible from 7 January"]
        );
        assert_eq!(titles(3, day), ["Next increase possible from 7 January"]);
    }

    #[test]
    fn should_ask_for_a_decision_only_when_the_number_moves() {
        let up = CheckIn::Verdict(suggestion(206, 3.0, Direction::Up));
        assert_eq!(
            summary(&up, 200),
            ("Suggests 206 W. Up 3% from 200 W.".into(), true)
        );
        let hold = CheckIn::Verdict(suggestion(200, 0.0, Direction::Hold));
        assert_eq!(summary(&hold, 200), ("FTP 200 W looks right".into(), false));
        // Set aside, it says when it asks again and asks for nothing now.
        let day = NaiveDate::from_ymd_opt(2027, 1, 10).expect("hardcoded valid date");
        let aside = |s| summary(&CheckIn::SetAside(s, day), 200);
        assert_eq!(
            aside(suggestion(200, 0.0, Direction::Hold)),
            (
                "FTP 200 W looks right. Check in again on 10 January.".into(),
                false
            )
        );
        assert_eq!(
            aside(suggestion(206, 3.0, Direction::Up)).0,
            "Suggests 206 W. Up 3% from 200 W. Check in again on 10 January."
        );
        let waiting = |hard_rides| {
            CheckIn::Waiting(Waiting {
                hard_rides,
                hard_watts: 182,
                next_increase: NaiveDate::from_ymd_opt(2027, 1, 7),
            })
        };
        assert_eq!(
            summary(&waiting(1), 200),
            ("1 of 3 hard rides in the last four weeks".into(), false)
        );
        assert_eq!(
            summary(&waiting(3), 200),
            ("Next increase possible from 7 January".into(), false)
        );
    }

    #[test]
    fn should_offer_a_new_ftp_only_when_the_number_moves() {
        assert!(offers_change(Direction::Up));
        assert!(offers_change(Direction::Down));
        assert!(!offers_change(Direction::Hold));
        assert_eq!(snooze_label(Direction::Up), "Not Now");
        assert_eq!(snooze_label(Direction::Down), "Not Now");
        assert_eq!(snooze_label(Direction::Hold), "Got It");
    }

    #[test]
    fn should_write_a_whole_change_without_a_decimal() {
        assert_eq!(percent(3.0), "3");
        assert_eq!(percent(-5.0), "5");
        assert_eq!(percent(0.0), "0");
    }

    #[test]
    fn should_keep_the_half_of_a_four_and_a_half_percent_drop() {
        // 200 → 191 W is −4.5 %. "{:.0}" rounds half to even and would say 4.
        assert_eq!(percent(-4.5), "4.5");
        assert_eq!(
            change_sentence(&suggestion(191, -4.5, Direction::Down), 200),
            "Down 4.5% from 200 W."
        );
    }

    #[test]
    fn should_round_float_noise_out_of_the_percentage() {
        // 206 W from 200 W is 3.0000038 % in f32.
        let delta = (206.0_f32 - 200.0) / 200.0 * 100.0;
        assert_eq!(percent(delta), "3");
        assert_eq!(percent(2.96), "3");
        assert_eq!(percent(2.94), "2.9");
    }

    #[test]
    fn should_say_which_way_the_number_moves() {
        assert_eq!(
            change_sentence(&suggestion(206, 3.0, Direction::Up), 200),
            "Up 3% from 200 W."
        );
        assert_eq!(headline(&suggestion(206, 3.0, Direction::Up)), "FTP 206 W");
    }

    #[test]
    fn should_say_the_number_is_right_on_a_hold() {
        let hold = suggestion(200, 0.0, Direction::Hold);
        assert_eq!(headline(&hold), "FTP 200 W looks right");
        assert!(!change_sentence(&hold, 200).contains('%'));
    }
}
