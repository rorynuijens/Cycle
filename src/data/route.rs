#![allow(dead_code)]

use anyhow::{Context, Result};
use std::path::Path;

// Physics model constants shared by `power_at` and `speed_from_power`.
const G: f32 = 9.81; // gravitational acceleration m/s²
const RHO: f32 = 1.22; // air density kg/m³
pub const CRR: f32 = 0.004; // rolling resistance coefficient
const CDA: f32 = 0.32; // combined drag area m²

/// The wind resistance coefficient the trainer must be told, in kg/m: ½·ρ·CdA, the same drag
/// `resistance_n` applies (≈ 0.195). The trainer and the app's physics must agree on it.
pub const CW_KG_PER_M: f32 = 0.5 * RHO * CDA;

/// Half-width of the window used to measure gradient, in metres.
const GRADIENT_WINDOW_M: f32 = 25.0;

/// Intensity factor assumed when estimating what a route will cost to ride.
///
/// A route ride is an endurance effort, not a workout: 0.70 of FTP is the usual
/// steady pace for one. It is a planning figure, so it is deliberately a single
/// documented constant rather than something to tune per route — the rider can
/// see the resulting TSS before scheduling and pick a different day if it looks
/// wrong.
const ENDURANCE_IF: f32 = 0.70;

/// Slowest speed an estimate will assume, in m/s (about 3.6 km/h).
///
/// Keeps a very steep segment from driving the solved speed to zero and the
/// estimated duration to infinity.
const MIN_SPEED_MS: f32 = 1.0;

/// A single point on a GPX route.
#[derive(Debug, Clone)]
pub struct RoutePoint {
    /// Latitude in degrees (WGS-84).
    pub lat: f64,
    /// Longitude in degrees (WGS-84).
    pub lng: f64,
    /// Elevation in metres (above sea level).
    pub elevation_m: f32,
    /// Cumulative distance from route start, in metres.
    pub distance_m: f32,
    /// Gradient to the *next* point (rise/run, fraction). 0.0 for the last point.
    pub gradient: f32,
}

/// A parsed GPX route ready for simulation.
#[derive(Debug, Clone)]
pub struct Route {
    pub name: String,
    pub points: Vec<RoutePoint>,
    /// Total distance in metres.
    pub total_distance_m: f32,
    /// Total elevation gain in metres.
    pub total_gain_m: f32,
}

