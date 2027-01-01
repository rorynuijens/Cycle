//! The light half of what the Dashboard reads: everything but the rides' samples.
//!
//! Cheap enough for every visit. What does come from the samples (zones, best power, the FTP
//! check-in) is [`crate::data::ride_totals`], which the page asks for afterwards.

use std::collections::HashSet;

use chrono::NaiveDate;
use sqlx::SqlitePool;

use crate::ai::brief::DailyBrief;
use crate::data::{ai_cache, db, settings, workout::Workout};
use crate::training::analytics::WELLNESS_WINDOW_DAYS;
use crate::training::fitness::{compute_load_metrics, LoadMetrics};
use crate::training::matching::trained_days;
use crate::training::program::{last_day, plan_view, CoachVerdict, PlannedSession, Program};
use crate::training::today::{choose, Choice, Coach, Today};

/// One day as the database has it. What depends on the rider's FTP is worked out by the
/// methods, since the profile can change after the load.
pub struct DayData {
    pub date: NaiveDate,
    /// Every finished ride recorded here, newest first, without samples.
    pub rides: Vec<db::SessionSummary>,
    pub intervals_pairs: Vec<(NaiveDate, f32)>,
    /// Synced activities that are not copies of `rides`.
    pub activities: Vec<db::IntervalsActivity>,
    pub wellness: Vec<db::WellnessEntry>,
    /// The brief written for `date`; an older one is left out.
    pub brief: Option<DailyBrief>,
    pub library: Vec<Workout>,
    /// The workout on the day's calendar, one still to be ridden before one that is done.
    pub entry: Option<db::TodayEntry>,
    pub time_off: bool,
    /// The running program and everything it has planned.
    pub program: Option<(Program, Vec<PlannedSession>)>,
    trained: HashSet<NaiveDate>,
    pub first_use_done: bool,
}

/// Load the day off the GTK main thread (CLAUDE.md §2.3). The first failure ends it: half a
/// page of old figures would look like the truth.
pub async fn load_day(pool: &SqlitePool, date: NaiveDate) -> anyhow::Result<DayData> {
    let day = date.format("%Y-%m-%d").to_string();
    let rides = db::load_session_summaries(pool).await?;
    let activities = db::load_unlinked_intervals_activities(pool).await?;
    let program = match db::active_program(pool).await? {
        Some(program) => {
            let sessions = db::load_program_sessions(pool, program.id).await?;
            Some((program, sessions))
        }
        None => None,
    };
    Ok(DayData {
        date,
        trained: trained_days(&rides, &activities),
        rides,
        intervals_pairs: db::load_intervals_tss_pairs(pool).await?,
        activities,
        wellness: db::load_wellness_recent(pool, WELLNESS_WINDOW_DAYS as u32).await?,
        brief: ai_cache::daily_brief(pool)
            .await?
            .filter(|b| b.is_for(&day)),
        library: db::load_workouts(pool).await?,
        entry: db::load_today_entry(pool, &day).await?,
        time_off: !db::load_time_off_between(pool, &day, &day)
            .await?
            .is_empty(),
        program,
        first_use_done: settings::first_use_complete(pool).await?,
    })
}

impl DayData {
    /// Form, fatigue and fitness as the day stands. `fallback_ftp` scores only rides that
    /// carry no FTP of their own.
    pub fn metrics(&self, fallback_ftp: u32) -> LoadMetrics {
        compute_load_metrics(&self.rides, &self.intervals_pairs, fallback_ftp, self.date)
    }

    /// How hard today should be, as the coach has it; as planned without a brief.
    pub fn verdict(&self) -> CoachVerdict {
        self.brief.as_ref().map(|b| b.verdict).unwrap_or_default()
    }

    /// Whether a program that has started and not run its course owns the days.
    pub fn in_program(&self) -> bool {
        self.started()
            && self.program.as_ref().is_some_and(|(program, sessions)| {
                self.date <= last_day(program)
                    || sessions.iter().any(|s| s.date >= self.date && !s.completed)
            })
    }

    /// Whether the program has begun. The days before it are the rider's own.
    fn started(&self) -> bool {
        self.program
            .as_ref()
            .is_some_and(|(program, _)| program.start_monday <= self.date)
    }

