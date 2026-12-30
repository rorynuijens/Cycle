//! Low-poly buildings from a footprint (the stylized-route skill, §6): flat-shaded walls
//! with windows and a door, under a tiled hip roof or a flat one with a parapet.
//! Pure: no GTK, no GL.

use crate::data::course3d::{Mesh, Vertex, MATERIAL_PLAIN};
use crate::data::palette::{self, Rgb};

const FLOOR_M: f32 = 3.2;
const MAX_CORNERS: usize = 8;

fn cross(o: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn area(p: &[(f32, f32)]) -> f32 {
    (0..p.len())
        .map(|i| cross((0.0, 0.0), p[i], p[(i + 1) % p.len()]))
        .sum::<f32>()
        / 2.0
}

/// The footprint with no closing repeat and at most [`MAX_CORNERS`], dropping the corner
/// that changes the shape least each time, wound with a positive area.
pub fn simplify(ring: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut p: Vec<(f32, f32)> = ring
        .iter()
        .copied()
        .filter(|c| c.0.is_finite() && c.1.is_finite())
        .collect();
    p.dedup();
    if p.len() > 1 && p.first() == p.last() {
        p.pop();
    }
    while p.len() > 3 {
        let n = p.len();
        let bend = |i: usize| cross(p[(i + n - 1) % n], p[i], p[(i + 1) % n]).abs();
        let Some(i) = (0..n).min_by(|&a, &b| bend(a).total_cmp(&bend(b))) else {
            break;
        };
        if n <= MAX_CORNERS && bend(i) > 2.0 {
            break;
        }
        p.remove(i);
    }
    if area(&p) < 0.0 {
        p.reverse();
    }
    p
}

/// Triangles covering a simple polygon of positive area, by ear clipping.
pub fn ears(p: &[(f32, f32)]) -> Vec<[(f32, f32); 3]> {
    let mut left: Vec<(f32, f32)> = p.to_vec();
    let mut out = Vec::new();
    while left.len() > 3 {
        let n = left.len();
        let found = (0..n).find(|&i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
            cross(a, b, c) > 0.0
                && !left.iter().any(|&q| {
                    q != a
                        && q != b
                        && q != c
                        && cross(a, b, q) >= 0.0
                        && cross(b, c, q) >= 0.0
                        && cross(c, a, q) >= 0.0
                })
        });
        // A footprint that crosses itself has no ear: stop, leaving a gap.
        let Some(i) = found else { return out };
        out.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    if let [a, b, c] = left[..] {
        out.push([a, b, c]);
    }
    out
}

fn face(m: &mut Mesh, pts: &[[f32; 3]], c: Rgb) {
    let base = m.vertices.len() as u32;
    m.vertices.extend(pts.iter().map(|&pos| Vertex {
        pos,
        colour: [c[0], c[1], c[2], MATERIAL_PLAIN],
    }));
    for k in 1..pts.len() as u32 - 1 {
        m.indices.extend([base, base + k, base + k + 1]);
    }
}

/// One building on `ring`, its foot at `ground` and `height` metres to the eaves.
/// `seed` picks its colours; `detail` adds windows and a door.
pub fn mesh(ring: &[(f32, f32)], ground: f32, height: f32, seed: u64, detail: bool) -> Mesh {
    let mut m = Mesh::default();
    let p = simplify(ring);
    if p.len() < 3 || area(&p) < 4.0 || !ground.is_finite() || !(2.0..=200.0).contains(&height) {
        return m;
    }
    let wall = palette::BUILDING_WALLS[(seed % 5) as usize];
    let roof = palette::BUILDING_ROOFS[((seed >> 8) % 3) as usize];
    let top = ground + height;
    let n = p.len();
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        let (dx, dz) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dz);
        if len < 0.1 {
            continue;
        }
        // Outward for a ring of positive area.
        let out = (dz / len, -dx / len);
        // A flat panel on the wall, from `s0` to `s1` metres along it.
        let panel = |m: &mut Mesh, s0: f32, s1: f32, y0: f32, y1: f32, proud: f32, c: Rgb| {
            let at = |s: f32, y: f32| {
                [
                    a.0 + dx * s / len + out.0 * proud,
                    y,
                    a.1 + dz * s / len + out.1 * proud,
                ]
            };
            face(m, &[at(s0, y0), at(s1, y0), at(s1, y1), at(s0, y1)], c);
        };
        // A long front reads as a row of houses, not one slab.
        let parts = (len / 14.0).round().max(1.0) as usize;
        for k in 0..parts {
            let (s0, s1) = (
                len * k as f32 / parts as f32,
                len * (k + 1) as f32 / parts as f32,
            );
            let c = if parts == 1 {
                wall
            } else {
                palette::BUILDING_WALLS[(seed as usize % 5 + k * 2) % 5]
            };
            panel(&mut m, s0, s1, ground - 1.0, top, 0.0, c);
        }
        if !detail {
            continue;
        }
        panel(
            &mut m,
            0.0,
            len,
            ground,
            ground + 0.7,
            0.06,
            palette::BUILDING_PLINTH,
        );
        let bays = ((len - 1.0) / 3.0).floor().max(0.0) as usize;
        let floors = ((height / FLOOR_M).round() as usize).max(1);
        let margin = (len - bays as f32 * 3.0) / 2.0;
        for f in 0..floors {
            let sill = ground + f as f32 * height / floors as f32 + 1.0;
            for k in 0..bays {
                let s = margin + k as f32 * 3.0 + 0.8;
                if f == 0 && i == 0 && k == bays / 2 {
                    panel(&mut m, s, s + 1.4, ground, ground + 2.3, 0.1, roof);
                } else {
                    panel(
                        &mut m,
                        s,
                        s + 1.4,
                        sill,
                        sill + 1.4,
                        0.08,
                        palette::BUILDING_GLASS,
                    );
                }
            }
        }
    }
    let c = p.iter().fold((0.0, 0.0), |s, q| (s.0 + q.0, s.1 + q.1));
    let c = (c.0 / n as f32, c.1 / n as f32);
    let convex = (0..n).all(|i| cross(p[i], p[(i + 1) % n], p[(i + 2) % n]) >= 0.0);
    if convex && n <= 6 && area(&p) < 600.0 && height <= 20.0 {
        // A hip roof with a little overhang.
        let eave = |q: (f32, f32)| {
            let (x, z) = (q.0 - c.0, q.1 - c.1);
            let k = 1.0 + 0.4 / x.hypot(z).max(1.0);
            [c.0 + x * k, top, c.1 + z * k]
        };
        for i in 0..n {
            face(
                &mut m,
                &[eave(p[i]), eave(p[(i + 1) % n]), [c.0, top + 2.2, c.1]],
                roof,
            );
        }
    } else {
        for t in ears(&p) {
            face(
                &mut m,
                &t.map(|q| [q.0, top, q.1]),
                palette::BUILDING_FLAT_ROOF,
            );
        }
        for i in 0..n {
            let (a, b) = (p[i], p[(i + 1) % n]);
            face(
                &mut m,
                &[
                    [a.0, top, a.1],
                    [b.0, top, b.1],
                    [b.0, top + 0.7, b.1],
                    [a.0, top + 0.7, a.1],
                ],
                roof,
            );
        }
    }
    m
}

