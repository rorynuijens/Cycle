//! A plan the coach has built and the rider has not yet agreed to.
//!
//! It was paid for, so it is kept until the rider uses it or discards it
//! (`data::ai_cache`), and nothing on the calendar changes before then.

use std::collections::HashSet;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use super::coach::{parse_program_response, ProgramEntry};
use super::context::{diversify, entry_date, weekday_name};
use super::naming::names_match;
use crate::data::training_profile::{TrainingProfile, MAX_EVENT_WEEK, ROLLING_WEEKS};
use crate::data::workout::Workout;
use crate::training::program::Cycle;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    week: u32,
    day: String,
    workout: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanDraft {
    /// The Monday of week 1. The coach was told this date, so it is fixed.
    pub start_monday: NaiveDate,
    /// As `programs.training_days` stores them: "monday,wednesday,friday".
    pub training_days: String,
    block_weeks: u32,
    entries: Vec<Entry>,
}

/// A draft laid against today's library, calendar and date.
#[derive(Debug, Default, PartialEq)]
pub struct Settled {
    /// Each session's place in the library, and its day, in date order.
    pub sessions: Vec<(usize, NaiveDate)>,
    /// Left out because the rider is away.
    pub away: usize,
    /// Left out because the day has gone by since the draft was built.
    pub past: usize,
    /// Left out because the library does not have them.
    pub unknown: Vec<String>,
}

impl PlanDraft {
    /// Read the coach's reply. `None` when it holds no sessions.
    pub fn from_reply(
        text: &str,
        profile: &TrainingProfile,
        start_monday: NaiveDate,
        library: &[Workout],
    ) -> Option<Self> {
        let asked = profile.weeks(start_monday).ok()?.unwrap_or(ROLLING_WEEKS);
        let mut entries = parse_program_response(text);
        // The prompt says how many weeks; this enforces it, above all that
        // nothing is planned after the event.
        entries.retain(|e| e.week <= asked);
        // The prompt asks for variety; this guarantees it.
        let swapped = diversify(&mut entries, library);
        if swapped > 0 {
            tracing::info!("Swapped {swapped} repeated workouts for variety");
        }
        if entries.is_empty() {
            return None;
        }
        Some(Self {
            start_monday,
            training_days: profile
                .training_days
                .iter()
                .map(|d| weekday_name(*d))
                .collect::<Vec<_>>()
                .join(","),
            block_weeks: profile.block_pattern().weeks(),
            entries: entries
                .into_iter()
                .map(|e| Entry {
                    week: e.week.max(1),
                    day: e.day,
                    workout: e.workout_name,
                })
                .collect(),
        })
    }

    /// Reads a stored draft, or `None` when the value cannot be trusted
    /// (CLAUDE.md §5.2).
    pub fn from_json(raw: &str) -> Option<Self> {
        let draft: Self = serde_json::from_str(raw)
            .map_err(|e| tracing::warn!("Discarding an unreadable plan draft: {e}"))
            .ok()?;
        let sound = draft.start_monday.weekday() == chrono::Weekday::Mon
            && !draft.entries.is_empty()
            && draft
                .entries
                .iter()
                .all(|e| (1..=MAX_EVENT_WEEK).contains(&e.week));
        if !sound {
            tracing::warn!("Discarding a plan draft that makes no sense");
        }
        sound.then_some(draft)
    }

    pub fn to_json(&self) -> anyhow::Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    /// The weeks the coach filled, which is what the rider is held to.
    pub fn weeks(&self) -> u32 {
        self.entries.iter().map(|e| e.week).max().unwrap_or(1)
    }

    pub fn cycle(&self) -> Cycle {
        Cycle::new(self.block_weeks)
    }

