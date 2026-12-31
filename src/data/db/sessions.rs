//! Recorded rides: writing them, checkpointing one in progress, and the Intervals.icu links that stop a ride being counted twice.

use anyhow::Result;

// Reconciling a ride against Intervals.icu reads the mirror.
use super::{load_intervals_activities, IntervalsActivity};
use crate::data::session::{DataPoint, Session};
use crate::training::integrity::Verdict;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{AssertSqlSafe, Row, SqlitePool};

/// Read a ride's `started_at`, which every caller needs and none can do without.
///
/// A timestamp that will not parse means the row is damaged. Falling back to
/// `Utc::now()` is the one thing that must not happen: it silently re-dates the
/// ride to today, where it inflates today's CTL and ATL, lands on today's page
/// in the calendar, and feeds the coach a session the rider never did — all
/// while looking entirely plausible. The epoch is wrong too, but inertly so:
/// the ride sorts to the bottom of history, falls outside every rolling window,
/// and is obviously broken to anyone who looks at it.
///
/// The row is kept rather than skipped, for the same reason an unreadable blob
/// keeps its row: a ride that vanishes with no explanation is worse than one
/// that is visibly wrong.
fn parse_started_at(raw: &str, session_id: i64) -> DateTime<Utc> {
    match DateTime::parse_from_rfc3339(raw) {
        Ok(dt) => dt.with_timezone(&Utc),
        Err(e) => {
            tracing::error!(
                "session {session_id}: started_at {raw:?} is unreadable ({e}) \
                 — dating it to the epoch so it cannot distort recent training load"
            );
            DateTime::UNIX_EPOCH
        }
    }
}

/// A ride reduced to the figures the list views actually need, read straight
/// from columns without touching `data_points_json`.
///
/// A recorded second costs roughly 140–210 bytes of JSON, so an hour of riding
/// is a half-megabyte blob. Deserialising every ride ever recorded on every page
/// navigation is what this type exists to avoid; reach for
/// [`load_session_records`] only when the samples themselves are needed.
#[derive(Debug, Clone)]
pub struct SessionSummary {
    /// Identifies the ride so callers can go on to load or act on it. Carried
    /// for that purpose rather than because a summary reader needs it today.
    #[allow(dead_code)]
    pub id: i64,
    pub started_at: DateTime<Utc>,
    pub duration_secs: u64,
    pub normalised_power: Option<f32>,
    pub average_power: Option<f32>,
    pub kilojoules: f32,
    /// FTP at ride time; `None` for rides recorded before it was stamped.
    pub ftp_watts: Option<u32>,
    pub rpe: Option<u8>,
    /// Name to file the ride under: its own title, else the workout's.
    pub workout_name: Option<String>,
    pub uploaded_to_icu: bool,
    pub icu_id: Option<String>,
    /// What the integrity check made of the ride, as stored at save time.
    ///
    /// An unassessed row — every row written before the check existed, until
    /// the backfill reaches it — reads as trusted, so a ride never disappears
    /// from the chart merely because nothing has looked at it yet.
    pub integrity: Verdict,
    /// Set when the rider has said to count this ride anyway.
    pub integrity_dismissed: bool,
}

impl SessionSummary {
    /// Training Stress Score, scored against the FTP the ride was ridden at.
    ///
    /// `fallback_ftp` is used only when the ride carries no stamped FTP, matching
    /// [`Session::tss`].
    pub fn tss(&self, fallback_ftp: u32) -> Option<f32> {
        let ftp = self.ftp_watts.unwrap_or(fallback_ftp);
        if ftp == 0 {
            return None;
        }
        let np = self.normalised_power?;
        let intensity = np / ftp as f32;
        let hours = self.duration_secs as f32 / 3600.0;
        Some(intensity.powi(2) * hours * 100.0)
    }

    /// Is this ride already represented in `intervals_activities`?
    ///
    /// True whether the app uploaded it directly or it came back from
    /// Intervals.icu after a round trip through Garmin or Strava and was matched
    /// to it. Load calculations must skip such rides, since the same training
    /// stress arrives again through the Intervals.icu figures.
    pub fn counted_via_intervals(&self) -> bool {
        self.uploaded_to_icu || self.icu_id.is_some()
    }

    /// Whether the figures derived from this ride may be counted.
    ///
    /// Mirrors [`crate::data::session::Session::numbers_are_trusted`], reading
    /// the stored judgement rather than recomputing it from the sample blob —
    /// which is the whole reason the verdict is a column.
    pub fn numbers_are_trusted(&self) -> bool {
        self.integrity_dismissed || self.integrity.is_trusted()
    }
}

#[cfg(test)]
impl SessionRecord {
    /// Reduce a fully-loaded ride to its summary. The app reads summaries with
    /// [`load_session_summaries`]; tests build rides, and need theirs.
    pub fn summary(&self) -> SessionSummary {
        SessionSummary {
            id: self.session.id,
            started_at: self.session.started_at,
            duration_secs: self.session.duration_secs(),
            normalised_power: self.session.normalised_power(),
            average_power: self.session.average_power(),
            kilojoules: self.session.kilojoules(),
            ftp_watts: self.session.ftp_watts,
            rpe: self.session.rpe,
            workout_name: self.workout_name.clone(),
            uploaded_to_icu: self.uploaded_to_icu,
            icu_id: self.session.icu_id.clone(),
            // Recomputed rather than read: a record holds the samples, so the
            // answer is available here without a second query, and a summary
            // made this way cannot disagree with the ride it was made from.
            integrity: crate::training::integrity::check(&self.session),
            integrity_dismissed: self.session.integrity_dismissed,
        }
    }
}

/// Every completed ride, as summaries. Does not read `data_points_json`.
pub async fn load_session_summaries(pool: &SqlitePool) -> Result<Vec<SessionSummary>> {
    let rows = sqlx::query(
        "SELECT s.id, s.started_at, s.duration_secs, s.normalised_power,
                s.average_power, s.kilojoules, s.ftp_watts, s.rpe, s.icu_id,
                s.uploaded_to_icu, s.integrity, s.integrity_dismissed,
                COALESCE(s.title, w.name) AS workout_name
         FROM sessions s
         LEFT JOIN workouts w ON s.workout_id = w.id
         WHERE s.ended_at IS NOT NULL
         ORDER BY s.started_at DESC",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| SessionSummary {
            id: r.get("id"),
            started_at: parse_started_at(r.get::<&str, _>("started_at"), r.get("id")),
            duration_secs: r.get::<Option<i64>, _>("duration_secs").unwrap_or(0).max(0) as u64,
            normalised_power: r
                .get::<Option<f64>, _>("normalised_power")
                .map(|v| v as f32),
            average_power: r.get::<Option<f64>, _>("average_power").map(|v| v as f32),
            kilojoules: r.get::<Option<f64>, _>("kilojoules").unwrap_or(0.0) as f32,
            ftp_watts: super::stored_count(r.get("ftp_watts")),
            rpe: r.get::<Option<i64>, _>("rpe").map(|v| v as u8),
            workout_name: r.get("workout_name"),
            uploaded_to_icu: r.get::<i64, _>("uploaded_to_icu") != 0,
            icu_id: r.get("icu_id"),
            integrity: r
                .get::<Option<&str>, _>("integrity")
                .map(Verdict::from_json)
                .unwrap_or_default(),
            integrity_dismissed: r.get::<i64, _>("integrity_dismissed") != 0,
        })
        .collect())
}

/// Fill in the metric columns for rides written before they existed. Reads the
/// blobs once, at migration, so no later read has to.
pub(super) async fn backfill_session_metrics(pool: &SqlitePool) -> Result<()> {
    let rows = sqlx::query(
        "SELECT id, started_at, ended_at, data_points_json
           FROM sessions
          WHERE duration_secs IS NULL AND ended_at IS NOT NULL",
    )
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }

    tracing::info!("Backfilling ride metrics for {} sessions", rows.len());
    for r in rows {
        let id: i64 = r.get("id");
        let data_points: Vec<DataPoint> = match serde_json::from_str(r.get("data_points_json")) {
            Ok(p) => p,
            Err(e) => {
                tracing::error!("session {id}: cannot backfill metrics ({e})");
                continue;
            }
        };
        let mut session = Session::new(None);
        session.started_at = parse_started_at(r.get::<&str, _>("started_at"), id);
        session.ended_at = r
            .get::<Option<&str>, _>("ended_at")
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc));
        session.data_points = data_points;
        write_session_metrics(pool, id, &session).await?;
    }
    Ok(())
}

