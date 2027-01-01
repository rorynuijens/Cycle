//! What the Dashboard offers for today, and what it is set against.
//!
//! This decides nothing about training. The program picks the session, [`suggest`] moves it a
//! step, and the coach says whether and how hard; this puts their answers in order, so that
//! the page offers one session first and says whose idea it was.
//!
//! [`suggest`]: crate::training::program::suggest

use chrono::NaiveDate;

use crate::data::workout::{Workout, WorkoutCategory};
use crate::training::program::{is_hard, Adjustment, CoachVerdict, PlannedSession, ProgramStatus};

/// The length a comparison aims for when there is no session to match, in seconds.
const COMPARISON_SECS: u32 = 60 * 60;

/// Something the rider could do today.
#[derive(Debug, Clone)]
pub enum Session {
    Rest,
    Ride(Workout),
}

impl Session {
    /// The training load it would add to today.
    pub fn tss(&self) -> f32 {
        match self {
            Self::Rest => 0.0,
            Self::Ride(workout) => workout.tss,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Rest => "Rest",
            Self::Ride(workout) => &workout.name,
        }
    }
}

/// Whose idea the first session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The morning brief chose it, or chose rest.
    Coach,
    /// It is on the calendar.
    Planned,
    /// The program's own rules moved today's session a step.
    Suggested,
    /// The program has nothing on today.
    RestDay,
    TimeOff,
    /// No plan, and no word from the coach.
    NothingPlanned,
}

impl Choice {
    /// Today's own workout, when that is what button `index` stands for: 0 is the session
    /// offered first, and the comparisons follow.
    pub fn as_planned(&self, index: usize) -> Option<&Workout> {
        self.planned.as_ref().filter(|_| index == 1)
    }
}

impl Source {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Coach => "Coach’s pick",
            Self::Planned => "Planned today",
            Self::Suggested => "Suggested",
            Self::RestDay => "Rest day",
            Self::TimeOff => "Time off",
            Self::NothingPlanned => "Nothing planned",
        }
    }
}

/// The session to offer first, and what to compare it with.
#[derive(Debug, Clone)]
pub struct Choice {
    pub source: Source,
    pub first: Session,
    pub compare: Vec<Session>,
    /// Today's own workout, when `first` is something else. It leads `compare`, and the rider
    /// may still choose it.
    pub planned: Option<Workout>,
    /// The change to the program that riding `first` asks for. Always `Some` when `source`
    /// is [`Source::Suggested`], and never otherwise.
    pub adjustment: Option<Adjustment>,
}

/// What today's brief said. A brief from another day must not be passed on.
#[derive(Debug, Clone, Copy)]
pub struct Coach<'a> {
    pub verdict: CoachVerdict,
    /// The workout it named, found in the library.
    pub recommended: Option<&'a Workout>,
}

/// Everything today is decided from.
#[derive(Debug, Clone, Copy)]
pub struct Today<'a> {
    pub date: NaiveDate,
    /// The workout on today's calendar that is still to be ridden, whoever put it there.
    pub planned: Option<&'a Workout>,
    /// Everything on today's calendar has been ridden, and there was something.
    pub done: bool,
    pub time_off: bool,
    /// The running program, with what [`crate::training::program::suggest`] made of it.
    pub program: Option<(&'a ProgramStatus, &'a [Adjustment])>,
    pub coach: Option<Coach<'a>>,
    pub library: &'a [Workout],
}

