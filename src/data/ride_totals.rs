//! What every ride's samples add up to: time in zones, best power, FTP evidence.
//!
//! The samples of all rides together are hundreds of megabytes and take seconds to read, so
//! two rules keep them out of memory and off the page's back:
//!
//! - One ride's samples are held at a time, and never on the GTK thread.
//! - [`RideTotalsStore`] keeps the totals and hands them out again until a ride changes.
//!   Finding out whether one did reads no samples.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use anyhow::Result;
use chrono::NaiveDate;
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use crate::data::db;
use crate::training::analytics::{synced_ride, RideFigures};
use crate::training::ftp_detect::{session_evidence, SessionEvidence};

/// The totals themselves. Nothing here depends on the rider's current FTP, maximum heart rate
/// or today's date: those are applied when the figures are drawn.
#[derive(Debug, Default, PartialEq)]
pub struct RideTotals {
    /// Every ride once: the app's own, and the synced ones that are not copies of those.
    pub figures: RideFigures,
    /// What the app's own rides say about the rider's FTP, newest first.
    pub evidence: Vec<SessionEvidence>,
}

/// The rides the totals are made from, and everything about them that shapes the totals.
#[derive(Hash)]
struct Sources {
    sessions: Vec<db::SampleStamp>,
    /// Id, day and size of the streams.
    synced: Vec<(String, NaiveDate, i64)>,
    ftp_history: Vec<(NaiveDate, u32)>,
}

impl Sources {
    async fn load(pool: &SqlitePool) -> Result<Self> {
        // Already without duplicates and without rides recorded here, so none counts twice.
        let shown: HashMap<String, NaiveDate> = db::load_unlinked_intervals_activities(pool)
            .await?
            .into_iter()
            .map(|a| (a.icu_id, a.date))
            .collect();
        Ok(Self {
            sessions: db::session_sample_stamps(pool).await?,
            synced: db::rides_with_streams(pool)
                .await?
                .into_iter()
                .filter_map(|(id, bytes)| {
                    let date = *shown.get(&id)?;
                    Some((id, date, bytes))
                })
                .collect(),
            ftp_history: db::load_ftp_history(pool).await?,
        })
    }

    /// A number that changes whenever the totals might.
    fn key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }

    /// Read every ride, one at a time, and add it up.
    async fn add_up(&self, pool: &SqlitePool) -> Result<RideTotals> {
        let mut totals = RideTotals::default();
        for stamp in &self.sessions {
            // Gone since the list was read: the next look at the key sees that too.
            let Some(record) = db::load_session_record(pool, stamp.id).await? else {
                continue;
            };
            totals.figures.add_session(&record.session);
            totals
                .evidence
                .extend(session_evidence(&record.session, stamp.planned_secs));
        }
        for (id, date, _) in &self.synced {
            let json = db::get_activity_streams(pool, id).await?;
            if let Some(ride) = json.and_then(|json| synced_ride(*date, &json, &self.ftp_history)) {
                totals.figures.add_synced(&ride);
            }
        }
        Ok(totals)
    }
}

/// Keeps the last totals for as long as they are right.
#[derive(Debug, Default)]
pub struct RideTotalsStore {
    last: Mutex<Option<(u64, Arc<RideTotals>)>>,
}

