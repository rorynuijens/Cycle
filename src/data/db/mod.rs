mod settings;
pub use settings::*;

mod goals;
pub use goals::*;

mod streams;
pub use streams::*;

mod routes;
pub use routes::*;

mod devices;
pub use devices::*;

mod athlete;
pub use athlete::*;

mod calendar;
pub use calendar::*;

mod programs;
pub use programs::*;

mod wellness;
pub use wellness::*;

mod workouts;
pub use workouts::*;

mod intervals;
pub use intervals::*;

mod sessions;
pub use sessions::*;
// Not re-exported: `migrate` is the only caller.
use sessions::{backfill_session_integrity, backfill_session_metrics};

use anyhow::Result;
use sqlx::{sqlite::SqliteConnectOptions, SqlitePool};
use std::str::FromStr;

/// Open (or create) the SQLite database at the XDG data path and run migrations.
pub async fn open() -> Result<SqlitePool> {
    let db_path = xdg_data_path()?;
    tracing::info!("Database path: {}", db_path.display());

    if let Some(parent) = db_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let options = SqliteConnectOptions::from_str(&format!("sqlite://{}", db_path.display()))?
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);

    let pool = SqlitePool::connect_with(options).await?;
    migrate(&pool).await?;
    Ok(pool)
}

fn xdg_data_path() -> Result<std::path::PathBuf> {
    Ok(crate::data::paths::data_dir().join("cycle.db"))
}

/// Bring the schema up to date, then fill in anything derived that is missing.
///
/// Schema shape lives in [`crate::data::migrate`]; this function adds only the
/// data backfills, which are separate because they read and rewrite rows rather
/// than change the schema, and are safe to repeat.
async fn migrate(pool: &SqlitePool) -> Result<()> {
    crate::data::migrate::run(pool).await?;
    backfill_session_metrics(pool).await?;
    backfill_session_integrity(pool).await?;
    devices::merge_renamed_adapters(pool).await?;
    // Once: the rides from before rides knew their route. A failure is
    // logged and tried again next launch — never a reason not to start.
    if !crate::data::settings::route_rides_linked(pool).await? {
        let load = |saved: &SavedRoute| {
            let path = routes_dir().ok()?.join(&saved.file_name);
            crate::data::route::Route::from_gpx_path(&path).ok()
        };
        match link_old_route_rides(pool, &load).await {
            Ok(n) => {
                tracing::info!("Linked {n} earlier rides to their routes");
                crate::data::settings::set_route_rides_linked(pool).await?;
            }
            Err(e) => tracing::error!("linking earlier rides to their routes failed: {e}"),
        }
    }
    Ok(())
}

/// Migrate API keys from the plaintext settings table to the system keyring.
///
/// Called once at startup. If a key exists in the DB it is moved to the keyring and
/// removed from the DB. Subsequent reads and writes go through `data::keystore` directly.
pub async fn migrate_secrets_to_keyring(pool: &SqlitePool) -> Result<()> {
    let secret_keys = [
        super::keystore::KEY_ANTHROPIC,
        super::keystore::KEY_INTERVALS_API,
    ];
    for key in &secret_keys {
        match get_setting(pool, key).await? {
            Some(val) if !val.is_empty() => {
                if let Err(e) = super::keystore::set_secret(key, &val) {
                    tracing::warn!("keyring migration for {key} failed: {e} — key stays in DB");
                    continue;
                }
                sqlx::query("DELETE FROM settings WHERE key = ?")
                    .bind(*key)
                    .execute(pool)
                    .await?;
                tracing::debug!("Migrated {key} from DB to keyring");
            }
            _ => {}
        }
    }
    Ok(())
}

/// Fixtures shared by the tests in every `db` submodule.
/// A stored count read back as a `u32`, or `None` if it cannot be one.
///
/// `v as u32` on a negative `i64` wraps rather than failing, so a damaged row
/// holding −5 reads as 4,294,967,291 and is believed (CLAUDE.md §5.2). A value
/// that cannot be a count is treated as missing, which every reader already
/// handles.
fn stored_count(v: Option<i64>) -> Option<u32> {
    v.and_then(|v| u32::try_from(v).ok())
}

/// As [`stored_count`], for a column that cannot be missing: a value that
/// cannot be a count reads as `fallback`, and the substitution is logged so a
/// damaged database can be traced (CLAUDE.md §5.1).
fn stored_count_or(v: i64, fallback: u32, column: &str) -> u32 {
    stored_count(Some(v)).unwrap_or_else(|| {
        tracing::warn!("{column} holds {v}, which cannot be a count — reading it as {fallback}");
        fallback
    })
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::data::workout::{Segment, Workout, WorkoutCategory};

    /// An in-memory database with no schema, for tests that migrate it
    /// themselves. Never touches the real XDG path (see CLAUDE.md §3.5).
    ///
    /// One connection, deliberately. sqlx gives every connection in a pool the
    /// *same* in-memory database, so a pool of them is a concurrency test
    /// nobody asked for: a second connection reading `PRAGMA user_version`
    /// while the first is inside a transaction fails with SQLITE_LOCKED,
    /// "database schema is locked". That surfaced as a migration test failing
    /// one run in four — the kind of intermittent red that teaches a suite to
    /// be re-run rather than believed.
    pub(crate) async fn empty_memory_pool() -> SqlitePool {
        sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite should connect")
    }

    /// Build a fresh, fully-migrated in-memory database for each test.
    /// Never touches the real XDG path (see CLAUDE.md §3.5).
    pub(crate) async fn test_pool() -> SqlitePool {
        let pool = empty_memory_pool().await;
        migrate(&pool).await.expect("migration should succeed");
        pool
    }

    pub(crate) fn sample_workout() -> Workout {
        Workout {
            id: 0,
            name: "Test Intervals".into(),
            description: "A test workout".into(),
            duration_secs: 600,
            tss: 42.0,
            category: WorkoutCategory::Threshold,
            segments: vec![
                Segment::steady(300, 60.0, "Warmup"),
                Segment::steady(300, 100.0, "Effort"),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn should_read_every_value_a_count_can_hold_and_nothing_else() {
        assert_eq!(stored_count(Some(0)), Some(0));
        assert_eq!(stored_count(Some(u32::MAX as i64)), Some(u32::MAX));
        assert_eq!(stored_count(Some(u32::MAX as i64 + 1)), None);
        assert_eq!(stored_count(Some(-1)), None);
        assert_eq!(stored_count(None), None);
    }

    #[tokio::test]
    async fn migrate_is_idempotent() {
        let pool = test_pool().await;
        // Schema steps run once and are recorded; the backfill is guarded on the
        // column it fills. See crate::data::migrate for the schema-side tests.
        migrate(&pool).await.expect("re-running migration is safe");
    }
}