    /// What to offer today, and what to compare it with. `None` once it has been ridden.
    pub fn choice(&self, fallback_ftp: u32) -> Option<Choice> {
        let coach = self.brief.as_ref().map(|brief| Coach {
            verdict: brief.verdict,
            recommended: brief.recommended_workout.as_deref().and_then(|name| {
                self.library
                    .iter()
                    .find(|w| crate::ai::naming::names_match(&w.name, name.trim()))
            }),
        });
        // The same call the Calendar and Coaching pages make, so the three cannot disagree.
        let plan = self.program.as_ref().map(|(program, sessions)| {
            plan_view(
                program,
                sessions,
                &self.trained,
                &self.metrics(fallback_ftp),
                &self.wellness,
                &self.library,
                self.date,
                coach.map(|c| c.verdict).unwrap_or_default(),
            )
        });
        choose(&Today {
            date: self.date,
            planned: self
                .entry
                .as_ref()
                .filter(|e| !e.completed)
                .map(|e| &e.workout),
            done: self.entry.as_ref().is_some_and(|e| e.completed),
            time_off: self.time_off,
            program: plan
                .as_ref()
                .filter(|_| self.started())
                .map(|(status, adjustments)| (status, adjustments.as_slice())),
            coach,
            library: &self.library,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::brief::BRIEF_VERSION;
    use crate::data::db::testing::{sample_workout, test_pool};
    use crate::data::workout::WorkoutCategory;
    use crate::training::today::Source;

    const DAY: &str = "2026-08-12";

    /// Wednesday.
    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 8, 12).expect("hardcoded valid date")
    }

    /// A database with three workouts of its own and none of the built-in ones.
    async fn pool() -> (SqlitePool, [i64; 3]) {
        let pool = test_pool().await;
        for sql in ["DELETE FROM calendar_entries", "DELETE FROM workouts"] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let mut ids = [0; 3];
        for (id, (name, category, tss)) in ids.iter_mut().zip([
            ("Easy", WorkoutCategory::Endurance, 30.0),
            ("Sweet", WorkoutCategory::SweetSpot, 40.0),
            ("Hard", WorkoutCategory::Threshold, 50.0),
        ]) {
            let mut workout = sample_workout();
            workout.name = name.into();
            workout.category = category;
            // Each heavier than the one before, as an eased session has to be lighter.
            workout.tss = tss;
            *id = db::save_workout(&pool, &workout).await.unwrap();
        }
        (pool, ids)
    }

    async fn brief(pool: &SqlitePool, for_day: &str, verdict: CoachVerdict, pick: Option<&str>) {
        let brief = DailyBrief {
            version: BRIEF_VERSION,
            written_for: for_day.into(),
            verdict,
            recommended_workout: pick.map(str::to_string),
            ..Default::default()
        };
        ai_cache::save_daily_brief(pool, &brief).await.unwrap();
    }

    async fn offered(pool: &SqlitePool) -> Option<(Source, String)> {
        let day = load_day(pool, date()).await.unwrap();
        day.choice(250)
            .map(|c| (c.source, c.first.name().to_string()))
    }

    fn offer(source: Source, name: &str) -> Option<(Source, String)> {
        Some((source, name.to_string()))
    }

    #[tokio::test]
    async fn should_offer_the_workout_the_brief_names_whatever_its_casing() {
        let (pool, _) = pool().await;
        assert_eq!(offered(&pool).await, offer(Source::NothingPlanned, "Rest"));
        brief(&pool, DAY, CoachVerdict::Proceed, Some(" hard ")).await;
        assert_eq!(offered(&pool).await, offer(Source::Coach, "Hard"));
    }

    #[tokio::test]
    async fn should_ignore_a_brief_written_for_another_day() {
        let (pool, _) = pool().await;
        brief(&pool, "2026-08-11", CoachVerdict::Rest, Some("Hard")).await;
        assert_eq!(offered(&pool).await, offer(Source::NothingPlanned, "Rest"));
    }

    #[tokio::test]
    async fn should_follow_a_workout_from_planned_to_ridden() {
        let (pool, [easy, ..]) = pool().await;
        let entry = db::schedule_workout(&pool, easy, DAY, None).await.unwrap();
        assert_eq!(offered(&pool).await, offer(Source::Planned, "Easy"));
        db::set_entry_completed(&pool, entry, true).await.unwrap();
        assert_eq!(offered(&pool).await, None);
    }

    #[tokio::test]
    async fn should_offer_the_step_down_the_program_makes_of_an_ease() {
        let (pool, [.., hard]) = pool().await;
        let monday = NaiveDate::from_ymd_opt(2026, 8, 10).expect("hardcoded valid date");
        let program = db::save_program(
            &pool,
            monday,
            4,
            "wednesday",
            crate::training::program::Cycle::default(),
        )
        .await
        .unwrap();
        let entry = db::schedule_workout(&pool, hard, DAY, Some(program))
            .await
            .unwrap();
        assert_eq!(offered(&pool).await, offer(Source::Planned, "Hard"));

        brief(&pool, DAY, CoachVerdict::Ease, None).await;
        let choice = load_day(&pool, date()).await.unwrap().choice(250).unwrap();
        assert_eq!(choice.source, Source::Suggested);
        assert_eq!(choice.first.name(), "Sweet");
        assert_eq!(choice.adjustment.map(|a| a.entry_id), Some(entry));

        brief(&pool, DAY, CoachVerdict::Rest, None).await;
        assert_eq!(offered(&pool).await, offer(Source::Coach, "Rest"));
    }

    #[tokio::test]
    async fn should_offer_rest_on_a_day_off_and_only_that_day() {
        let (pool, [easy, ..]) = pool().await;
        db::schedule_workout(&pool, easy, DAY, None).await.unwrap();
        db::save_time_off(&pool, date().succ_opt().unwrap(), "")
            .await
            .unwrap();
        assert_eq!(offered(&pool).await, offer(Source::Planned, "Easy"));
        db::save_time_off(&pool, date(), "").await.unwrap();
        assert_eq!(offered(&pool).await, offer(Source::TimeOff, "Rest"));
    }

    /// A road ride on the day settles the program's session without ticking it.
    #[tokio::test]
    async fn should_offer_nothing_once_other_training_settled_the_programs_day() {
        let (pool, [easy, ..]) = pool().await;
        let monday = NaiveDate::from_ymd_opt(2026, 8, 10).expect("hardcoded valid date");
        let program = db::save_program(
            &pool,
            monday,
            4,
            "wednesday",
            crate::training::program::Cycle::default(),
        )
        .await
        .unwrap();
        db::schedule_workout(&pool, easy, DAY, Some(program))
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO intervals_activities (icu_id, date, name, sport_type, tss, duration_secs)
             VALUES ('road', '2026-08-12', 'Road', 'Ride', 80, 5400)",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(offered(&pool).await, None);
        let day = load_day(&pool, date()).await.unwrap();
        assert!(day.metrics(250).atl > 0.0, "its load counts today");
    }
}
