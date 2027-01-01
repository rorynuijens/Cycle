//! What the Plan page draws: a plan's weeks as they stand, and the shape of a
//! plan that has not been built yet.
//!
//! [`plan_weeks`] is the sheet, one row per week of the plan being followed.
//! [`outline`] is the builder's preview, drawn from the rider's answers alone.
//! It names no workouts, because the coach picks those.
//!
//! Nothing here decides anything about training. Which weeks recover comes from
//! [`Cycle`], whether a day is settled from [`PlannedSession::settled`], and the
//! length of a plan from [`TrainingProfile::weeks`]; this only lays them out.

// Nothing calls this until the sheet (step 6 of docs/PLAN_PAGE.md) and the
// builder (step 8) are built. Remove this line with the last of them.
#![cfg_attr(not(test), allow(dead_code))]

use std::collections::HashSet;

use chrono::{Datelike, Duration, NaiveDate};

use crate::data::training_profile::{TrainingProfile, ROLLING_WEEKS};
use crate::training::program::{week_of, Cycle, Phase, PlannedSession, Program};

/// The most weeks the sheet lays out. Far past any plan the app can build, so
/// only a damaged week count in the database ever meets it.
const MAX_WEEKS: u32 = 520;

/// Weeks of taper before an event, its own week included. The same two weeks
/// [`TrainingProfile::prompt_section`] asks the coach for.
const TAPER_WEEKS: u32 = 2;

// ── A plan being followed ─────────────────────────────────────────────────────

/// What became of one planned session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// The rider did it.
    Ridden,
    /// The rider trained that day, but not on this session.
    TrainedOtherwise,
    /// The day passed with no training on it.
    Missed,
    /// Still to come, today included.
    Planned,
}

impl SessionState {
    fn of(session: &PlannedSession, today: NaiveDate) -> Self {
        if session.completed {
            Self::Ridden
        } else if session.trained && session.date <= today {
            Self::TrainedOtherwise
        } else if session.date < today {
            Self::Missed
        } else {
            Self::Planned
        }
    }
}

/// One row of the sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanWeek {
    /// 1-based.
    pub number: u32,
    pub monday: NaiveDate,
    pub phase: Phase,
    /// Whether today falls in this week. No week is current before the plan
    /// starts or after it ends.
    pub current: bool,
    /// The TSS of its sessions, without the missed ones: a missed session is
    /// gone, and its load with it.
    pub load: f32,
    /// In the order they are ridden.
    pub sessions: Vec<(PlannedSession, SessionState)>,
}

/// Lay a plan out week by week, empty weeks included.
///
/// `sessions` must already know which days were trained
/// ([`crate::training::program::mark_trained`]). One that was moved to before
/// the plan or past its end goes in the nearest week, as [`week_of`] has it, so
/// that no session disappears from the page.
pub fn plan_weeks(
    program: &Program,
    sessions: &[PlannedSession],
    today: NaiveDate,
) -> Vec<PlanWeek> {
    let count = program.num_weeks.clamp(1, MAX_WEEKS);
    let mut weeks: Vec<PlanWeek> = (1..=count)
        .map(|number| {
            let monday = monday_of(program.start_monday, number);
            PlanWeek {
                number,
                monday,
                phase: program.cycle.phase(number),
                current: (0..7).contains(&(today - monday).num_days()),
                load: 0.0,
                sessions: Vec::new(),
            }
        })
        .collect();

    let mut ordered: Vec<&PlannedSession> = sessions.iter().collect();
    ordered.sort_by_key(|s| (s.date, s.entry_id));
    for session in ordered {
        let state = SessionState::of(session, today);
        let number = week_of(program, session.date).min(count);
        let week = &mut weeks[number as usize - 1];
        if state != SessionState::Missed {
            week.load += session.tss;
        }
        week.sessions.push((session.clone(), state));
    }
    weeks
}

// ── A plan not built yet ──────────────────────────────────────────────────────

/// What one day of the outline holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineDay {
    Rest,
    Ride,
    /// Time off, whether or not it is a training day.
    Away,
    Event,
}

/// What a week of the outline is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeekKind {
    Build,
    Recovery,
    /// Every training day of the week is time off.
    TimeOff,
    Taper,
    /// The event's own week, which is the last of the taper.
    Event,
}

/// One week of the outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineWeek {
    /// 1-based.
    pub number: u32,
    pub monday: NaiveDate,
    pub kind: WeekKind,
    /// Monday first.
    pub days: [OutlineDay; 7],
}

impl OutlineWeek {
    pub fn rides(&self) -> usize {
        self.days.iter().filter(|d| **d == OutlineDay::Ride).count()
    }
}

