//! Coastline and building outlines around a route, from OpenStreetMap: what to
//! ask for, how to read the answer, and where it is kept. Scenery only: nothing
//! here touches the ride (the stylized-route skill, §1). No network, no GTK.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::data::route::RoutePoint;

/// Route length covered by one box asked for.
const BOX_ALONG_M: f32 = 2_000.0;
/// How far a box reaches past the route's own points, in degrees (about 250 m).
const PAD_DEG: f64 = 0.0025;
/// The most boxes asked for: 400 km of route.
const MAX_BOXES: usize = 200;
const MAX_BUILDINGS: usize = 20_000;
const MAX_SHORE_POINTS: usize = 150_000;
/// A feature further than this from the route is not placed.
const REACH_M: f64 = 300.0;

/// `(lat, lng)` in degrees.
pub type LatLng = (f64, f64);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MapData {
    /// Coastline, as separate lines.
    pub coast: Vec<Vec<LatLng>>,
    /// Building outlines and their height to the eaves, in metres.
    pub buildings: Vec<(Vec<LatLng>, f32)>,
}

/// How far out islands are looked for, in degrees (about 10 km).
const ISLAND_PAD_DEG: f64 = 0.09;
/// Smaller ones are rocks, in square metres.
const ISLAND_MIN_M2: f64 = 30_000.0;
const MAX_ISLANDS: usize = 30;

impl MapData {
    /// The closed rings of coastline, largest first: coastline ways joined end
    /// to end.
    pub fn islands(&self) -> Vec<Vec<LatLng>> {
        let mut ways: std::collections::HashMap<(u64, u64), &Vec<LatLng>> = Default::default();
        let key = |p: LatLng| (p.0.to_bits(), p.1.to_bits());
        for w in self.coast.iter().filter(|w| w.len() > 1) {
            ways.insert(key(w[0]), w);
        }
        let mut starts: Vec<_> = ways.keys().copied().collect();
        starts.sort_unstable();
        let mut rings = Vec::new();
        for start in starts {
            let Some(first) = ways.remove(&start) else {
                continue;
            };
            let mut ring = first.clone();
            while key(ring[ring.len() - 1]) != start {
                let Some(next) = ways.remove(&key(ring[ring.len() - 1])) else {
                    break;
                };
                ring.extend_from_slice(&next[1..]);
            }
            let size = area_m2(&ring);
            if key(ring[ring.len() - 1]) == start && size >= ISLAND_MIN_M2 {
                rings.push((size, ring));
            }
        }
        rings.sort_by(|a, b| b.0.total_cmp(&a.0));
        rings.into_iter().take(MAX_ISLANDS).map(|r| r.1).collect()
    }
}

