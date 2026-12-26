//! Everything the Fitness page reads from the database.
//!
//! Each struct is one page concern, and each loader fetches that concern in a
//! single pass off the GTK main thread (CLAUDE.md §2.3).

use chrono::NaiveDate;
use sqlx::SqlitePool;

use crate::data::{db, settings};
use crate::training::analytics::{
    run_figures, synced_ride, RunFigures, SyncedFigures, WELLNESS_WINDOW_DAYS,
};
use crate::training::ftp_detect::{session_evidence, SessionEvidence, Snooze};

/// Everything the page's charts are drawn from, loaded in one pass.
pub struct FitnessData {
    pub records: Vec<db::SessionRecord>,
    pub intervals_pairs: Vec<(NaiveDate, f32)>,
    pub icu_activities: Vec<db::IntervalsActivity>,
    pub wellness: Vec<db::WellnessEntry>,
    pub runs: Vec<RunFigures>,
    /// The synced rides, already added up: their samples are hundreds of
    /// megabytes, which must be neither read on the GTK thread nor held.
    pub synced: SyncedFigures,
    pub check_in: CheckInData,
}

/// What the FTP check-in is judged from. The verdict itself is reached on the
/// main thread, against the FTP in force when the page is drawn.
pub struct CheckInData {
    /// Every in-app ride that has evidence to give, already reduced: reading
    /// it means parsing each ride's samples, which stays off the GTK thread.
    pub evidence: Vec<SessionEvidence>,
    /// The day of the most recent FTP change, whatever made it.
    pub last_change: Option<NaiveDate>,
    pub snooze: Option<Snooze>,
}

/// Reduce rides to check-in evidence. `planned` gives a workout's planned
/// length by id, which is how a ride stopped part-way through an interval is
/// told from one that was finished.
fn check_in_evidence(
    records: &[db::SessionRecord],
    planned: &std::collections::HashMap<i64, u32>,
) -> Vec<SessionEvidence> {
    records
        .iter()
        .filter_map(|r| {
            let duration = r
                .session
                .workout_id
                .and_then(|id| planned.get(&id).copied());
            session_evidence(&r.session, duration)
        })
        .collect()
}

/// Add up the synced rides, one ride's samples in memory at a time.
///
/// Only rides in `activities` count: already de-duplicated and with app-recorded rides
/// removed, so no ride is counted twice.
async fn load_synced_figures(
    pool: &SqlitePool,
    activities: &[db::IntervalsActivity],
    ftp_history: &[(NaiveDate, u32)],
) -> anyhow::Result<SyncedFigures> {
    let shown: std::collections::HashMap<&str, NaiveDate> = activities
        .iter()
        .map(|a| (a.icu_id.as_str(), a.date))
        .collect();
    let mut figures = SyncedFigures::default();
    for id in db::rides_with_streams(pool).await? {
        let Some(&date) = shown.get(id.as_str()) else {
            continue;
        };
        let json = db::get_activity_streams(pool, &id).await?;
        if let Some(ride) = json.and_then(|json| synced_ride(date, &json, ftp_history)) {
            figures.add(&ride);
        }
    }
    Ok(figures)
}

/// Reduce each synced run to its best paces, one run's samples in memory at a time.
async fn load_run_figures(pool: &SqlitePool) -> anyhow::Result<Vec<RunFigures>> {
    let mut runs = Vec::new();
    for (id, date) in db::runs_with_streams(pool).await? {
        let json = db::get_activity_streams(pool, &id).await?;
        runs.extend(json.and_then(|json| run_figures(date, &json)));
    }
    Ok(runs)
}

/// Load the page's data off the GTK main thread (CLAUDE.md §2.3).
///
/// Every query hits the same local database, so the first failure aborts the
/// whole load rather than leaving the page part-drawn from stale data.
pub async fn load_fitness_data(pool: &SqlitePool) -> anyhow::Result<FitnessData> {
    let icu_activities = db::load_unlinked_intervals_activities(pool).await?;
    let ftp_history = db::load_ftp_history(pool).await?;
    let synced = load_synced_figures(pool, &icu_activities, &ftp_history).await?;
    let records = db::load_session_records(pool).await?;
    let planned = db::load_workouts(pool)
        .await?
        .into_iter()
        .map(|w| (w.id, w.duration_secs))
        .collect();
    let check_in = CheckInData {
        evidence: check_in_evidence(&records, &planned),
        // Oldest first, so the last entry is the latest change.
        last_change: ftp_history.last().map(|(day, _)| *day),
        snooze: settings::ftp_check_in_snooze(pool).await?,
    };
    Ok(FitnessData {
        records,
        intervals_pairs: db::load_intervals_tss_pairs(pool).await?,
        icu_activities,
        wellness: db::load_wellness_recent(pool, WELLNESS_WINDOW_DAYS as u32).await?,
        runs: load_run_figures(pool).await?,
        synced,
        check_in,
    })
}