/// Recompute and store the metric columns for one ride.
async fn write_session_metrics(pool: &SqlitePool, id: i64, session: &Session) -> Result<()> {
    sqlx::query(
        "UPDATE sessions
            SET duration_secs = ?, normalised_power = ?, average_power = ?, kilojoules = ?,
                integrity = ?
          WHERE id = ?",
    )
    .bind(session.duration_secs() as i64)
    .bind(session.normalised_power().map(|v| v as f64))
    .bind(session.average_power().map(|v| v as f64))
    .bind(session.kilojoules() as f64)
    // Judged here for the same reason the metrics are: the answer needs the
    // samples, and every reader of it has deliberately been kept away from them.
    // Deliberately not touching `integrity_dismissed` — a rewritten ride keeps
    // the rider's decision about it.
    .bind(crate::training::integrity::check(session).to_json())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Link the rides recorded before rides knew their route (schema v9) to the
/// saved route each rode, and say whether the rider's own effort set its
/// speed. The ride's title is no guide — it is the name inside the GPX, the
/// saved route's is the rider's own, and three routes can share one — so a
/// ride is linked to the saved route its track rode from start to finish
/// (`route_link::rode`). `load` reads a saved route's GPX — passed in so a
/// test needs no files. Returns how many rides were linked.
pub async fn link_old_route_rides(
    pool: &SqlitePool,
    load: &dyn Fn(&super::SavedRoute) -> Option<crate::data::route::Route>,
) -> Result<usize> {
    use crate::data::route_link;
    let routes: Vec<(i64, crate::data::route::Route)> = super::load_routes(pool)
        .await?
        .iter()
        .filter_map(|saved| Some((saved.id, load(saved)?)))
        .collect();
    if routes.is_empty() {
        return Ok(0);
    }
    let rows = sqlx::query(
        "SELECT id, data_points_json FROM sessions
          WHERE route_id IS NULL AND ended_at IS NOT NULL",
    )
    .fetch_all(pool)
    .await?;
    let mut linked = 0;
    for r in rows {
        let id: i64 = r.get("id");
        let Ok(points) = serde_json::from_str::<Vec<DataPoint>>(r.get("data_points_json")) else {
            continue;
        };
        let track = route_link::track(&points);
        if track.is_empty() {
            continue;
        }
        let Some((route_id, _)) = routes
            .iter()
            .find(|(_, route)| route_link::rode(&track, route))
        else {
            continue;
        };
        sqlx::query("UPDATE sessions SET route_id = ?, rider_driven = ? WHERE id = ?")
            .bind(route_id)
            .bind(route_link::rider_driven(&points) as i64)
            .bind(id)
            .execute(pool)
            .await?;
        linked += 1;
    }
    Ok(linked)
}

/// Judge every finished ride that has never been judged.
///
/// Separate from [`backfill_session_metrics`] because the two look for different
/// gaps: that one fills rides written before the metric columns existed, this one
/// fills every ride written before the check did — which, the first time it runs,
/// is all of them.
pub(super) async fn backfill_session_integrity(pool: &SqlitePool) -> Result<()> {
    let rows = sqlx::query(
        "SELECT id, started_at, ended_at, data_points_json
           FROM sessions
          WHERE integrity IS NULL AND ended_at IS NOT NULL",
    )
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }

    tracing::info!("Checking {} previously unassessed rides", rows.len());
    let mut flagged = 0;
    for r in rows {
        let id: i64 = r.get("id");
        let data_points: Vec<DataPoint> = match serde_json::from_str(r.get("data_points_json")) {
            Ok(p) => p,
            Err(e) => {
                // Leaving `integrity` NULL would retry this row on every launch.
                // A ride whose samples cannot be read has nothing to assess, and
                // reads as trusted everywhere; record that rather than re-deciding
                // it forever.
                tracing::error!("session {id}: cannot assess ({e}) — recording it as trusted");
                set_session_integrity(pool, id, "[]").await?;
                continue;
            }
        };
        let mut session = Session::new(None);
        session.started_at = parse_started_at(r.get::<&str, _>("started_at"), id);
        session.ended_at = r
            .get::<Option<&str>, _>("ended_at")
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc));
        session.data_points = data_points;

        let verdict = crate::training::integrity::check(&session);
        if !verdict.is_trusted() {
            flagged += 1;
            tracing::info!("session {id}: {:?}", verdict.concerns());
        }
        set_session_integrity(pool, id, &verdict.to_json()).await?;
    }
    if flagged > 0 {
        tracing::info!("{flagged} ride(s) flagged for review");
    }
    Ok(())
}

