//! Props: the many copies of a few small shapes that fill the world — trees,
//! sheep, birds.
//!
//! Every prop of one shape is the same mesh, drawn many times over
//! (instancing). Per prop the view gets where it stands, its size, which way
//! it faces, its colour, and how it moves: animals move by transforms worked
//! out on the GPU from the time alone (the stylized-route skill, §7.8), so
//! nothing here changes once built and nothing reaches the ride.
//!
//! Pure: no GTK, no GL. Scene space as in `course3d`: metres, x east, z south.

use crate::data::course3d::Mesh;

/// The shapes a prop can take. The biome data file names them in lower
/// case, words joined: `haybale`, `windmill`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// A ball of leaves on a short trunk.
    Round,
    /// Two stacked cones: a conifer.
    Cone,
    /// A tall narrow crown: a poplar.
    Poplar,
    Sheep,
    Bird,
    Olive,
    Cypress,
    Palm,
    Cactus,
    Birch,
    Reeds,
    Bush,
    Boulder,
    HayBale,
    Barn,
    House,
    Villa,
    Hut,
    Windmill,
    Lighthouse,
    Boat,
    Cow,
    Deer,
    Goat,
    Camel,
    Duck,
    Heron,
    Dog,
    Snake,
    Rat,
    /// A shepherd with a crook.
    Person,
    Rabbit,
    Frog,
    Tumbleweed,
    Squirrel,
    Chicken,
    Dolphin,
    Marmot,
    /// A tuft of grass on the verge.
    Tuft,
    /// A clump of wild flowers on the verge.
    Flowers,
    /// A butterfly over the verge's flowers.
    Butterfly,
    /// A dragonfly over the water's edge.
    Dragonfly,
    /// A petal or a leaf blowing on the wind.
    Petal,
    /// A fish, leaping now and then from a pool.
    Fish,
    /// A white stork standing in a field.
    Stork,
    /// A fallen tree trunk.
    Log,
    /// A few toadstools together.
    Mushrooms,
    /// A short run of a lavender row: bushes in a line along x.
    Lavender,
    /// A short run of a sunflower row, heads turned to the sun.
    Sunflowers,
    /// A patch of poppies in a field.
    Poppies,
    /// A length of dry-stone wall along x.
    Wall,
    /// A length of post-and-rail fence along x.
    Fence,
    /// A village fountain: a basin, a column and a spout.
    Fountain,
    /// A cliff with water falling down the face it turns to +x.
    Waterfall,
    /// An Istanbul ferry, sailing by.
    Vapur,
}

impl Shape {
    pub const ALL: [Shape; 55] = [
        Shape::Round,
        Shape::Cone,
        Shape::Poplar,
        Shape::Sheep,
        Shape::Bird,
        Shape::Olive,
        Shape::Cypress,
        Shape::Palm,
        Shape::Cactus,
        Shape::Birch,
        Shape::Reeds,
        Shape::Bush,
        Shape::Boulder,
        Shape::HayBale,
        Shape::Barn,
        Shape::House,
        Shape::Villa,
        Shape::Hut,
        Shape::Windmill,
        Shape::Lighthouse,
        Shape::Boat,
        Shape::Cow,
        Shape::Deer,
        Shape::Goat,
        Shape::Camel,
        Shape::Duck,
        Shape::Heron,
        Shape::Dog,
        Shape::Snake,
        Shape::Rat,
        Shape::Person,
        Shape::Rabbit,
        Shape::Frog,
        Shape::Tumbleweed,
        Shape::Squirrel,
        Shape::Chicken,
        Shape::Dolphin,
        Shape::Marmot,
        Shape::Tuft,
        Shape::Flowers,
        Shape::Butterfly,
        Shape::Dragonfly,
        Shape::Petal,
        Shape::Fish,
        Shape::Stork,
        Shape::Log,
        Shape::Mushrooms,
        Shape::Lavender,
        Shape::Sunflowers,
        Shape::Poppies,
        Shape::Wall,
        Shape::Fence,
        Shape::Fountain,
        Shape::Waterfall,
        Shape::Vapur,
    ];

