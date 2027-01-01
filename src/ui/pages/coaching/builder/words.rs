//! The builder's questions in the rider's words, and the answers in a line.

use chrono::{Datelike, Duration, NaiveDate, Weekday};

use crate::data::training_profile::{
    Approach, BackToBack, Experience, Goal, Length, Recovery, TrainingProfile,
};
use crate::training::plan_outline::{OutlineWeek, WeekKind};

/// An option's name, and the one line saying when to pick it.
pub type Choice = (&'static str, &'static str);

pub fn goal(goal: Goal) -> Choice {
    match goal {
        Goal::ClimbingEvent => (
            "Climbing event or hilly gran fondo",
            "Long climbs decide the day",
        ),
        Goal::LongEvent => (
            "Long flat or rolling event",
            "A sportive or gran fondo where endurance matters most",
        ),
        Goal::Racing => ("Racing", "Road races or criteriums with surges and sprints"),
        Goal::TimeTrial => (
            "Time trial or triathlon",
            "Steady, hard power for the whole distance",
        ),
        Goal::GetFaster => ("Get faster, no event", "Raise your FTP"),
        Goal::Fitness => (
            "General fitness, no event",
            "Stay fit and healthy, without chasing numbers",
        ),
    }
}

pub fn length(length: Length) -> Choice {
    match length {
        Length::FourWeeks => ("4 weeks", "A short block to try a plan"),
        Length::EightWeeks => ("8 weeks", "Time for two blocks of build and recovery"),
        Length::TwelveWeeks => ("12 weeks", "For a bigger change"),
        Length::Rolling => (
            "Keep rolling, 8 weeks at a time",
            "When they run out, you start the next block",
        ),
    }
}

pub fn approach(approach: Approach) -> Choice {
    match approach {
        Approach::CoachChooses => ("Let the coach choose", "Picked to suit your goal"),
        Approach::Polarised => (
            "Polarised",
            "Mostly easy, some very hard, almost nothing in between",
        ),
        Approach::Pyramidal => (
            "Pyramidal",
            "Mostly easy, some tempo and sweet spot, a little very hard",
        ),
        Approach::SweetSpot => (
            "Sweet spot and threshold",
            "For short weeks: most rides are hard but controlled",
        ),
    }
}

pub fn recovery(recovery: Recovery) -> Choice {
    match recovery {
        Recovery::NextDay => ("Fresh again", "Ready for another session"),
        Recovery::OneEasyDay => ("I need one easy day", "Then I am ready again"),
        Recovery::TwoPlusEasyDays => (
            "I need two or more easy days",
            "Gives a recovery week every third week",
        ),
        Recovery::NotSure => ("Not sure", "The coach decides"),
    }
}

pub fn back_to_back(b: BackToBack) -> Choice {
    match b {
        BackToBack::Fine => ("Fine", "Two hard days in a row suit me"),
        BackToBack::Avoid => ("Avoid them", "Always an easy day between hard ones"),
        BackToBack::NotSure => ("Not sure", "The coach decides"),
    }
}

pub fn experience(experience: Experience) -> Choice {
    match experience {
        Experience::New => ("Under a year", "Gives a recovery week every third week"),
        Experience::OneToThree => ("One to three years", "Used to following a plan"),
        Experience::ThreePlus => ("Over three years", "Experienced with structured training"),
    }
}