impl Route {
    /// Parse a GPX file from disk.
    pub fn from_gpx_path(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).context("failed to read GPX file")?;
        anyhow::ensure!(bytes.len() <= 5_242_880, "GPX file exceeds 5 MB");
        parse_gpx(&bytes)
    }

    /// Power required to ride at `speed_ms` (m/s) on a segment with the given `gradient`
    /// (fraction, e.g. 0.05 = 5% climb) at a combined mass of `mass_kg`.
    ///
    /// Uses a simplified road-cycling physics model:
    ///   P = (F_gravity + F_rolling + F_aero) × v
    pub fn power_at(speed_ms: f32, gradient: f32, mass_kg: f32) -> f32 {
        let power = Self::resistance_n(speed_ms, gradient, mass_kg) * speed_ms;
        power.max(0.0)
    }

    /// Force (N) holding a rider back at `speed_ms` on `gradient`: gravity,
    /// rolling resistance and air. Negative on a descent steep enough that
    /// gravity pulls harder than the rest resist. The one place the model's
    /// constants are applied, so a speed worked out second by second and one
    /// solved for steady state can never disagree.
    pub fn resistance_n(speed_ms: f32, gradient: f32, mass_kg: f32) -> f32 {
        let f_gravity = mass_kg * G * gradient;
        let f_rolling = mass_kg * G * CRR;
        let f_aero = 0.5 * RHO * CDA * speed_ms * speed_ms;
        f_gravity + f_rolling + f_aero
    }

    /// Speed (m/s) sustained at `power_watts` on the given `gradient` — the inverse
    /// of [`Route::power_at`], used by SIM mode to derive virtual speed from the
    /// rider's actual power.
    ///
    /// Solves `P = (a + b·v²)·v` with `a = m·G·(gradient + Crr)` (which is negative
    /// on descents) and `b = ½·ρ·CdA`. On a descent at low power the cubic has
    /// multiple roots; the physical solution is the largest one, so bisection
    /// starts at the curve's stationary point where it is guaranteed monotonic.
    /// Zero power downhill therefore yields the coasting terminal speed.
    pub fn speed_from_power(power_watts: f32, gradient: f32, mass_kg: f32) -> f32 {
        let a = mass_kg * G * (gradient + CRR);
        let b = 0.5 * RHO * CDA;
        let f = |v: f32| (a + b * v * v) * v - power_watts;

        // Below the stationary point the curve can decrease; above it, it only rises.
        let mut lo = if a < 0.0 {
            (-a / (3.0 * b)).sqrt()
        } else {
            0.0
        };
        if f(lo) >= 0.0 {
            return lo; // already at/above the requested power at the minimum speed
        }
        let mut hi = 40.0; // 144 km/h — beyond any indoor-realistic speed
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if f(mid) < 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) / 2.0
    }

    /// Climbing still to come after `distance_m`, in metres.
    ///
    /// The same sum as [`Route::total_gain_m`] — every rise between
    /// consecutive points, descents ignored — taken from the rider's position
    /// on, so "climb left" at the start reads exactly the route's own total.
    /// The stretch the rider is part-way along counts in proportion.
    pub fn gain_after(&self, distance_m: f32) -> f32 {
        self.points
            .windows(2)
            .filter(|w| w[1].distance_m > distance_m)
            .map(|w| {
                let rise = (w[1].elevation_m - w[0].elevation_m).max(0.0);
                let span = w[1].distance_m - w[0].distance_m;
                if w[0].distance_m >= distance_m || span <= 0.0 {
                    rise
                } else {
                    rise * (w[1].distance_m - distance_m) / span
                }
            })
            .sum()
    }

    /// Elevation at `distance_m` by linear interpolation between route points.
    pub fn elevation_at(&self, distance_m: f32) -> f32 {
        let pts = &self.points;
        if pts.is_empty() {
            return 0.0;
        }
        let idx = pts.partition_point(|p| p.distance_m <= distance_m);
        if idx == 0 {
            return pts[0].elevation_m;
        }
        if idx >= pts.len() {
            return pts[pts.len() - 1].elevation_m;
        }
        let p0 = &pts[idx - 1];
        let p1 = &pts[idx];
        let span = p1.distance_m - p0.distance_m;
        if span < 0.1 {
            return p0.elevation_m;
        }
        let t = (distance_m - p0.distance_m) / span;
        p0.elevation_m + t * (p1.elevation_m - p0.elevation_m)
    }

    /// Gradient (fraction) at `distance_m`, measured as rise over a
    /// ±[`GRADIENT_WINDOW_M`] run of interpolated elevation rather than taken
    /// from the nearest point.
    ///
    /// GPX points are often only a few metres apart, where GPS elevation noise
    /// dominates the real slope and each point's own gradient is a step change.
    /// Measuring over a window instead gives a gradient that varies continuously
    /// with position — used both to drive the trainer and to colour the profile.
    pub fn gradient_at(&self, distance_m: f32) -> f32 {
        if self.points.len() < 2 {
            return 0.0;
        }
        let lo = (distance_m - GRADIENT_WINDOW_M).max(0.0);
        let hi = (distance_m + GRADIENT_WINDOW_M).min(self.total_distance_m);
        let run = hi - lo;
        if run < 1.0 {
            return 0.0; // route shorter than the window — no meaningful slope
        }
        (self.elevation_at(hi) - self.elevation_at(lo)) / run
    }

    /// Build a per-second workout segment list for the route driven at constant FTP percentage.
    /// Returns `(distance_m, gradient, target_watts)` for each metre-granularity step
    /// (sub-sampled to ~1 point per 10 m for efficiency).
    pub fn workout_targets(&self, speed_ms: f32, mass_kg: f32) -> Vec<(f32, f32, u32)> {
        self.points
            .windows(2)
            .map(|w| {
                let watts = Self::power_at(speed_ms, w[0].gradient, mass_kg);
                (w[0].distance_m, w[0].gradient, watts as u32)
            })
            .collect()
    }

    /// Estimated ride time in seconds and training load (TSS) for this route.
    ///
    /// Models the route ridden at a **steady effort** rather than a steady speed:
    /// power is held at [`ENDURANCE_IF`] × `ftp` and the speed for each segment
    /// follows from its gradient via [`Route::speed_from_power`], so climbs take
    /// longer and descents less. That is the opposite assumption to
    /// [`Route::workout_targets`], which holds speed fixed because ERG mode
    /// drives the trainer; for *planning* a ride, effort is the thing that stays
    /// roughly constant.
    ///
    /// Because power is steady, normalised power equals the target, so intensity
    /// factor is `ENDURANCE_IF` exactly and TSS reduces to `IF² × hours × 100`.
    ///
    /// `mass_kg` is the rider's weight, matching what the route player passes to
    /// [`crate::training::route_engine::RouteEngine`], so an estimate and the ride
    /// it predicts use the same figure.
    ///
    /// Returns `(0, 0.0)` for a route with no usable length, or an FTP of zero —
    /// callers show "unknown", never a fabricated number.
    pub fn estimated_load(&self, ftp: u32, mass_kg: f32) -> (u32, f32) {
        if ftp == 0 || mass_kg <= 0.0 || self.points.len() < 2 {
            return (0, 0.0);
        }

        let target_watts = ENDURANCE_IF * ftp as f32;
        let mut secs = 0.0f32;

        for w in self.points.windows(2) {
            let length_m = w[1].distance_m - w[0].distance_m;
            if length_m <= 0.0 {
                continue; // duplicate or out-of-order points; contribute nothing
            }
            // A steep enough ramp drives the solved speed towards zero, which would
            // make the estimate diverge. Floor it at a walking pace: nobody rides a
            // wall, they get off and push, and either way the day is not longer than
            // this says.
            let speed_ms =
                Self::speed_from_power(target_watts, w[0].gradient, mass_kg).max(MIN_SPEED_MS);
            secs += length_m / speed_ms;
        }

        let hours = secs / 3600.0;
        let tss = ENDURANCE_IF * ENDURANCE_IF * hours * 100.0;
        (secs as u32, tss)
    }
}