/// The area a closed ring holds, in square metres.
pub fn area_m2(ring: &[LatLng]) -> f64 {
    let Some(&(lat0, lng0)) = ring.first() else {
        return 0.0;
    };
    let east = 111_320.0 * lat0.to_radians().cos();
    let at = |p: LatLng| ((p.1 - lng0) * east, (p.0 - lat0) * 110_540.0);
    ring.windows(2)
        .map(|w| {
            let (a, b) = (at(w[0]), at(w[1]));
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        .abs()
        / 2.0
}

/// The boxes `(south, west, north, east)` covering the route, rounded outwards
/// to 0.001° so that a request says roughly where, not exactly which streets.
pub fn boxes(points: &[RoutePoint]) -> Vec<[f64; 4]> {
    let mut out: Vec<[f64; 4]> = Vec::new();
    let mut from = f32::MIN;
    for p in points {
        if !(p.lat.abs() <= 85.0 && p.lng.abs() <= 180.0) {
            continue;
        }
        if out.is_empty() || p.distance_m - from >= BOX_ALONG_M {
            if out.len() == MAX_BOXES {
                break;
            }
            from = p.distance_m;
            out.push([p.lat, p.lng, p.lat, p.lng]);
        }
        if let Some(b) = out.last_mut() {
            *b = [
                b[0].min(p.lat),
                b[1].min(p.lng),
                b[2].max(p.lat),
                b[3].max(p.lng),
            ];
        }
    }
    for b in &mut out {
        let down = |v: f64| ((v - PAD_DEG) * 1000.0).floor() / 1000.0;
        let up = |v: f64| ((v + PAD_DEG) * 1000.0).ceil() / 1000.0;
        *b = [down(b[0]), down(b[1]), up(b[2]), up(b[3])];
    }
    out.dedup();
    out
}

/// The Overpass query for `boxes`.
pub fn query(boxes: &[[f64; 4]]) -> String {
    let mut q = String::from("[out:json][timeout:60][maxsize:67108864];(");
    // Coastline from far wider round, for the islands out at sea.
    if let Some(first) = boxes.first() {
        let [s, w, n, e] = boxes.iter().fold(*first, |a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        let p = ISLAND_PAD_DEG;
        q.push_str(&format!(
            "way[natural=coastline]({:.3},{:.3},{:.3},{:.3});",
            s - p,
            w - p,
            n + p,
            e + p
        ));
    }
    for [s, w, n, e] in boxes {
        let b = format!("({s:.3},{w:.3},{n:.3},{e:.3})");
        q.push_str(&format!("way[building]{b};"));
    }
    q.push_str(");out tags geom;");
    q
}

#[derive(Deserialize)]
struct Answer {
    elements: Vec<Element>,
}

#[derive(Deserialize)]
struct Element {
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
    #[serde(default)]
    geometry: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    lat: f64,
    lon: f64,
}

/// Read an Overpass answer. Height comes from `height` or `building:levels`,
/// else 6–12 m seeded by the outline.
///
/// # Errors
/// When `json` is not an Overpass answer.
pub fn parse(json: &[u8]) -> Result<MapData, serde_json::Error> {
    let answer: Answer = serde_json::from_slice(json)?;
    let mut map = MapData::default();
    let mut shore_points = 0;
    for e in answer.elements {
        let line: Vec<LatLng> = e
            .geometry
            .iter()
            .map(|n| (n.lat, n.lon))
            .filter(|p| p.0.abs() <= 90.0 && p.1.abs() <= 180.0)
            .collect();
        if e.tags.get("natural").is_some_and(|v| v == "coastline") {
            shore_points += line.len();
            if shore_points <= MAX_SHORE_POINTS {
                map.coast.push(line);
            }
        } else if e.tags.contains_key("building")
            && line.len() >= 4
            && map.buildings.len() < MAX_BUILDINGS
        {
            let number = |k: &str| e.tags.get(k).and_then(|v| v.trim().parse::<f32>().ok());
            let height = number("height")
                .or_else(|| number("building:levels").map(|l| l * 3.0))
                .filter(|h| h.is_finite() && *h > 0.0)
                .unwrap_or_else(|| 6.0 + (line[0].0.to_bits() % 7) as f32);
            map.buildings.push((line, height.clamp(3.0, 45.0)));
        }
    }
    Ok(map)
}

/// The file this route's map is kept in, named by what was asked for.
pub fn cache_path(boxes: &[[f64; 4]]) -> PathBuf {
    // FNV-1a: stable across builds, unlike the standard hasher.
    let key = query(boxes)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        });
    crate::data::paths::data_dir()
        .join("maps")
        .join(format!("{key:016x}.json"))
}

/// The kept map, if there is one and it reads.
pub fn load(boxes: &[[f64; 4]]) -> Option<MapData> {
    serde_json::from_slice(&std::fs::read(cache_path(boxes)).ok()?).ok()
}

/// Keep `map` for the next ride.
///
/// # Errors
/// When the file cannot be written.
pub fn save(boxes: &[[f64; 4]], map: &MapData) -> std::io::Result<()> {
    let path = cache_path(boxes);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_vec(map)?)
}

/// An outline's middle (along, right) and its corners (forward, right) of it.
pub type Shape = (f32, f32, Vec<(f32, f32)>);

/// An island as seen: distance along, middle and corners (forward, right).
pub type Sight = (f32, (f32, f32), Vec<(f32, f32)>);

/// Places a position on the map against the route: how far along it, and how
/// far to the right (negative: left), in metres.
pub struct Placer {
    /// Route points in local metres east and north, with their distance.
    line: Vec<(f64, f64, f32)>,
    lat0: f64,
    lng0: f64,
    /// Which segments pass through each square cell.
    cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
}