/// The session to offer first today. `None` once today's session has been ridden: there is
/// nothing left to choose.
pub fn choose(today: &Today) -> Option<Choice> {
    if today.done {
        return None;
    }
    if today.time_off {
        return Some(just_rest(Source::TimeOff));
    }

    // A program that has run its course no longer owns the day.
    let program = today.program.filter(|(status, _)| !status.over);
    let session =
        program.and_then(|(status, _)| status.upcoming.iter().find(|s| s.date == today.date));
    // Other training on the day settles a program's session, as everywhere else.
    if session.is_some_and(PlannedSession::settled) {
        return None;
    }
    // The program's own session, before anything else that shares its day.
    let planned = session
        .and_then(|s| by_id(today, s.workout_id))
        .or(today.planned);

    let verdict = today.coach.map(|c| c.verdict).unwrap_or_default();
    if verdict == CoachVerdict::Rest {
        return Some(Choice {
            source: Source::Coach,
            first: Session::Rest,
            compare: ride(planned.or_else(|| easy(today.library, COMPARISON_SECS))),
            planned: planned.cloned(),
            adjustment: None,
        });
    }

    if let (Some((_, adjustments)), Some(session)) = (program, session) {
        let moved = adjustments
            .iter()
            .find(|a| a.entry_id == session.entry_id)
            .and_then(|a| Some((a, by_id(today, a.to_workout_id)?)));
        if let Some((adjustment, workout)) = moved {
            let mut compare = ride(planned);
            compare.push(Session::Rest);
            return Some(Choice {
                source: Source::Suggested,
                first: Session::Ride(workout.clone()),
                compare,
                planned: planned.cloned(),
                adjustment: Some(adjustment.clone()),
            });
        }
    }

    // Only without a program may the coach name a session of its own.
    let picked = today
        .coach
        .and_then(|c| c.recommended)
        .filter(|w| program.is_none() && planned.is_none_or(|p| p.id != w.id));
    if let Some(workout) = picked {
        let mut compare = ride(planned);
        compare.push(Session::Rest);
        if planned.is_none() {
            compare.extend(ride(contrast(today.library, workout)));
        }
        return Some(Choice {
            source: Source::Coach,
            first: Session::Ride(workout.clone()),
            compare,
            planned: planned.cloned(),
            adjustment: None,
        });
    }

    if let Some(workout) = planned {
        let mut compare = vec![Session::Rest];
        compare.extend(ride(contrast(today.library, workout)));
        return Some(Choice {
            source: Source::Planned,
            first: Session::Ride(workout.clone()),
            compare,
            planned: None,
            adjustment: None,
        });
    }

    if program.is_some() {
        return Some(just_rest(Source::RestDay));
    }
    let mut compare = ride(easy(today.library, COMPARISON_SECS));
    compare.extend(ride(hard(today.library, COMPARISON_SECS)));
    Some(Choice {
        source: Source::NothingPlanned,
        first: Session::Rest,
        compare,
        planned: None,
        adjustment: None,
    })
}

/// A day off, with nothing held up against it: the rider planned it that way.
fn just_rest(source: Source) -> Choice {
    Choice {
        source,
        first: Session::Rest,
        compare: Vec::new(),
        planned: None,
        adjustment: None,
    }
}

fn ride(workout: Option<&Workout>) -> Vec<Session> {
    workout.cloned().map(Session::Ride).into_iter().collect()
}

fn by_id<'a>(today: &Today<'a>, id: i64) -> Option<&'a Workout> {
    today
        .library
        .iter()
        .chain(today.planned)
        .find(|w| w.id == id)
}

/// A session clearly unlike `workout` and about as long: hard beside an easy one, easy beside
/// a hard one. Only to compare with, so unlike the program's rules it may jump several steps.
fn contrast<'a>(library: &'a [Workout], workout: &Workout) -> Option<&'a Workout> {
    if is_hard(workout.category) {
        easy(library, workout.duration_secs)
    } else {
        hard(library, workout.duration_secs)
    }
}

fn easy(library: &[Workout], secs: u32) -> Option<&Workout> {
    use WorkoutCategory::*;
    first_of(library, &[Endurance, Recovery], secs)
}

fn hard(library: &[Workout], secs: u32) -> Option<&Workout> {
    use WorkoutCategory::*;
    first_of(library, &[Threshold, Vo2Max, Anaerobic], secs)
}