/// Haversine distance in metres between two GPS coordinates.
pub(crate) fn haversine(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f32 {
    const R: f64 = 6_371_000.0; // Earth radius in metres
    let dlat = (lat2 - lat1).to_radians();
    let dlng = (lng2 - lng1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlng / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());
    (R * c) as f32
}

fn parse_gpx(data: &[u8]) -> Result<Route> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let text = std::str::from_utf8(data).context("GPX file is not valid UTF-8")?;
    let mut reader = Reader::from_str(text);
    // Deliberately NOT trim_text: the reader splits character data around every
    // entity reference, so trimming each piece would eat the spaces on either
    // side of an `&amp;` inside a route name. Text is accumulated whole and
    // trimmed once, below.
    reader.config_mut().trim_text(false);

    let mut name = String::from("GPX Route");
    let mut raw_pts: Vec<(f64, f64, f32)> = Vec::new(); // (lat, lng, elevation_m)
    let mut in_name = false;
    let mut in_ele = false;
    let mut text_buf = String::new();
    let mut current_lat: Option<f64> = None;
    let mut current_lng: Option<f64> = None;

    loop {
        match reader.read_event() {
            // Only a Start opens a text element — an empty `<name/>` never sends a
            // matching End, so treating it as an opener would leave the flag stuck
            // and swallow unrelated text into the name.
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"name" => {
                    in_name = true;
                    text_buf.clear();
                }
                b"ele" => {
                    in_ele = true;
                    text_buf.clear();
                }
                b"trkpt" | b"rtept" | b"wpt" => {
                    let lat = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"lat")
                        .and_then(|a| {
                            std::str::from_utf8(a.value.as_ref())
                                .ok()
                                .and_then(|s| s.parse::<f64>().ok())
                        });
                    let lng = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"lon")
                        .and_then(|a| {
                            std::str::from_utf8(a.value.as_ref())
                                .ok()
                                .and_then(|s| s.parse::<f64>().ok())
                        });
                    current_lat = lat;
                    current_lng = lng;
                }
                _ => {}
            },
            // An empty element carries the same attributes but sends no End, so
            // trackpoint coordinates are still read from it.
            Ok(Event::Empty(e)) => {
                if matches!(e.name().as_ref(), b"trkpt" | b"rtept" | b"wpt") {
                    let coord = |key: &[u8]| {
                        e.attributes()
                            .filter_map(|a| a.ok())
                            .find(|a| a.key.as_ref() == key)
                            .and_then(|a| {
                                std::str::from_utf8(a.value.as_ref())
                                    .ok()
                                    .and_then(|s| s.parse::<f64>().ok())
                            })
                    };
                    current_lat = coord(b"lat");
                    current_lng = coord(b"lon");
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"name" => {
                    // The first name in the file wins, as before.
                    if name == "GPX Route" && !text_buf.trim().is_empty() {
                        name = text_buf.trim().to_string();
                    }
                    in_name = false;
                }
                b"ele" => {
                    if let (Some(lat), Some(lng)) = (current_lat, current_lng) {
                        if let Ok(ele) = text_buf.trim().parse::<f32>() {
                            // Elevation completes the pending point
                            raw_pts.push((lat, lng, ele));
                            current_lat = None;
                            current_lng = None;
                        }
                    }
                    in_ele = false;
                }
                b"trkpt" | b"rtept" | b"wpt" => {
                    if let (Some(lat), Some(lng)) = (current_lat, current_lng) {
                        let ele = raw_pts.last().map(|&(_, _, e)| e).unwrap_or(0.0);
                        raw_pts.push((lat, lng, ele));
                    }
                    current_lat = None;
                    current_lng = None;
                }
                _ => {}
            },
            // Character data arrives in pieces: quick-xml ends a Text event at
            // every entity reference and emits the reference as its own event.
            // Both are appended so the element's full text survives.
            Ok(Event::Text(e)) if in_name || in_ele => {
                if let Ok(decoded) = e.xml10_content() {
                    text_buf.push_str(&decoded);
                }
            }
            Ok(Event::GeneralRef(e)) if in_name || in_ele => {
                if let Ok(raw) = e.decode() {
                    if let Ok(resolved) = quick_xml::escape::unescape(&format!("&{raw};")) {
                        text_buf.push_str(&resolved);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => anyhow::bail!("GPX parse error: {e}"),
            _ => {}
        }
    }

    anyhow::ensure!(!raw_pts.is_empty(), "GPX file contains no trackpoints");

    // Smooth elevation with a 5-point moving average to reduce GPS noise
    let smoothed_ele: Vec<f32> = {
        let n = raw_pts.len();
        (0..n)
            .map(|i| {
                let lo = i.saturating_sub(2);
                let hi = (i + 3).min(n);
                let sum: f32 = raw_pts[lo..hi].iter().map(|&(_, _, e)| e).sum();
                sum / (hi - lo) as f32
            })
            .collect()
    };

    // Build RoutePoints with cumulative distance and gradient
    let mut points: Vec<RoutePoint> = Vec::with_capacity(raw_pts.len());
    let mut cumulative_m = 0.0f32;
    let mut total_gain = 0.0f32;

    for (i, &(lat, lng, _)) in raw_pts.iter().enumerate() {
        let ele = smoothed_ele[i];
        let dist_to_next = if i + 1 < raw_pts.len() {
            haversine(lat, lng, raw_pts[i + 1].0, raw_pts[i + 1].1)
        } else {
            0.0
        };
        let ele_to_next = if i + 1 < raw_pts.len() {
            smoothed_ele[i + 1] - ele
        } else {
            0.0
        };

        let gradient = if dist_to_next > 0.1 {
            (ele_to_next / dist_to_next).clamp(-0.30, 0.30)
        } else {
            0.0
        };

        if ele_to_next > 0.0 {
            total_gain += ele_to_next;
        }

        points.push(RoutePoint {
            lat,
            lng,
            elevation_m: ele,
            distance_m: cumulative_m,
            gradient,
        });

        cumulative_m += dist_to_next;
    }

    let total_distance_m = cumulative_m;
    anyhow::ensure!(
        total_distance_m > 10.0,
        "GPX route is too short ({:.0} m)",
        total_distance_m
    );

    Ok(Route {
        name,
        points,
        total_distance_m,
        total_gain_m: total_gain,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── What the trainer is driven from (stylized-route skill, §11) ──────────

    /// One point every 10 m at these heights: 90 m of road.
    fn reference_route() -> Route {
        let heights = [0.0, 1.0, 3.0, 6.0, 6.0, 5.0, 5.0, 5.0, 8.0, 8.0];
        let points: Vec<RoutePoint> = heights
            .iter()
            .enumerate()
            .map(|(i, &h)| RoutePoint {
                lat: 52.0 + i as f64 * 0.0001,
                lng: 6.0,
                elevation_m: h,
                distance_m: i as f32 * 10.0,
                gradient: 0.0,
            })
            .collect();
        Route {
            name: "Reference".into(),
            total_distance_m: 90.0,
            total_gain_m: 9.0,
            points,
        }
    }

    #[test]
    fn should_keep_the_elevation_the_ride_is_driven_from() {
        // Worked by hand: straight lines between the points, flat past the ends.
        let r = reference_route();
        for (d, want) in [
            (-5.0, 0.0),
            (15.0, 2.0),
            (47.0, 5.3),
            (90.0, 8.0),
            (95.0, 8.0),
        ] {
            let got = r.elevation_at(d);
            assert!(
                (got - want).abs() < 1e-5,
                "elevation at {d} m: {got}, want {want}"
            );
        }
    }

    #[test]
    fn should_keep_the_gradient_the_trainer_is_driven_from() {
        // Worked by hand: rise over the ±25 m window, cut short at either end.
        // If a change to the 3D view moves one of these, the view is feeding
        // the physics — rule 5 of the stylized-route skill.
        let r = reference_route();
        for (d, want) in [
            (0.0, 4.5 / 25.0),
            (30.0, 4.5 / 50.0),
            (45.0, 2.0 / 50.0),
            (60.0, 2.0 / 50.0),
            (75.0, 3.0 / 40.0),
            (90.0, 3.0 / 25.0),
            (200.0, 0.0),
        ] {
            let got = r.gradient_at(d);
            assert!(
                (got - want).abs() < 1e-6,
                "gradient at {d} m: {got}, want {want}"
            );
        }
    }

    #[test]
    fn haversine_known_distance() {
        // London to Paris is approximately 341 km
        let d = haversine(51.5074, -0.1278, 48.8566, 2.3522);
        assert!(
            (d - 341_500.0).abs() < 5000.0,
            "expected ~341 km, got {d:.0} m"
        );
    }

    #[test]
    fn power_model_flat_known_value() {
        // 10 m/s (36 km/h), 0% gradient, 80 kg combined — expect ~200–250 W
        let p = Route::power_at(10.0, 0.0, 80.0);
        assert!(
            (160.0..300.0).contains(&p),
            "expected ~200-250 W on flat at 10 m/s, got {p:.0} W"
        );
    }

    #[test]
    fn power_model_climb_higher_than_flat() {
        let flat = Route::power_at(10.0, 0.0, 80.0);
        let climb = Route::power_at(10.0, 0.08, 80.0);
        assert!(climb > flat, "climbing should require more power than flat");
    }

    // ── speed_from_power (SIM mode virtual speed) ────────────────────────────

    #[test]
    fn should_ride_around_34_kmh_at_200w_on_the_flat() {
        let v = Route::speed_from_power(200.0, 0.0, 75.0);
        assert!((9.0..10.0).contains(&v), "got {v} m/s");
    }

    #[test]
    fn should_slow_to_a_crawl_at_200w_on_8_percent() {
        let v = Route::speed_from_power(200.0, 0.08, 75.0);
        assert!((2.8..3.5).contains(&v), "got {v} m/s");
    }

    #[test]
    fn should_coast_downhill_at_zero_power() {
        // −5%: terminal coasting speed, well above zero
        let v = Route::speed_from_power(0.0, -0.05, 75.0);
        assert!((12.0..15.0).contains(&v), "got {v} m/s");
    }

    #[test]
    fn should_stand_still_at_zero_power_on_the_flat() {
        let v = Route::speed_from_power(0.0, 0.0, 75.0);
        assert!(v < 0.2, "got {v} m/s");
    }

    #[test]
    fn speed_from_power_inverts_power_at() {
        for &(watts, grade) in &[(150.0, 0.0), (250.0, 0.05), (100.0, -0.02)] {
            let v = Route::speed_from_power(watts, grade, 78.0);
            let p = Route::power_at(v, grade, 78.0);
            assert!((p - watts).abs() < 1.0, "P({v})={p}, expected {watts}");
        }
    }

    #[test]
    fn more_power_means_more_speed() {
        let slow = Route::speed_from_power(150.0, 0.04, 75.0);
        let fast = Route::speed_from_power(300.0, 0.04, 75.0);
        assert!(fast > slow);
    }

    #[test]
    fn parse_minimal_gpx() {
        let gpx = br#"<?xml version="1.0"?>
<gpx version="1.1">
  <trk>
    <name>Test Route</name>
    <trkseg>
      <trkpt lat="51.5" lon="-0.1"><ele>10</ele></trkpt>
      <trkpt lat="51.6" lon="-0.1"><ele>20</ele></trkpt>
      <trkpt lat="51.7" lon="-0.1"><ele>15</ele></trkpt>
    </trkseg>
  </trk>
</gpx>"#;
        let route = parse_gpx(gpx).unwrap();
        assert_eq!(route.name, "Test Route");
        assert_eq!(route.points.len(), 3);
        assert!(route.total_distance_m > 10_000.0, "should be > 10 km");
    }

    // quick-xml 0.41 replaced the single `unescape()` call this parser used with
    // separate decode and entity-resolution steps. Entity references only appear
    // in real-world route names, so nothing else would catch getting that wrong.
    #[test]
    fn should_resolve_entity_references_in_a_gpx_name() {
        let gpx = br#"<?xml version="1.0"?>
<gpx version="1.1">
  <trk>
    <name>Alpe d&apos;Huez &amp; Col de Sarenne</name>
    <trkseg>
      <trkpt lat="45.0" lon="6.0"><ele>720</ele></trkpt>
      <trkpt lat="45.1" lon="6.1"><ele>1120</ele></trkpt>
    </trkseg>
  </trk>
</gpx>"#;
        let route = parse_gpx(gpx).unwrap();
        assert_eq!(route.name, "Alpe d'Huez & Col de Sarenne");
    }
    // ── gain_after ───────────────────────────────────────────────────────────

    fn route_of(points: &[(f32, f32)]) -> Route {
        let points: Vec<RoutePoint> = points
            .iter()
            .map(|&(d, e)| RoutePoint {
                lat: 45.0,
                lng: 6.0,
                elevation_m: e,
                distance_m: d,
                gradient: 0.0,
            })
            .collect();
        let gain = points
            .windows(2)
            .map(|w| (w[1].elevation_m - w[0].elevation_m).max(0.0))
            .sum();
        Route {
            name: "test".into(),
            total_distance_m: points.last().map(|p| p.distance_m).unwrap_or(0.0),
            points,
            total_gain_m: gain,
        }
    }

    /// Up 100 m, down 50 m, up 30 m, each over a kilometre.
    fn hills() -> Route {
        route_of(&[(0.0, 0.0), (1000.0, 100.0), (2000.0, 50.0), (3000.0, 80.0)])
    }

    #[test]
    fn should_have_the_whole_climb_left_at_the_start() {
        let r = hills();
        assert_eq!(r.gain_after(0.0), r.total_gain_m);
        assert_eq!(r.gain_after(0.0), 130.0);
    }

    #[test]
    fn should_have_nothing_left_at_the_finish_or_past_it() {
        assert_eq!(hills().gain_after(3000.0), 0.0);
        assert_eq!(hills().gain_after(5000.0), 0.0);
    }

    #[test]
    fn should_count_the_climb_being_ridden_in_proportion() {
        // A quarter of the way up the first hill: 75 m of it left, plus 30.
        assert_eq!(hills().gain_after(250.0), 105.0);
    }

    #[test]
    fn should_not_take_a_descent_off_what_is_left() {
        // Halfway down the descent only the last hill remains.
        assert_eq!(hills().gain_after(1500.0), 30.0);
    }

    #[test]
    fn should_count_from_a_point_exactly_on_a_route_point() {
        assert_eq!(hills().gain_after(1000.0), 30.0);
        assert_eq!(hills().gain_after(2000.0), 30.0);
    }

    #[test]
    fn should_treat_a_position_before_the_start_as_the_start() {
        assert_eq!(hills().gain_after(-10.0), 130.0);
    }

    #[test]
    fn should_have_no_climb_on_a_route_with_no_points() {
        assert_eq!(route_of(&[]).gain_after(0.0), 0.0);
    }

    #[test]
    fn should_not_divide_by_two_points_in_the_same_place() {
        // A GPX file can repeat a point; the zero-length stretch must not
        // produce NaN.
        let r = route_of(&[(0.0, 0.0), (500.0, 50.0), (500.0, 60.0), (1000.0, 60.0)]);
        assert_eq!(r.gain_after(500.0), 0.0);
        assert!(r.gain_after(250.0).is_finite());
        assert_eq!(r.gain_after(250.0), 35.0);
    }

    // ── estimated_load ───────────────────────────────────────────────────────

    /// A route of `len_m` at a constant `gradient`, sampled every 10 m.
    fn ramp(len_m: f32, gradient: f32) -> Route {
        let step = 10.0;
        let n = (len_m / step) as usize;
        let points = (0..=n)
            .map(|i| {
                let d = i as f32 * step;
                RoutePoint {
                    lat: 45.0,
                    lng: 6.0,
                    elevation_m: d * gradient,
                    distance_m: d,
                    gradient,
                }
            })
            .collect();
        Route {
            name: "test".into(),
            points,
            total_distance_m: len_m,
            total_gain_m: (len_m * gradient).max(0.0),
        }
    }

    #[test]
    fn should_estimate_nothing_for_a_route_with_no_points() {
        let empty = Route {
            name: "empty".into(),
            points: vec![],
            total_distance_m: 0.0,
            total_gain_m: 0.0,
        };
        assert_eq!(empty.estimated_load(250, 75.0), (0, 0.0));
    }

    #[test]
    fn should_estimate_nothing_when_ftp_is_unknown() {
        // A zero FTP would otherwise give a zero target power, an infinite time
        // and a nonsense TSS. Callers show "unknown" instead.
        assert_eq!(ramp(10_000.0, 0.0).estimated_load(0, 75.0), (0, 0.0));
    }

    #[test]
    fn should_take_longer_and_cost_more_on_a_climb_than_on_the_flat() {
        let flat = ramp(5_000.0, 0.0).estimated_load(250, 75.0);
        let climb = ramp(5_000.0, 0.06).estimated_load(250, 75.0);
        assert!(
            climb.0 > flat.0,
            "5 km at 6% must take longer than 5 km flat ({} vs {} s)",
            climb.0,
            flat.0
        );
        assert!(
            climb.1 > flat.1,
            "a longer ride at the same effort is more load ({} vs {} TSS)",
            climb.1,
            flat.1
        );
    }

    #[test]
    fn should_score_an_hour_at_the_assumed_effort_as_if_squared_times_100() {
        // Power is held steady, so IF is exactly ENDURANCE_IF and TSS is a pure
        // function of time. This pins the arithmetic, not the physics.
        let (secs, tss) = ramp(20_000.0, 0.0).estimated_load(250, 75.0);
        let expected = ENDURANCE_IF * ENDURANCE_IF * (secs as f32 / 3600.0) * 100.0;
        assert!(
            (tss - expected).abs() < 0.01,
            "TSS {tss} should be IF² × hours × 100 = {expected}"
        );
    }

    #[test]
    fn should_not_run_away_on_an_unrideably_steep_segment() {
        // A wall drives the solved speed towards zero; without the floor the
        // estimate diverges instead of just being large.
        let (secs, _) = ramp(1_000.0, 0.35).estimated_load(250, 75.0);
        assert!(secs > 0, "a steep kilometre still takes time");
        assert!(
            secs <= 1_000,
            "1 km must not be estimated slower than the walking floor ({secs} s)"
        );
    }

    #[test]
    fn should_ignore_points_that_do_not_advance() {
        // Real GPX files repeat a coordinate when a rider pauses. A zero-length
        // window must contribute nothing rather than divide by zero.
        let mut route = ramp(1_000.0, 0.0);
        let dup = route.points[5].clone();
        route.points.insert(6, dup);
        let (secs, _) = route.estimated_load(250, 75.0);
        let (clean_secs, _) = ramp(1_000.0, 0.0).estimated_load(250, 75.0);
        assert_eq!(secs, clean_secs, "a repeated point must not add time");
    }
}

/// Generative tests over GPX import and the virtual-speed physics.
///
/// A `.gpx` is a file the rider downloaded from somewhere, so it is untrusted
/// input in exactly the sense CLAUDE.md §5.3 means. The physics model is not
/// untrusted, but it is fed by one: a route with two points in the same place,
/// or a vertical step between them, reaches it as a division no example test
/// thought to write down.
#[cfg(test)]
mod property_tests {
    use super::*;
    use proptest::prelude::*;

    /// GPX-shaped text: real tags in any order, with numbers that a well-formed
    /// file would never carry. Fragments rather than random bytes, so the parser
    /// is exercised past its first rejection.
    fn any_gpx() -> impl Strategy<Value = String> {
        let fragment = prop_oneof![
            Just("<gpx>"),
            Just("</gpx>"),
            Just("<trk>"),
            Just("</trk>"),
            Just("<trkseg>"),
            Just("</trkseg>"),
            Just("<trkpt lat=\""),
            Just("\" lon=\""),
            Just("\">"),
            Just("</trkpt>"),
            Just("<ele>"),
            Just("</ele>"),
            Just("<name>x</name>"),
            Just("0"),
            Just("-0"),
            Just("51.5"),
            Just("-0.12"),
            Just("9e99"),
            Just("-9e99"),
            Just("NaN"),
            Just("inf"),
            Just("1e-40"),
            Just("."),
            Just(""),
            Just("&#x41;"),
            Just("\u{0}"),
        ];
        proptest::collection::vec(fragment, 0..40).prop_map(|parts| parts.concat())
    }

    /// Distances to sample a route at, including outside it in both directions.
    fn any_distance() -> impl Strategy<Value = f32> {
        prop_oneof![
            4 => 0.0f32..200_000.0f32,
            1 => Just(0.0f32),
            1 => Just(-1.0f32),
            1 => Just(f32::MAX),
        ]
    }

    proptest! {
        /// No GPX file may panic the parser, and one it accepts must describe a
        /// route the rest of the app can do arithmetic on.
        #[test]
        fn should_accept_only_routes_that_are_finite(doc in any_gpx()) {
            let Ok(route) = parse_gpx(doc.as_bytes()) else { return Ok(()) };
            prop_assert!(route.total_distance_m.is_finite(), "distance not finite");
            prop_assert!(route.total_distance_m >= 0.0, "negative distance");
            prop_assert!(route.total_gain_m.is_finite(), "gain not finite");
            prop_assert!(route.total_gain_m >= 0.0, "negative gain");
            for p in &route.points {
                prop_assert!(p.distance_m.is_finite(), "point distance not finite");
                prop_assert!(p.elevation_m.is_finite(), "point elevation not finite");
                prop_assert!(p.gradient.is_finite(), "point gradient not finite");
            }
        }

        /// Sampling a route anywhere — before its start, past its end — answers
        /// with a number. The player asks for these every frame.
        #[test]
        fn should_sample_any_route_at_any_distance(doc in any_gpx(), d in any_distance()) {
            let Ok(route) = parse_gpx(doc.as_bytes()) else { return Ok(()) };
            prop_assert!(route.elevation_at(d).is_finite(), "elevation at {} not finite", d);
            prop_assert!(route.gradient_at(d).is_finite(), "gradient at {} not finite", d);
        }

        /// An accepted route yields a load estimate the calendar can show.
        #[test]
        fn should_estimate_a_plausible_load_for_any_route(doc in any_gpx()) {
            let Ok(route) = parse_gpx(doc.as_bytes()) else { return Ok(()) };
            let (tss, hours) = route.estimated_load(250, 75.0);
            prop_assert!(hours.is_finite(), "duration not finite");
            prop_assert!(hours >= 0.0, "negative duration {}", hours);
            prop_assert!(tss < 10_000, "implausible TSS {}", tss);
        }

        /// The physics model answers with a real number for every gradient a
        /// route can present, at every speed and rider mass.
        #[test]
        fn should_stay_finite_across_the_physics_model(
            speed_ms in 0.0f32..30.0f32,
            gradient in -1.0f32..1.0f32,
            mass_kg in 30.0f32..200.0f32,
        ) {
            let power = Route::power_at(speed_ms, gradient, mass_kg);
            prop_assert!(power.is_finite(), "power {} not finite", power);
        }

        /// Solving the model backwards never returns a negative or impossible
        /// speed — the route player integrates this into distance ridden.
        #[test]
        fn should_solve_a_plausible_speed_for_any_power(
            power_watts in 0.0f32..2000.0f32,
            gradient in -1.0f32..1.0f32,
            mass_kg in 30.0f32..200.0f32,
        ) {
            let speed = Route::speed_from_power(power_watts, gradient, mass_kg);
            prop_assert!(speed.is_finite(), "speed {} not finite", speed);
            prop_assert!(speed >= 0.0, "negative speed {}", speed);
            prop_assert!(speed < 50.0, "implausible speed {} m/s", speed);
        }
    }
}