/// Store one ride's verdict without touching anything else about it.
async fn set_session_integrity(pool: &SqlitePool, id: i64, verdict_json: &str) -> Result<()> {
    sqlx::query("UPDATE sessions SET integrity = ? WHERE id = ?")
        .bind(verdict_json)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Record that the rider has seen what was found in a ride and wants it counted.
///
/// The concern list is left in place: the ride goes on saying what looked wrong,
/// it just stops being held back over it.
pub async fn dismiss_session_integrity(pool: &SqlitePool, session_id: i64) -> Result<()> {
    sqlx::query("UPDATE sessions SET integrity_dismissed = 1 WHERE id = ?")
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Persist a completed session and return its new DB id.
pub async fn save_session(pool: &SqlitePool, session: &Session) -> Result<i64> {
    upsert_session(pool, None, session).await
}

/// Write a session, inserting a new row or overwriting an existing one.
///
/// `id` is `None` for a ride that has never been written and `Some` for one that
/// is already on disk — which is how mid-ride checkpoints keep updating a single
/// row rather than accumulating a row per checkpoint. A row whose `ended_at` is
/// NULL is a ride that was interrupted; see [`load_unfinished_sessions`].
pub async fn upsert_session(pool: &SqlitePool, id: Option<i64>, session: &Session) -> Result<i64> {
    let data_points_json = serde_json::to_string(&session.data_points)?;
    let started_at = session.started_at.to_rfc3339();
    let ended_at = session.ended_at.map(|t| t.to_rfc3339());

    let row_id = match id {
        Some(existing) => {
            sqlx::query(
                "UPDATE sessions
                    SET workout_id = ?, started_at = ?, ended_at = ?, data_points_json = ?,
                        ftp_watts = ?, title = ?, icu_id = ?, is_ftp_test = ?,
                        route_id = ?, rider_driven = ?
                  WHERE id = ?",
            )
            .bind(session.workout_id)
            .bind(&started_at)
            .bind(&ended_at)
            .bind(&data_points_json)
            .bind(session.ftp_watts.map(|v| v as i64))
            .bind(session.title.as_deref())
            .bind(session.icu_id.as_deref())
            .bind(session.is_ftp_test as i64)
            .bind(session.route_id)
            .bind(session.rider_driven as i64)
            .bind(existing)
            .execute(pool)
            .await?;
            existing
        }
        None => {
            let result = sqlx::query(
                "INSERT INTO sessions (workout_id, started_at, ended_at, data_points_json,
                                       ftp_watts, title, icu_id, is_ftp_test,
                                       route_id, rider_driven)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(session.workout_id)
            .bind(&started_at)
            .bind(&ended_at)
            .bind(&data_points_json)
            .bind(session.ftp_watts.map(|v| v as i64))
            .bind(session.title.as_deref())
            .bind(session.icu_id.as_deref())
            .bind(session.is_ftp_test as i64)
            .bind(session.route_id)
            .bind(session.rider_driven as i64)
            .execute(pool)
            .await?;
            result.last_insert_rowid()
        }
    };

    // Derive the list-view metrics once, here, so no read path has to reopen the
    // blob to get them back.
    write_session_metrics(pool, row_id, session).await?;
    Ok(row_id)
}

/// Write a mid-ride checkpoint, inserting the row on the first call and updating
/// it thereafter. Returns the row id.
///
/// Unlike [`upsert_session`] this never writes `ended_at`, and its UPDATE matches
/// only rows that are still unfinished. Both matter because a checkpoint issued
/// just before the rider finishes can land *after* the finishing write: the
/// `ended_at IS NULL` guard turns that late checkpoint into a no-op instead of
/// letting it reopen a completed ride or truncate its final seconds.
pub async fn checkpoint_session(
    pool: &SqlitePool,
    id: Option<i64>,
    session: &Session,
) -> Result<i64> {
    let data_points_json = serde_json::to_string(&session.data_points)?;
    let started_at = session.started_at.to_rfc3339();

    match id {
        Some(existing) => {
            sqlx::query(
                "UPDATE sessions
                    SET workout_id = ?, started_at = ?, data_points_json = ?,
                        ftp_watts = ?, title = ?, is_ftp_test = ?,
                        route_id = ?, rider_driven = ?
                  WHERE id = ? AND ended_at IS NULL",
            )
            .bind(session.workout_id)
            .bind(&started_at)
            .bind(&data_points_json)
            .bind(session.ftp_watts.map(|v| v as i64))
            .bind(session.title.as_deref())
            .bind(session.is_ftp_test as i64)
            .bind(session.route_id)
            .bind(session.rider_driven as i64)
            .bind(existing)
            .execute(pool)
            .await?;
            Ok(existing)
        }
        None => {
            let result = sqlx::query(
                "INSERT INTO sessions (workout_id, started_at, ended_at, data_points_json,
                                       ftp_watts, title, is_ftp_test, route_id, rider_driven)
                 VALUES (?, ?, NULL, ?, ?, ?, ?, ?, ?)",
            )
            .bind(session.workout_id)
            .bind(&started_at)
            .bind(&data_points_json)
            .bind(session.ftp_watts.map(|v| v as i64))
            .bind(session.title.as_deref())
            .bind(session.is_ftp_test as i64)
            .bind(session.route_id)
            .bind(session.rider_driven as i64)
            .execute(pool)
            .await?;
            Ok(result.last_insert_rowid())
        }
    }
}

/// Rides that were checkpointed but never finished — the app was closed, crashed
/// or lost power mid-session. Offered back to the rider at startup.
pub async fn load_unfinished_sessions(pool: &SqlitePool) -> Result<Vec<SessionRecord>> {
    load_session_records_where(pool, "s.ended_at IS NULL", None).await
}

/// Close out a recovered ride, stamping the end time the rider actually stopped at.
pub async fn finalise_session(pool: &SqlitePool, id: i64, ended_at: &str) -> Result<()> {
    sqlx::query("UPDATE sessions SET ended_at = ? WHERE id = ?")
        .bind(ended_at)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Link a session to the Intervals.icu activity that is the same ride, or pass
/// `None` to unlink it.
pub async fn set_session_icu_id(
    pool: &SqlitePool,
    session_id: i64,
    icu_id: Option<&str>,
) -> Result<()> {
    sqlx::query("UPDATE sessions SET icu_id = ? WHERE id = ?")
        .bind(icu_id)
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Unlink a ride from its Intervals.icu activity at the rider's request, and
/// remember the decision so the matcher does not pair them again.
pub async fn unlink_session_from_icu(pool: &SqlitePool, session_id: i64) -> Result<()> {
    sqlx::query("UPDATE sessions SET icu_id = NULL, icu_link_rejected = 1 WHERE id = ?")
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Match unlinked local sessions against synced Intervals.icu activities and record
/// the links found. Returns how many new links were made.
///
/// Runs after an Intervals.icu sync and after a session is saved, because either
/// record can arrive first: a ride recorded today reaches Intervals.icu hours later
/// via Garmin, while a FIT file imported from an old ride may arrive long after
/// Intervals.icu already knew about it.
///
/// Only the recent past is considered — re-examining years of history on every sync
/// would be wasted work, and a ride old enough to have fallen out of this window has
/// long since been matched or will never match.
pub async fn reconcile_icu_links(pool: &SqlitePool) -> Result<usize> {
    const RECONCILE_WINDOW_DAYS: i64 = 60;
    reconcile_icu_links_within(pool, Some(RECONCILE_WINDOW_DAYS)).await
}

/// [`reconcile_icu_links`] over the last `window_days`, or every session when
/// `None` — what a Garmin history import needs, since it brings in years of
/// activities at once, each of which may be a ride recorded here.
pub async fn reconcile_icu_links_within(
    pool: &SqlitePool,
    window_days: Option<i64>,
) -> Result<usize> {
    use crate::data::dedupe;

    let cutoff = window_days
        .map(|days| (Utc::now() - chrono::Duration::days(days)).to_rfc3339())
        .unwrap_or_default();

    let unmatched = unmatched_session_ids(pool, &cutoff).await?;
    if unmatched.is_empty() {
        return Ok(0);
    }

    // An activity already claimed by another session must not be claimed twice.
    let mut taken: std::collections::HashSet<String> =
        sqlx::query("SELECT icu_id FROM sessions WHERE icu_id IS NOT NULL")
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| r.get::<String, _>("icu_id"))
            .collect();

    let activities = load_intervals_activities(pool).await?;
    let mut linked = 0;

    // One ride's samples in memory at a time: they are megabytes each, and the
    // match only wants a duration and a distance from them.
    for id in unmatched {
        let Some(record) = load_session_records_where(pool, "s.id = ?", Some(id))
            .await?
            .pop()
        else {
            continue;
        };
        let candidates: Vec<&IntervalsActivity> = activities
            .iter()
            .filter(|a| !taken.contains(&a.icu_id))
            .collect();
        if let Some(activity) = dedupe::find_match(&record.session, candidates) {
            set_session_icu_id(pool, record.session.id, Some(&activity.icu_id)).await?;
            taken.insert(activity.icu_id.clone());
            linked += 1;
            tracing::info!(
                "Linked session {} to Intervals.icu activity {}",
                record.session.id,
                activity.icu_id
            );
        }
    }

    Ok(linked)
}

/// The finished rides started at `cutoff` (RFC 3339, UTC) or later that no activity
/// is linked to, newest first. Rides the rider has explicitly unlinked are left out:
/// they must not be paired up again.
async fn unmatched_session_ids(pool: &SqlitePool, cutoff: &str) -> Result<Vec<i64>> {
    let rows = sqlx::query(
        "SELECT id, started_at FROM sessions
         WHERE ended_at IS NOT NULL AND icu_id IS NULL AND icu_link_rejected = 0
         ORDER BY started_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.get::<i64, _>("id"), r.get::<String, _>("started_at")))
        .filter(|(id, started)| parse_started_at(started, *id).to_rfc3339().as_str() >= cutoff)
        .map(|(id, _)| id)
        .collect())
}

/// The Intervals.icu activities already accounted for by a local session. Callers
/// use this to show and count each ride once.
pub async fn linked_icu_ids(pool: &SqlitePool) -> Result<std::collections::HashSet<String>> {
    let rows = sqlx::query("SELECT icu_id FROM sessions WHERE icu_id IS NOT NULL")
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(|r| r.get::<String, _>("icu_id"))
        .collect())
}

