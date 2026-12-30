//! Fetching a route's map from OpenStreetMap's Overpass servers. No key and no
//! account; only the boxes around the route are sent. No GTK.

use anyhow::{Context, Result};

use crate::data::mapdata::{self, MapData};
use crate::data::route::RoutePoint;

const SERVERS: [&str; 2] = [
    "https://overpass-api.de/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
];
const MAX_ANSWER_BYTES: usize = 40 * 1024 * 1024;

/// The map around `points`: the kept copy, else fetched and kept. Blocks, so
/// call it off the main thread. Under test only the kept copy is used.
pub fn map_for(points: &[RoutePoint]) -> Option<MapData> {
    let boxes = mapdata::boxes(points);
    if let Some(map) = mapdata::load(&boxes) {
        return Some(map);
    }
    if cfg!(test) || boxes.is_empty() {
        return None;
    }
    let fetched = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("no runtime")
        .and_then(|rt| rt.block_on(fetch(&mapdata::query(&boxes))));
    match fetched {
        Ok(map) => {
            if let Err(e) = mapdata::save(&boxes, &map) {
                tracing::warn!("Could not keep the route's map: {e}");
            }
            Some(map)
        }
        Err(e) => {
            tracing::warn!("Could not fetch the route's map: {e:#}");
            None
        }
    }
}

async fn fetch(query: &str) -> Result<MapData> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .user_agent(concat!(
            "TourDuSalon/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/rorynuijens/cycle)"
        ))
        .build()
        .context("failed to build HTTP client")?;
    let mut last = anyhow::anyhow!("no map server");
    for server in SERVERS {
        match ask(&client, server, query).await {
            Ok(map) => return Ok(map),
            Err(e) => last = e,
        }
    }
    Err(last)
}

async fn ask(client: &reqwest::Client, server: &str, query: &str) -> Result<MapData> {
    // Sent as the body itself, which Overpass reads as the query.
    let mut answer = client
        .post(server)
        .body(query.to_owned())
        .send()
        .await?
        .error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await? {
        anyhow::ensure!(
            body.len() + chunk.len() <= MAX_ANSWER_BYTES,
            "the map answer is too large"
        );
        body.extend_from_slice(&chunk);
    }
    mapdata::parse(&body).context("unreadable map answer")
}