/// The shape the coach will be asked to fill, from the rider's answers.
///
/// `start_monday` is the first day of week 1. Errors, with a message for the
/// rider, when no plan can be built from the answers: no training days, or an
/// event that [`TrainingProfile::event_week`] refuses.
pub fn outline(
    profile: &TrainingProfile,
    start_monday: NaiveDate,
    time_off: &HashSet<NaiveDate>,
) -> anyhow::Result<Vec<OutlineWeek>> {
    anyhow::ensure!(
        !profile.training_days.is_empty(),
        "Choose at least one training day"
    );
    let count = profile.weeks(start_monday)?.unwrap_or(ROLLING_WEEKS);
    // An old date can sit behind a goal that has no event.
    let event = profile.event_date.filter(|_| profile.goal.has_event());
    let cycle = Cycle::new(profile.block_pattern().weeks());

    Ok((1..=count)
        .map(|number| {
            let monday = monday_of(start_monday, number);
            let days: [OutlineDay; 7] = std::array::from_fn(|i| {
                let date = monday + Duration::days(i as i64);
                outline_day(profile, date, event, time_off)
            });
            OutlineWeek {
                number,
                monday,
                kind: week_kind(&days, number, event.map(|_| count), cycle),
                days,
            }
        })
        .collect())
}

fn outline_day(
    profile: &TrainingProfile,
    date: NaiveDate,
    event: Option<NaiveDate>,
    time_off: &HashSet<NaiveDate>,
) -> OutlineDay {
    if event == Some(date) {
        OutlineDay::Event
    } else if time_off.contains(&date) {
        OutlineDay::Away
    } else if profile.training_days.contains(&date.weekday())
        // The coach is told to plan nothing after the event.
        && event.is_none_or(|event| date < event)
    {
        OutlineDay::Ride
    } else {
        OutlineDay::Rest
    }
}

/// The taper comes before everything else, and a week away before its phase.
fn week_kind(
    days: &[OutlineDay; 7],
    number: u32,
    event_week: Option<u32>,
    cycle: Cycle,
) -> WeekKind {
    if let Some(event_week) = event_week {
        if number == event_week {
            return WeekKind::Event;
        }
        if number + TAPER_WEEKS > event_week {
            return WeekKind::Taper;
        }
    }
    // Every week before the event has a training day, so one without a ride
    // lost them all to time off.
    if !days.contains(&OutlineDay::Ride) {
        return WeekKind::TimeOff;
    }
    match cycle.phase(number) {
        Phase::Build => WeekKind::Build,
        Phase::Recovery => WeekKind::Recovery,
    }
}