/// Rename a saved activity. An empty `title` clears the name, so the session
/// falls back to its linked workout's name (or "Unstructured Ride").
pub async fn set_session_title(pool: &SqlitePool, session_id: i64, title: &str) -> Result<()> {
    let trimmed = title.trim();
    let value = (!trimmed.is_empty()).then_some(trimmed);
    sqlx::query("UPDATE sessions SET title = ? WHERE id = ?")
        .bind(value)
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Update the RPE score on an already-saved session.
pub async fn save_session_rpe(pool: &SqlitePool, session_id: i64, rpe: u8) -> Result<()> {
    sqlx::query("UPDATE sessions SET rpe = ? WHERE id = ?")
        .bind(rpe as i64)
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_session(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM sessions WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// A stored session row, joined with its workout name.
#[derive(Clone)]
pub struct SessionRecord {
    pub session: Session,
    pub workout_name: Option<String>,
    /// True when this session was successfully uploaded to Intervals.icu.
    /// Such sessions are excluded from local CTL calculation; they are already
    /// counted via `intervals_activities`.
    #[cfg_attr(not(test), allow(dead_code))] // the app asks a summary, not a whole ride
    pub uploaded_to_icu: bool,
}

/// Returns true if any session already has the given `started_at` timestamp — used
/// to prevent re-importing the same FIT file twice.
pub async fn session_exists_at(pool: &SqlitePool, started_at: &DateTime<Utc>) -> Result<bool> {
    let ts = started_at.to_rfc3339();
    let row = sqlx::query("SELECT 1 FROM sessions WHERE started_at = ? LIMIT 1")
        .bind(&ts)
        .fetch_optional(pool)
        .await?;
    Ok(row.is_some())
}

/// Load all sessions, newest first, joined with workout names.
/// Every completed ride. Rides still in progress (checkpointed but not finished)
/// are excluded — they must not reach history, the fitness curve or the calendar
/// until the rider has actually finished or recovered them.
pub async fn load_session_records(pool: &SqlitePool) -> Result<Vec<SessionRecord>> {
    load_session_records_where(pool, "s.ended_at IS NOT NULL", None).await
}

/// One finished ride with its samples, or `None` when there is no such ride.
pub async fn load_session_record(pool: &SqlitePool, id: i64) -> Result<Option<SessionRecord>> {
    let found = load_session_records_where(pool, "s.ended_at IS NOT NULL AND s.id = ?", Some(id));
    Ok(found.await?.pop())
}

/// Everything about a finished ride that what is worked out from its samples depends on,
/// without the samples. Two equal stamps mean the same answers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SampleStamp {
    pub id: i64,
    /// How long the ride's workout is planned to be.
    pub planned_secs: Option<u32>,
    started_at: String,
    ftp_watts: Option<i64>,
    rpe: Option<i64>,
    is_ftp_test: bool,
    /// The size of the stored samples, which SQLite knows without reading them.
    bytes: i64,
}

/// A stamp for every finished ride, newest first. Never reads a ride's samples.
pub async fn session_sample_stamps(pool: &SqlitePool) -> Result<Vec<SampleStamp>> {
    let rows = sqlx::query(
        "SELECT s.id, s.started_at, s.ftp_watts, s.rpe, s.is_ftp_test,
                octet_length(s.data_points_json) AS bytes, w.duration_secs AS planned_secs
         FROM sessions s
         LEFT JOIN workouts w ON s.workout_id = w.id
         WHERE s.ended_at IS NOT NULL
         ORDER BY s.started_at DESC, s.id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| SampleStamp {
            id: r.get("id"),
            planned_secs: super::stored_count(r.get("planned_secs")),
            started_at: r.get("started_at"),
            ftp_watts: r.get("ftp_watts"),
            rpe: r.get("rpe"),
            is_ftp_test: r.get::<i64, _>("is_ftp_test") != 0,
            bytes: r.get("bytes"),
        })
        .collect())
}

/// The finished rides of the saved route `route_id` that the rider drove:
/// the ones a ghost can be made of (`data::ghost::fastest`).
pub async fn load_route_rides(pool: &SqlitePool, route_id: i64) -> Result<Vec<Session>> {
    let records = load_session_records_where(
        pool,
        "s.ended_at IS NOT NULL AND s.rider_driven = 1 AND s.route_id = ?",
        Some(route_id),
    )
    .await?;
    Ok(records.into_iter().map(|r| r.session).collect())
}

/// Shared body of the full-fidelity session loaders. `predicate` is a trusted
/// literal supplied by this module only — never user input, so it is inlined
/// rather than bound (there is no way to parameterise a WHERE clause in SQL).
/// Its one `?`, if it has one, is bound to `value`.
async fn load_session_records_where(
    pool: &SqlitePool,
    predicate: &'static str,
    value: Option<i64>,
) -> Result<Vec<SessionRecord>> {
    let sql = format!(
        "SELECT s.id, s.workout_id, s.started_at, s.ended_at, s.data_points_json,
                s.uploaded_to_icu, s.rpe, s.ftp_watts, s.title, s.icu_id,
                s.integrity_dismissed, s.is_ftp_test, s.route_id, s.rider_driven,
                COALESCE(s.title, w.name) AS workout_name
         FROM sessions s
         LEFT JOIN workouts w ON s.workout_id = w.id
         WHERE {predicate}
         ORDER BY s.started_at DESC"
    );
    // `predicate` is `&'static str` from this module; any value is bound.
    let mut query = sqlx::query(AssertSqlSafe(sql));
    if let Some(v) = value {
        query = query.bind(v);
    }
    let rows = query.fetch_all(pool).await?;

    let mut records = Vec::new();
    for r in rows {
        let session_id: i64 = r.get("id");
        // A blob that will not parse means the ride's samples are gone. Keep the
        // row so the ride is still listed, but say so — silently substituting an
        // empty ride makes it show 0 TSS and vanish from the fitness curve with
        // no indication anything was lost.
        let data_points: Vec<DataPoint> = match serde_json::from_str(r.get("data_points_json")) {
            Ok(points) => points,
            Err(e) => {
                tracing::error!(
                    "session {session_id}: data points unreadable ({e}) — treating as empty"
                );
                Vec::new()
            }
        };

        let started_at = parse_started_at(r.get::<&str, _>("started_at"), session_id);

        let ended_at: Option<DateTime<Utc>> = r
            .get::<Option<&str>, _>("ended_at")
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc));

        records.push(SessionRecord {
            session: Session {
                id: session_id,
                workout_id: r.get("workout_id"),
                started_at,
                ended_at,
                data_points,
                rpe: r.get::<Option<i64>, _>("rpe").map(|v| v as u8),
                ftp_watts: super::stored_count(r.get("ftp_watts")),
                title: r.get("title"),
                icu_id: r.get("icu_id"),
                integrity_dismissed: r.get::<i64, _>("integrity_dismissed") != 0,
                is_ftp_test: r.get::<i64, _>("is_ftp_test") != 0,
                route_id: r.get("route_id"),
                rider_driven: r.get::<i64, _>("rider_driven") != 0,
            },
            workout_name: r.get("workout_name"),
            uploaded_to_icu: r.get::<i64, _>("uploaded_to_icu") != 0,
        });
    }
    Ok(records)
}

/// Mark a session as successfully uploaded to Intervals.icu so its TSS is not
/// double-counted alongside the same activity in `intervals_activities`.
pub async fn mark_session_uploaded_to_icu(pool: &SqlitePool, session_id: i64) -> Result<()> {
    sqlx::query("UPDATE sessions SET uploaded_to_icu = 1 WHERE id = ?")
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Load sessions whose start time falls within [start_utc, end_utc] (ISO 8601), newest first.
pub async fn load_sessions_between(
    pool: &SqlitePool,
    start_utc: &str,
    end_utc: &str,
) -> Result<Vec<SessionRecord>> {
    let rows = sqlx::query(
        "SELECT s.id, s.workout_id, s.started_at, s.ended_at, s.data_points_json,
                s.uploaded_to_icu, s.rpe, s.ftp_watts, s.title, s.icu_id,
                s.integrity_dismissed, s.is_ftp_test, s.route_id, s.rider_driven,
                COALESCE(s.title, w.name) AS workout_name
         FROM sessions s
         LEFT JOIN workouts w ON s.workout_id = w.id
         WHERE s.started_at >= ? AND s.started_at <= ? AND s.ended_at IS NOT NULL
         ORDER BY s.started_at ASC",
    )
    .bind(start_utc)
    .bind(end_utc)
    .fetch_all(pool)
    .await?;

    let mut records = Vec::new();
    for r in rows {
        let data_points: Vec<DataPoint> =
            serde_json::from_str(r.get("data_points_json")).unwrap_or_default();
        let started_at = parse_started_at(r.get::<&str, _>("started_at"), r.get("id"));
        let ended_at: Option<DateTime<Utc>> = r
            .get::<Option<&str>, _>("ended_at")
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc));
        records.push(SessionRecord {
            session: Session {
                id: r.get("id"),
                workout_id: r.get("workout_id"),
                started_at,
                ended_at,
                data_points,
                rpe: r.get::<Option<i64>, _>("rpe").map(|v| v as u8),
                ftp_watts: super::stored_count(r.get("ftp_watts")),
                title: r.get("title"),
                icu_id: r.get("icu_id"),
                integrity_dismissed: r.get::<i64, _>("integrity_dismissed") != 0,
                is_ftp_test: r.get::<i64, _>("is_ftp_test") != 0,
                route_id: r.get("route_id"),
                rider_driven: r.get::<i64, _>("rider_driven") != 0,
            },
            workout_name: r.get("workout_name"),
            uploaded_to_icu: r.get::<i64, _>("uploaded_to_icu") != 0,
        });
    }
    Ok(records)
}