/// The short names of the training days: "Mon, Wed, Fri".
fn days_text(days: &[Weekday]) -> String {
    days.iter()
        .map(|d| match d {
            Weekday::Mon => "Mon",
            Weekday::Tue => "Tue",
            Weekday::Wed => "Wed",
            Weekday::Thu => "Thu",
            Weekday::Fri => "Fri",
            Weekday::Sat => "Sat",
            Weekday::Sun => "Sun",
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The saved answers for the plan page's list: the goal, and the rest under it.
pub fn summary(profile: &TrainingProfile) -> (String, String) {
    let mut parts = vec![
        match profile.event_date.filter(|_| profile.goal.has_event()) {
            Some(date) => date.format("%A %-d %B %Y").to_string(),
            None if profile.length == Length::Rolling => "Keep rolling".to_string(),
            None => length(profile.length).0.to_string(),
        },
    ];
    parts.push(days_text(&profile.training_days));
    if profile.approach != Approach::CoachChooses {
        parts.push(approach(profile.approach).0.to_string());
    }
    parts.push(format!(
        "{} of structured training",
        experience(profile.experience).0
    ));
    (
        goal(profile.goal).0.to_string(),
        format!("{}.", parts.join(". ")),
    )
}

/// The Mondays a plan may start on: today's, if today is one, and the next
/// seven weeks. Never a day gone by, whose sessions would open as missed.
pub fn start_mondays(today: NaiveDate) -> [NaiveDate; 8] {
    let ahead = (7 - today.weekday().num_days_from_monday()) % 7;
    std::array::from_fn(|i| today + Duration::days(i64::from(ahead) + 7 * i as i64))
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The outline's heading and the sentence under it.
pub fn outline(weeks: &[OutlineWeek], rolling: bool) -> (String, String) {
    let rides: usize = weeks.iter().map(OutlineWeek::rides).sum();
    let title = format!(
        "{}, {}",
        count(weeks.len(), "week", "weeks"),
        count(rides, "ride", "rides")
    );
    let of = |kinds: &[WeekKind]| weeks.iter().filter(|w| kinds.contains(&w.kind)).count();
    let parts: Vec<String> = [
        (of(&[WeekKind::Build]), "build week", "build weeks"),
        (of(&[WeekKind::Recovery]), "recovery week", "recovery weeks"),
        (of(&[WeekKind::TimeOff]), "week off", "weeks off"),
        (
            of(&[WeekKind::Taper, WeekKind::Event]),
            "week of taper",
            "weeks of taper",
        ),
    ]
    .into_iter()
    .filter(|(n, _, _)| *n > 0)
    .map(|(n, one, many)| count(n, one, many))
    .collect();
    let mut text = match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    };
    text.push('.');
    if rolling {
        text.push_str(" When they run out, you can start the next block.");
    }
    (title, text)
}

/// A week's kind as the outline names it. A build week is the ordinary one and
/// goes without.
pub fn week_kind(kind: WeekKind) -> &'static str {
    match kind {
        WeekKind::Build => "",
        WeekKind::Recovery => "Recovery",
        WeekKind::TimeOff => "Time off",
        WeekKind::Taper => "Taper",
        WeekKind::Event => "Event",
    }
}

/// One week of the outline, for a screen reader.
pub fn week_said(week: &OutlineWeek) -> String {
    let kind = match week.kind {
        WeekKind::Build => "build",
        WeekKind::Recovery => "recovery",
        WeekKind::TimeOff => "time off",
        WeekKind::Taper => "taper",
        WeekKind::Event => "event week",
    };
    format!(
        "Week {}, {}, {kind}, {}",
        week.number,
        week.monday.format("%-d %B"),
        count(week.rides(), "ride", "rides")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("hardcoded valid date")
    }

    #[test]
    fn should_sum_up_a_plan_without_an_event() {
        let profile = TrainingProfile {
            length: Length::Rolling,
            experience: Experience::ThreePlus,
            // Left over from an earlier goal, and not to be mentioned.
            event_date: Some(date(2027, 3, 14)),
            ..TrainingProfile::default()
        };
        assert_eq!(
            summary(&profile),
            (
                "Get faster, no event".to_string(),
                "Keep rolling. Mon, Wed, Fri. Over three years of structured training.".to_string()
            )
        );
    }

    #[test]
    fn should_sum_up_an_event_with_its_date_and_approach() {
        let profile = TrainingProfile {
            goal: Goal::Racing,
            event_date: Some(date(2027, 3, 14)),
            approach: Approach::Polarised,
            training_days: vec![Weekday::Sat],
            ..TrainingProfile::default()
        };
        assert_eq!(
            summary(&profile).1,
            "Sunday 14 March 2027. Sat. Polarised. One to three years of structured training."
        );
    }

    #[test]
    fn should_offer_only_mondays_that_have_not_gone_by() {
        // Monday, Tuesday and Sunday.
        assert_eq!(start_mondays(date(2027, 1, 4))[0], date(2027, 1, 4));
        assert_eq!(start_mondays(date(2027, 1, 5))[0], date(2027, 1, 11));
        assert_eq!(start_mondays(date(2027, 1, 3))[0], date(2027, 1, 4));
        let mondays = start_mondays(date(2027, 1, 1));
        assert_eq!(mondays[7], date(2027, 2, 22));
        assert!(mondays.iter().all(|m| m.weekday() == Weekday::Mon));
    }

    fn outlined(profile: &TrainingProfile, off: &HashSet<NaiveDate>) -> (String, String) {
        let weeks = crate::training::plan_outline::outline(profile, date(2027, 1, 4), off)
            .expect("answers a plan can be built from");
        outline(&weeks, profile.length == Length::Rolling)
    }

    #[test]
    fn should_describe_the_outline() {
        let (title, text) = outlined(&TrainingProfile::default(), &HashSet::new());
        assert_eq!(title, "8 weeks, 24 rides");
        assert_eq!(text, "6 build weeks and 2 recovery weeks.");
        let rolling = TrainingProfile {
            length: Length::Rolling,
            ..TrainingProfile::default()
        };
        assert!(outlined(&rolling, &HashSet::new())
            .1
            .ends_with("the next block."));
    }

    #[test]
    fn should_describe_an_event_with_time_off_before_it() {
        // The agreed mockup's example: Saturday 20 March, away from 15 February.
        let profile = TrainingProfile {
            goal: Goal::ClimbingEvent,
            event_date: Some(date(2027, 3, 20)),
            training_days: vec![Weekday::Mon, Weekday::Wed, Weekday::Fri, Weekday::Sat],
            ..TrainingProfile::default()
        };
        let off = (15..22).map(|d| date(2027, 2, d)).collect();
        let (title, text) = outlined(&profile, &off);
        assert_eq!(title, "11 weeks, 39 rides");
        assert_eq!(
            text,
            "6 build weeks, 2 recovery weeks, 1 week off and 2 weeks of taper."
        );
    }
}