fn monday_of(start_monday: NaiveDate, week: u32) -> NaiveDate {
    start_monday + Duration::days((i64::from(week) - 1) * 7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::training_profile::{Experience, Goal, Length};
    use crate::data::workout::WorkoutCategory;
    use chrono::Weekday;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("hardcoded valid date")
    }

    /// Monday 4 January 2027.
    fn start() -> NaiveDate {
        date(2027, 1, 4)
    }

    fn day(offset: i64) -> NaiveDate {
        start() + Duration::days(offset)
    }

    fn program(num_weeks: u32) -> Program {
        Program {
            id: 1,
            start_monday: start(),
            num_weeks,
            training_days: "monday,wednesday,friday".into(),
            cycle: Cycle::default(),
        }
    }

    fn session(id: i64, date: NaiveDate, tss: f32) -> PlannedSession {
        PlannedSession {
            entry_id: id,
            date,
            workout_id: id,
            workout_name: format!("Session {id}"),
            category: WorkoutCategory::Endurance,
            tss,
            duration_secs: 3600,
            completed: false,
            trained: false,
            adjusted_from: None,
            previous_step_name: None,
        }
    }

    fn ids(week: &PlanWeek) -> Vec<i64> {
        week.sessions.iter().map(|(s, _)| s.entry_id).collect()
    }

    // ── plan_weeks ───────────────────────────────────────────────────────────

    #[test]
    fn should_split_weeks_between_sunday_and_monday() {
        let sessions = [
            session(3, day(7), 50.0),
            session(2, day(6), 40.0),
            session(1, day(0), 30.0),
        ];
        let weeks = plan_weeks(&program(2), &sessions, day(0));
        assert_eq!(ids(&weeks[0]), [1, 2]);
        assert_eq!(ids(&weeks[1]), [3]);
        assert_eq!((weeks[0].load, weeks[1].load), (70.0, 50.0));
        assert_eq!((weeks[0].monday, weeks[1].monday), (day(0), day(7)));
    }

    #[test]
    fn should_mark_only_the_week_that_holds_today() {
        let current = |today| -> Vec<u32> {
            plan_weeks(&program(3), &[], today)
                .iter()
                .filter(|w| w.current)
                .map(|w| w.number)
                .collect()
        };
        assert_eq!(current(day(6)), [1]);
        assert_eq!(current(day(7)), [2]);
        assert_eq!(current(day(20)), [3]);
        assert!(current(day(-1)).is_empty(), "the plan has not started");
        assert!(current(day(21)).is_empty(), "the plan has ended");
    }

    #[test]
    fn should_lay_out_every_week_of_a_short_and_a_long_plan() {
        assert_eq!(plan_weeks(&program(1), &[], day(0)).len(), 1);
        let long = plan_weeks(&program(96), &[], day(0));
        assert_eq!(long.len(), 96);
        assert_eq!(long[95].number, 96);
        assert_eq!(long[95].monday, day(95 * 7));
        assert_eq!(long[95].phase, Phase::Recovery);
        assert_eq!(long[94].phase, Phase::Build);
    }

    #[test]
    fn should_survive_a_damaged_week_count() {
        assert_eq!(plan_weeks(&program(0), &[], day(0)).len(), 1);
        let far = [session(1, day(7 * 600), 50.0)];
        let weeks = plan_weeks(&program(u32::MAX), &far, day(0));
        assert_eq!(weeks.len(), MAX_WEEKS as usize);
        assert_eq!(ids(&weeks[MAX_WEEKS as usize - 1]), [1]);
    }

    #[test]
    fn should_keep_a_week_with_no_sessions() {
        let sessions = [session(1, day(0), 50.0), session(2, day(14), 50.0)];
        let weeks = plan_weeks(&program(3), &sessions, day(0));
        assert!(weeks[1].sessions.is_empty());
        assert_eq!(weeks[1].load, 0.0);
    }

    #[test]
    fn should_follow_the_plan_s_own_cycle() {
        let phases = |cycle| -> Vec<u32> {
            plan_weeks(
                &Program {
                    cycle,
                    ..program(6)
                },
                &[],
                day(0),
            )
            .iter()
            .filter(|w| w.phase == Phase::Recovery)
            .map(|w| w.number)
            .collect()
        };
        assert_eq!(phases(Cycle::new(3)), [3, 6]);
        assert_eq!(phases(Cycle::default().opening_easy(true)), [1, 5]);
    }

    #[test]
    fn should_show_sessions_on_days_the_plan_does_not_train() {
        // Tuesday and Sunday, on a Monday, Wednesday and Friday plan.
        let sessions = [session(1, day(1), 50.0), session(2, day(6), 50.0)];
        let weeks = plan_weeks(&program(1), &sessions, day(0));
        assert_eq!(ids(&weeks[0]), [1, 2]);
    }

    #[test]
    fn should_keep_sessions_moved_outside_the_plan_in_the_nearest_week() {
        let sessions = [session(1, day(-3), 50.0), session(2, day(16), 50.0)];
        let weeks = plan_weeks(&program(2), &sessions, day(0));
        assert_eq!(ids(&weeks[0]), [1]);
        assert_eq!(ids(&weeks[1]), [2]);
    }

    #[test]
    fn should_say_what_became_of_each_session() {
        let today = day(4);
        let done = |completed, trained, s| PlannedSession {
            completed,
            trained,
            ..s
        };
        let sessions = [
            done(true, true, session(1, day(0), 10.0)),
            done(false, true, session(2, day(1), 20.0)),
            session(3, day(3), 40.0),
            session(4, today, 80.0),
            done(true, false, session(5, day(5), 160.0)),
            session(6, day(6), 320.0),
        ];
        let week = &plan_weeks(&program(1), &sessions, today)[0];
        let states: Vec<SessionState> = week.sessions.iter().map(|(_, s)| *s).collect();
        use SessionState::*;
        assert_eq!(
            states,
            [Ridden, TrainedOtherwise, Missed, Planned, Ridden, Planned]
        );
        assert_eq!(week.load, 590.0, "all but the missed 40");
    }

    // ── outline ──────────────────────────────────────────────────────────────

    /// Monday, Wednesday and Friday; eight weeks; three and one.
    fn profile() -> TrainingProfile {
        TrainingProfile::default()
    }

    fn with_event(date: NaiveDate) -> TrainingProfile {
        TrainingProfile {
            goal: Goal::ClimbingEvent,
            event_date: Some(date),
            ..profile()
        }
    }

    fn kinds(weeks: &[OutlineWeek]) -> Vec<WeekKind> {
        weeks.iter().map(|w| w.kind).collect()
    }

    fn drawn(profile: &TrainingProfile, away: &[NaiveDate]) -> Vec<OutlineWeek> {
        outline(profile, start(), &away.iter().copied().collect()).expect("an outline")
    }

    #[test]
    fn should_outline_the_training_days_and_recovery_weeks() {
        use OutlineDay::{Rest, Ride};
        use WeekKind::{Build, Recovery};
        let weeks = drawn(&profile(), &[]);
        assert_eq!(
            kinds(&weeks),
            [Build, Build, Build, Recovery, Build, Build, Build, Recovery]
        );
        for week in &weeks {
            assert_eq!(week.days, [Ride, Rest, Ride, Rest, Ride, Rest, Rest]);
            assert_eq!(week.rides(), 3);
        }
        assert_eq!((weeks[7].number, weeks[7].monday), (8, day(49)));
    }

    #[test]
    fn should_recover_every_third_week_for_a_new_rider() {
        let new = TrainingProfile {
            experience: Experience::New,
            length: Length::FourWeeks,
            ..profile()
        };
        use WeekKind::{Build, Recovery};
        assert_eq!(kinds(&drawn(&new, &[])), [Build, Build, Recovery, Build]);
    }

    #[test]
    fn should_outline_a_rolling_plan_at_the_length_it_is_built() {
        let rolling = TrainingProfile {
            length: Length::Rolling,
            ..profile()
        };
        assert_eq!(drawn(&rolling, &[]).len(), ROLLING_WEEKS as usize);
    }

    #[test]
    fn should_taper_into_the_event_and_stop_there() {
        use OutlineDay::{Event, Rest, Ride};
        // Thursday of week 5; the taper takes week 4, which would recover.
        let weeks = drawn(&with_event(day(31)), &[]);
        assert_eq!(
            kinds(&weeks),
            [
                WeekKind::Build,
                WeekKind::Build,
                WeekKind::Build,
                WeekKind::Taper,
                WeekKind::Event
            ]
        );
        assert_eq!(weeks[4].days, [Ride, Rest, Ride, Event, Rest, Rest, Rest]);
        assert_eq!(weeks[4].rides(), 2, "Friday is after the event");
    }

    #[test]
    fn should_taper_in_the_weeks_the_coach_is_told_to() {
        let profile = with_event(day(31));
        assert!(profile
            .prompt_section(start())
            .contains("Taper in weeks 4 and 5:"));
        let taper: Vec<u32> = drawn(&profile, &[])
            .iter()
            .filter(|w| matches!(w.kind, WeekKind::Taper | WeekKind::Event))
            .map(|w| w.number)
            .collect();
        assert_eq!(taper, [4, 5]);
    }

    #[test]
    fn should_still_call_it_the_event_week_when_the_event_is_on_its_monday() {
        let weeks = drawn(&with_event(day(28)), &[day(28)]);
        assert_eq!(weeks.len(), 5);
        assert_eq!(weeks[4].kind, WeekKind::Event);
        assert_eq!(weeks[4].rides(), 0);
        assert_eq!(weeks[4].days[0], OutlineDay::Event, "over the time off");
    }

    #[test]
    fn should_ignore_an_event_date_left_behind_by_another_goal() {
        let left = TrainingProfile {
            event_date: Some(day(10)),
            ..profile()
        };
        assert_eq!(drawn(&left, &[]), drawn(&profile(), &[]));
    }

    #[test]
    fn should_show_time_off_over_a_whole_week() {
        let away: Vec<NaiveDate> = (7..14).map(day).collect();
        let weeks = drawn(&profile(), &away);
        assert_eq!(weeks[1].days, [OutlineDay::Away; 7]);
        assert_eq!(weeks[1].kind, WeekKind::TimeOff);
        // The week off does not move the recovery week after it.
        assert_eq!(weeks[3].kind, WeekKind::Recovery);
        assert_eq!((weeks[0].rides(), weeks[2].rides()), (3, 3));
    }

    #[test]
    fn should_be_a_week_off_only_when_every_training_day_is_lost() {
        let weeks = drawn(&profile(), &[day(0), day(2), day(4), day(7), day(9)]);
        assert_eq!(weeks[0].kind, WeekKind::TimeOff);
        assert_eq!((weeks[1].kind, weeks[1].rides()), (WeekKind::Build, 1));
        // A free Tuesday off costs the week nothing.
        let weeks = drawn(&profile(), &[day(1)]);
        assert_eq!((weeks[0].kind, weeks[0].rides()), (WeekKind::Build, 3));
        assert_eq!(weeks[0].days[1], OutlineDay::Away);
    }

    #[test]
    fn should_refuse_answers_no_plan_can_be_built_from() {
        let none = HashSet::new();
        let no_days = TrainingProfile {
            training_days: Vec::<Weekday>::new(),
            ..profile()
        };
        assert!(outline(&no_days, start(), &none).is_err());
        assert!(outline(&with_event(day(13)), start(), &none).is_err());
        assert_eq!(drawn(&with_event(day(14)), &[]).len(), 3);
        assert_eq!(drawn(&with_event(day(363)), &[]).len(), 52);
        assert!(outline(&with_event(day(364)), start(), &none).is_err());
    }
}