/// An island from its shore `ring`: a sandy edge and wooded slopes to a top
/// `height` over the water at `sea`.
pub fn island(ring: &[(f32, f32)], sea: f32, height: f32) -> Mesh {
    let mut m = Mesh::default();
    // Thinned, not simplified: an island keeps more corners than a house.
    let step = (ring.len() / 28).max(1);
    let mut p: Vec<(f32, f32)> = ring.iter().copied().step_by(step).collect();
    if p.len() < 3 || !(sea.is_finite() && height > 0.0) {
        return m;
    }
    if area(&p) < 0.0 {
        p.reverse();
    }
    let n = p.len();
    let k = n as f32;
    let c = p
        .iter()
        .fold((0.0, 0.0), |s, q| (s.0 + q.0 / k, s.1 + q.1 / k));
    // (share of the way out from the middle, share of the height)
    let tiers = [(1.0, -0.05), (0.95, 0.1), (0.62, 0.55), (0.28, 0.88)];
    let at = |i: usize, t: usize| {
        let (out, up) = tiers[t];
        let q = p[i % n];
        // Ridges: every corner a little higher or lower above the shore.
        let jag = if t > 1 {
            0.8 + 0.1 * ((i % n * 7) % 5) as f32
        } else {
            1.0
        };
        [
            c.0 + (q.0 - c.0) * out,
            sea + height * up * jag,
            c.1 + (q.1 - c.1) * out,
        ]
    };
    for t in 0..tiers.len() - 1 {
        for i in 0..n {
            let colour = if t == 0 {
                palette::ISLAND_SHORE
            } else {
                palette::ISLAND_GREENS[(i + t) % 3]
            };
            face(
                &mut m,
                &[at(i, t), at(i + 1, t), at(i + 1, t + 1), at(i, t + 1)],
                colour,
            );
        }
    }
    for i in 0..n {
        let top = tiers.len() - 1;
        face(
            &mut m,
            &[at(i, top), at(i + 1, top), [c.0, sea + height, c.1]],
            palette::ISLAND_GREENS[i % 3],
        );
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: [(f32, f32); 7] = [
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 8.0),
        (8.0, 8.0),
        (8.0, 20.0),
        (0.0, 20.0),
        (0.0, 0.0),
    ];

    #[test]
    fn should_cover_an_l_shaped_roof_exactly() {
        let p = simplify(&L);
        let covered: f32 = ears(&p).iter().map(|t| area(t)).sum();
        assert_eq!(covered, 256.0);
    }

    #[test]
    fn should_keep_no_more_than_eight_corners() {
        let ring: Vec<(f32, f32)> = (0..40)
            .map(|i| {
                let a = i as f32 / 40.0 * std::f32::consts::TAU;
                (30.0 * a.cos(), 30.0 * a.sin())
            })
            .collect();
        assert_eq!(simplify(&ring).len(), MAX_CORNERS);
    }

    #[test]
    fn should_build_nothing_from_nonsense() {
        for (ring, h) in [
            (&[][..], 9.0),
            (&[(0.0, 0.0), (1.0, 0.0)][..], 9.0),
            (&[(f32::NAN, 0.0); 4][..], 9.0),
            (&L[..], f32::NAN),
            (&L[..], 1.0),
        ] {
            assert!(mesh(ring, 0.0, h, 7, true).vertices.is_empty());
        }
    }

    #[test]
    fn should_build_the_same_building_from_the_same_seed() {
        assert_eq!(mesh(&L, 0.0, 9.6, 3, true), mesh(&L, 0.0, 9.6, 3, true));
    }
}