    /// The shape's mesh, one unit in size, standing on the origin and
    /// facing +x.
    pub fn mesh(self) -> Mesh {
        match self {
            Shape::Round | Shape::Cone | Shape::Poplar => crate::data::trees::mesh(self),
            Shape::Sheep | Shape::Bird => crate::data::animals::mesh(self),
            _ => crate::data::kit::mesh(self),
        }
    }

    /// How far from the eye this shape is drawn, if nearer than every
    /// other prop: there are thousands of verge plants, and past this each
    /// is a pixel or two.
    pub fn reach_m(self) -> Option<f32> {
        matches!(
            self,
            Shape::Tuft
                | Shape::Flowers
                | Shape::Butterfly
                | Shape::Dragonfly
                | Shape::Petal
                | Shape::Mushrooms
                | Shape::Lavender
                | Shape::Sunflowers
                | Shape::Poppies
                | Shape::Wall
                | Shape::Fence
        )
        .then_some(VERGE_REACH_M)
    }

    /// How far the wind bends the top of this shape, as a share of its
    /// size: the grass a lot, a tree's crown a little, a house not at all.
    /// The view's shader bends a shape more the higher up it, so a trunk
    /// stays put and only the crown moves.
    pub fn sway(self) -> f32 {
        match self {
            Shape::Tuft => 0.15,
            Shape::Reeds => 0.13,
            Shape::Flowers | Shape::Poppies => 0.12,
            Shape::Lavender => 0.08,
            Shape::Sunflowers => 0.05,
            // Tall and slender, the trees seen sway: a poplar's crown moves
            // most of a metre.
            Shape::Palm | Shape::Cypress => 0.06,
            Shape::Poplar => 0.055,
            Shape::Birch => 0.05,
            Shape::Round | Shape::Bush => 0.04,
            Shape::Olive | Shape::Cone => 0.035,
            _ => 0.0,
        }
    }

    /// Something an animal must go round, not through: everything but the
    /// animals and the small plants a flock runs through — the verge's
    /// tufts and flowers, a field's rows. A wall and a fence are low but
    /// solid.
    pub fn is_solid(self) -> bool {
        !self.is_animal()
            && (self.reach_m().is_none() || matches!(self, Shape::Wall | Shape::Fence))
            && self != Shape::Petal
    }

    /// How far the shape reaches from its middle across the ground, in
    /// mesh units.
    pub fn footprint(self) -> f32 {
        self.mesh()
            .vertices
            .iter()
            .map(|v| v.pos[0].hypot(v.pos[2]))
            .fold(0.0, f32::max)
    }

    /// An animal: hidden, with the encounters, when the rider turns animals
    /// off.
    pub fn is_animal(self) -> bool {
        matches!(
            self,
            Shape::Sheep
                | Shape::Bird
                | Shape::Cow
                | Shape::Deer
                | Shape::Goat
                | Shape::Camel
                | Shape::Duck
                | Shape::Heron
                | Shape::Dog
                | Shape::Snake
                | Shape::Rat
                | Shape::Person
                | Shape::Rabbit
                | Shape::Frog
                | Shape::Squirrel
                | Shape::Chicken
                | Shape::Dolphin
                | Shape::Marmot
                | Shape::Butterfly
                | Shape::Dragonfly
                | Shape::Fish
                | Shape::Stork
        )
    }

    /// A tree, of any kind: what the tree rules plant.
    #[cfg(test)]
    pub fn is_tree(self) -> bool {
        matches!(
            self,
            Shape::Round
                | Shape::Cone
                | Shape::Poplar
                | Shape::Olive
                | Shape::Cypress
                | Shape::Palm
                | Shape::Birch
        )
    }
}