impl Placer {
    pub fn new(points: &[RoutePoint]) -> Self {
        let (lat0, lng0) = points.first().map_or((0.0, 0.0), |p| (p.lat, p.lng));
        let mut placer = Self {
            line: Vec::new(),
            lat0,
            lng0,
            cells: Default::default(),
        };
        for p in points {
            let (x, y) = placer.local((p.lat, p.lng));
            if x.is_finite() && y.is_finite() {
                placer.line.push((x, y, p.distance_m));
            }
        }
        for i in 1..placer.line.len() {
            let (a, b) = (placer.line[i - 1], placer.line[i]);
            // A gap this long is a fault in the recording, not road.
            if (b.0 - a.0).hypot(b.1 - a.1) > 2_000.0 {
                continue;
            }
            for cx in cell(a.0.min(b.0) - REACH_M)..=cell(a.0.max(b.0) + REACH_M) {
                for cy in cell(a.1.min(b.1) - REACH_M)..=cell(a.1.max(b.1) + REACH_M) {
                    placer.cells.entry((cx, cy)).or_default().push(i);
                }
            }
        }
        placer
    }

    fn local(&self, p: LatLng) -> (f64, f64) {
        (
            (p.1 - self.lng0) * 111_320.0 * self.lat0.to_radians().cos(),
            (p.0 - self.lat0) * 110_540.0,
        )
    }

