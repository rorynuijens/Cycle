//! Training programs: the plan the rider is following, and the calendar
//! entries that belong to it.
//!
//! A program owns calendar rows rather than duplicating them. Adaptation acts
//! on `calendar_entries.program_id`, which is what keeps it away from anything
//! the rider scheduled by hand or accepted from a daily suggestion.
//!
//! The logic that reads all this lives in [`crate::training::program`].

use anyhow::Result;
use chrono::{NaiveDate, Utc};
use sqlx::{AssertSqlSafe, Row, SqlitePool};

use crate::data::workout::WorkoutCategory;
use crate::training::program::{Cycle, PlannedSession, Program};

/// Persist a new program and return its id. Does not schedule anything — the
/// caller writes the calendar entries against the id this returns.
pub async fn save_program(
    pool: &SqlitePool,
    start_monday: NaiveDate,
    num_weeks: u32,
    training_days: &str,
    cycle: Cycle,
) -> Result<i64> {
    let result = sqlx::query(
        "INSERT INTO programs
             (created_at, start_monday, num_weeks, training_days, block_weeks, easy_first, active)
         VALUES (?, ?, ?, ?, ?, ?, 1)",
    )
    .bind(Utc::now().to_rfc3339())
    .bind(start_monday.format("%Y-%m-%d").to_string())
    .bind(num_weeks as i64)
    .bind(training_days)
    .bind(cycle.weeks() as i64)
    .bind(cycle.is_easy_first())
    .execute(pool)
    .await?;
    Ok(result.last_insert_rowid())
}