/// How a prop moves. The numbers are what the view's shader reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Still = 0,
    /// Turns slowly this way and that, head dipping to the grass.
    Graze = 1,
    /// Circles its spot high up, wings beating.
    Orbit = 2,
    /// Rides the water, rising and falling and turning a little.
    Bob = 3,
    /// Turns the sails in front of its hub — see `kit::SAIL_FROM`.
    Spin = 4,
    /// Running: legs swinging in pairs, the body bouncing.
    Run = 5,
    /// A snake's body waving side to side.
    Slither = 6,
    /// Wings beating, in place: a bird flown by an encounter.
    Flap = 7,
    /// Rolling over and over along the way it faces: tumbleweed.
    Roll = 8,
    /// Fluttering about its spot in wandering loops, wings beating fast: a
    /// butterfly.
    Flutter = 9,
    /// Hanging in the air, then darting to a new spot nearby: a dragonfly.
    Dart = 10,
    /// Carried along on the wind, tumbling, rising and sinking: a petal.
    Drift = 11,
    /// Under the water, leaping out in an arc now and then: a fish.
    Leap = 12,
    /// Steaming slowly ahead for [`SAIL_M`], then round again from the start.
    Sail = 13,
}

/// How far a sailing prop goes before starting again — the view's shader
/// carries it this far, centred on its spot.
pub const SAIL_M: f32 = 500.0;

/// How far an orbiting prop strays from its spot, in metres — the view's
/// shader circles at this radius.
pub const ORBIT_M: f32 = 22.0;

/// How far a fluttering butterfly wanders from its spot, in metres, at most:
/// the view's shader loops it up to 1.7 m each way along x and z. A
/// butterfly set nearer the road's edge than this would cross the road.
pub const FLUTTER_M: f32 = 2.41;

/// How far a darting dragonfly strays from its spot, in metres, at most: the
/// view's shader darts it up to 1.6 m each way along x and z. A dragonfly set
/// nearer the road's edge than this would cross the road.
pub const DART_M: f32 = 2.27;

/// Mesh vertices marked with this colour take the prop's own colour instead:
/// a tree's crown, a sheep's fleece. Negative, so no real colour can be taken
/// for it.
pub const OWN_COLOUR: [f32; 3] = [-1.0, -1.0, -1.0];

/// One prop, ready to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prop {
    pub shape: Shape,
    /// Where it stands — for an orbiting bird, the middle of its circle.
    pub pos: [f32; 3],
    /// How big: the mesh's unit is scaled to this many metres.
    pub size: f32,
    /// Turned about the vertical, in radians.
    pub yaw: f32,
    pub colour: [f32; 3],
    pub motion: Motion,
    /// Where in its motion it starts, in radians, so a flock does not move
    /// as one.
    pub phase: f32,
}

/// Props are sent to the view in square chunks this wide, so a chunk out of
/// sight is skipped whole.
pub const CHUNK_M: f32 = 500.0;

/// Verge plants are drawn this far from the eye, in metres, shrinking away
/// over the last quarter of it rather than blinking out.
pub const VERGE_REACH_M: f32 = 200.0;

/// Floats per prop as the view reads them: x, y, z, size, yaw, red, green,
/// blue, motion, phase.
pub const INSTANCE_FLOATS: usize = 10;

/// One chunk's run of props within a [`Batch`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chunk {
    pub centre: (f32, f32),
    pub start: u32,
    pub count: u32,
}

/// Every prop of one shape, chunk by chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub shape: Shape,
    /// [`INSTANCE_FLOATS`] per prop, each chunk's props together.
    pub instances: Vec<f32>,
    pub chunks: Vec<Chunk>,
}

/// The props sorted for drawing: one batch per shape that has any, each prop
/// in the chunk it stands in, chunks in a fixed order.
pub fn batches(props: &[Prop]) -> Vec<Batch> {
    Shape::ALL
        .iter()
        .filter_map(|&shape| {
            let mut cells: std::collections::BTreeMap<(i64, i64), Vec<&Prop>> =
                std::collections::BTreeMap::new();
            for p in props.iter().filter(|p| p.shape == shape) {
                let key = (
                    (p.pos[0] / CHUNK_M).floor() as i64,
                    (p.pos[2] / CHUNK_M).floor() as i64,
                );
                cells.entry(key).or_default().push(p);
            }
            if cells.is_empty() {
                return None;
            }
            let mut instances = Vec::new();
            let mut chunks = Vec::new();
            for ((i, j), members) in cells {
                chunks.push(Chunk {
                    centre: ((i as f32 + 0.5) * CHUNK_M, (j as f32 + 0.5) * CHUNK_M),
                    start: (instances.len() / INSTANCE_FLOATS) as u32,
                    count: members.len() as u32,
                });
                instances.extend(self::instances(members));
            }
            Some(Batch {
                shape,
                instances,
                chunks,
            })
        })
        .collect()
}

