//! The plan the card's tests are written against.

use chrono::NaiveDate;

use crate::data::workout::WorkoutCategory;
use crate::training::program::{PlannedSession, Program};

pub(in crate::ui::pages::coaching) fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("hardcoded valid date")
}

pub(in crate::ui::pages::coaching) fn program() -> Program {
    Program {
        id: 1,
        start_monday: date(2026, 8, 3),
        num_weeks: 12,
        training_days: "monday".into(),
        cycle: crate::training::program::Cycle::default(),
    }
}

pub(in crate::ui::pages::coaching) fn session(
    id: i64,
    d: NaiveDate,
    completed: bool,
) -> PlannedSession {
    PlannedSession {
        trained: false,
        entry_id: id,
        date: d,
        workout_id: id,
        workout_name: "Threshold".into(),
        category: WorkoutCategory::Threshold,
        tss: 60.0,
        duration_secs: 3600,
        completed,
        adjusted_from: None,
        previous_step_name: None,
    }
}