/// Follow a new plan in place of any the rider has, and return its id.
///
/// Unridden sessions of the old plan go from `start_monday` on. Ridden ones, and
/// everything before that day, stay. It is one transaction: a failure leaves the
/// rider with exactly the plan they had.
pub async fn replace_program(
    pool: &SqlitePool,
    start_monday: NaiveDate,
    num_weeks: u32,
    training_days: &str,
    cycle: Cycle,
    sessions: &[(i64, NaiveDate)],
) -> Result<i64> {
    anyhow::ensure!(!sessions.is_empty(), "a plan needs at least one session");
    let start = start_monday.format("%Y-%m-%d").to_string();
    let mut tx = pool.begin().await?;
    sqlx::query(
        "DELETE FROM calendar_entries
          WHERE completed = 0 AND scheduled_date >= ?
            AND program_id IN (SELECT id FROM programs WHERE active = 1)",
    )
    .bind(&start)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE programs SET active = 0 WHERE active = 1")
        .execute(&mut *tx)
        .await?;
    let id = sqlx::query(
        "INSERT INTO programs
             (created_at, start_monday, num_weeks, training_days, block_weeks, easy_first, active)
         VALUES (?, ?, ?, ?, ?, ?, 1)",
    )
    .bind(Utc::now().to_rfc3339())
    .bind(&start)
    .bind(num_weeks as i64)
    .bind(training_days)
    .bind(cycle.weeks() as i64)
    .bind(cycle.is_easy_first())
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    for (workout_id, date) in sessions {
        sqlx::query(
            "INSERT INTO calendar_entries (workout_id, scheduled_date, completed, program_id)
             VALUES (?, ?, 0, ?)",
        )
        .bind(workout_id)
        .bind(date.format("%Y-%m-%d").to_string())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// The program the rider is currently following, if any.
///
/// Newest wins. Only one should ever be active, and [`save_program`] callers
/// deactivate the previous one, but ordering makes that a preference rather
/// than something a stale row can break.
pub async fn active_program(pool: &SqlitePool) -> Result<Option<Program>> {
    let row = sqlx::query(
        "SELECT id, start_monday, num_weeks, training_days, block_weeks, easy_first
           FROM programs
          WHERE active = 1
          ORDER BY id DESC
          LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;

    Ok(row.and_then(|r| {
        let raw: String = r.get("start_monday");
        // A program whose start date will not parse cannot be placed on a
        // calendar at all, so it is reported as no program rather than one
        // silently anchored to today.
        let start_monday = match NaiveDate::parse_from_str(&raw, "%Y-%m-%d") {
            Ok(d) => d,
            Err(e) => {
                tracing::error!("program {}: unreadable start date {raw:?} ({e})", {
                    let id: i64 = r.get("id");
                    id
                });
                return None;
            }
        };
        Some(Program {
            id: r.get("id"),
            start_monday,
            // At least a week: a program of none has no span to lay out.
            num_weeks: super::stored_count_or(r.get("num_weeks"), 1, "programs.num_weeks").max(1),
            training_days: r.get("training_days"),
            cycle: Cycle::new(super::stored_count_or(
                r.get("block_weeks"),
                Cycle::default().weeks(),
                "programs.block_weeks",
            ))
            .opening_easy(r.get::<i64, _>("easy_first") != 0),
        })
    }))
}

/// Move where a program ends.
///
/// The only writer of `num_weeks` after creation, and the reason it exists: a
/// rebuild writes sessions past the span the row claims, and a row that
/// disagrees with its own calendar pins [`crate::training::program::week_of`]
/// to a final week the rider has already left behind.
///
/// `start_monday` is deliberately not touched. A program really did begin when
/// it began; what a replan moves is the far end.
///
/// Returns whether a row changed, so a caller cannot report a moved span for a
/// program that was ended from another surface while the request was in flight.
pub async fn update_program_span(pool: &SqlitePool, id: i64, num_weeks: u32) -> Result<bool> {
    let result = sqlx::query("UPDATE programs SET num_weeks = ? WHERE id = ?")
        .bind(num_weeks as i64)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Stop tracking a program. Its calendar entries are left alone — those rides
/// were still planned, and history should not rewrite itself.
pub async fn deactivate_program(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("UPDATE programs SET active = 0 WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// End a program the rider no longer wants: stand it down and take its
/// upcoming, unridden workouts off the calendar. Returns how many were removed.
///
/// `today` is included — an unridden session today is as unwanted as one next
/// week. Ridden sessions and earlier days stay: they are what happened. Both
/// writes share one transaction, so a failure cannot leave an active program
/// with an empty calendar or an ended one still filling it.
pub async fn end_program(pool: &SqlitePool, id: i64, today: NaiveDate) -> Result<u64> {
    let mut tx = pool.begin().await?;
    let removed = sqlx::query(
        "DELETE FROM calendar_entries
          WHERE program_id = ? AND completed = 0 AND scheduled_date >= ?",
    )
    .bind(id)
    .bind(today.format("%Y-%m-%d").to_string())
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query("UPDATE programs SET active = 0 WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(removed)
}

/// Every session a program has on the calendar, oldest first.
pub async fn load_program_sessions(
    pool: &SqlitePool,
    program_id: i64,
) -> Result<Vec<PlannedSession>> {
    let rows = sqlx::query(
        "SELECT ce.id, ce.scheduled_date, ce.completed, ce.workout_id,
                w.name AS workout_name, w.category, w.tss, w.duration_secs,
                orig.name AS original_name, prev.name AS previous_step_name
           FROM calendar_entries ce
           JOIN workouts w ON ce.workout_id = w.id
           LEFT JOIN workouts orig ON ce.original_workout_id = orig.id
           LEFT JOIN workouts prev ON prev.id = (
               SELECT from_workout_id FROM calendar_entry_adjustments
                WHERE entry_id = ce.id ORDER BY id DESC LIMIT 1)
          WHERE ce.program_id = ?
          ORDER BY ce.scheduled_date, ce.id",
    )
    .bind(program_id)
    .fetch_all(pool)
    .await?;

    let mut sessions = Vec::with_capacity(rows.len());
    for r in rows {
        let raw: String = r.get("scheduled_date");
        let Ok(date) = NaiveDate::parse_from_str(&raw, "%Y-%m-%d") else {
            // One unreadable row must not take the whole plan down with it.
            tracing::warn!("calendar entry with unreadable date {raw:?} — skipped");
            continue;
        };
        sessions.push(PlannedSession {
            trained: false,
            entry_id: r.get("id"),
            date,
            workout_id: r.get("workout_id"),
            workout_name: r.get("workout_name"),
            category: WorkoutCategory::from_db_str(&r.get::<String, _>("category")),
            tss: r.get::<f32, _>("tss"),
            duration_secs: super::stored_count_or(r.get("duration_secs"), 0, "duration_secs"),
            completed: r.get::<i64, _>("completed") != 0,
            adjusted_from: r.get("original_name"),
            previous_step_name: r.get("previous_step_name"),
        });
    }
    Ok(sessions)
}

/// Swap the workout on one calendar entry, remembering what was there.
///
/// Two facts are recorded, because they are two different questions. The day
/// still names its **origin** — `original_workout_id` is written only when it
/// is still empty, so easing a session twice keeps pointing at what the program
/// first asked for. And one row per ease goes into `calendar_entry_adjustments`,
/// the **chain**, so [`revert_adjustment`] can step back a rung at a time
/// instead of jumping the whole way home.
///
/// Both writes are one transaction. A crash between them would leave a chain
/// that lies about the state — an Undo offering to return to a workout the
/// entry never left, or an eased entry with no way back at all.
///
/// Returns whether anything actually changed. It can legitimately be `false` —
/// the entry may have been ridden or deleted since the suggestion was drawn,
/// and two surfaces now offer the button — and a caller that reports success
/// regardless would tell the rider their session was eased when it was not.
pub async fn apply_adjustment(
    pool: &SqlitePool,
    entry_id: i64,
    new_workout_id: i64,
) -> Result<bool> {
    let mut tx = pool.begin().await?;

    // The rung being left. Read under the same guard the UPDATE uses, so a
    // completed or deleted entry adds no chain row before the UPDATE declines.
    let Some(from_workout_id) = sqlx::query_scalar::<_, i64>(
        "SELECT workout_id FROM calendar_entries WHERE id = ? AND completed = 0",
    )
    .bind(entry_id)
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(false);
    };

    // Easing to the workout already on the day would add a rung that goes
    // nowhere, and Undo would appear to do nothing. Nothing changed, so say so.
    if from_workout_id == new_workout_id {
        return Ok(false);
    }

    sqlx::query(
        "INSERT INTO calendar_entry_adjustments (entry_id, from_workout_id, applied_at)
         VALUES (?, ?, ?)",
    )
    .bind(entry_id)
    .bind(from_workout_id)
    .bind(Utc::now().to_rfc3339())
    .execute(&mut *tx)
    .await?;

    let result = sqlx::query(
        "UPDATE calendar_entries
            SET original_workout_id = COALESCE(original_workout_id, workout_id),
                workout_id = ?
          WHERE id = ? AND completed = 0",
    )
    .bind(new_workout_id)
    .bind(entry_id)
    .execute(&mut *tx)
    .await?;

    let changed = result.rows_affected() > 0;
    if changed {
        tx.commit().await?;
    }
    Ok(changed)
}

/// Step one ease back: put the entry on the workout it held before the most
/// recent adjustment.
///
/// Undo used to jump straight to `original_workout_id`, so a session eased
/// twice lost both steps at once and the middle workout could not be reached
/// from either direction. It now walks the chain: the newest rung names where
/// to go, and is removed on the way. When the last rung goes, so does the
/// origin — the entry stands as the program first planned it, and is no longer
/// eased.
///
/// Returns whether anything changed, for the same reason as
/// [`apply_adjustment`].
pub async fn revert_adjustment(pool: &SqlitePool, entry_id: i64) -> Result<bool> {
    let mut tx = pool.begin().await?;

    let rung = sqlx::query(
        "SELECT a.id, a.from_workout_id
           FROM calendar_entry_adjustments a
           JOIN calendar_entries ce ON ce.id = a.entry_id
          WHERE a.entry_id = ? AND ce.completed = 0
          ORDER BY a.id DESC LIMIT 1",
    )
    .bind(entry_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(rung) = rung else {
        // No chain. Either nothing was eased, or this is a database migrated
        // from before v5 whose backfill has since been undone — fall back to
        // the pre-v5 behaviour, which for a single ease is the same answer.
        let result = sqlx::query(
            "UPDATE calendar_entries
                SET workout_id = original_workout_id,
                    original_workout_id = NULL
              WHERE id = ? AND completed = 0 AND original_workout_id IS NOT NULL",
        )
        .bind(entry_id)
        .execute(&mut *tx)
        .await?;
        let changed = result.rows_affected() > 0;
        if changed {
            tx.commit().await?;
        }
        return Ok(changed);
    };

    let rung_id: i64 = rung.get("id");
    let back_to: i64 = rung.get("from_workout_id");

    sqlx::query("UPDATE calendar_entries SET workout_id = ? WHERE id = ?")
        .bind(back_to)
        .bind(entry_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM calendar_entry_adjustments WHERE id = ?")
        .bind(rung_id)
        .execute(&mut *tx)
        .await?;

    // The origin outlives every rung but the last: while any ease is still
    // applied the day is still eased, and the badge must keep saying so.
    let remaining = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM calendar_entry_adjustments WHERE entry_id = ?",
    )
    .bind(entry_id)
    .fetch_one(&mut *tx)
    .await?;
    if remaining == 0 {
        sqlx::query("UPDATE calendar_entries SET original_workout_id = NULL WHERE id = ?")
            .bind(entry_id)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(true)
}

/// Clear a program's future, unridden sessions, ready for a rebuilt plan.
///
/// Completed entries and anything before `from` are untouched: the past is not
/// up for revision, and neither is work already done.
pub async fn clear_future_sessions(
    pool: &SqlitePool,
    program_id: i64,
    from: NaiveDate,
) -> Result<u64> {
    let result = sqlx::query(
        "DELETE FROM calendar_entries
          WHERE program_id = ? AND completed = 0 AND scheduled_date >= ?",
    )
    .bind(program_id)
    .bind(from.format("%Y-%m-%d").to_string())
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// Which calendar entries were left behind by programs that have ended.
///
/// Before 0.13.2, ending a program left its whole future on the calendar. A
/// leftover is an unridden entry, today or later, of an inactive program — but
/// only where no running program owns those days. Scheduling a new program to
/// start later keeps the old one's sessions until then on purpose: the rider
/// is still riding that plan. From the new program's start they would double
/// up with it, so from there they count as leftovers too. `?1` is today.
const LEFTOVER_FILTER: &str = "
      completed = 0
  AND scheduled_date >= ?1
  AND program_id IN (SELECT id FROM programs WHERE active = 0)
  AND scheduled_date >= COALESCE(
        (SELECT start_monday FROM programs WHERE active = 1 ORDER BY id DESC LIMIT 1),
        ?1)";

/// Leftover entries from ended programs: first date, last date and how many.
/// `None` when there are none. See [`LEFTOVER_FILTER`] for what counts.
pub async fn leftover_entry_span(
    pool: &SqlitePool,
    today: NaiveDate,
) -> Result<Option<(NaiveDate, NaiveDate, i64)>> {
    // Only the `LEFTOVER_FILTER` constant is formatted in; `today` is bound.
    let row = sqlx::query(AssertSqlSafe(format!(
        "SELECT MIN(scheduled_date) AS first, MAX(scheduled_date) AS last, COUNT(*) AS n
           FROM calendar_entries
          WHERE {LEFTOVER_FILTER}"
    )))
    .bind(today.format("%Y-%m-%d").to_string())
    .fetch_one(pool)
    .await?;
    let n: i64 = row.get("n");
    if n == 0 {
        return Ok(None);
    }
    let first: Option<String> = row.get("first");
    let last: Option<String> = row.get("last");
    let parse = |s: Option<String>| s.and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok());
    Ok(parse(first).zip(parse(last)).map(|(f, l)| (f, l, n)))
}

/// Delete the leftover entries [`leftover_entry_span`] reports, returning how
/// many went. Re-evaluated at delete time, so a session ridden since the count
/// was shown is kept.
pub async fn remove_leftover_entries(pool: &SqlitePool, today: NaiveDate) -> Result<u64> {
    // Only the `LEFTOVER_FILTER` constant is formatted in; `today` is bound.
    let result = sqlx::query(AssertSqlSafe(format!(
        "DELETE FROM calendar_entries WHERE {LEFTOVER_FILTER}"
    )))
    .bind(today.format("%Y-%m-%d").to_string())
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// Calendar entries that belong to no program, within a date range.
///
/// These are what the rider scheduled before programs were tracked. Reported so
/// the Coaching page can offer to adopt them rather than showing nothing at all
/// to someone who plainly has a plan.
pub async fn orphan_entry_span(pool: &SqlitePool) -> Result<Option<(NaiveDate, NaiveDate, i64)>> {
    let row = sqlx::query(
        "SELECT MIN(scheduled_date) AS first, MAX(scheduled_date) AS last, COUNT(*) AS n
           FROM calendar_entries
          WHERE program_id IS NULL AND completed = 0",
    )
    .fetch_one(pool)
    .await?;

    let count: i64 = row.get("n");
    if count == 0 {
        return Ok(None);
    }
    let (Some(first), Some(last)) = (
        row.get::<Option<String>, _>("first"),
        row.get::<Option<String>, _>("last"),
    ) else {
        return Ok(None);
    };
    match (
        NaiveDate::parse_from_str(&first, "%Y-%m-%d"),
        NaiveDate::parse_from_str(&last, "%Y-%m-%d"),
    ) {
        (Ok(a), Ok(b)) => Ok(Some((a, b, count))),
        _ => Ok(None),
    }
}

/// Hand every unowned calendar entry to `program_id`.
///
/// Returns how many were adopted. Completed entries are included: a program
/// that cannot see the sessions the rider already rode would report them all as
/// missed.
pub async fn adopt_orphan_entries(pool: &SqlitePool, program_id: i64) -> Result<u64> {
    let result = sqlx::query("UPDATE calendar_entries SET program_id = ? WHERE program_id IS NULL")
        .bind(program_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db::testing::*;
    use crate::data::db::{save_workout, schedule_workout, set_entry_completed};

    #[tokio::test]
    async fn should_read_an_impossible_program_length_as_one_week() {
        // Too big for a u32: cast straight, 5 000 000 000 wrapped to 705 032 704.
        let pool = test_pool().await;
        save_program(&pool, date(2026, 8, 3), 12, "", Cycle::default())
            .await
            .unwrap();
        for weeks in ["5000000000", "-3", "0"] {
            sqlx::query(AssertSqlSafe(format!(
                "UPDATE programs SET num_weeks = {weeks}"
            )))
            .execute(&pool)
            .await
            .unwrap();
            let p = active_program(&pool).await.unwrap().expect("just saved");
            assert_eq!(p.num_weeks, 1, "stored {weeks}");
        }
    }

    #[tokio::test]
    async fn should_read_a_negative_stored_session_duration_as_zero() {
        let pool = test_pool().await;
        let (program, _, _) = program_with_one_session(&pool).await;
        sqlx::query("UPDATE calendar_entries SET duration_secs = -1")
            .execute(&pool)
            .await
            .ok();
        sqlx::query("UPDATE workouts SET duration_secs = -1")
            .execute(&pool)
            .await
            .unwrap();
        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions[0].duration_secs, 0);
    }

    #[tokio::test]
    async fn should_refuse_to_follow_a_plan_without_sessions() {
        let pool = test_pool().await;
        let (old, _, _) = program_with_one_session(&pool).await;
        let empty = replace_program(&pool, date(2026, 8, 3), 4, "", Cycle::default(), &[]).await;
        assert!(empty.is_err());
        assert_eq!(active_program(&pool).await.unwrap().unwrap().id, old);
        assert_eq!(load_program_sessions(&pool, old).await.unwrap().len(), 1);
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("hardcoded valid date")
    }

    async fn workout_named(pool: &SqlitePool, name: &str, category: WorkoutCategory) -> i64 {
        let mut w = sample_workout();
        w.name = name.to_string();
        w.category = category;
        save_workout(pool, &w).await.expect("saving a workout")
    }

    async fn program_with_one_session(pool: &SqlitePool) -> (i64, i64, i64) {
        let program = save_program(
            pool,
            date(2026, 8, 3),
            12,
            "monday,wednesday",
            Cycle::default(),
        )
        .await
        .unwrap();
        let workout = workout_named(pool, "Threshold 4x8", WorkoutCategory::Threshold).await;
        let entry = schedule_workout(pool, workout, "2026-08-05", Some(program))
            .await
            .unwrap();
        (program, workout, entry)
    }

    #[tokio::test]
    async fn should_round_trip_the_active_program() {
        let pool = test_pool().await;
        let id = save_program(
            &pool,
            date(2026, 8, 3),
            12,
            "monday,friday",
            Cycle::default(),
        )
        .await
        .unwrap();

        let loaded = active_program(&pool).await.unwrap().expect("just saved");
        assert_eq!(loaded.id, id);
        assert_eq!(loaded.start_monday, date(2026, 8, 3));
        assert_eq!(loaded.num_weeks, 12);
        assert_eq!(loaded.training_days, "monday,friday");
    }

    #[tokio::test]
    async fn should_round_trip_every_cycle_a_program_can_have() {
        let pool = test_pool().await;
        for weeks in [3, 4] {
            for easy_first in [false, true] {
                let cycle = Cycle::new(weeks).opening_easy(easy_first);
                save_program(&pool, date(2026, 8, 3), 8, "monday", cycle)
                    .await
                    .unwrap();
                let read = active_program(&pool).await.unwrap().unwrap();
                assert_eq!(read.cycle, cycle);
            }
        }
    }

    #[tokio::test]
    async fn should_read_a_damaged_cycle_as_three_and_one() {
        let pool = test_pool().await;
        save_program(&pool, date(2026, 8, 3), 8, "monday", Cycle::new(3))
            .await
            .unwrap();
        for stored in [0_i64, -3, 99, i64::MAX] {
            sqlx::query("UPDATE programs SET block_weeks = ?")
                .bind(stored)
                .execute(&pool)
                .await
                .unwrap();
            let read = active_program(&pool).await.unwrap().unwrap();
            assert_eq!(read.cycle, Cycle::default(), "stored {stored}");
        }
    }

    #[tokio::test]
    async fn should_move_a_programs_span_when_it_is_replanned() {
        let pool = test_pool().await;
        let id = save_program(
            &pool,
            date(2026, 8, 3),
            12,
            "monday,friday",
            Cycle::default(),
        )
        .await
        .unwrap();

        assert!(update_program_span(&pool, id, 18).await.unwrap());
        let loaded = active_program(&pool).await.unwrap().expect("just saved");
        assert_eq!(loaded.num_weeks, 18);
    }

    #[tokio::test]
    async fn should_keep_the_start_and_the_training_days_when_only_the_span_moves() {
        // A program really did begin when it began; a replan moves the far end.
        let pool = test_pool().await;
        let id = save_program(
            &pool,
            date(2026, 8, 3),
            12,
            "monday,friday",
            Cycle::default(),
        )
        .await
        .unwrap();

        update_program_span(&pool, id, 18).await.unwrap();
        let loaded = active_program(&pool).await.unwrap().expect("just saved");
        assert_eq!(loaded.start_monday, date(2026, 8, 3));
        assert_eq!(loaded.training_days, "monday,friday");
    }

    #[tokio::test]
    async fn should_report_no_change_when_the_program_does_not_exist() {
        let pool = test_pool().await;
        assert!(!update_program_span(&pool, 99, 4).await.unwrap());
    }

    #[tokio::test]
    async fn should_follow_the_newest_program_when_a_block_rolls_over() {
        // The roll-over writes the new block before standing the old one down,
        // so both rows are briefly active. Newest must win throughout.
        let pool = test_pool().await;
        let old = save_program(&pool, date(2026, 6, 15), 15, "", Cycle::default())
            .await
            .unwrap();
        let new = save_program(
            &pool,
            date(2026, 9, 28),
            4,
            "monday,wednesday,friday",
            Cycle::default(),
        )
        .await
        .unwrap();

        assert_eq!(active_program(&pool).await.unwrap().unwrap().id, new);
        deactivate_program(&pool, old).await.unwrap();
        let loaded = active_program(&pool).await.unwrap().expect("the new block");
        assert_eq!(loaded.id, new);
        assert_eq!(
            loaded.training_days, "monday,wednesday,friday",
            "a rolled-over block records the days it was built around"
        );
    }

    #[tokio::test]
    async fn should_clear_only_the_old_programs_future_when_a_block_rolls_over() {
        let pool = test_pool().await;
        let (old, workout, _) = program_with_one_session(&pool).await;
        // One session before the new block opens, one after.
        schedule_workout(&pool, workout, "2026-10-07", Some(old))
            .await
            .unwrap();

        let cleared = clear_future_sessions(&pool, old, date(2026, 9, 28))
            .await
            .unwrap();
        assert_eq!(cleared, 1, "only the session inside the new block's span");
        assert_eq!(
            load_program_sessions(&pool, old).await.unwrap().len(),
            1,
            "the August session is history and stays"
        );
    }

    #[tokio::test]
    async fn should_take_an_ended_programs_upcoming_workouts_off_the_calendar() {
        let pool = test_pool().await;
        // One session on 5 Aug (history), then today and later ones.
        let (program, workout, _) = program_with_one_session(&pool).await;
        for day in ["2026-10-10", "2026-10-12", "2026-11-02"] {
            schedule_workout(&pool, workout, day, Some(program))
                .await
                .unwrap();
        }

        let removed = end_program(&pool, program, date(2026, 10, 10))
            .await
            .unwrap();

        assert_eq!(removed, 3, "today and both later sessions");
        let left = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(left.len(), 1, "the August session is history and stays");
        assert_eq!(left[0].date, date(2026, 8, 5));
        assert!(active_program(&pool).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn should_keep_a_session_already_ridden_today_when_a_program_ends() {
        let pool = test_pool().await;
        let (program, workout, _) = program_with_one_session(&pool).await;
        let ridden = schedule_workout(&pool, workout, "2026-10-10", Some(program))
            .await
            .unwrap();
        set_entry_completed(&pool, ridden, true).await.unwrap();

        assert_eq!(
            end_program(&pool, program, date(2026, 10, 10))
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            load_program_sessions(&pool, program).await.unwrap().len(),
            2
        );
    }

    #[tokio::test]
    async fn should_leave_other_workouts_alone_when_a_program_ends() {
        // Only this program's sessions go: a workout the rider scheduled by hand,
        // and another program's, are not the rider's to lose by ending this one.
        let pool = test_pool().await;
        let (program, workout, _) = program_with_one_session(&pool).await;
        let other = save_program(&pool, date(2026, 10, 5), 4, "monday", Cycle::default())
            .await
            .unwrap();
        schedule_workout(&pool, workout, "2026-10-12", Some(program))
            .await
            .unwrap();
        schedule_workout(&pool, workout, "2026-10-12", Some(other))
            .await
            .unwrap();
        schedule_workout(&pool, workout, "2026-10-12", None)
            .await
            .unwrap();

        assert_eq!(
            end_program(&pool, program, date(2026, 10, 10))
                .await
                .unwrap(),
            1
        );
        assert_eq!(load_program_sessions(&pool, other).await.unwrap().len(), 1);
        assert_eq!(
            orphan_entry_span(&pool).await.unwrap().map(|o| o.2),
            Some(1)
        );
    }

    // ── Leftovers from ended programs ────────────────────────────────────────

    /// A program ended the pre-0.13.2 way: stood down with its calendar intact.
    async fn ended_the_old_way(pool: &SqlitePool, days: &[&str]) -> (i64, i64) {
        let (program, workout, _) = program_with_one_session(pool).await;
        for day in days {
            schedule_workout(pool, workout, day, Some(program))
                .await
                .unwrap();
        }
        deactivate_program(pool, program).await.unwrap();
        (program, workout)
    }

    #[tokio::test]
    async fn should_count_an_ended_programs_future_from_today_on() {
        let pool = test_pool().await;
        // 5 Aug (history), yesterday, today, and two later sessions.
        ended_the_old_way(
            &pool,
            &["2026-10-09", "2026-10-10", "2026-10-14", "2026-11-02"],
        )
        .await;

        assert_eq!(
            leftover_entry_span(&pool, date(2026, 10, 10))
                .await
                .unwrap(),
            Some((date(2026, 10, 10), date(2026, 11, 2), 3))
        );
    }

    #[tokio::test]
    async fn should_not_count_a_leftover_already_ridden() {
        let pool = test_pool().await;
        let (program, workout) = ended_the_old_way(&pool, &[]).await;
        let ridden = schedule_workout(&pool, workout, "2026-10-12", Some(program))
            .await
            .unwrap();
        set_entry_completed(&pool, ridden, true).await.unwrap();

        assert_eq!(
            leftover_entry_span(&pool, date(2026, 10, 10))
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn should_keep_the_old_plan_until_a_later_new_program_starts() {
        // A new program scheduled to start on Monday 19 Oct: the old plan's
        // sessions before then are still the rider's plan, not leftovers. From
        // the new start, on and after, they would double up with it.
        let pool = test_pool().await;
        let (_, workout) = ended_the_old_way(
            &pool,
            &["2026-10-12", "2026-10-18", "2026-10-19", "2026-10-21"],
        )
        .await;
        let current = save_program(&pool, date(2026, 10, 19), 4, "monday", Cycle::default())
            .await
            .unwrap();
        schedule_workout(&pool, workout, "2026-10-19", Some(current))
            .await
            .unwrap();

        assert_eq!(
            leftover_entry_span(&pool, date(2026, 10, 10))
                .await
                .unwrap(),
            Some((date(2026, 10, 19), date(2026, 10, 21), 2))
        );
    }

    #[tokio::test]
    async fn should_never_count_unassigned_workouts_or_the_running_programs_own() {
        let pool = test_pool().await;
        let workout = workout_named(&pool, "Endurance", WorkoutCategory::Endurance).await;
        let current = save_program(&pool, date(2026, 10, 5), 4, "monday", Cycle::default())
            .await
            .unwrap();
        schedule_workout(&pool, workout, "2026-10-12", Some(current))
            .await
            .unwrap();
        schedule_workout(&pool, workout, "2026-10-12", None)
            .await
            .unwrap();

        assert_eq!(
            leftover_entry_span(&pool, date(2026, 10, 10))
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn should_remove_exactly_the_leftovers_it_counted() {
        let pool = test_pool().await;
        let (program, _) =
            ended_the_old_way(&pool, &["2026-10-09", "2026-10-10", "2026-11-02"]).await;
        let today = date(2026, 10, 10);
        let (_, _, counted) = leftover_entry_span(&pool, today).await.unwrap().unwrap();

        assert_eq!(
            remove_leftover_entries(&pool, today).await.unwrap(),
            counted as u64
        );
        assert_eq!(leftover_entry_span(&pool, today).await.unwrap(), None);
        let kept: Vec<_> = load_program_sessions(&pool, program)
            .await
            .unwrap()
            .into_iter()
            .map(|s| s.date)
            .collect();
        assert_eq!(
            kept,
            vec![date(2026, 8, 5), date(2026, 10, 9)],
            "history stays"
        );
    }

    #[tokio::test]
    async fn should_report_no_program_before_one_is_built() {
        let pool = test_pool().await;
        assert!(active_program(&pool).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn should_forget_a_deactivated_program() {
        let pool = test_pool().await;
        let id = save_program(&pool, date(2026, 8, 3), 8, "monday", Cycle::default())
            .await
            .unwrap();
        deactivate_program(&pool, id).await.unwrap();
        assert!(active_program(&pool).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn should_prefer_the_newest_of_two_active_programs() {
        let pool = test_pool().await;
        save_program(&pool, date(2026, 6, 1), 4, "monday", Cycle::default())
            .await
            .unwrap();
        let newer = save_program(&pool, date(2026, 8, 3), 12, "friday", Cycle::default())
            .await
            .unwrap();
        assert_eq!(active_program(&pool).await.unwrap().unwrap().id, newer);
    }

    #[tokio::test]
    async fn should_load_a_programs_sessions_with_their_workouts() {
        let pool = test_pool().await;
        let (program, workout, entry) = program_with_one_session(&pool).await;

        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].entry_id, entry);
        assert_eq!(sessions[0].workout_id, workout);
        assert_eq!(sessions[0].workout_name, "Threshold 4x8");
        assert_eq!(sessions[0].category, WorkoutCategory::Threshold);
        assert_eq!(sessions[0].date, date(2026, 8, 5));
        assert!(!sessions[0].completed);
        assert_eq!(sessions[0].adjusted_from, None);
    }

    #[tokio::test]
    async fn should_not_see_sessions_belonging_to_another_program() {
        let pool = test_pool().await;
        let (program, _, _) = program_with_one_session(&pool).await;
        let other = save_program(&pool, date(2026, 8, 3), 4, "monday", Cycle::default())
            .await
            .unwrap();

        assert_eq!(load_program_sessions(&pool, other).await.unwrap().len(), 0);
        assert_eq!(
            load_program_sessions(&pool, program).await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn should_ignore_a_hand_scheduled_workout() {
        // Scheduled with no program: adaptation must never touch it.
        let pool = test_pool().await;
        let (program, _, _) = program_with_one_session(&pool).await;
        let loose = workout_named(&pool, "Ad-hoc", WorkoutCategory::Endurance).await;
        schedule_workout(&pool, loose, "2026-08-06", None)
            .await
            .unwrap();

        assert_eq!(
            load_program_sessions(&pool, program).await.unwrap().len(),
            1
        );
    }

    /// How many easing rungs an entry currently carries.
    async fn chain_len(pool: &SqlitePool, entry_id: i64) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM calendar_entry_adjustments WHERE entry_id = ?",
        )
        .bind(entry_id)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn should_swap_the_workout_and_remember_the_original() {
        let pool = test_pool().await;
        let (program, original, entry) = program_with_one_session(&pool).await;
        let easier = workout_named(&pool, "Sweet Spot 3x12", WorkoutCategory::SweetSpot).await;

        apply_adjustment(&pool, entry, easier).await.unwrap();

        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions[0].workout_id, easier);
        assert_eq!(sessions[0].adjusted_from.as_deref(), Some("Threshold 4x8"));
        assert_ne!(sessions[0].workout_id, original);
    }

    #[tokio::test]
    async fn should_keep_pointing_at_the_first_plan_after_easing_twice() {
        let pool = test_pool().await;
        let (program, _, entry) = program_with_one_session(&pool).await;
        let sweet = workout_named(&pool, "Sweet Spot", WorkoutCategory::SweetSpot).await;
        let tempo = workout_named(&pool, "Tempo", WorkoutCategory::Tempo).await;

        apply_adjustment(&pool, entry, sweet).await.unwrap();
        apply_adjustment(&pool, entry, tempo).await.unwrap();

        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions[0].workout_id, tempo);
        assert_eq!(
            sessions[0].adjusted_from.as_deref(),
            Some("Threshold 4x8"),
            "the original plan, not the previous adjustment"
        );
    }

    #[tokio::test]
    async fn should_put_an_eased_session_back() {
        let pool = test_pool().await;
        let (program, original, entry) = program_with_one_session(&pool).await;
        let easier = workout_named(&pool, "Sweet Spot", WorkoutCategory::SweetSpot).await;

        apply_adjustment(&pool, entry, easier).await.unwrap();
        revert_adjustment(&pool, entry).await.unwrap();

        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions[0].workout_id, original);
        assert_eq!(sessions[0].adjusted_from, None);
    }

    #[tokio::test]
    async fn should_step_back_one_ease_at_a_time() {
        let pool = test_pool().await;
        let (program, original, entry) = program_with_one_session(&pool).await;
        let sweet = workout_named(&pool, "Sweet Spot", WorkoutCategory::SweetSpot).await;
        let tempo = workout_named(&pool, "Tempo", WorkoutCategory::Tempo).await;

        apply_adjustment(&pool, entry, sweet).await.unwrap();
        apply_adjustment(&pool, entry, tempo).await.unwrap();
        assert!(revert_adjustment(&pool, entry).await.unwrap());

        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(
            sessions[0].workout_id, sweet,
            "one Undo returns to the middle step, not all the way to the origin"
        );
        assert_eq!(
            sessions[0].adjusted_from.as_deref(),
            Some("Threshold 4x8"),
            "still eased, so the day still names where the plan started"
        );

        assert!(revert_adjustment(&pool, entry).await.unwrap());
        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions[0].workout_id, original);
        assert_eq!(
            sessions[0].adjusted_from, None,
            "the last rung taken away leaves a session that is no longer eased"
        );
    }

    #[tokio::test]
    async fn should_name_the_previous_step_not_the_origin() {
        // The button label reads off this. Before v5 it could only name the
        // origin, so a session eased twice offered "back to Threshold 4x8" for
        // a press that actually landed on Sweet Spot.
        let pool = test_pool().await;
        let (program, _, entry) = program_with_one_session(&pool).await;
        let sweet = workout_named(&pool, "Sweet Spot", WorkoutCategory::SweetSpot).await;
        let tempo = workout_named(&pool, "Tempo", WorkoutCategory::Tempo).await;

        apply_adjustment(&pool, entry, sweet).await.unwrap();
        apply_adjustment(&pool, entry, tempo).await.unwrap();

        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(
            sessions[0].previous_step_name.as_deref(),
            Some("Sweet Spot")
        );
        assert_eq!(sessions[0].adjusted_from.as_deref(), Some("Threshold 4x8"));
    }

    #[tokio::test]
    async fn should_leave_no_chain_behind_on_a_session_never_eased() {
        let pool = test_pool().await;
        let (program, _, entry) = program_with_one_session(&pool).await;

        assert!(
            !revert_adjustment(&pool, entry).await.unwrap(),
            "nothing to undo"
        );
        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions[0].previous_step_name, None);
        assert_eq!(chain_len(&pool, entry).await, 0);
    }

    #[tokio::test]
    async fn should_not_add_a_rung_going_nowhere() {
        // Easing to the workout already on the day would leave an Undo that
        // appears to do nothing when pressed.
        let pool = test_pool().await;
        let (_, original, entry) = program_with_one_session(&pool).await;

        assert!(!apply_adjustment(&pool, entry, original).await.unwrap());
        assert_eq!(chain_len(&pool, entry).await, 0);
    }

    #[tokio::test]
    async fn should_record_no_ease_on_a_session_already_ridden() {
        // The UPDATE has always declined a completed entry. The chain write
        // comes first, so it has to decline on the same terms or the entry
        // grows a rung it never climbed.
        let pool = test_pool().await;
        let (_, _, entry) = program_with_one_session(&pool).await;
        set_entry_completed(&pool, entry, true).await.unwrap();
        let easier = workout_named(&pool, "Sweet Spot", WorkoutCategory::SweetSpot).await;

        assert!(!apply_adjustment(&pool, entry, easier).await.unwrap());
        assert_eq!(chain_len(&pool, entry).await, 0);
    }

    #[tokio::test]
    async fn should_undo_a_pre_v5_ease_that_has_no_chain() {
        // A database eased before v5 and restored from a backup can hold an
        // origin with no rung beside it. Undo still has to work there.
        let pool = test_pool().await;
        let (program, original, entry) = program_with_one_session(&pool).await;
        let easier = workout_named(&pool, "Sweet Spot", WorkoutCategory::SweetSpot).await;
        apply_adjustment(&pool, entry, easier).await.unwrap();
        sqlx::query("DELETE FROM calendar_entry_adjustments WHERE entry_id = ?")
            .bind(entry)
            .execute(&pool)
            .await
            .unwrap();

        assert!(revert_adjustment(&pool, entry).await.unwrap());

        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions[0].workout_id, original);
        assert_eq!(sessions[0].adjusted_from, None);
    }

    #[tokio::test]
    async fn should_refuse_to_rewrite_a_session_already_ridden() {
        let pool = test_pool().await;
        let (program, original, entry) = program_with_one_session(&pool).await;
        set_entry_completed(&pool, entry, true).await.unwrap();
        let easier = workout_named(&pool, "Sweet Spot", WorkoutCategory::SweetSpot).await;

        apply_adjustment(&pool, entry, easier).await.unwrap();

        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(
            sessions[0].workout_id, original,
            "what the rider actually rode must stand"
        );
    }

    #[tokio::test]
    async fn should_clear_only_the_future_and_unridden() {
        let pool = test_pool().await;
        let program = save_program(&pool, date(2026, 8, 3), 12, "monday", Cycle::default())
            .await
            .unwrap();
        let w = workout_named(&pool, "Endurance", WorkoutCategory::Endurance).await;
        let past = schedule_workout(&pool, w, "2026-08-03", Some(program))
            .await
            .unwrap();
        let done = schedule_workout(&pool, w, "2026-08-12", Some(program))
            .await
            .unwrap();
        schedule_workout(&pool, w, "2026-08-14", Some(program))
            .await
            .unwrap();
        set_entry_completed(&pool, done, true).await.unwrap();

        let removed = clear_future_sessions(&pool, program, date(2026, 8, 10))
            .await
            .unwrap();

        assert_eq!(removed, 1, "only the future, unridden one");
        let left: Vec<i64> = load_program_sessions(&pool, program)
            .await
            .unwrap()
            .iter()
            .map(|s| s.entry_id)
            .collect();
        assert!(left.contains(&past));
        assert!(left.contains(&done));
    }

    #[tokio::test]
    async fn should_leave_another_programs_future_alone() {
        let pool = test_pool().await;
        let (mine, _, _) = program_with_one_session(&pool).await;
        let theirs = save_program(&pool, date(2026, 8, 3), 4, "monday", Cycle::default())
            .await
            .unwrap();
        let w = workout_named(&pool, "Other", WorkoutCategory::Endurance).await;
        schedule_workout(&pool, w, "2026-08-20", Some(theirs))
            .await
            .unwrap();

        clear_future_sessions(&pool, mine, date(2026, 8, 1))
            .await
            .unwrap();

        assert_eq!(load_program_sessions(&pool, theirs).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn should_describe_the_span_of_untracked_entries() {
        let pool = test_pool().await;
        let w = workout_named(&pool, "Endurance", WorkoutCategory::Endurance).await;
        schedule_workout(&pool, w, "2026-06-16", None)
            .await
            .unwrap();
        schedule_workout(&pool, w, "2026-09-25", None)
            .await
            .unwrap();

        let (first, last, count) = orphan_entry_span(&pool)
            .await
            .unwrap()
            .expect("two loose entries");
        assert_eq!(first, date(2026, 6, 16));
        assert_eq!(last, date(2026, 9, 25));
        assert_eq!(count, 2);
    }

    #[tokio::test]
    async fn should_find_no_orphans_once_everything_belongs_to_a_program() {
        let pool = test_pool().await;
        program_with_one_session(&pool).await;
        assert!(orphan_entry_span(&pool).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn should_adopt_loose_entries_including_the_ones_already_ridden() {
        let pool = test_pool().await;
        let w = workout_named(&pool, "Endurance", WorkoutCategory::Endurance).await;
        let ridden = schedule_workout(&pool, w, "2026-06-16", None)
            .await
            .unwrap();
        schedule_workout(&pool, w, "2026-09-25", None)
            .await
            .unwrap();
        set_entry_completed(&pool, ridden, true).await.unwrap();

        let program = save_program(&pool, date(2026, 6, 15), 15, "monday", Cycle::default())
            .await
            .unwrap();
        let adopted = adopt_orphan_entries(&pool, program).await.unwrap();

        assert_eq!(adopted, 2, "a completed session is part of the plan too");
        let sessions = load_program_sessions(&pool, program).await.unwrap();
        assert_eq!(sessions.len(), 2);
        assert!(
            sessions.iter().any(|s| s.completed),
            "the ridden one must come back as completed, not missed"
        );
    }

    #[tokio::test]
    async fn should_not_let_a_scheduled_workout_be_deleted_from_under_the_plan() {
        // The foreign key on calendar_entries.workout_id is what guarantees
        // load_program_sessions can inner-join to workouts and always find one.
        let pool = test_pool().await;
        let (program, workout, _) = program_with_one_session(&pool).await;

        let deleted = sqlx::query("DELETE FROM workouts WHERE id = ?")
            .bind(workout)
            .execute(&pool)
            .await;

        assert!(deleted.is_err(), "a planned workout must not vanish");
        assert_eq!(
            load_program_sessions(&pool, program).await.unwrap().len(),
            1
        );
    }
}