    /// A far-off outline seen from the nearest point of the whole route,
    /// however far: that point's distance along, the outline's middle as metres
    /// forward and right of it, and each corner the same way from the middle.
    pub fn sight(&self, outline: &[LatLng]) -> Option<Sight> {
        let k = outline.len() as f64;
        let mid = outline
            .iter()
            .fold((0.0, 0.0), |s, p| (s.0 + p.0 / k, s.1 + p.1 / k));
        let (mx, my) = self.local(mid);
        let from = |p: &(f64, f64, f32)| (p.0 - mx).hypot(p.1 - my);
        let i = (0..self.line.len())
            .min_by(|&a, &b| from(&self.line[a]).total_cmp(&from(&self.line[b])))?;
        // The route's heading over a few hundred metres about there.
        let here = self.line[i].2;
        let a = self.line[..=i].iter().rev().find(|p| here - p.2 >= 200.0);
        let b = self.line[i..].iter().find(|p| p.2 - here >= 200.0);
        let (a, b) = (a.unwrap_or(&self.line[0]), b.unwrap_or(self.line.last()?));
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        if len.is_nan() || len <= 1.0 {
            return None;
        }
        let (fx, fy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        let turned = |dx: f64, dy: f64| ((dx * fx + dy * fy) as f32, (dx * fy - dy * fx) as f32);
        let middle = turned(mx - self.line[i].0, my - self.line[i].1);
        let corners = outline
            .iter()
            .map(|&p| {
                let (x, y) = self.local(p);
                turned(x - mx, y - my)
            })
            .collect();
        Some((here, middle, corners))
    }

    /// A whole outline, kept in one piece: where its middle stands (along, right)
    /// and each corner as metres forward and right of that middle, going the
    /// way the route does there.
    pub fn shape(&self, outline: &[LatLng]) -> Option<Shape> {
        let k = outline.len() as f64;
        let mid = outline
            .iter()
            .fold((0.0, 0.0), |s, p| (s.0 + p.0 / k, s.1 + p.1 / k));
        let (along, right, (fx, fy)) = self.find(mid)?;
        let (mx, my) = self.local(mid);
        let corners = outline
            .iter()
            .map(|&p| {
                let (x, y) = self.local(p);
                let (dx, dy) = (x - mx, y - my);
                ((dx * fx + dy * fy) as f32, (dx * fy - dy * fx) as f32)
            })
            .collect();
        Some((along, right, corners))
    }

    /// `None` further than [`REACH_M`] from the route. Where the route passes
    /// twice, as out and back, the first pass decides.
    pub fn place(&self, p: LatLng) -> Option<(f32, f32)> {
        self.find(p).map(|(along, right, _)| (along, right))
    }

    /// [`Placer::place`] and the unit direction of the route there.
    fn find(&self, p: LatLng) -> Option<(f32, f32, (f64, f64))> {
        let (x, y) = self.local(p);
        let near = self.cells.get(&(cell(x), cell(y)))?;
        let hits: Vec<(f64, f32, f32, (f64, f64))> = near
            .iter()
            .filter_map(|&i| {
                let (a, b) = (self.line[i - 1], self.line[i]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let len2 = dx * dx + dy * dy;
                if len2 < 0.01 {
                    return None;
                }
                let t = (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0);
                let d = (x - a.0 - dx * t).hypot(y - a.1 - dy * t);
                let right = if dx * (y - a.1) - dy * (x - a.0) < 0.0 {
                    d
                } else {
                    -d
                };
                let along = a.2 + (b.2 - a.2) * t as f32;
                let len = len2.sqrt();
                (d <= REACH_M).then_some((d, along, right as f32, (dx / len, dy / len)))
            })
            .collect();
        let best = hits.iter().map(|h| h.0).fold(f64::MAX, f64::min);
        hits.iter()
            .filter(|h| h.0 <= best + 30.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|h| (h.1, h.2, h.3))
    }
}

fn cell(v: f64) -> i64 {
    (v / 500.0).floor() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A road due east along the equator, 4 km long.
    fn road() -> Vec<RoutePoint> {
        (0..=40)
            .map(|i| RoutePoint {
                lat: 0.0,
                lng: f64::from(i) * 100.0 / 111_320.0,
                elevation_m: 5.0,
                distance_m: i as f32 * 100.0,
                gradient: 0.0,
            })
            .collect()
    }

    #[test]
    fn should_place_south_of_an_eastward_road_on_its_right() {
        let placer = Placer::new(&road());
        let (along, right) = placer.place((-0.0005, 1_000.0 / 111_320.0)).expect("near");
        assert!((along - 1_000.0).abs() < 1.0);
        assert!((right - 55.3).abs() < 1.0);
    }

    #[test]
    fn should_keep_the_shape_of_an_outline() {
        let at = |north: f64, east: f64| (north / 110_540.0, east / 111_320.0);
        let square = [
            at(-100.0, 990.0),
            at(-100.0, 1010.0),
            at(-120.0, 1010.0),
            at(-120.0, 990.0),
        ];
        let (along, right, corners) = Placer::new(&road()).shape(&square).expect("near");
        assert!((along - 1_000.0).abs() < 1.0 && (right - 110.0).abs() < 1.0);
        let expected = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
        for (c, e) in corners.iter().zip(expected) {
            assert!((c.0 - e.0).abs() < 0.1 && (c.1 - e.1).abs() < 0.1);
        }
    }

    #[test]
    fn should_place_nothing_far_from_the_route() {
        assert!(Placer::new(&road()).place((0.02, 0.01)).is_none());
    }

    #[test]
    fn should_cover_a_route_with_a_box_every_two_kilometres() {
        assert_eq!(boxes(&road()).len(), 3);
    }

    #[test]
    fn should_read_coast_and_building_heights() {
        let json = br#"{"elements":[
            {"tags":{"natural":"coastline"},"geometry":[{"lat":1,"lon":2},{"lat":1,"lon":3}]},
            {"tags":{"building":"yes","building:levels":"4"},"geometry":
             [{"lat":0,"lon":0},{"lat":0,"lon":1},{"lat":1,"lon":1},{"lat":0,"lon":0}]}]}"#;
        let map = parse(json).expect("an answer");
        assert_eq!(map.coast.len(), 1);
        assert_eq!(map.buildings[0].1, 12.0);
    }

    #[test]
    fn should_join_coastline_ways_into_an_island() {
        let c = [(0.0, 0.0), (0.0, 0.01), (0.01, 0.01), (0.01, 0.0)];
        let map = MapData {
            coast: vec![
                vec![c[0], c[1], c[2]],
                vec![c[2], c[3], c[0]],
                vec![c[1], c[3]],
            ],
            buildings: Vec::new(),
        };
        assert_eq!(map.islands().len(), 1);
        assert_eq!(map.islands()[0].len(), 5);
    }

    #[test]
    fn should_reject_an_answer_that_is_not_one() {
        assert!(parse(b"<html>busy</html>").is_err());
    }
}
