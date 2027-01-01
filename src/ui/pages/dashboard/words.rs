//! What the Dashboard says at the top: a headline, and one sentence of reason.
//!
//! The headline is the coach's when there is a brief for today. Without one it comes from
//! form and the recovery readings, and then nothing here is called the coach's.

use crate::training::analytics::{RecoverySignal, ADVERSE_DEVIATION_PCT};
use crate::training::fitness::TsbBand;
use crate::training::program::{CoachVerdict, Reason};
use crate::training::today::{Choice, Session, Source};
use crate::ui::markdown::strip_markdown;

/// What today's brief said, as far as the top of the page needs it.
#[derive(Clone, Copy)]
pub struct Word<'a> {
    pub verdict: CoachVerdict,
    /// Its paragraph on today's session, or on readiness when that is missing.
    pub why: Option<&'a str>,
}

/// The headline and the sentence under it. `form` is `None` before the first ride, `choice`
/// once today's session is done.
pub fn verdict(
    choice: Option<&Choice>,
    word: Option<Word>,
    form: Option<f64>,
    signals: &[RecoverySignal; 3],
) -> (&'static str, String) {
    let Some(choice) = choice else {
        return (
            "Done for today",
            "Your form counts every ride recorded so far.".into(),
        );
    };
    if choice.source == Source::TimeOff {
        return ("Time off", "Today is marked as time off.".into());
    }
    let coach = word.map(|w| {
        w.why.map(first_sentence).unwrap_or_else(|| {
            "The morning brief at the bottom of this page has the coach’s reasons.".into()
        })
    });
    if let Some(adjustment) = &choice.adjustment {
        let headline = match adjustment.reason {
            Reason::Primed { .. } => "Room for more today",
            _ => "Ride easier today",
        };
        // The brief's own sentence says more than "the brief said so".
        let reason = match (adjustment.reason, coach) {
            (Reason::CoachAdvised, Some(coach)) => coach,
            (reason, _) => reason.text(),
        };
        return (headline, reason);
    }
    if let (Some(word), Some(why)) = (word, coach) {
        let headline = match (word.verdict, choice.source) {
            (CoachVerdict::Rest, _) => "Rest today",
            (_, Source::RestDay) => "Rest day",
            (CoachVerdict::Ease, _) => "Ride easier today",
            (CoachVerdict::Proceed, Source::Planned) => "Proceed as planned",
            (CoachVerdict::Proceed, _) => "Ready to train",
        };
        return (headline, why);
    }
    if choice.source == Source::RestDay {
        return ("Rest day", "Your plan has nothing on today.".into());
    }
    from_the_numbers(form, signals)
}

/// The headline when the coach has said nothing today.
fn from_the_numbers(form: Option<f64>, signals: &[RecoverySignal; 3]) -> (&'static str, String) {
    let Some(form) = form else {
        return (
            "Ready for your first ride",
            "Form, fatigue and fitness start with it.".into(),
        );
    };
    let off = off_average(signals);
    let headline = match TsbBand::of(form) {
        TsbBand::High => "Rest first",
        TsbBand::Elevated => "Keep it easy",
        _ if off.is_some() => "Take care today",
        TsbBand::Normal => "Ready to train",
        TsbBand::Fresh => "Fresh and ready",
        TsbBand::VeryFresh => "Very fresh",
    };
    let reason = off.unwrap_or_else(|| {
        match TsbBand::of(form) {
            TsbBand::High => "You are carrying far more fatigue than fitness.",
            TsbBand::Elevated => "Your recent training still weighs on you.",
            TsbBand::Normal => "You carry the usual fatigue of regular training.",
            TsbBand::Fresh => "You are rested enough for a hard session.",
            TsbBand::VeryFresh => "You are well rested, and slowly losing fitness.",
        }
        .into()
    });
    (headline, reason)
}

/// The readings that point the wrong way, as a sentence; `None` when none does.
fn off_average(signals: &[RecoverySignal; 3]) -> Option<String> {
    let parts: Vec<String> = ["HRV", "resting heart rate", "sleep score"]
        .into_iter()
        .zip(signals)
        .filter_map(|(name, signal)| Some((name, signal.reading.as_ref()?)))
        .filter(|(_, r)| r.is_adverse(ADVERSE_DEVIATION_PCT))
        .map(|(name, r)| {
            let side = if r.deviation_pct > 0.0 {
                "above"
            } else {
                "below"
            };
            format!("{name} is {:.0}% {side}", r.deviation_pct.abs())
        })
        .collect();
    let (last, rest) = parts.split_last()?;
    let list = if rest.is_empty() {
        last.clone()
    } else {
        format!("{} and {last}", rest.join(", "))
    };
    Some(format!("Your {list} your average."))
}

/// How the day ends if the rider does `session`. `harder` is a harder session on offer beside
/// it: an eased day can still end very tired, and then what it saves has to be said.
pub fn tonight(session: &Session, form: f64, harder: Option<&str>) -> String {
    if matches!(session, Session::Rest) {
        return "Form now already counts today as a day without a ride.".into();
    }
    match (TsbBand::of(form), harder) {
        (TsbBand::VeryFresh, _) => "You would still be very fresh tonight.",
        (TsbBand::Fresh, _) => "You would still be fresh tonight.",
        (TsbBand::Normal, _) => "You would end the day in normal training fatigue.",
        (TsbBand::Elevated, _) => "You would end the day tired. Keep tomorrow easy.",
        (TsbBand::High, None) => "You would end the day very tired. Rest tomorrow.",
        (TsbBand::High, Some(harder)) => {
            return format!(
                "You would end the day very tired, but less than after {harder}. Rest tomorrow."
            )
        }
    }
    .into()
}