/// The training history behind a retrospective prompt.
pub struct RetroPromptData {
    /// Sessions inside the retrospective period.
    pub records: Vec<db::SessionRecord>,
    pub icu_acts: Vec<db::IntervalsActivity>,
    pub intervals_all: Vec<(NaiveDate, f32)>,
    pub wellness: Vec<db::WellnessEntry>,
    /// Every ride ever, as summaries — the fitness trend needs history from
    /// before the period. Summaries, not records: the trend only reads stored
    /// metrics, and loading each ride's samples to compute figures the columns
    /// already hold costs half a megabyte of JSON per riding hour.
    pub all_rides: Vec<db::SessionSummary>,
    pub athlete_context: String,
}

/// Load the history a retrospective is based on. Aborts on the first failure,
/// for the same reason as [`load_fitness_prompt_data`].
pub async fn load_retro_prompt_data(
    pool: &SqlitePool,
    start_utc: &str,
    end_utc: &str,
    start_date: NaiveDate,
    today: NaiveDate,
) -> anyhow::Result<RetroPromptData> {
    Ok(RetroPromptData {
        records: db::load_sessions_between(pool, start_utc, end_utc).await?,
        icu_acts: db::load_unlinked_intervals_activities(pool).await?,
        intervals_all: db::load_intervals_tss_pairs(pool).await?,
        wellness: db::load_wellness_between(
            pool,
            &start_date.format("%Y-%m-%d").to_string(),
            &today.format("%Y-%m-%d").to_string(),
        )
        .await?,
        all_rides: db::load_session_summaries(pool).await?,
        athlete_context: settings::coaching_context(pool).await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::training::analytics::{
        compute_hr_zones, compute_pace_curve, compute_power_curve, compute_zone_seconds,
    };

    use crate::data::db::testing::test_pool;

    async fn activity(pool: &SqlitePool, id: &str, date: &str, sport: &str, streams: &str) {
        sqlx::query(
            "INSERT INTO intervals_activities (icu_id, date, name, sport_type)
             VALUES (?, ?, 'Test', ?)",
        )
        .bind(id)
        .bind(date)
        .bind(sport)
        .execute(pool)
        .await
        .unwrap();
        db::save_activity_streams(pool, id, streams).await.unwrap();
    }

    fn ride(watts: u32, bpm: u32, secs: usize) -> String {
        serde_json::json!([
            {"type": "watts", "data": vec![watts; secs]},
            {"type": "heartrate", "data": vec![bpm; secs]},
        ])
        .to_string()
    }

    #[tokio::test]
    async fn should_add_up_every_shown_activity_once() {
        let pool = test_pool().await;
        activity(&pool, "old", "2026-06-01", "Ride", &ride(200, 100, 10)).await;
        activity(&pool, "new", "2026-08-05", "Ride", &ride(150, 190, 5)).await;
        activity(&pool, "junk", "2026-08-06", "Ride", "not json").await;
        // The synced copy of a ride recorded here: counting it would count that ride twice.
        activity(&pool, "copy", "2026-08-07", "Ride", &ride(900, 150, 10)).await;
        sqlx::query(
            "INSERT INTO sessions (started_at, icu_id) VALUES ('2026-08-07T08:00:00Z', 'copy')",
        )
        .execute(&pool)
        .await
        .unwrap();
        // 5 m/s for 200 s: 400 m in 80 s, which is 200 s/km.
        let run = serde_json::json!([
            {"type": "time", "data": (0..=200).collect::<Vec<u32>>()},
            {"type": "distance", "data": (0..=200).map(|s| s * 5).collect::<Vec<u32>>()},
        ]);
        activity(&pool, "run", "2026-08-08", "Run", &run.to_string()).await;

        let data = load_fitness_data(&pool).await.unwrap();
        let cutoff = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap();
        assert_eq!(
            compute_power_curve(&[], &data.synced, cutoff)[..2],
            [(200, 150), (200, 0)]
        );
        // No FTP on record: the profile's own decides, and may differ from one draw to the
        // next without another load.
        assert_eq!(
            compute_zone_seconds(&[], &data.synced, 200),
            [0, 5, 0, 10, 0, 0, 0]
        );
        assert_eq!(
            compute_zone_seconds(&[], &data.synced, 400),
            [15, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(compute_hr_zones(&[], &data.synced, 200), [10, 0, 0, 0, 5]);
        assert_eq!(compute_pace_curve(&data.runs, cutoff)[0], (200, 200));
    }
}