    /// Work out which sessions can go on the calendar.
    ///
    /// Run again when the draft is used, not only when it is shown: time off
    /// may have been booked, or days gone by, since.
    pub fn settle(
        &self,
        library: &[Workout],
        time_off: &HashSet<NaiveDate>,
        today: NaiveDate,
    ) -> Settled {
        let mut settled = Settled::default();
        for entry in &self.entries {
            let date = entry_date(
                self.start_monday,
                &ProgramEntry {
                    week: entry.week,
                    day: entry.day.clone(),
                    workout_name: String::new(),
                },
            );
            let found = library
                .iter()
                .position(|w| names_match(&w.name, &entry.workout));
            match found {
                None => settled.unknown.push(entry.workout.clone()),
                Some(_) if date < today => settled.past += 1,
                Some(_) if time_off.contains(&date) => settled.away += 1,
                Some(at) => settled.sessions.push((at, date)),
            }
        }
        settled.sessions.sort_by_key(|(_, date)| *date);
        settled
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A reply naming `workout` on a Monday and a Wednesday for `weeks` weeks.
    pub(crate) fn reply(workout: &str, weeks: u32) -> String {
        let entries: Vec<String> = (1..=weeks)
            .flat_map(|w| ["monday", "wednesday"].map(|d| (w, d)))
            .map(|(w, d)| format!(r#"{{"week": {w}, "day": "{d}", "workout": "{workout}"}}"#))
            .collect();
        format!("[{}]", entries.join(","))
    }

    pub(crate) fn draft(workout: &str, weeks: u32, start_monday: NaiveDate) -> PlanDraft {
        let profile = TrainingProfile::default();
        PlanDraft::from_reply(&reply(workout, weeks), &profile, start_monday, &[])
            .expect("a reply with sessions in it")
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{draft, reply};
    use super::*;
    use crate::data::training_profile::{Experience, Goal, Length};
    use crate::data::workout::{Segment, WorkoutCategory};

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).expect("valid test date")
    }

    fn library() -> Vec<Workout> {
        vec![Workout {
            id: 7,
            name: "Steady".into(),
            description: String::new(),
            duration_secs: 3600,
            tss: 50.0,
            category: WorkoutCategory::Endurance,
            segments: vec![Segment::steady(3600, 65.0, "")],
        }]
    }

    #[test]
    fn should_keep_only_the_weeks_that_were_asked_for() {
        let of = |profile: &TrainingProfile, text: &str| {
            PlanDraft::from_reply(text, profile, day(4), &[]).map(|d| d.weeks())
        };
        let four = TrainingProfile {
            length: Length::FourWeeks,
            ..TrainingProfile::default()
        };
        assert_eq!(of(&four, &reply("Steady", 6)), Some(4));
        assert_eq!(of(&four, &reply("Steady", 3)), Some(3));
        let rolling = TrainingProfile {
            length: Length::Rolling,
            ..TrainingProfile::default()
        };
        assert_eq!(of(&rolling, &reply("Steady", 12)), Some(ROLLING_WEEKS));
        // Saturday 30 January is in week 4.
        let event = TrainingProfile {
            goal: Goal::Racing,
            event_date: Some(day(30)),
            ..TrainingProfile::default()
        };
        assert_eq!(of(&event, &reply("Steady", 8)), Some(4));
    }

    #[test]
    fn should_be_no_draft_when_the_reply_holds_no_sessions() {
        let profile = TrainingProfile::default();
        let huge = r#"[{"week": 4294967295, "day": "monday", "workout": "Steady"}]"#;
        for text in ["", "I can't help with that.", "[]", huge] {
            assert!(PlanDraft::from_reply(text, &profile, day(4), &[]).is_none());
        }
    }

    #[test]
    fn should_remember_the_days_and_cycle_it_was_built_for() {
        let new = TrainingProfile {
            experience: Experience::New,
            ..TrainingProfile::default()
        };
        let draft = PlanDraft::from_reply(&reply("Steady", 3), &new, day(4), &[]).unwrap();
        assert_eq!(draft.training_days, "monday,wednesday,friday");
        assert_eq!(draft.cycle(), Cycle::new(3));
    }

    #[test]
    fn should_leave_out_what_cannot_be_ridden_and_say_why() {
        // Mondays 4, 11 and Wednesdays 6, 13 January.
        let off = HashSet::from([day(13)]);
        let plan = draft("steady", 2, day(4));
        let settled = plan.settle(&library(), &off, day(5));
        assert_eq!(settled.sessions, [(0, day(6)), (0, day(11))]);
        assert_eq!((settled.past, settled.away), (1, 1));
        assert!(settled.unknown.is_empty());

        // A session today can still be ridden.
        assert_eq!(plan.settle(&library(), &off, day(4)).past, 0);

        let settled = draft("Gone", 1, day(4)).settle(&library(), &off, day(4));
        assert!(settled.sessions.is_empty());
        assert_eq!(settled.unknown, ["Gone", "Gone"]);
    }

    #[test]
    fn should_survive_being_stored_and_refuse_a_damaged_copy() {
        let plan = draft("Steady", 2, day(4));
        let json = plan.to_json().unwrap();
        assert_eq!(PlanDraft::from_json(&json), Some(plan));
        for broken in [
            "{".to_string(),
            json.replace("2027-01-04", "2027-01-05"),
            json.replace("\"week\":2", "\"week\":4000000000"),
            json.replace("\"week\":2", "\"week\":0"),
        ] {
            assert_eq!(PlanDraft::from_json(&broken), None, "{broken}");
        }
    }
}