/// The first sentence of what the coach wrote, as plain text on one line.
fn first_sentence(text: &str) -> String {
    let plain = strip_markdown(text);
    let words: Vec<&str> = plain.split_whitespace().collect();
    // A full stop ends a word only at the end of a sentence: "5.2%" does not.
    let end = words
        .iter()
        .position(|w| w.ends_with(['.', '!', '?']))
        .map_or(words.len(), |i| i + 1);
    words[..end].join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::workout::Workout;
    use crate::training::analytics::SignalReading;
    use crate::training::program::Adjustment;
    use chrono::NaiveDate;

    fn signals(deviations: [f32; 3]) -> [RecoverySignal; 3] {
        let mut worse_above = [false, true, false].into_iter();
        deviations.map(|deviation_pct| RecoverySignal {
            latest: Some(50.0),
            reading: Some(SignalReading {
                label: "x",
                latest: 50.0,
                baseline: 50.0,
                deviation_pct,
                higher_is_worse: worse_above.next().unwrap_or_default(),
            }),
        })
    }

    fn choice(source: Source, reason: Option<Reason>) -> Choice {
        Choice {
            source,
            first: Session::Ride(Workout::sample_threshold()),
            compare: vec![],
            planned: None,
            adjustment: reason.map(|reason| Adjustment {
                entry_id: 1,
                date: NaiveDate::from_ymd_opt(2026, 8, 12).expect("hardcoded valid date"),
                from_workout_id: 1,
                from_name: "A".into(),
                to_workout_id: 2,
                to_name: "B".into(),
                reason,
            }),
        }
    }

    fn word(verdict: CoachVerdict) -> Option<Word<'static>> {
        Some(Word {
            verdict,
            why: Some("**Sweet spot** at 5.2% over. Then rest."),
        })
    }

    #[test]
    fn should_give_the_coachs_verdict_and_first_sentence() {
        let calm = signals([0.0; 3]);
        for (source, said, headline) in [
            (Source::Planned, CoachVerdict::Proceed, "Proceed as planned"),
            (Source::Coach, CoachVerdict::Proceed, "Ready to train"),
            (Source::Planned, CoachVerdict::Ease, "Ride easier today"),
            (Source::Coach, CoachVerdict::Rest, "Rest today"),
            (Source::RestDay, CoachVerdict::Proceed, "Rest day"),
        ] {
            assert_eq!(
                verdict(Some(&choice(source, None)), word(said), Some(0.0), &calm),
                (headline, "Sweet spot at 5.2% over.".to_string())
            );
        }
    }

    #[test]
    fn should_say_which_way_the_program_moved_the_session() {
        let calm = signals([0.0; 3]);
        let say = |reason, said| {
            verdict(
                Some(&choice(Source::Suggested, Some(reason))),
                said,
                Some(0.0),
                &calm,
            )
        };
        let primed = Reason::Primed { mornings: 3 };
        assert_eq!(
            say(primed, word(CoachVerdict::Proceed)),
            ("Room for more today", primed.text())
        );
        let tired = Reason::Fatigued { tsb: -20.0 };
        assert_eq!(
            say(tired, word(CoachVerdict::Ease)),
            ("Ride easier today", tired.text())
        );
        assert_eq!(
            say(Reason::CoachAdvised, word(CoachVerdict::Ease)).1,
            "Sweet spot at 5.2% over."
        );
    }

    #[test]
    fn should_never_name_the_coach_without_a_brief() {
        for source in [
            Source::Planned,
            Source::RestDay,
            Source::TimeOff,
            Source::NothingPlanned,
        ] {
            for form in [None, Some(-35.0), Some(-20.0), Some(0.0), Some(10.0)] {
                for readings in [signals([0.0; 3]), signals([-20.0, 9.0, 0.0])] {
                    let (headline, why) =
                        verdict(Some(&choice(source, None)), None, form, &readings);
                    let said = format!("{headline} {why}").to_lowercase();
                    assert!(!said.contains("coach") && !said.contains("brief"), "{said}");
                }
            }
        }
    }

    #[test]
    fn should_warn_of_poor_recovery_until_fatigue_says_more() {
        let poor = signals([-21.0, 8.0, 12.0]);
        let say = |form| {
            verdict(
                Some(&choice(Source::Planned, None)),
                None,
                Some(form),
                &poor,
            )
        };
        assert_eq!(
            say(10.0),
            (
                "Take care today",
                "Your HRV is 21% below and resting heart rate is 8% above your average.".into()
            )
        );
        assert_eq!(say(-30.0).0, "Rest first");
        assert_eq!(off_average(&signals([-4.9, 4.9, 20.0])), None);
    }

    #[test]
    fn should_close_the_day_when_nothing_is_left_to_choose() {
        let calm = signals([0.0; 3]);
        assert_eq!(
            verdict(None, word(CoachVerdict::Rest), Some(0.0), &calm).0,
            "Done for today"
        );
    }

    #[test]
    fn should_keep_a_sentence_without_an_end_whole() {
        assert_eq!(first_sentence("No\nfull stop"), "No full stop");
        assert_eq!(first_sentence(""), "");
    }

    #[test]
    fn should_say_what_an_eased_session_saves_when_the_day_still_ends_very_tired() {
        let ride = Session::Ride(Workout::sample_threshold());
        assert_eq!(
            tonight(&ride, -35.0, Some("Threshold 2x10")),
            "You would end the day very tired, but less than after Threshold 2x10. Rest tomorrow."
        );
        assert_eq!(
            tonight(&ride, -35.0, None),
            "You would end the day very tired. Rest tomorrow."
        );
        // Only worth saying of the worst band.
        assert_eq!(
            tonight(&ride, -20.0, Some("Threshold 2x10")),
            tonight(&ride, -20.0, None)
        );
    }
}