/// Load past in-app sessions whose start date (local) falls within [start_date, end_date].
pub async fn load_sessions_for_dates(
    pool: &SqlitePool,
    start_date: NaiveDate,
    end_date: NaiveDate,
) -> Result<Vec<SessionRecord>> {
    use chrono::{Local, TimeZone};
    let start_utc = Local
        .from_local_datetime(&start_date.and_hms_opt(0, 0, 0).expect("valid time"))
        .earliest()
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .unwrap_or_else(chrono::Utc::now);
    let end_utc = Local
        .from_local_datetime(&end_date.and_hms_opt(23, 59, 59).expect("valid time"))
        .latest()
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .unwrap_or_else(chrono::Utc::now);
    load_sessions_between(pool, &start_utc.to_rfc3339(), &end_utc.to_rfc3339()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    // Rides are checked against the mirror and the route list, so these tests
    // reach the sibling modules through the parent's re-exports.
    use crate::data::db::testing::*;
    use crate::data::db::*;

    #[tokio::test]
    async fn should_treat_a_negative_stamped_ftp_as_no_stamp() {
        // An unstamped ride is scored against today's FTP; a wrapped −1 would
        // score it against four billion watts and call every ride easy.
        let pool = test_pool().await;
        let mut ride = Session::new(None);
        ride.ftp_watts = Some(250);
        ride.ended_at = Some(ride.started_at + chrono::Duration::minutes(30));
        let id = save_session(&pool, &ride).await.unwrap();
        sqlx::query("UPDATE sessions SET ftp_watts = -1 WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();

        let summary = load_session_summaries(&pool).await.unwrap();
        assert_eq!(summary.iter().find(|s| s.id == id).unwrap().ftp_watts, None);
        let records = load_session_records(&pool).await.unwrap();
        assert_eq!(
            records
                .iter()
                .find(|r| r.session.id == id)
                .unwrap()
                .session
                .ftp_watts,
            None
        );
        let between = load_sessions_between(&pool, "2000-01-01T00:00:00Z", "2100-01-01T00:00:00Z")
            .await
            .unwrap();
        assert_eq!(
            between
                .iter()
                .find(|r| r.session.id == id)
                .unwrap()
                .session
                .ftp_watts,
            None
        );
    }

    #[tokio::test]
    async fn save_session_persists_data_points() {
        let pool = test_pool().await;
        let mut session = Session::new(None);
        session.data_points.push(DataPoint {
            elapsed_secs: 0,
            power_watts: Some(210),
            target_watts: None,
            heart_rate_bpm: Some(150),
            cadence_rpm: Some(90),
            speed_kmh: Some(32.0),
            lat: None,
            lng: None,
            altitude_m: None,
        });
        let id = save_session(&pool, &session).await.unwrap();
        assert!(id > 0);

        let json: String = sqlx::query("SELECT data_points_json FROM sessions WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("data_points_json");
        let points: Vec<DataPoint> = serde_json::from_str(&json).unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].power_watts, Some(210));
    }

    #[tokio::test]
    async fn save_session_persists_target_and_ftp() {
        let pool = test_pool().await;
        let mut session = Session::new(None);
        session.ftp_watts = Some(250);
        session.data_points.push(DataPoint {
            elapsed_secs: 0,
            power_watts: Some(228),
            target_watts: Some(230),
            heart_rate_bpm: None,
            cadence_rpm: None,
            speed_kmh: None,
            lat: None,
            lng: None,
            altitude_m: None,
        });
        let id = save_session(&pool, &session).await.unwrap();

        let row = sqlx::query("SELECT ftp_watts, data_points_json FROM sessions WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(row.get::<Option<i64>, _>("ftp_watts"), Some(250));
        let points: Vec<DataPoint> =
            serde_json::from_str(row.get::<&str, _>("data_points_json")).unwrap();
        assert_eq!(points[0].target_watts, Some(230));
    }

    /// 2 km due north from 52° N.
    fn north_route() -> crate::data::route::Route {
        let deg = 100.0 / 111_320.0;
        let points = (0..=20)
            .map(|k| crate::data::route::RoutePoint {
                lat: 52.0 + k as f64 * deg,
                lng: 6.0,
                elevation_m: 10.0,
                distance_m: k as f32 * 100.0,
                gradient: 0.0,
            })
            .collect();
        crate::data::route::Route {
            name: "North".into(),
            points,
            total_distance_m: 2_000.0,
            total_gain_m: 0.0,
        }
    }

    /// A finished ride called `title` along `north_route` up to `to_m`, at
    /// `kmh(second)`.
    async fn old_ride(pool: &SqlitePool, title: &str, to_m: f32, kmh: fn(u32) -> f32) -> i64 {
        let deg = 1.0 / 111_320.0;
        let mut ride = Session::new(None);
        ride.title = Some(title.into());
        ride.ended_at = Some(ride.started_at + chrono::Duration::minutes(10));
        let mut d = 0.0f32;
        let mut s = 0u32;
        while d <= to_m {
            ride.data_points.push(DataPoint {
                elapsed_secs: s,
                power_watts: Some(180),
                target_watts: None,
                heart_rate_bpm: None,
                cadence_rpm: None,
                speed_kmh: Some(kmh(s)),
                lat: Some(52.0 + f64::from(d) * deg),
                lng: Some(6.0),
                altitude_m: None,
            });
            d += 5.0;
            s += 1;
        }
        save_session(pool, &ride).await.unwrap()
    }

    #[tokio::test]
    async fn should_link_only_old_rides_that_rode_a_saved_route_to_the_end() {
        let pool = test_pool().await;
        let north = save_route(&pool, "North", "north.gpx", 2_000.0, 0.0)
            .await
            .unwrap();
        save_route(&pool, "South", "south.gpx", 2_000.0, 0.0)
            .await
            .unwrap();
        // Titled as the GPX names the road, not as the rider named the route.
        let own = old_ride(&pool, "Virtual North Road", 2_000.0, |s| {
            24.0 + (s % 7) as f32
        })
        .await;
        let erg = old_ride(&pool, "North Road", 2_000.0, |_| 25.0).await;
        let short = old_ride(&pool, "North Road", 1_000.0, |_| 30.0).await;
        let mut indoors = Session::new(None);
        indoors.title = Some("North".into());
        indoors.ended_at = Some(indoors.started_at);
        indoors.data_points.push(DataPoint {
            elapsed_secs: 1,
            power_watts: Some(200),
            target_watts: None,
            heart_rate_bpm: None,
            cadence_rpm: None,
            speed_kmh: Some(30.0),
            lat: None,
            lng: None,
            altitude_m: None,
        });
        let other = save_session(&pool, &indoors).await.unwrap();
        let mut done = Session::new(None);
        done.title = Some("North".into());
        done.ended_at = Some(done.started_at);
        done.route_id = Some(north);
        done.rider_driven = true;
        let already = save_session(&pool, &done).await.unwrap();

        let load = |s: &SavedRoute| (s.name == "North").then(north_route);
        let n = link_old_route_rides(&pool, &load).await.unwrap();
        assert_eq!(n, 2);

        let by_id = |id: i64| {
            let pool = pool.clone();
            async move {
                sqlx::query_as::<_, (Option<i64>, i64)>(
                    "SELECT route_id, rider_driven FROM sessions WHERE id = ?",
                )
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
            }
        };
        assert_eq!(by_id(own).await, (Some(north), 1));
        assert_eq!(
            by_id(erg).await,
            (Some(north), 0),
            "on the route, but not raceable"
        );
        assert_eq!(by_id(short).await, (None, 0), "given up halfway");
        assert_eq!(
            by_id(other).await,
            (None, 0),
            "named for the route, but no track"
        );
        assert_eq!(by_id(already).await, (Some(north), 1), "left as it was");
        // Run again: nothing more to link.
        assert_eq!(link_old_route_rides(&pool, &load).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn should_load_only_the_routes_finished_rides_the_rider_drove() {
        let pool = test_pool().await;
        let north = save_route(&pool, "North", "north.gpx", 2_000.0, 0.0)
            .await
            .unwrap();
        let south = save_route(&pool, "South", "south.gpx", 2_000.0, 0.0)
            .await
            .unwrap();
        let ride = |route: i64, driven: bool, done: bool| {
            let mut s = Session::new(None);
            s.route_id = Some(route);
            s.rider_driven = driven;
            s.ended_at = done.then_some(s.started_at);
            s
        };
        let keep = save_session(&pool, &ride(north, true, true)).await.unwrap();
        save_session(&pool, &ride(north, false, true))
            .await
            .unwrap();
        checkpoint_session(&pool, None, &ride(north, true, false))
            .await
            .unwrap();
        save_session(&pool, &ride(south, true, true)).await.unwrap();

        let rides = load_route_rides(&pool, north).await.unwrap();
        assert_eq!(rides.iter().map(|s| s.id).collect::<Vec<_>>(), vec![keep]);
    }

    #[tokio::test]
    async fn should_remember_the_route_a_ride_was_on_and_who_set_its_speed() {
        // The ghost is looked up by route and must be the rider's own effort:
        // both have to come back exactly as written, through a checkpoint as
        // well as a finish.
        let pool = test_pool().await;
        sqlx::query(
            "INSERT INTO routes (id, name, file_name, distance_m, elevation_gain_m, added_at)
             VALUES (7, 'Alpe', 'alpe.gpx', 13800, 1071, '2026-09-01T09:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let mut ride = Session::new(None);
        ride.route_id = Some(7);
        ride.rider_driven = true;
        let id = checkpoint_session(&pool, None, &ride).await.unwrap();
        let unfinished = load_unfinished_sessions(&pool).await.unwrap();
        assert_eq!(unfinished[0].session.route_id, Some(7));
        assert!(unfinished[0].session.rider_driven);

        ride.ended_at = Some(chrono::Utc::now());
        ride.rider_driven = false;
        upsert_session(&pool, Some(id), &ride).await.unwrap();
        let mut plain = Session::new(None);
        plain.ended_at = Some(chrono::Utc::now());
        save_session(&pool, &plain).await.unwrap();

        let loaded = load_session_records(&pool).await.unwrap();
        let on_route: Vec<_> = loaded
            .iter()
            .filter(|r| r.session.route_id == Some(7))
            .collect();
        assert_eq!(on_route.len(), 1);
        assert!(
            !on_route[0].session.rider_driven,
            "the finish's word is the last"
        );
        assert!(loaded.iter().any(|r| r.session.route_id.is_none()));
    }

    #[tokio::test]
    async fn should_remember_that_a_ride_was_an_ftp_test() {
        // The flag is what keeps a ramp test out of the FTP evidence
        // (`training::ftp_detect`). If it does not survive the round trip, the
        // exclusion is decoration.
        let pool = test_pool().await;
        let mut test_ride = Session::new(None);
        test_ride.ftp_watts = Some(250);
        test_ride.is_ftp_test = true;
        test_ride.ended_at = Some(chrono::Utc::now());
        save_session(&pool, &test_ride).await.unwrap();

        let mut ordinary = Session::new(None);
        ordinary.ftp_watts = Some(250);
        ordinary.ended_at = Some(chrono::Utc::now());
        save_session(&pool, &ordinary).await.unwrap();

        let loaded = load_session_records(&pool).await.unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(
            loaded.iter().filter(|r| r.session.is_ftp_test).count(),
            1,
            "exactly the ride that was a test comes back flagged"
        );
    }

    #[tokio::test]
    async fn should_keep_the_test_flag_through_a_mid_ride_checkpoint() {
        // A test interrupted and recovered is still a test, and the recovery
        // path writes through `checkpoint_session` rather than `save_session`.
        let pool = test_pool().await;
        let mut test_ride = Session::new(None);
        test_ride.ftp_watts = Some(250);
        test_ride.is_ftp_test = true;
        let id = checkpoint_session(&pool, None, &test_ride).await.unwrap();
        // And again on the second checkpoint, which takes the UPDATE branch.
        checkpoint_session(&pool, Some(id), &test_ride)
            .await
            .unwrap();

        let unfinished = load_unfinished_sessions(&pool).await.unwrap();
        assert_eq!(unfinished.len(), 1);
        assert!(unfinished[0].session.is_ftp_test);
    }

    #[tokio::test]
    async fn should_not_flag_an_ordinary_ride_as_a_test() {
        let pool = test_pool().await;
        let mut ride = Session::new(None);
        ride.ftp_watts = Some(250);
        ride.ended_at = Some(chrono::Utc::now());
        save_session(&pool, &ride).await.unwrap();

        let loaded = load_session_records(&pool).await.unwrap();
        assert!(!loaded[0].session.is_ftp_test);
    }

    fn riding_session(secs: u32) -> Session {
        let mut s = Session::new(None);
        s.ftp_watts = Some(250);
        for i in 0..secs {
            s.data_points.push(DataPoint {
                elapsed_secs: i,
                power_watts: Some(200),
                target_watts: None,
                heart_rate_bpm: None,
                cadence_rpm: None,
                speed_kmh: None,
                lat: None,
                lng: None,
                altitude_m: None,
            });
        }
        s
    }

    #[tokio::test]
    async fn checkpoints_keep_updating_one_row() {
        let pool = test_pool().await;
        let first = checkpoint_session(&pool, None, &riding_session(30))
            .await
            .unwrap();
        let second = checkpoint_session(&pool, Some(first), &riding_session(60))
            .await
            .unwrap();
        assert_eq!(first, second, "a checkpoint must reuse its row");

        let unfinished = load_unfinished_sessions(&pool).await.unwrap();
        assert_eq!(unfinished.len(), 1);
        assert_eq!(unfinished[0].session.data_points.len(), 60);
    }

    #[tokio::test]
    async fn an_unfinished_ride_stays_out_of_history() {
        let pool = test_pool().await;
        checkpoint_session(&pool, None, &riding_session(30))
            .await
            .unwrap();
        assert!(
            load_session_records(&pool).await.unwrap().is_empty(),
            "a ride still in progress must not appear in history"
        );
    }

    #[tokio::test]
    async fn finishing_overwrites_the_checkpoint_instead_of_adding_a_row() {
        let pool = test_pool().await;
        let row = checkpoint_session(&pool, None, &riding_session(30))
            .await
            .unwrap();

        let mut finished = riding_session(45);
        finished.ended_at = Some(Utc::now());
        upsert_session(&pool, Some(row), &finished).await.unwrap();

        let records = load_session_records(&pool).await.unwrap();
        assert_eq!(records.len(), 1, "finishing must not insert a second ride");
        assert_eq!(records[0].session.data_points.len(), 45);
        assert!(load_unfinished_sessions(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_late_checkpoint_cannot_reopen_a_finished_ride() {
        // The checkpoint issued just before the rider finishes can land after the
        // finishing write. It must not clear ended_at or roll back the last
        // seconds of the ride.
        let pool = test_pool().await;
        let row = checkpoint_session(&pool, None, &riding_session(30))
            .await
            .unwrap();

        let mut finished = riding_session(45);
        finished.ended_at = Some(Utc::now());
        upsert_session(&pool, Some(row), &finished).await.unwrap();

        checkpoint_session(&pool, Some(row), &riding_session(31))
            .await
            .unwrap();

        assert!(load_unfinished_sessions(&pool).await.unwrap().is_empty());
        let records = load_session_records(&pool).await.unwrap();
        assert_eq!(records[0].session.data_points.len(), 45);
    }

    #[tokio::test]
    async fn a_summary_reports_the_same_tss_as_the_full_ride() {
        // The whole point of the stored columns: reading a ride without its
        // samples must not change any number the rider sees.
        let pool = test_pool().await;
        let mut session = riding_session(3600);
        session.started_at = Utc::now() - chrono::Duration::seconds(3600);
        session.ended_at = Some(Utc::now());
        save_session(&pool, &session).await.unwrap();

        let full = load_session_records(&pool).await.unwrap();
        let summaries = load_session_summaries(&pool).await.unwrap();

        let from_blob = full[0].session.tss(250).unwrap();
        let from_columns = summaries[0].tss(250).unwrap();
        assert!(
            (from_blob - from_columns).abs() < 0.5,
            "blob said {from_blob}, columns said {from_columns}"
        );
        assert_eq!(summaries[0].duration_secs, full[0].session.duration_secs());
    }

    /// Corrupt a saved ride's timestamp behind the loaders' backs, the way a
    /// damaged or hand-edited database would.
    async fn break_started_at(pool: &SqlitePool, id: i64) {
        sqlx::query("UPDATE sessions SET started_at = 'not a timestamp' WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await
            .expect("the row exists");
    }

    #[tokio::test]
    async fn an_unreadable_start_time_does_not_re_date_a_ride_to_today() {
        // Dating it to "now" would put a ride the rider never did into today's
        // CTL, ATL and calendar, looking entirely plausible.
        let pool = test_pool().await;
        let mut session = riding_session(3600);
        session.started_at = Utc::now() - chrono::Duration::days(400);
        session.ended_at = Some(Utc::now() - chrono::Duration::days(400));
        let id = save_session(&pool, &session).await.unwrap();
        break_started_at(&pool, id).await;

        for started_at in [
            load_session_records(&pool).await.unwrap()[0]
                .session
                .started_at,
            load_session_summaries(&pool).await.unwrap()[0].started_at,
        ] {
            assert_eq!(started_at, DateTime::UNIX_EPOCH);
            assert!(
                Utc::now().signed_duration_since(started_at).num_days() > 365,
                "a damaged ride must fall outside every rolling load window"
            );
        }
    }

    #[tokio::test]
    async fn a_ride_with_an_unreadable_start_time_is_still_listed() {
        // Keeping the row matters as much as not trusting it: a ride that
        // vanishes with no explanation is worse than one visibly wrong.
        let pool = test_pool().await;
        let mut session = riding_session(600);
        session.ended_at = Some(Utc::now());
        let id = save_session(&pool, &session).await.unwrap();
        break_started_at(&pool, id).await;

        assert_eq!(load_session_records(&pool).await.unwrap().len(), 1);
        assert_eq!(load_session_summaries(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_summary_scores_against_the_stamped_ftp() {
        let pool = test_pool().await;
        let mut session = riding_session(3600);
        session.started_at = Utc::now() - chrono::Duration::seconds(3600);
        session.ended_at = Some(Utc::now());
        session.ftp_watts = Some(200);
        save_session(&pool, &session).await.unwrap();

        let summaries = load_session_summaries(&pool).await.unwrap();
        // Ridden at 200 W FTP; the caller's 400 must not override the stamp.
        let expected = session.tss(400).unwrap();
        let actual = summaries[0].tss(400).unwrap();
        assert!((expected - actual).abs() < 0.5, "{expected} vs {actual}");
    }

    #[tokio::test]
    async fn metrics_are_backfilled_for_rides_written_before_the_columns_existed() {
        let pool = test_pool().await;
        let mut session = riding_session(3600);
        session.started_at = Utc::now() - chrono::Duration::seconds(3600);
        session.ended_at = Some(Utc::now());
        let id = save_session(&pool, &session).await.unwrap();

        // Simulate a row from before the migration.
        sqlx::query(
            "UPDATE sessions SET duration_secs = NULL, normalised_power = NULL,
                                 average_power = NULL, kilojoules = NULL WHERE id = ?",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
        assert!(load_session_summaries(&pool).await.unwrap()[0]
            .normalised_power
            .is_none());

        backfill_session_metrics(&pool).await.unwrap();

        let summaries = load_session_summaries(&pool).await.unwrap();
        assert!(summaries[0].normalised_power.is_some());
        assert_eq!(summaries[0].duration_secs, 3600);
    }

    #[tokio::test]
    async fn summaries_leave_out_a_ride_still_in_progress() {
        let pool = test_pool().await;
        checkpoint_session(&pool, None, &riding_session(60))
            .await
            .unwrap();
        assert!(load_session_summaries(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn session_title_survives_a_round_trip_and_names_the_activity() {
        let pool = test_pool().await;
        let mut session = Session::new(None);
        session.title = Some("Alpe d'Huez".into());
        // A finished ride: load_session_records lists completed rides only.
        session.ended_at = Some(Utc::now());
        save_session(&pool, &session).await.unwrap();

        let records = load_session_records(&pool).await.unwrap();
        assert_eq!(records[0].session.title.as_deref(), Some("Alpe d'Huez"));
        // A named ride must no longer read as "Unstructured Ride" in the calendar,
        // which takes its label from workout_name.
        assert_eq!(records[0].workout_name.as_deref(), Some("Alpe d'Huez"));
    }

    /// Store an Intervals.icu activity that mirrors `session`, as the sync would
    /// after the ride made the round trip through Garmin.
    async fn insert_icu_mirror(pool: &SqlitePool, icu_id: &str, session: &Session) {
        let local = session.started_at.with_timezone(&chrono::Local);
        upsert_intervals_activity(
            pool,
            icu_id,
            local.date_naive(),
            "Morning Ride",
            Some(80.0),
            Some(session.duration_secs() as u32),
            Some(200),
            Some(210),
            Some(140),
            Some(170),
            "Ride",
            Some(local.naive_local()),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    }

    fn hour_long_ride() -> Session {
        let mut s = Session::new(None);
        s.started_at = Utc::now() - chrono::Duration::hours(3);
        s.ended_at = Some(s.started_at + chrono::Duration::hours(1));
        s
    }

    #[tokio::test]
    async fn the_same_file_cannot_be_recorded_twice() {
        let pool = test_pool().await;
        save_route(&pool, "Alpe", "alpe-1.gpx", 1.0, 1.0)
            .await
            .unwrap();
        assert!(
            save_route(&pool, "Alpe again", "alpe-1.gpx", 1.0, 1.0)
                .await
                .is_err(),
            "file_name is unique, so one file backs at most one library entry"
        );
    }

    #[tokio::test]
    async fn reconcile_links_a_ride_that_came_back_from_intervals() {
        let pool = test_pool().await;
        let session = hour_long_ride();
        save_session(&pool, &session).await.unwrap();
        insert_icu_mirror(&pool, "icu-1", &session).await;

        assert_eq!(reconcile_icu_links(&pool).await.unwrap(), 1);

        let records = load_session_records(&pool).await.unwrap();
        assert_eq!(records[0].session.icu_id.as_deref(), Some("icu-1"));
        // The calendar hides the Intervals.icu copy, and load metrics skip the
        // local ride so the same stress is not counted twice.
        assert!(linked_icu_ids(&pool).await.unwrap().contains("icu-1"));
        assert!(records[0].summary().counted_via_intervals());
    }

    #[tokio::test]
    async fn a_linked_activity_is_hidden_from_everything_that_counts_rides() {
        let pool = test_pool().await;
        let session = hour_long_ride();
        save_session(&pool, &session).await.unwrap();
        insert_icu_mirror(&pool, "icu-1", &session).await;
        // A ride of its own, earlier the same day. It needs a start time of its
        // own: two rides sharing one to the second are indistinguishable from a
        // single ride uploaded twice, and would be collapsed as such.
        let mut other = hour_long_ride();
        other.started_at -= chrono::Duration::hours(4);
        other.ended_at = Some(other.started_at + chrono::Duration::hours(1));
        insert_icu_mirror(&pool, "icu-2", &other).await;
        reconcile_icu_links(&pool).await.unwrap();

        // The raw list still has both — reconciliation needs to see them.
        assert_eq!(load_intervals_activities(&pool).await.unwrap().len(), 2);
        // What the calendar, the fitness totals and the AI read has only the
        // ride that no local session already covers.
        let unlinked = load_unlinked_intervals_activities(&pool).await.unwrap();
        assert_eq!(unlinked.len(), 1);
        assert_eq!(unlinked[0].icu_id, "icu-2");
    }

    #[tokio::test]
    async fn a_ride_uploaded_three_times_is_still_one_ride() {
        // Re-exporting a ride to Intervals.icu gives each upload its own id, so
        // nothing downstream recognises the copies as one ride: it showed up
        // three times in the calendar and its TSS was counted three times, which
        // inflated fitness and fatigue for weeks afterwards.
        let pool = test_pool().await;
        let session = hour_long_ride();
        save_session(&pool, &session).await.unwrap();
        for icu_id in ["icu-1", "icu-2", "icu-3"] {
            insert_icu_mirror(&pool, icu_id, &session).await;
        }
        reconcile_icu_links(&pool).await.unwrap();

        // All three rows are still stored — reconciliation needs to see them.
        assert_eq!(load_intervals_activities(&pool).await.unwrap().len(), 3);

        // The local session covers the ride, so nothing is left to show.
        assert!(
            load_unlinked_intervals_activities(&pool)
                .await
                .unwrap()
                .is_empty(),
            "the ride is already on the calendar as a local session"
        );

        // One ride, one score — not three.
        let tss = load_intervals_tss_pairs(&pool).await.unwrap();
        assert_eq!(tss.len(), 1, "got {tss:?}");
        assert_eq!(tss[0].1, 80.0);

        assert_eq!(count_intervals_activities(&pool).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn a_duplicated_ride_with_no_local_session_still_shows_once() {
        // The same ride reaching Intervals.icu twice from elsewhere: there is no
        // local session to stand in for it, so exactly one copy must survive.
        let pool = test_pool().await;
        let ride = hour_long_ride();
        insert_icu_mirror(&pool, "icu-1", &ride).await;
        insert_icu_mirror(&pool, "icu-2", &ride).await;

        let unlinked = load_unlinked_intervals_activities(&pool).await.unwrap();
        assert_eq!(unlinked.len(), 1);
        assert_eq!(load_intervals_tss_pairs(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn reconcile_is_idempotent_and_leaves_unrelated_rides_alone() {
        let pool = test_pool().await;
        let session = hour_long_ride();
        save_session(&pool, &session).await.unwrap();
        insert_icu_mirror(&pool, "icu-1", &session).await;

        // A ride on another day must not be swept up.
        let mut other = hour_long_ride();
        other.started_at = Utc::now() - chrono::Duration::days(4);
        other.ended_at = Some(other.started_at + chrono::Duration::hours(1));
        save_session(&pool, &other).await.unwrap();

        assert_eq!(reconcile_icu_links(&pool).await.unwrap(), 1);
        // A second pass finds nothing new — links are not remade or duplicated.
        assert_eq!(reconcile_icu_links(&pool).await.unwrap(), 0);
        assert_eq!(linked_icu_ids(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn should_read_only_the_rides_still_to_be_matched() {
        let pool = test_pool().await;
        let start = Utc::now();
        let mut ids = Vec::new();
        for days in 0..5 {
            let mut s = hour_long_ride();
            s.started_at = start - chrono::Duration::days(days);
            // The third is still being ridden.
            s.ended_at = (days != 2).then(|| s.started_at + chrono::Duration::hours(1));
            ids.push(save_session(&pool, &s).await.unwrap());
        }
        set_session_icu_id(&pool, ids[0], Some("icu-1"))
            .await
            .unwrap();
        unlink_session_from_icu(&pool, ids[1]).await.unwrap();

        assert_eq!(
            unmatched_session_ids(&pool, "").await.unwrap(),
            vec![ids[3], ids[4]]
        );
        // The cutoff itself is still inside the window.
        let cutoff = (start - chrono::Duration::days(3)).to_rfc3339();
        assert_eq!(
            unmatched_session_ids(&pool, &cutoff).await.unwrap(),
            vec![ids[3]]
        );
    }

    #[tokio::test]
    async fn one_activity_cannot_be_claimed_by_two_sessions() {
        let pool = test_pool().await;
        let session = hour_long_ride();
        save_session(&pool, &session).await.unwrap();
        // A near-identical second recording of the same slot — only one may win.
        save_session(&pool, &session).await.unwrap();
        insert_icu_mirror(&pool, "icu-1", &session).await;

        assert_eq!(reconcile_icu_links(&pool).await.unwrap(), 1);
        let linked = load_session_records(&pool)
            .await
            .unwrap()
            .iter()
            .filter(|r| r.session.icu_id.is_some())
            .count();
        assert_eq!(linked, 1);
    }

    #[tokio::test]
    async fn unlinking_survives_the_next_sync() {
        let pool = test_pool().await;
        let session = hour_long_ride();
        let id = save_session(&pool, &session).await.unwrap();
        insert_icu_mirror(&pool, "icu-1", &session).await;
        reconcile_icu_links(&pool).await.unwrap();

        unlink_session_from_icu(&pool, id).await.unwrap();
        // The matcher would happily pair these again — the rider's decision wins.
        assert_eq!(reconcile_icu_links(&pool).await.unwrap(), 0);
        let records = load_session_records(&pool).await.unwrap();
        assert_eq!(records[0].session.icu_id, None);
        assert!(!records[0].summary().counted_via_intervals());
    }

    #[tokio::test]
    async fn a_directly_uploaded_ride_is_still_excluded_from_load() {
        // The pre-existing upload path must keep working untouched.
        let pool = test_pool().await;
        let id = save_session(&pool, &hour_long_ride()).await.unwrap();
        mark_session_uploaded_to_icu(&pool, id).await.unwrap();

        let records = load_session_records(&pool).await.unwrap();
        assert!(records[0].summary().counted_via_intervals());
        assert_eq!(records[0].session.icu_id, None);
    }

    #[tokio::test]
    async fn clearing_a_title_restores_the_default_name() {
        let pool = test_pool().await;
        let mut session = Session::new(None);
        session.title = Some("Typo Ride".into());
        session.ended_at = Some(Utc::now());
        let id = save_session(&pool, &session).await.unwrap();

        set_session_title(&pool, id, "Evening Ride").await.unwrap();
        let records = load_session_records(&pool).await.unwrap();
        assert_eq!(records[0].workout_name.as_deref(), Some("Evening Ride"));

        // Blank input clears the name rather than storing an empty string.
        set_session_title(&pool, id, "   ").await.unwrap();
        let records = load_session_records(&pool).await.unwrap();
        assert_eq!(records[0].session.title, None);
        assert_eq!(records[0].workout_name, None);
    }

    #[tokio::test]
    async fn old_data_points_without_target_deserialise_as_none() {
        // JSON recorded before the target_watts field existed must still load.
        let json = r#"[{"elapsed_secs":0,"power_watts":200,"heart_rate_bpm":null,
                        "cadence_rpm":null,"speed_kmh":null}]"#;
        let points: Vec<DataPoint> = serde_json::from_str(json).unwrap();
        assert_eq!(points[0].power_watts, Some(200));
        assert_eq!(points[0].target_watts, None);
    }

    #[tokio::test]
    async fn save_session_rpe_updates_existing_row() {
        let pool = test_pool().await;
        let id = save_session(&pool, &Session::new(None)).await.unwrap();
        save_session_rpe(&pool, id, 7).await.unwrap();

        let rpe: Option<i64> = sqlx::query("SELECT rpe FROM sessions WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("rpe");
        assert_eq!(rpe, Some(7));
    }
}