/// The workout nearest `secs` long, of the first category that has one. Never the ramp test:
/// how long it lasts, and so what it costs, is not known beforehand.
fn first_of<'a>(
    library: &'a [Workout],
    categories: &[WorkoutCategory],
    secs: u32,
) -> Option<&'a Workout> {
    categories.iter().find_map(|&category| {
        library
            .iter()
            .filter(|w| w.category == category && !w.is_ramp_test())
            .min_by_key(|w| w.duration_secs.abs_diff(secs))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::workout::{Segment, RAMP_TEST_NAME};
    use crate::training::program::{self, Program, Reason};
    use WorkoutCategory::*;

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 8, 12).expect("hardcoded valid date")
    }

    fn workout(id: i64, name: &str, category: WorkoutCategory, minutes: u32) -> Workout {
        Workout {
            id,
            name: name.into(),
            description: String::new(),
            duration_secs: minutes * 60,
            tss: minutes as f32,
            category,
            segments: vec![Segment::steady(minutes * 60, 60.0, "Ride")],
        }
    }

    fn library() -> Vec<Workout> {
        vec![
            workout(1, "Spin", Recovery, 60),
            workout(2, "Long Easy", Endurance, 120),
            workout(3, "Easy", Endurance, 60),
            workout(4, "Tempo", Tempo, 60),
            workout(5, "Sweet Spot", SweetSpot, 60),
            workout(6, "Threshold", Threshold, 60),
            workout(7, "Long Threshold", Threshold, 120),
        ]
    }

    fn named<'a>(library: &'a [Workout], name: &str) -> &'a Workout {
        library
            .iter()
            .find(|w| w.name == name)
            .expect("in the library")
    }

    /// A program with `workout` on `date`, as the plan's own code would describe it.
    fn program_with(workout: &Workout, date: NaiveDate, trained: bool) -> ProgramStatus {
        let session = PlannedSession {
            entry_id: 70,
            date,
            workout_id: workout.id,
            workout_name: workout.name.clone(),
            category: workout.category,
            tss: workout.tss,
            duration_secs: workout.duration_secs,
            completed: false,
            trained,
            adjusted_from: None,
            previous_step_name: None,
        };
        let program = Program {
            id: 1,
            start_monday: day() - chrono::Days::new(2),
            num_weeks: 4,
            training_days: "monday,wednesday,friday".into(),
            cycle: crate::training::program::Cycle::default(),
        };
        program::status(&program, &[session], day())
    }

    fn move_to(from: &Workout, to: &Workout, entry_id: i64) -> Adjustment {
        Adjustment {
            entry_id,
            date: day(),
            from_workout_id: from.id,
            from_name: from.name.clone(),
            to_workout_id: to.id,
            to_name: to.name.clone(),
            reason: Reason::CoachAdvised,
        }
    }

    fn empty(library: &[Workout]) -> Today<'_> {
        Today {
            date: day(),
            planned: None,
            done: false,
            time_off: false,
            program: None,
            coach: None,
            library,
        }
    }

    fn says(verdict: CoachVerdict) -> Option<Coach<'static>> {
        Some(Coach {
            verdict,
            recommended: None,
        })
    }

    /// The choice in one line: "label: first | compared, compared".
    fn read(today: &Today) -> String {
        let choice = choose(today).expect("something to choose");
        assert_eq!(
            choice.adjustment.is_some(),
            choice.source == Source::Suggested,
            "only a suggestion changes the program"
        );
        if let Some(planned) = &choice.planned {
            assert_eq!(choice.compare[0].name(), planned.name);
            assert_ne!(choice.first.name(), planned.name);
        }
        let compare: Vec<&str> = choice.compare.iter().map(Session::name).collect();
        format!(
            "{}: {} | {}",
            choice.source.label(),
            choice.first.name(),
            compare.join(", ")
        )
    }

    // ── No program ────────────────────────────────────────────────────────

    #[test]
    fn should_offer_the_coachs_workout_when_no_program_owns_the_day() {
        let lib = library();
        for (pick, expected) in [
            ("Easy", "Coach’s pick: Easy | Rest, Threshold"),
            ("Threshold", "Coach’s pick: Threshold | Rest, Easy"),
        ] {
            let coach = Some(Coach {
                verdict: CoachVerdict::Proceed,
                recommended: Some(named(&lib, pick)),
            });
            assert_eq!(
                read(&Today {
                    coach,
                    ..empty(&lib)
                }),
                expected
            );
        }
    }

    #[test]
    fn should_compare_with_the_planned_workout_when_the_coach_swaps_it() {
        let lib = library();
        let mut today = Today {
            planned: Some(named(&lib, "Threshold")),
            coach: Some(Coach {
                verdict: CoachVerdict::Ease,
                recommended: Some(named(&lib, "Easy")),
            }),
            ..empty(&lib)
        };
        assert_eq!(read(&today), "Coach’s pick: Easy | Threshold, Rest");
        // Naming what is already planned is agreeing with it.
        today.planned = Some(named(&lib, "Easy"));
        assert_eq!(read(&today), "Planned today: Easy | Rest, Threshold");
    }

    #[test]
    fn should_let_the_rider_keep_to_the_plan_only_when_something_else_comes_first() {
        let lib = library();
        let own = |today: &Today| {
            let choice = choose(today).expect("something to choose");
            (0..3)
                .map(|i| choice.as_planned(i).map(|w| w.name.clone()))
                .collect::<Vec<_>>()
        };
        let hard = named(&lib, "Threshold");
        let kept = vec![None, Some("Threshold".to_string()), None];
        // The coach says rest, or names another workout.
        let mut today = Today {
            planned: Some(hard),
            coach: says(CoachVerdict::Rest),
            ..empty(&lib)
        };
        assert_eq!(own(&today), kept);
        today.coach = Some(Coach {
            verdict: CoachVerdict::Ease,
            recommended: Some(named(&lib, "Easy")),
        });
        assert_eq!(own(&today), kept);
        // It is first already.
        today.coach = None;
        assert_eq!(own(&today), vec![None; 3]);
        // Rest, with an easy hour to compare that nobody planned.
        today.planned = None;
        today.coach = says(CoachVerdict::Rest);
        assert_eq!(own(&today), vec![None; 3]);

        // The program moved it, down or up.
        for (from, to) in [("Threshold", "Sweet Spot"), ("Easy", "Tempo")] {
            let (from, to) = (named(&lib, from), named(&lib, to));
            let status = program_with(from, day(), false);
            let moved = [move_to(from, to, 70)];
            let today = Today {
                program: Some((&status, &moved)),
                ..empty(&lib)
            };
            assert_eq!(own(&today), vec![None, Some(from.name.clone()), None]);
        }
    }

    #[test]
    fn should_not_name_the_coach_when_nobody_planned_anything() {
        let lib = library();
        let expected = "Nothing planned: Rest | Easy, Threshold";
        assert_eq!(read(&empty(&lib)), expected);
        // A brief that arrived without a workout picked nothing either.
        let coach = says(CoachVerdict::Proceed);
        assert_eq!(
            read(&Today {
                coach,
                ..empty(&lib)
            }),
            expected
        );
    }

    #[test]
    fn should_hold_an_hours_ride_up_against_an_empty_day() {
        let lib = [
            workout(1, "Short", Endurance, 20),
            workout(2, "Hour", Endurance, 60),
            workout(3, "Long", Endurance, 90),
        ];
        assert_eq!(read(&empty(&lib)), "Nothing planned: Rest | Hour");
    }

    // ── A program ─────────────────────────────────────────────────────────

    #[test]
    fn should_offer_the_programs_session_when_nothing_moves_it() {
        let lib = library();
        for (name, expected) in [
            ("Easy", "Planned today: Easy | Rest, Threshold"),
            (
                "Long Easy",
                "Planned today: Long Easy | Rest, Long Threshold",
            ),
            ("Threshold", "Planned today: Threshold | Rest, Easy"),
        ] {
            let status = program_with(named(&lib, name), day(), false);
            // With "ease" too: the program's rules decide, and here they offered nothing.
            for coach in [None, says(CoachVerdict::Proceed), says(CoachVerdict::Ease)] {
                let today = Today {
                    program: Some((&status, &[])),
                    coach,
                    ..empty(&lib)
                };
                assert_eq!(read(&today), expected);
            }
        }
    }

    #[test]
    fn should_offer_the_moved_session_first_whichever_way_it_moved() {
        let lib = library();
        for (from, to, expected) in [
            (
                "Threshold",
                "Sweet Spot",
                "Suggested: Sweet Spot | Threshold, Rest",
            ),
            ("Easy", "Tempo", "Suggested: Tempo | Easy, Rest"),
        ] {
            let (from, to) = (named(&lib, from), named(&lib, to));
            let status = program_with(from, day(), false);
            let adjustments = [move_to(from, to, 70)];
            let today = Today {
                program: Some((&status, &adjustments)),
                ..empty(&lib)
            };
            assert_eq!(read(&today), expected);
            assert_eq!(
                choose(&today).and_then(|c| c.adjustment),
                Some(adjustments[0].clone())
            );
        }
    }

    #[test]
    fn should_ignore_a_change_that_is_for_another_session_or_a_missing_workout() {
        let lib = library();
        let planned = named(&lib, "Threshold");
        let status = program_with(planned, day(), false);
        let gone = workout(99, "Deleted", Tempo, 60);
        for adjustment in [
            move_to(planned, named(&lib, "Tempo"), 71),
            move_to(planned, &gone, 70),
        ] {
            let adjustments = [adjustment];
            let today = Today {
                program: Some((&status, &adjustments)),
                ..empty(&lib)
            };
            assert_eq!(read(&today), "Planned today: Threshold | Rest, Easy");
        }
    }

    #[test]
    fn should_not_let_the_coach_pick_a_session_when_a_program_owns_the_day() {
        let lib = library();
        let status = program_with(named(&lib, "Threshold"), day(), false);
        let coach = Some(Coach {
            verdict: CoachVerdict::Proceed,
            recommended: Some(named(&lib, "Tempo")),
        });
        let mut today = Today {
            program: Some((&status, &[])),
            coach,
            ..empty(&lib)
        };
        assert_eq!(read(&today), "Planned today: Threshold | Rest, Easy");
        // Nor on the program's rest day.
        let tomorrow = program_with(
            named(&lib, "Threshold"),
            day() + chrono::Days::new(1),
            false,
        );
        today.program = Some((&tomorrow, &[]));
        assert_eq!(read(&today), "Rest day: Rest | ");
    }

    #[test]
    fn should_offer_the_programs_session_before_another_workout_that_day() {
        let lib = library();
        let status = program_with(named(&lib, "Threshold"), day(), false);
        let today = Today {
            planned: Some(named(&lib, "Spin")),
            program: Some((&status, &[])),
            ..empty(&lib)
        };
        assert_eq!(read(&today), "Planned today: Threshold | Rest, Easy");
    }

    #[test]
    fn should_hand_the_day_back_to_the_coach_once_the_program_is_over() {
        let lib = library();
        let status = ProgramStatus {
            over: true,
            upcoming: Vec::new(),
            ..program_with(named(&lib, "Easy"), day(), false)
        };
        let coach = Some(Coach {
            verdict: CoachVerdict::Proceed,
            recommended: Some(named(&lib, "Tempo")),
        });
        let today = Today {
            program: Some((&status, &[])),
            coach,
            ..empty(&lib)
        };
        assert_eq!(read(&today), "Coach’s pick: Tempo | Rest, Threshold");
    }

    // ── Rest, time off, done ──────────────────────────────────────────────

    #[test]
    fn should_put_rest_first_when_the_coach_says_rest() {
        let lib = library();
        let planned = named(&lib, "Threshold");
        let status = program_with(planned, day(), false);
        // An easing on offer as well: rest outranks it.
        let adjustments = [move_to(planned, named(&lib, "Tempo"), 70)];
        let coach = says(CoachVerdict::Rest);
        let mut today = Today {
            program: Some((&status, &adjustments)),
            coach,
            ..empty(&lib)
        };
        assert_eq!(read(&today), "Coach’s pick: Rest | Threshold");
        today.program = None;
        assert_eq!(read(&today), "Coach’s pick: Rest | Easy");
    }

    #[test]
    fn should_offer_only_rest_on_time_off_whatever_is_planned() {
        let lib = library();
        let today = Today {
            time_off: true,
            planned: Some(named(&lib, "Threshold")),
            coach: says(CoachVerdict::Proceed),
            ..empty(&lib)
        };
        assert_eq!(read(&today), "Time off: Rest | ");
    }

    #[test]
    fn should_offer_nothing_once_todays_session_is_ridden() {
        let lib = library();
        assert!(choose(&Today {
            done: true,
            ..empty(&lib)
        })
        .is_none());
        // A road ride settles the program's session, which stays unticked.
        let status = program_with(named(&lib, "Easy"), day(), true);
        let today = Today {
            planned: Some(named(&lib, "Easy")),
            program: Some((&status, &[])),
            ..empty(&lib)
        };
        assert!(choose(&today).is_none());
    }

    // ── What it is compared with ──────────────────────────────────────────

    #[test]
    fn should_never_compare_with_the_ramp_test_or_invent_a_workout() {
        let lib = [
            workout(1, "Easy", Endurance, 60),
            workout(2, RAMP_TEST_NAME, Threshold, 60),
        ];
        let today = Today {
            planned: Some(&lib[0]),
            ..empty(&lib)
        };
        assert_eq!(read(&today), "Planned today: Easy | Rest");
        assert_eq!(read(&empty(&[])), "Nothing planned: Rest | ");
    }

    #[test]
    fn should_add_no_load_when_the_session_is_rest() {
        assert_eq!(Session::Rest.tss(), 0.0);
        assert_eq!(Session::Ride(workout(1, "Easy", Endurance, 45)).tss(), 45.0);
    }
}