impl RideTotalsStore {
    /// The totals of every ride as the database has them now.
    ///
    /// Reads the samples only when a ride, its FTP or its plan changed since the last call.
    /// Callers that arrive while the samples are being read wait for that one reading and
    /// share it, so there is never more than one under way.
    pub async fn get(&self, pool: &SqlitePool) -> Result<Arc<RideTotals>> {
        let mut last = self.last.lock().await;
        let sources = Sources::load(pool).await?;
        let key = sources.key();
        if let Some((_, totals)) = last.as_ref().filter(|(k, _)| *k == key) {
            return Ok(Arc::clone(totals));
        }
        let totals = Arc::new(sources.add_up(pool).await?);
        *last = Some((key, Arc::clone(&totals)));
        Ok(totals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db::testing::{sample_workout, test_pool};
    use crate::data::session::{DataPoint, Session};
    use crate::training::analytics::{compute_hr_zones, compute_power_curve, compute_zone_seconds};
    use chrono::{Duration, TimeZone, Utc};
    use sqlx::AssertSqlSafe;

    async fn run(pool: &SqlitePool, sql: &str) {
        sqlx::query(AssertSqlSafe(sql.to_string()))
            .execute(pool)
            .await
            .unwrap();
    }

    async fn activity(pool: &SqlitePool, id: &str, date: &str, sport: &str, streams: &str) {
        run(
            pool,
            &format!(
                "INSERT INTO intervals_activities (icu_id, date, name, sport_type)
                 VALUES ('{id}', '{date}', 'Test', '{sport}')"
            ),
        )
        .await;
        db::save_activity_streams(pool, id, streams).await.unwrap();
    }

    fn streams(watts: u32, bpm: u32, secs: usize) -> String {
        serde_json::json!([
            {"type": "watts", "data": vec![watts; secs]},
            {"type": "heartrate", "data": vec![bpm; secs]},
        ])
        .to_string()
    }

    /// A ride recorded here, at `watts` on a target of the same, on 10 August.
    async fn session(pool: &SqlitePool, watts: u32, secs: u32, workout: Option<i64>) -> i64 {
        let mut session = Session::new(workout);
        session.started_at = Utc
            .with_ymd_and_hms(2026, 8, 10, 12, 0, 0)
            .single()
            .expect("hardcoded valid time");
        session.ended_at = Some(session.started_at + Duration::seconds(secs as i64));
        session.ftp_watts = Some(200);
        session.data_points = (0..secs)
            .map(|i| DataPoint {
                elapsed_secs: i,
                power_watts: Some(watts),
                target_watts: Some(watts),
                heart_rate_bpm: Some(150),
                cadence_rpm: Some(90),
                speed_kmh: None,
                altitude_m: None,
                lat: None,
                lng: None,
            })
            .collect();
        db::upsert_session(pool, None, &session).await.unwrap()
    }

    #[tokio::test]
    async fn should_add_up_every_ride_once() {
        let pool = test_pool().await;
        activity(&pool, "old", "2026-06-01", "Ride", &streams(200, 100, 10)).await;
        activity(&pool, "new", "2026-08-05", "Ride", &streams(150, 190, 5)).await;
        activity(&pool, "junk", "2026-08-06", "Ride", "not json").await;
        activity(&pool, "run", "2026-08-08", "Run", &streams(900, 150, 10)).await;
        // The synced copy of a ride recorded here: counting it would count that ride twice.
        activity(&pool, "copy", "2026-08-10", "Ride", &streams(900, 150, 10)).await;
        let id = session(&pool, 180, 7, None).await;
        run(
            &pool,
            &format!("UPDATE sessions SET icu_id = 'copy' WHERE id = {id}"),
        )
        .await;
        // Still being ridden: not a ride yet.
        let unfinished = session(&pool, 800, 60, None).await;
        run(
            &pool,
            &format!("UPDATE sessions SET ended_at = NULL WHERE id = {unfinished}"),
        )
        .await;

        let totals = RideTotalsStore::default().get(&pool).await.unwrap();
        let cutoff = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap();
        assert_eq!(
            compute_power_curve(&totals.figures, cutoff)[..2],
            [(200, 180), (200, 0)]
        );
        // No FTP on record for the synced rides: the profile's own decides, and may differ from
        // one draw to the next without another load. The app's ride keeps its own 200 W.
        assert_eq!(
            compute_zone_seconds(&totals.figures, 200),
            [0, 5, 7, 10, 0, 0, 0]
        );
        assert_eq!(
            compute_zone_seconds(&totals.figures, 400),
            [15, 0, 7, 0, 0, 0, 0]
        );
        assert_eq!(compute_hr_zones(&totals.figures, 200), [10, 0, 7, 0, 5]);
    }

    /// The whole point: with nothing changed, no ride is opened again.
    #[tokio::test]
    async fn should_hand_out_the_same_totals_while_no_ride_changed() {
        let pool = test_pool().await;
        activity(&pool, "ride", "2026-08-05", "Ride", &streams(200, 150, 10)).await;
        session(&pool, 180, 60, None).await;
        let store = RideTotalsStore::default();
        let first = store.get(&pool).await.unwrap();
        // Changes that say nothing about any ride's samples.
        run(&pool, "UPDATE athletes SET ftp_watts = 300").await;
        run(&pool, "UPDATE sessions SET title = 'Renamed'").await;
        let again = store.get(&pool).await.unwrap();
        assert!(Arc::ptr_eq(&first, &again), "the samples were read again");
    }

    #[tokio::test]
    async fn should_read_the_rides_again_whenever_the_totals_could_differ() {
        let pool = test_pool().await;
        let workout = db::save_workout(&pool, &sample_workout()).await.unwrap();
        activity(&pool, "ride", "2026-08-05", "Ride", &streams(200, 150, 10)).await;
        let id = session(&pool, 200, 1200, Some(workout)).await;
        session(&pool, 180, 60, None).await;
        let store = RideTotalsStore::default();
        let mut before = store.get(&pool).await.unwrap();

        let of_ride = |set: &str| format!("UPDATE sessions SET {set} WHERE id = {id}");
        let longer = streams(210, 150, 100);
        let longer = format!("UPDATE activity_streams SET streams_json = '{longer}'");
        let planned = "UPDATE workouts SET duration_secs = 3600".to_string();
        let moved = "UPDATE intervals_activities SET date = '2026-08-04'".to_string();
        let ftp = "INSERT INTO ftp_history (date, ftp_watts, source)
                   VALUES ('2026-08-01', 180, 'manual')";
        let linked = "UPDATE sessions SET icu_id = 'ride'".to_string();
        for (what, sql) in [
            ("the planned length", planned),
            ("the ride's FTP", of_ride("ftp_watts = 250")),
            ("how it felt", of_ride("rpe = 9")),
            ("its day", of_ride("started_at = '2026-08-09T12:00:00Z'")),
            ("that it was a test", of_ride("is_ftp_test = 1")),
            ("its samples", of_ride("data_points_json = '[]'")),
            (
                "a deleted ride",
                format!("DELETE FROM sessions WHERE id = {id}"),
            ),
            ("a synced ride's streams", longer),
            ("a synced ride's day", moved),
            ("the FTP history", ftp.to_string()),
            ("a synced ride linked", linked),
        ] {
            run(&pool, &sql).await;
            let after = store.get(&pool).await.unwrap();
            assert!(!Arc::ptr_eq(&before, &after), "{what} went unnoticed");
            assert_ne!(before, after, "{what} changed nothing: it tests nothing");
            before = after;
        }
    }

    #[tokio::test]
    async fn should_read_the_rides_once_for_callers_that_arrive_together() {
        let pool = test_pool().await;
        activity(&pool, "ride", "2026-08-05", "Ride", &streams(200, 150, 10)).await;
        let store = RideTotalsStore::default();
        let (a, b, c) = tokio::join!(store.get(&pool), store.get(&pool), store.get(&pool));
        let (a, b, c) = (a.unwrap(), b.unwrap(), c.unwrap());
        assert!(Arc::ptr_eq(&a, &b) && Arc::ptr_eq(&b, &c));
    }

    #[tokio::test]
    async fn should_keep_nothing_when_a_reading_fails() {
        let pool = test_pool().await;
        activity(&pool, "ride", "2026-08-05", "Ride", &streams(200, 150, 10)).await;
        let store = RideTotalsStore::default();
        run(&pool, "ALTER TABLE activity_streams RENAME TO gone").await;
        assert!(store.get(&pool).await.is_err());
        run(&pool, "ALTER TABLE gone RENAME TO activity_streams").await;
        let totals = store.get(&pool).await.unwrap();
        assert_ne!(*totals, RideTotals::default());
    }
}
