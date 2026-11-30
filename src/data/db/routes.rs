//! Saved GPX routes, and the directory their files live in.

use anyhow::Result;
use chrono::Utc;
use sqlx::{Row, SqlitePool};

use crate::data::atmosphere::Conditions;
use crate::data::biome::Scenery;

/// A GPX route saved in the library.
#[derive(Debug, Clone)]
pub struct SavedRoute {
    pub id: i64,
    pub name: String,
    /// File name within the routes directory — not a full path, so moving the
    /// data directory (or running under flatpak) does not orphan the entry.
    pub file_name: String,
    pub distance_m: f32,
    pub elevation_gain_m: f32,
    /// What the 3D world around it is made of.
    pub scenery: Scenery,
    /// The time of day and weather it is ridden under.
    pub conditions: Conditions,
}

/// A stored scenery key, read without trusting it: a missing, empty or
/// unknown one is the countryside.
fn scenery_from_column(key: Option<String>) -> Scenery {
    key.as_deref()
        .and_then(Scenery::from_key)
        .unwrap_or_default()
}

/// Directory holding saved GPX files, created on first use.
pub fn routes_dir() -> Result<std::path::PathBuf> {
    let dir = crate::data::paths::data_dir().join("routes");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Record a saved route. `file_name` must already exist in [`routes_dir`].
pub async fn save_route(
    pool: &SqlitePool,
    name: &str,
    file_name: &str,
    distance_m: f32,
    elevation_gain_m: f32,
) -> Result<i64> {
    let result = sqlx::query(
        "INSERT INTO routes (name, file_name, distance_m, elevation_gain_m, added_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(name)
    .bind(file_name)
    .bind(distance_m as f64)
    .bind(elevation_gain_m as f64)
    .bind(Utc::now().to_rfc3339())
    .execute(pool)
    .await?;
    Ok(result.last_insert_rowid())
}

/// Every saved route, newest first.
pub async fn load_routes(pool: &SqlitePool) -> Result<Vec<SavedRoute>> {
    let rows = sqlx::query(
        "SELECT id, name, file_name, distance_m, elevation_gain_m, scenery, time_of_day, weather
         FROM routes ORDER BY added_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| SavedRoute {
            id: r.get("id"),
            name: r.get("name"),
            file_name: r.get("file_name"),
            distance_m: r.get::<f64, _>("distance_m") as f32,
            elevation_gain_m: r.get::<f64, _>("elevation_gain_m") as f32,
            scenery: scenery_from_column(r.get("scenery")),
            conditions: Conditions::from_keys(
                r.get::<Option<String>, _>("time_of_day").as_deref(),
                r.get::<Option<String>, _>("weather").as_deref(),
            ),
        })
        .collect())
}

/// The scenery chosen for a saved route; the countryside for a route that
/// has none, or is gone.
pub async fn route_scenery(pool: &SqlitePool, id: i64) -> Result<Scenery> {
    let key: Option<Option<String>> = sqlx::query_scalar("SELECT scenery FROM routes WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(scenery_from_column(key.flatten()))
}

/// Remember `scenery` for a saved route.
pub async fn set_route_scenery(pool: &SqlitePool, id: i64, scenery: Scenery) -> Result<()> {
    sqlx::query("UPDATE routes SET scenery = ? WHERE id = ?")
        .bind(scenery.key())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The conditions chosen for a saved route; a clear day for a route that has
/// none, or is gone.
pub async fn route_conditions(pool: &SqlitePool, id: i64) -> Result<Conditions> {
    let row = sqlx::query("SELECT time_of_day, weather FROM routes WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map_or_else(Conditions::default, |r| {
        Conditions::from_keys(
            r.get::<Option<String>, _>("time_of_day").as_deref(),
            r.get::<Option<String>, _>("weather").as_deref(),
        )
    }))
}

/// Remember `conditions` for a saved route.
pub async fn set_route_conditions(
    pool: &SqlitePool,
    id: i64,
    conditions: Conditions,
) -> Result<()> {
    sqlx::query("UPDATE routes SET time_of_day = ?, weather = ? WHERE id = ?")
        .bind(conditions.time.key())
        .bind(conditions.weather.key())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Rename a saved route. A blank name is ignored rather than clearing the title,
/// since a route with no name is unusable in the list.
pub async fn rename_route(pool: &SqlitePool, id: i64, name: &str) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    sqlx::query("UPDATE routes SET name = ? WHERE id = ?")
        .bind(trimmed)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Forget a saved route and delete its GPX file.
///
/// The database row goes first: an entry pointing at a missing file is a broken
/// library, while a file with no entry is merely a few kilobytes wasted.
pub async fn delete_route(pool: &SqlitePool, id: i64) -> Result<()> {
    let row = sqlx::query("SELECT file_name FROM routes WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    sqlx::query("DELETE FROM routes WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    if let Some(row) = row {
        let file_name: String = row.get("file_name");
        if let Ok(dir) = routes_dir() {
            if let Err(e) = std::fs::remove_file(dir.join(&file_name)) {
                tracing::warn!("could not delete route file {file_name}: {e}");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db::testing::*;

    #[tokio::test]
    async fn routes_round_trip_newest_first() {
        let pool = test_pool().await;
        save_route(&pool, "Alpe", "alpe-1.gpx", 13_800.0, 1071.0)
            .await
            .unwrap();
        save_route(&pool, "Sea Wall", "seawall-1.gpx", 22_000.0, 15.0)
            .await
            .unwrap();

        let routes = load_routes(&pool).await.unwrap();
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].name, "Sea Wall", "newest first");
        assert_eq!(routes[1].file_name, "alpe-1.gpx");
        assert!((routes[1].distance_m - 13_800.0).abs() < 0.5);
        assert!((routes[1].elevation_gain_m - 1071.0).abs() < 0.5);
    }

    #[tokio::test]
    async fn should_remember_a_routes_conditions_and_start_on_a_clear_day() {
        use crate::data::atmosphere::{TimeOfDay, Weather};
        let pool = test_pool().await;
        let alpe = save_route(&pool, "Alpe", "alpe.gpx", 13_800.0, 1_071.0)
            .await
            .unwrap();
        let sea = save_route(&pool, "Sea", "sea.gpx", 40_000.0, 90.0)
            .await
            .unwrap();
        assert_eq!(
            route_conditions(&pool, alpe).await.unwrap(),
            Conditions::default()
        );
        let rainy_night = Conditions {
            time: TimeOfDay::Night,
            weather: Weather::Rain,
        };
        set_route_conditions(&pool, alpe, rainy_night)
            .await
            .unwrap();
        assert_eq!(route_conditions(&pool, alpe).await.unwrap(), rainy_night);

        // The other route keeps its own, and the list reads the same values.
        let routes = load_routes(&pool).await.unwrap();
        let of = |name: &str| routes.iter().find(|r| r.name == name).unwrap().conditions;
        assert_eq!(of("Alpe"), rainy_night);
        assert_eq!(of("Sea"), Conditions::default());
        assert_eq!(
            route_conditions(&pool, sea).await.unwrap(),
            Conditions::default()
        );

        // A route that is gone reads as a clear day rather than failing.
        assert_eq!(
            route_conditions(&pool, 9_999).await.unwrap(),
            Conditions::default()
        );
    }

    #[tokio::test]
    async fn should_read_a_tampered_conditions_column_as_a_clear_day() {
        let pool = test_pool().await;
        let alpe = save_route(&pool, "Alpe", "alpe.gpx", 13_800.0, 1_071.0)
            .await
            .unwrap();
        sqlx::query("UPDATE routes SET time_of_day = 'noon', weather = 'mist' WHERE id = ?")
            .bind(alpe)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            route_conditions(&pool, alpe).await.unwrap(),
            Conditions::default()
        );
    }

    #[tokio::test]
    async fn should_remember_a_routes_scenery_and_start_in_the_countryside() {
        let pool = test_pool().await;
        let alpe = save_route(&pool, "Alpe", "alpe.gpx", 1.0, 1.0)
            .await
            .unwrap();
        let sea = save_route(&pool, "Sea", "sea.gpx", 1.0, 1.0).await.unwrap();
        assert_eq!(
            route_scenery(&pool, alpe).await.unwrap(),
            Scenery::Countryside
        );

        let desert = Scenery::Only(crate::data::biome::Biome::Desert);
        set_route_scenery(&pool, alpe, desert).await.unwrap();
        set_route_scenery(&pool, sea, Scenery::Mixed).await.unwrap();
        assert_eq!(route_scenery(&pool, alpe).await.unwrap(), desert);
        let routes = load_routes(&pool).await.unwrap();
        let of = |name: &str| routes.iter().find(|r| r.name == name).unwrap().scenery;
        assert_eq!(
            (of("Alpe"), of("Sea")),
            (desert, Scenery::Mixed),
            "one route each"
        );

        // Changed back, it is the countryside again.
        set_route_scenery(&pool, alpe, Scenery::Countryside)
            .await
            .unwrap();
        assert_eq!(
            route_scenery(&pool, alpe).await.unwrap(),
            Scenery::Countryside
        );
        // A route that is gone has no choice to read.
        assert_eq!(
            route_scenery(&pool, 999).await.unwrap(),
            Scenery::Countryside
        );
    }

    #[tokio::test]
    async fn should_read_a_tampered_scenery_as_the_countryside() {
        let pool = test_pool().await;
        let id = save_route(&pool, "r", "r.gpx", 1.0, 1.0).await.unwrap();
        // "urban" was a biome until 0.23.0: a route may still have it stored.
        for bad in [
            "volcano",
            "",
            "DESERT",
            "mixed'; DROP TABLE routes; --",
            "urban",
        ] {
            sqlx::query("UPDATE routes SET scenery = ? WHERE id = ?")
                .bind(bad)
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
            assert_eq!(
                route_scenery(&pool, id).await.unwrap(),
                Scenery::Countryside,
                "{bad:?}"
            );
            assert_eq!(
                load_routes(&pool).await.unwrap()[0].scenery,
                Scenery::Countryside
            );
        }
    }

    #[tokio::test]
    async fn renaming_a_route_sticks_and_ignores_a_blank_name() {
        let pool = test_pool().await;
        let id = save_route(&pool, "route", "r.gpx", 1.0, 1.0).await.unwrap();

        rename_route(&pool, id, "  Alpe d'Huez  ").await.unwrap();
        assert_eq!(
            load_routes(&pool).await.unwrap()[0].name,
            "Alpe d'Huez",
            "surrounding whitespace is trimmed"
        );

        rename_route(&pool, id, "   ").await.unwrap();
        assert_eq!(
            load_routes(&pool).await.unwrap()[0].name,
            "Alpe d'Huez",
            "a blank name leaves the route named as it was"
        );
    }

    #[tokio::test]
    async fn deleting_a_route_forgets_it() {
        let pool = test_pool().await;
        let id = save_route(&pool, "Alpe", "alpe-1.gpx", 13_800.0, 1071.0)
            .await
            .unwrap();
        // No file on disk here; deletion must still remove the row rather than
        // leaving a library entry pointing at nothing.
        delete_route(&pool, id).await.unwrap();
        assert!(load_routes(&pool).await.unwrap().is_empty());
    }
}