/// `props` as the view reads them, [`INSTANCE_FLOATS`] each.
pub fn instances<'a>(props: impl IntoIterator<Item = &'a Prop>) -> Vec<f32> {
    let mut out = Vec::new();
    for p in props {
        out.extend_from_slice(&[
            p.pos[0],
            p.pos[1],
            p.pos[2],
            p.size,
            p.yaw,
            p.colour[0],
            p.colour[1],
            p.colour[2],
            p.motion as u8 as f32,
            p.phase,
        ]);
    }
    out
}

/// Whether any of `chunk` could be in sight of an eye at `eye` looking
/// along `forward` (flat, unit length) with a view `tan_half` wide either
/// side (the tangent of half the horizontal field of view): within
/// `reach`, and not wholly behind the eye or off to either side of what it
/// sees.
pub fn in_view(
    chunk: &Chunk,
    eye: [f32; 3],
    forward: (f32, f32),
    tan_half: f32,
    reach: f32,
) -> bool {
    if !in_reach(chunk, eye[0], eye[2], reach) {
        return false;
    }
    let (dx, dz) = (chunk.centre.0 - eye[0], chunk.centre.1 - eye[2]);
    let ahead = dx * forward.0 + dz * forward.1;
    let side = (dx * forward.1 - dz * forward.0).abs();
    if !(ahead.is_finite() && side.is_finite() && tan_half.is_finite()) {
        // No direction to go on: draw it rather than lose it.
        return true;
    }
    // Half the chunk's diagonal: the furthest any of it reaches past its
    // centre in any direction. Against a side of the view, that reach
    // counts across the side's slant.
    let r = CHUNK_M * std::f32::consts::FRAC_1_SQRT_2;
    let t = tan_half.max(0.0);
    ahead >= -r && side <= ahead * t + r * (1.0 + t * t).sqrt()
}

