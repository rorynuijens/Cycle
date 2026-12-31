//! Everything the Fitness page reads from the database.
//!
//! Each struct is one page concern, and each loader fetches that concern in a
//! single pass off the GTK main thread (CLAUDE.md §2.3).

use std::sync::Arc;

use chrono::NaiveDate;
use sqlx::SqlitePool;

use crate::data::db;
use crate::data::ride_totals::{RideTotals, RideTotalsStore};
use crate::training::analytics::{run_figures, RunFigures, WELLNESS_WINDOW_DAYS};

/// Everything the page's charts are drawn from, loaded in one pass.
pub struct FitnessData {
    pub rides: Vec<db::SessionSummary>,
    pub intervals_pairs: Vec<(NaiveDate, f32)>,
    pub icu_activities: Vec<db::IntervalsActivity>,
    pub wellness: Vec<db::WellnessEntry>,
    pub runs: Vec<RunFigures>,
    /// What the rides' samples add up to.
    pub totals: Arc<RideTotals>,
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
pub async fn load_fitness_data(
    pool: &SqlitePool,
    totals: &RideTotalsStore,
) -> anyhow::Result<FitnessData> {
    Ok(FitnessData {
        rides: db::load_session_summaries(pool).await?,
        intervals_pairs: db::load_intervals_tss_pairs(pool).await?,
        icu_activities: db::load_unlinked_intervals_activities(pool).await?,
        wellness: db::load_wellness_recent(pool, WELLNESS_WINDOW_DAYS as u32).await?,
        runs: load_run_figures(pool).await?,
        totals: totals.get(pool).await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db::testing::test_pool;
    use crate::training::analytics::compute_pace_curve;

    #[tokio::test]
    async fn should_read_the_best_pace_of_a_synced_run() {
        let pool = test_pool().await;
        sqlx::query(
            "INSERT INTO intervals_activities (icu_id, date, name, sport_type)
             VALUES ('run', '2026-08-08', 'Test', 'Run')",
        )
        .execute(&pool)
        .await
        .unwrap();
        // 5 m/s for 200 s: 400 m in 80 s, which is 200 s/km.
        let run = serde_json::json!([
            {"type": "time", "data": (0..=200).collect::<Vec<u32>>()},
            {"type": "distance", "data": (0..=200).map(|s| s * 5).collect::<Vec<u32>>()},
        ]);
        db::save_activity_streams(&pool, "run", &run.to_string())
            .await
            .unwrap();
        let data = load_fitness_data(&pool, &RideTotalsStore::default())
            .await
            .unwrap();
        let cutoff = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap();
        assert_eq!(compute_pace_curve(&data.runs, cutoff)[0], (200, 200));
    }
}