/// Whether any of `chunk` lies within `reach` of the eye at `(x, z)`.
pub fn in_reach(chunk: &Chunk, x: f32, z: f32, reach: f32) -> bool {
    let half = CHUNK_M / 2.0;
    let dx = ((x - chunk.centre.0).abs() - half).max(0.0);
    let dz = ((z - chunk.centre.1).abs() - half).max(0.0);
    dx.hypot(dz) <= reach
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::biome::Biome;
    use crate::data::dressing::Moves;

    #[test]
    fn should_sway_every_tree_and_verge_plant_and_nothing_else() {
        for shape in Shape::ALL {
            let plant = shape.is_tree()
                || matches!(
                    shape,
                    Shape::Tuft
                        | Shape::Flowers
                        | Shape::Reeds
                        | Shape::Bush
                        | Shape::Lavender
                        | Shape::Sunflowers
                        | Shape::Poppies
                );
            assert_eq!(
                shape.sway() > 0.0,
                plant,
                "{shape:?} sways {}",
                shape.sway()
            );
            if shape.is_animal() {
                assert_eq!(shape.sway(), 0.0, "{shape:?} is an animal");
            }
        }
        // Grass bends further than any tree.
        let trees = Shape::ALL.iter().filter(|s| s.is_tree()).map(|s| s.sway());
        assert!(trees.fold(0.0, f32::max) < Shape::Flowers.sway());
    }

    #[test]
    fn should_sway_a_tall_tree_enough_to_see_from_the_saddle() {
        // At 2 % of its height a 10 m tree moved 20 cm at the very top, and
        // the rider saw no wind at all. The poplars and cypresses lining a
        // road are the trees the rider watches.
        for (shape, smallest_m) in [(Shape::Poplar, 13.0 * 0.8), (Shape::Cypress, 11.0 * 0.8)] {
            let top = shape.sway() * smallest_m;
            assert!(top >= 0.5, "{shape:?}: top moves {top} m");
        }
        // And a tree, 8 m clear of the road at least, never reaches it.
        let most = Shape::ALL
            .iter()
            .filter(|s| s.is_tree())
            .map(|s| 1.25 * s.sway() * 17.0);
        assert!(most.fold(0.0, f32::max) < 2.0);
    }

    #[test]
    fn should_never_sway_a_verge_plant_over_the_road() {
        // The shader leans a plant's top by up to its sway, plus a quarter
        // more across the wind.
        for biome in Biome::ALL {
            for rule in &biome.def().props {
                let reach = 1.25 * rule.shape.sway() * rule.size[1];
                assert!(
                    reach < rule.from_m.max(0.01) || reach == 0.0,
                    "{biome:?} {:?}: leans {reach} m, set {} m from the road",
                    rule.shape,
                    rule.from_m
                );
            }
        }
    }

    #[test]
    fn should_keep_butterflies_off_the_road_and_by_the_flowers() {
        for biome in Biome::ALL {
            let props = &biome.def().props;
            let flowers = props.iter().any(|r| r.shape == Shape::Flowers);
            let butterflies: Vec<_> = props
                .iter()
                .filter(|r| r.shape == Shape::Butterfly)
                .collect();
            assert_eq!(!butterflies.is_empty(), flowers, "{biome:?}");
            for rule in butterflies {
                assert_eq!(rule.motion, Moves::Flutter, "{biome:?}");
                assert!(
                    rule.from_m >= FLUTTER_M,
                    "{biome:?}: butterflies {} m from the road wander {FLUTTER_M} m",
                    rule.from_m
                );
            }
        }
        // Hidden with the animals, and drawn only near, as the flowers are.
        assert!(Shape::Butterfly.is_animal());
        assert_eq!(Shape::Butterfly.reach_m(), Shape::Flowers.reach_m());
    }

    #[test]
    fn should_keep_dragonflies_to_the_wet_lands_and_off_the_road() {
        // Ditches and pools lie 30 m and more from the road, where a
        // dragonfly is a pixel: they patrol the verge, as real ones do, but
        // only where the land is wet.
        let mut seen = Vec::new();
        for biome in Biome::ALL {
            for rule in biome
                .def()
                .props
                .iter()
                .filter(|r| r.shape == Shape::Dragonfly)
            {
                seen.push(biome);
                assert_eq!(rule.motion, Moves::Dart, "{biome:?}");
                assert!(
                    rule.from_m >= DART_M,
                    "{biome:?}: dragonflies {} m from the road dart {DART_M} m",
                    rule.from_m
                );
            }
        }
        assert_eq!(seen, [Biome::Polder, Biome::Wetland]);
        assert!(Shape::Dragonfly.is_animal());
    }

    #[test]
    fn should_lay_logs_and_toadstools_in_the_forest_and_storks_in_the_polder() {
        let has = |b: Biome, s: Shape| b.def().props.iter().any(|r| r.shape == s);
        assert!(has(Biome::Forest, Shape::Log) && has(Biome::Forest, Shape::Mushrooms));
        assert!(has(Biome::Polder, Shape::Stork));
        for biome in Biome::ALL {
            for rule in biome.def().props.iter().filter(|r| r.shape == Shape::Stork) {
                // A stork grazes: as far from the road as any herd.
                assert!(
                    rule.from_m >= crate::data::animals::CLEAR_OF_ROAD_M,
                    "{biome:?}"
                );
            }
            // Trees grow round a log, not through it.
            for rule in biome.def().props.iter().filter(|r| r.shape == Shape::Log) {
                assert!(rule.claims_m * 2.0 >= rule.size[1] * 4.0, "{biome:?}");
            }
        }
        assert!(Shape::Stork.is_animal());
        assert!(!Shape::Log.is_animal() && !Shape::Mushrooms.is_animal());
    }

    #[test]
    fn should_set_walls_and_fences_end_to_end_along_the_road() {
        let mut lengths = 0;
        for biome in Biome::ALL {
            for rule in &biome.def().props {
                let length = match rule.shape {
                    Shape::Wall => crate::data::kit::WALL_LENGTH,
                    Shape::Fence => crate::data::kit::FENCE_LENGTH,
                    _ => continue,
                };
                lengths += 1;
                // Each length reaches the next, with no gap between.
                assert!(
                    rule.along_road && rule.run_m > 0.0,
                    "{biome:?} {:?}",
                    rule.shape
                );
                assert!(
                    rule.every_m <= length * rule.size[0],
                    "{biome:?} {:?}",
                    rule.shape
                );
                // On a bend the next length turns: they overlap, never part.
                assert!(rule.every_m >= 0.9 * length * rule.size[1], "{biome:?}");
            }
        }
        assert!(lengths >= 4);
    }

    #[test]
    fn should_lay_lavender_sunflowers_and_poppies_only_in_fields_in_bloom() {
        use crate::data::dressing::Ground;
        for (shape, home) in [
            (Shape::Lavender, Biome::Mediterranean),
            (Shape::Sunflowers, Biome::Farmland),
            (Shape::Poppies, Biome::Temperate),
        ] {
            for biome in Biome::ALL {
                let def = biome.def();
                let rules: Vec<_> = def.props.iter().filter(|r| r.shape == shape).collect();
                assert_eq!(!rules.is_empty(), biome == home, "{shape:?} in {biome:?}");
                for rule in rules {
                    assert_eq!(rule.on, Ground::Bloom);
                    assert!(rule.rows_m[0] > 0.0 && def.land.bloom > 0.0);
                    // Runs of a row meet end to end along it.
                    if shape != Shape::Poppies {
                        assert!(rule.rows_m[1] <= rule.size[0], "{shape:?}");
                    }
                    // Past the rows, the field's own colour is the bloom's.
                    let bloom = def.palette.field_bloom;
                    assert_ne!(bloom, def.palette.field_wheat);
                    assert_ne!(bloom, def.palette.grass_low);
                }
            }
        }
    }

    #[test]
    fn should_leap_fish_only_from_water_and_blow_petals_on_the_wind() {
        use crate::data::dressing::Ground;
        let (mut fish, mut petals) = (0, 0);
        for biome in Biome::ALL {
            for rule in &biome.def().props {
                match rule.shape {
                    Shape::Fish => {
                        fish += 1;
                        assert_eq!(rule.on, Ground::Water, "{biome:?}");
                        assert_eq!(rule.motion, Moves::Leap, "{biome:?}");
                    }
                    Shape::Petal => {
                        petals += 1;
                        assert_eq!(rule.motion, Moves::Drift, "{biome:?}");
                    }
                    _ => {}
                }
            }
        }
        assert!(fish > 0 && petals > 0);
        // A fish is an animal; a petal is not, and stays when they go.
        assert!(Shape::Fish.is_animal());
        assert!(!Shape::Petal.is_animal());
    }

    fn prop_at(shape: Shape, x: f32, z: f32) -> Prop {
        Prop {
            shape,
            pos: [x, 1.0, z],
            size: 9.0,
            yaw: 0.5,
            colour: [0.1, 0.2, 0.3],
            motion: Motion::Graze,
            phase: 2.0,
        }
    }

    #[test]
    fn should_send_every_prop_once_in_the_chunk_it_stands_in() {
        let props: Vec<Prop> = (0..400)
            .map(|k| {
                let shape = Shape::ALL[k % Shape::ALL.len()];
                let x = (k as f32 * 37.0) % 2_300.0 - 1_100.0;
                let z = (k as f32 * 53.0) % 1_700.0 - 600.0;
                prop_at(shape, x, z)
            })
            .collect();
        let batches = batches(&props);
        assert_eq!(batches.len(), Shape::ALL.len());
        let mut sent = 0;
        for b in &batches {
            assert_eq!(b.instances.len() % INSTANCE_FLOATS, 0);
            let n = (b.instances.len() / INSTANCE_FLOATS) as u32;
            let mut next = 0;
            for c in &b.chunks {
                assert_eq!(c.start, next, "runs cover the batch in order");
                next += c.count;
                for k in c.start..c.start + c.count {
                    let at = k as usize * INSTANCE_FLOATS;
                    assert!((b.instances[at] - c.centre.0).abs() <= CHUNK_M / 2.0 + 1e-3);
                    assert!((b.instances[at + 2] - c.centre.1).abs() <= CHUNK_M / 2.0 + 1e-3);
                }
            }
            assert_eq!(next, n);
            sent += n;
        }
        assert_eq!(sent as usize, props.len());
        assert_eq!(batches, super::batches(&props), "the same order every time");
    }

    #[test]
    fn should_send_each_field_where_the_shader_reads_it() {
        assert!(batches(&[]).is_empty());
        let only = batches(&[prop_at(Shape::Sheep, 0.0, 0.0)]);
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].shape, Shape::Sheep);
        assert_eq!(
            &only[0].instances,
            &[0.0, 1.0, 0.0, 9.0, 0.5, 0.1, 0.2, 0.3, 1.0, 2.0]
        );
    }

    #[test]
    fn should_skip_only_chunks_wholly_behind_the_eye_or_off_to_a_side() {
        let at = |x: f32, z: f32| Chunk {
            centre: (x, z),
            start: 0,
            count: 1,
        };
        let eye = [0.0, 0.0, 0.0];
        let north = (0.0, -1.0);
        // A view 90° wide: tan 45° = 1.
        let v = |c: &Chunk, f| in_view(c, eye, f, 1.0, 1_300.0);
        assert!(v(&at(0.0, -600.0), north), "ahead");
        assert!(v(&at(0.0, 0.0), north), "standing in it");
        assert!(v(&at(600.0, -600.0), north), "on the edge of the view");
        // A corner of it reaches level with the eye: kept.
        assert!(v(&at(0.0, 353.0), north));
        assert!(!v(&at(0.0, 360.0), north), "wholly behind");
        assert!(!v(&at(0.0, -2_000.0), north), "out of reach");
        // Off to the side: even its nearest corner is outside the 45° line.
        assert!(!v(&at(1_250.0, -200.0), north), "wholly off to the right");
        assert!(v(&at(900.0, -600.0), north), "partly in view");
        // No direction to go on: draw it rather than lose it.
        assert!(v(&at(0.0, 600.0), (f32::NAN, f32::NAN)));
    }

    #[test]
    fn should_keep_a_chunk_whose_edge_is_in_reach() {
        let c = Chunk {
            centre: (250.0, 250.0),
            start: 0,
            count: 1,
        };
        assert!(in_reach(&c, 250.0, 250.0, 0.0), "standing in it");
        assert!(
            in_reach(&c, 1_500.0, 250.0, 1_000.0),
            "edge exactly at the reach"
        );
        assert!(!in_reach(&c, 1_501.0, 250.0, 1_000.0));
        assert!(!in_reach(&c, 1_300.0, 1_300.0, 1_000.0), "corner just past");
    }

    #[test]
    fn should_draw_only_the_verge_plants_near_the_eye() {
        // And the butterflies, dragonflies and petals among them: a third
        // of a metre across or less, a pixel past this. The rows of a field
        // in bloom and the walls and fences are low and many: past this the
        // field's own colour and the verge carry them.
        for shape in Shape::ALL {
            let small = matches!(
                shape,
                Shape::Tuft
                    | Shape::Flowers
                    | Shape::Butterfly
                    | Shape::Dragonfly
                    | Shape::Petal
                    | Shape::Mushrooms
                    | Shape::Lavender
                    | Shape::Sunflowers
                    | Shape::Poppies
                    | Shape::Wall
                    | Shape::Fence
            );
            assert_eq!(shape.reach_m(), small.then_some(VERGE_REACH_M), "{shape:?}");
        }
    }

    #[test]
    fn should_give_every_shape_a_mesh_on_the_ground_facing_forward() {
        for shape in Shape::ALL {
            let m = shape.mesh();
            assert!(!m.vertices.is_empty(), "{shape:?}");
            let n = m.vertices.len() as u32;
            assert!(m.indices.iter().all(|&i| i < n));
            assert_eq!(m.indices.len() % 3, 0);
            let lo = m.vertices.iter().map(|v| v.pos[1]).fold(f32::MAX, f32::min);
            assert!(
                lo.abs() < 1e-4 || shape == Shape::Bird,
                "{shape:?} starts at {lo}"
            );
        }
    }
}
