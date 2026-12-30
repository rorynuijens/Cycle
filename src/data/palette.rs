//! Every colour the 3D view draws, by name.
//!
//! The scene is a bright, low-poly game world (the stylized-route skill, §3):
//! no mesh builder or shader names a colour of its own, they all come from
//! here. A biome (`data/biome.rs`) overrides some names with its own values;
//! the road and its paint never change, so the route always reads as the
//! same track. The world draws no outlines: [`LIGHT`] shapes it.
//!
//! Values are the display colours as written in hex: the view draws into an
//! ordinary 8-bit framebuffer and lights them by multiplying, so `#7BC950`
//! in full sun is `#7BC950` on screen. Fixed rather than theme-derived, the
//! same exemption the 2D map takes for its tiles (CLAUDE.md §1.6).

/// Red, green, blue, each 0–1.
pub type Rgb = [f32; 3];

/// `0xRRGGBB` as [`Rgb`].
pub const fn hex(v: u32) -> Rgb {
    [
        ((v >> 16) & 0xFF) as f32 / 255.0,
        ((v >> 8) & 0xFF) as f32 / 255.0,
        (v & 0xFF) as f32 / 255.0,
    ]
}

/// `#rrggbb` as [`Rgb`]; `None` for anything else. For colours read from
/// the biome data file.
pub fn parse(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok().map(hex)
}

/// One full set of named colours. `repr(C)`: a test walks the fields in order.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub grass_low: Rgb,
    pub grass_high: Rgb,
    pub rock: Rgb,
    pub snow: Rgb,
    pub road: Rgb,
    pub road_edge: Rgb,
    /// The dashed line down the middle of the track.
    pub road_line: Rgb,
    pub side_road: Rgb,
    /// Bridge decks, parapets, pillars and tunnel walls.
    pub concrete: Rgb,
    pub water: Rgb,
    pub tree_a: Rgb,
    pub tree_b: Rgb,
    pub tree_c: Rgb,
    pub trunk: Rgb,
    pub wall_a: Rgb,
    pub wall_b: Rgb,
    pub wall_c: Rgb,
    pub roof_a: Rgb,
    pub roof_b: Rgb,
    pub roof_c: Rgb,
    pub sky_top: Rgb,
    /// The sky at the horizon, which is also the colour of the haze.
    pub sky_horizon: Rgb,
    /// The HUD's ink. The world itself draws no lines.
    pub outline: Rgb,
    /// Squares, car parks and the ground in towns.
    pub sand: Rgb,
    pub wet_sand: Rgb,
    pub field_wheat: Rgb,
    pub field_ploughed: Rgb,
    pub field_green: Rgb,
    pub sea_deep: Rgb,
    pub sea_shallow: Rgb,
    pub foam: Rgb,
    /// Sheep's faces and legs.
    pub animal_dark: Rgb,
    pub fleece_a: Rgb,
    pub fleece_b: Rgb,
    pub fleece_c: Rgb,
    pub bird: Rgb,
    /// Mountains on the horizon, and the snow on their peaks.
    pub mountain: Rgb,
    pub mountain_snow: Rgb,
    pub cloud: Rgb,
    /// The rider: helmet, hair, jersey, skin, shorts and shoes, the bike's
    /// frame, and its tyres — the default avatar (`rider::Avatar`).
    pub helmet: Rgb,
    pub hair: Rgb,
    pub jersey: Rgb,
    pub skin: Rgb,
    pub kit: Rgb,
    pub frame: Rgb,
    pub tyre: Rgb,
    /// Desert plants and the dressing of every biome's own scenery.
    pub cactus: Rgb,
    pub palm_leaf: Rgb,
    pub reed: Rgb,
    pub cattail: Rgb,
    pub hay: Rgb,
    pub barn: Rgb,
    pub cow_a: Rgb,
    pub cow_b: Rgb,
    pub patch: Rgb,
    pub deer: Rgb,
    pub goat_a: Rgb,
    pub goat_b: Rgb,
    pub camel: Rgb,
    pub duck: Rgb,
    pub heron: Rgb,
    pub beak: Rgb,
    pub boat_a: Rgb,
    pub boat_b: Rgb,
    pub sail: Rgb,
    pub birch_bark: Rgb,
    pub hut: Rgb,
    pub lighthouse: Rgb,
    pub windmill: Rgb,
    pub dog_a: Rgb,
    pub dog_b: Rgb,
    pub dog_c: Rgb,
    pub snake: Rgb,
    pub rat: Rgb,
    pub eagle: Rgb,
    pub gull: Rgb,
    pub coat: Rgb,
    pub rabbit: Rgb,
    pub frog: Rgb,
    pub tumbleweed: Rgb,
    pub squirrel: Rgb,
    pub chicken: Rgb,
    pub dolphin: Rgb,
    pub marmot: Rgb,
    pub goose: Rgb,
    pub owl: Rgb,
    /// Tufts of grass along the verge, a shade deeper than the grass round
    /// them so they read; dry ones where the land is dry.
    pub verge_grass: Rgb,
    pub dry_grass: Rgb,
    /// Wild flowers along the verge.
    pub flower_a: Rgb,
    pub flower_b: Rgb,
    pub flower_c: Rgb,
    /// Butterflies over the verge: orange, white and blue.
    pub butterfly_a: Rgb,
    pub butterfly_b: Rgb,
    pub butterfly_c: Rgb,
    /// Dragonflies by the water, blue or green, on pale wings.
    pub dragonfly_a: Rgb,
    pub dragonfly_b: Rgb,
    pub dragonfly_wing: Rgb,
    /// Blossom blowing across the road, pink and white.
    pub blossom_a: Rgb,
    pub blossom_b: Rgb,
    /// Leaves blowing across the road: a birch's gold, an oak's rust.
    pub leaf_gold: Rgb,
    pub leaf_rust: Rgb,
    /// A fish leaping from a pool.
    pub fish: Rgb,
    /// A white stork, on red legs and bill.
    pub stork: Rgb,
    pub stork_bill: Rgb,
    /// The pale cut end of a fallen log.
    pub log_end: Rgb,
    /// Toadstools: pale stems, red or brown caps.
    pub mushroom_stem: Rgb,
    pub mushroom_red: Rgb,
    pub mushroom_brown: Rgb,
    /// The ground of a field in bloom, under and past its rows: a poppy
    /// meadow green (the red is the flowers), lavender purple, sunflower gold.
    pub field_bloom: Rgb,
    /// Lavender bushes.
    pub lavender: Rgb,
    /// Sunflowers: gold petals round a dark eye, on green stems and leaves.
    pub sunflower: Rgb,
    pub sunflower_eye: Rgb,
    pub sunflower_leaf: Rgb,
    /// A poppy's red head.
    pub poppy: Rgb,
    /// A dry-stone wall, and a post-and-rail fence.
    pub wall_stone: Rgb,
    pub fence_wood: Rgb,
    /// A village fountain's pale stone.
    pub fountain_stone: Rgb,
    /// Water falling down a cliff, white where it lands.
    pub falls: Rgb,
    /// The finish: the arch, its banner, and the chequers on the banner and
    /// across the road.
    pub arch: Rgb,
    pub banner: Rgb,
    pub chequer: Rgb,
    /// The ghost rider: pale all over, with a soft blue for its kit.
    pub ghost: Rgb,
    pub ghost_trim: Rgb,
}

/// The shared base palette: the skill's names (§3, §7.1), tuned to the
/// bright countryside the rider chose, plus this app's own for the animals,
/// the horizon and the rider.
pub const BASE: Palette = Palette {
    grass_low: hex(0xA6EC6A),
    grass_high: hex(0x84D457),
    rock: hex(0xA79A8A),
    snow: hex(0xF2F5F7),
    road: hex(0x5C606C),
    road_edge: hex(0xF6E27A),
    road_line: hex(0xF7F7F2),
    side_road: hex(0x8A8D94),
    concrete: hex(0xC9C6BF),
    water: hex(0x5CC6F2),
    tree_a: hex(0x4FA83E),
    tree_b: hex(0x3E9440),
    tree_c: hex(0x66B845),
    trunk: hex(0x7A5134),
    wall_a: hex(0xF1E3C8),
    wall_b: hex(0xE8C9A6),
    wall_c: hex(0xD9E2EC),
    roof_a: hex(0xC8553D),
    roof_b: hex(0x8C5E58),
    roof_c: hex(0x5C6B7A),
    sky_top: hex(0x8DBDE8),
    sky_horizon: hex(0xD8ECF7),
    outline: hex(0x1E2430),
    sand: hex(0xF3DFA8),
    wet_sand: hex(0xD9C089),
    field_wheat: hex(0xF1DE8C),
    field_ploughed: hex(0xC98A57),
    field_green: hex(0xC4EE7C),
    sea_deep: hex(0x2F8FD1),
    sea_shallow: hex(0x5FD0E3),
    foam: hex(0xFFFFFF),
    animal_dark: hex(0x2C2F38),
    fleece_a: hex(0xF4F2EA),
    fleece_b: hex(0xE9E4D4),
    fleece_c: hex(0xFFFFFF),
    bird: hex(0x3D4250),
    mountain: hex(0xB4CCE0),
    mountain_snow: hex(0xEEF4FA),
    cloud: hex(0xFFFFFF),
    helmet: hex(0xF6D84A),
    hair: hex(0x6B4428),
    jersey: hex(0xF29A3C),
    skin: hex(0xE8B48E),
    kit: hex(0x2A2E3A),
    frame: hex(0xE2463B),
    tyre: hex(0x23252C),
    cactus: hex(0x5E9E4A),
    palm_leaf: hex(0x5DAA3C),
    reed: hex(0xB9B45A),
    cattail: hex(0x6B4A2E),
    hay: hex(0xE9C86A),
    barn: hex(0xB8432F),
    cow_a: hex(0x2C2C30),
    cow_b: hex(0x8A5A3C),
    patch: hex(0xF5F2EA),
    deer: hex(0xA8703F),
    goat_a: hex(0xEDE6D6),
    goat_b: hex(0x6E5038),
    camel: hex(0xD3A35F),
    duck: hex(0x8A6A48),
    heron: hex(0x9AA3AE),
    beak: hex(0xF2A33A),
    boat_a: hex(0xD9503F),
    boat_b: hex(0x3F7FBF),
    sail: hex(0xF7F5EE),
    birch_bark: hex(0xF2F0E8),
    hut: hex(0x8B5A3A),
    lighthouse: hex(0xD8432F),
    windmill: hex(0x4A5A4E),
    dog_a: hex(0xC9A66B),
    dog_b: hex(0xEFE3C8),
    dog_c: hex(0x7A5230),
    snake: hex(0x9A8A3E),
    rat: hex(0x7D746A),
    eagle: hex(0x5A4030),
    gull: hex(0xF4F6F8),
    coat: hex(0x5B6E8C),
    rabbit: hex(0xB59A7A),
    frog: hex(0x5FA84A),
    tumbleweed: hex(0xB08A55),
    squirrel: hex(0xB5562E),
    chicken: hex(0xF7F3EA),
    dolphin: hex(0x7C95AB),
    marmot: hex(0x9A7350),
    goose: hex(0xE9E6DF),
    owl: hex(0x8C6B4A),
    verge_grass: hex(0x6FBF4A),
    dry_grass: hex(0xC9B46A),
    flower_a: hex(0xF5D547),
    flower_b: hex(0xF27A9C),
    flower_c: hex(0xF7F5EE),
    butterfly_a: hex(0xF2902E),
    butterfly_b: hex(0xF5F2E8),
    butterfly_c: hex(0x7AA7EE),
    dragonfly_a: hex(0x2E8FC4),
    dragonfly_b: hex(0x3DAA6E),
    dragonfly_wing: hex(0xE2F0F4),
    blossom_a: hex(0xF6C3D3),
    blossom_b: hex(0xFFF4F0),
    leaf_gold: hex(0xE6BF3E),
    leaf_rust: hex(0xC9772F),
    fish: hex(0xA9B8BF),
    stork: hex(0xF4F2EC),
    stork_bill: hex(0xD9452B),
    log_end: hex(0xD9B583),
    mushroom_stem: hex(0xF1E9D8),
    mushroom_red: hex(0xD2392B),
    mushroom_brown: hex(0xA0673A),
    field_bloom: hex(0x8CBF4C),
    lavender: hex(0x8A66C2),
    sunflower: hex(0xF5C232),
    sunflower_eye: hex(0x5A3A1E),
    sunflower_leaf: hex(0x5E8F32),
    poppy: hex(0xD8302A),
    wall_stone: hex(0xB3A994),
    fence_wood: hex(0x9A7550),
    fountain_stone: hex(0xE6DCC6),
    falls: hex(0xDDF2FB),
    arch: hex(0xD63333),
    banner: hex(0xFFFFFF),
    chequer: hex(0x1E2430),
    ghost: hex(0xDCEBFF),
    ghost_trim: hex(0x6FA3EC),
};

/// The fullscreen ride HUD's colours. The HUD is drawn inside the 3D view in
/// the world's style — cream stickers with the world's outline — and looks
/// the same in every biome, so it is not part of [`Palette`], which a biome
/// may override. Power zones take `ZONE_COLORS`, as everywhere else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudColours {
    /// A panel's face.
    pub panel: Rgb,
    /// Outlines, numbers and the panels' hard shadow: the world's outline.
    pub ink: Rgb,
    /// Captions and units.
    pub label: Rgb,
    /// A reading with nothing to show.
    pub dim: Rgb,
    /// The power zones above the rider's.
    pub zone_off: Rgb,
    pub heart: Rgb,
    /// The gradient sign's red border, its white face and its post.
    pub sign: Rgb,
    pub sign_face: Rgb,
    pub post: Rgb,
    /// The route's profile, the part already ridden, and the rider on it.
    pub profile: Rgb,
    pub ridden: Rgb,
    pub marker: Rgb,
    /// The route-name flag.
    pub flag: Rgb,
}

pub const HUD: HudColours = HudColours {
    panel: hex(0xFFF8E7),
    ink: BASE.outline,
    label: hex(0x4E5566),
    dim: hex(0x8A90A0),
    zone_off: hex(0xE9E3D3),
    heart: hex(0xFF7A63),
    sign: hex(0xD63333),
    sign_face: hex(0xFFFFFF),
    post: hex(0x9AA0AE),
    profile: BASE.grass_low,
    ridden: hex(0x6CB84C),
    marker: BASE.jersey,
    flag: BASE.road_edge,
};

/// The light the world is painted by. Each of the first three is what a
/// colour is multiplied by: in full sun, in shade, and along the edge of a
/// wall or crown with the sun on it. Then the blue the middle distance sinks
/// into, the near-white the sky brightens to at the horizon, and what the
/// picture's corners are darkened by; then the grass's patches and the
/// rock's cracks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    pub sunlit: Rgb,
    pub shade: Rgb,
    pub rim: Rgb,
    pub haze: Rgb,
    pub horizon_glow: Rgb,
    pub corner: Rgb,
    /// The grass's painted patches run between these, and the cracks
    /// between blocks of rock are darkened by this.
    pub patch_cool: Rgb,
    pub patch_warm: Rgb,
    pub crack: Rgb,
}

pub const LIGHT: Light = Light {
    sunlit: [1.04, 1.01, 0.94],
    shade: [0.50, 0.58, 0.86],
    rim: hex(0xFFE2A8),
    haze: hex(0x9EC4F0),
    horizon_glow: hex(0xFFFFFF),
    corner: [0.78, 0.82, 0.95],
    patch_cool: [0.92, 0.96, 1.03],
    patch_warm: [1.06, 1.04, 0.93],
    crack: [0.72, 0.72, 0.82],
};

/// The light of one time of day: where the sun stands, what it paints with,
/// and how much of the biome's own sky gives way to this hour's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hour {
    pub sun: [f32; 3],
    pub light: Light,
    pub sky_top: Rgb,
    pub sky_horizon: Rgb,
    pub sky_take: f32,
    pub cloud: Rgb,
    /// What a weather's greys are multiplied by at this hour: how bright they
    /// come out, and how warm or blue.
    pub ambient: Rgb,
    /// Whether the moon and stars are out, under a clear sky.
    pub stars: bool,
    /// How far cue signs shine by their own light, 0–1.
    pub sign_glow: f32,
    /// Whether the bike's lamps are on, 0–1.
    pub lamps: f32,
}

/// Today's world: nothing here differs from the biome's own sky and [`LIGHT`].
pub const HOUR_DAY: Hour = Hour {
    sun: [-0.45, 0.85, 0.40],
    light: LIGHT,
    sky_top: BASE.sky_top,
    sky_horizon: BASE.sky_horizon,
    sky_take: 0.0,
    cloud: BASE.cloud,
    ambient: [1.0, 1.0, 1.0],
    stars: false,
    sign_glow: 0.0,
    lamps: 0.0,
};

pub const HOUR_MORNING: Hour = Hour {
    sun: [0.75, 0.32, 0.35],
    light: Light {
        sunlit: [1.08, 0.97, 0.82],
        shade: [0.46, 0.52, 0.82],
        rim: hex(0xFFC98A),
        haze: hex(0xC9C8E2),
        horizon_glow: hex(0xFFE9C8),
        ..LIGHT
    },
    sky_top: hex(0x8FB6E6),
    sky_horizon: hex(0xFCE3C4),
    sky_take: 0.8,
    cloud: hex(0xFFF0E0),
    ambient: [0.97, 0.95, 0.92],
    stars: false,
    sign_glow: 0.0,
    lamps: 0.0,
};

pub const HOUR_EVENING: Hour = Hour {
    sun: [-0.80, 0.22, 0.35],
    light: Light {
        sunlit: [1.15, 0.84, 0.62],
        shade: [0.38, 0.38, 0.70],
        rim: hex(0xFF9C5A),
        haze: hex(0xC79AB8),
        horizon_glow: hex(0xFFD29A),
        corner: [0.70, 0.66, 0.82],
        ..LIGHT
    },
    sky_top: hex(0x5B6FB0),
    sky_horizon: hex(0xF9B27A),
    sky_take: 0.9,
    cloud: hex(0xFFC9A6),
    ambient: [0.78, 0.68, 0.66],
    stars: false,
    sign_glow: 0.45,
    lamps: 0.0,
};

pub const HOUR_NIGHT: Hour = Hour {
    // The moon: low enough to be seen from the saddle when riding towards it.
    sun: [0.55, 0.38, -0.70],
    light: Light {
        sunlit: [0.42, 0.50, 0.72],
        shade: [0.18, 0.22, 0.40],
        rim: hex(0x6C84C0),
        haze: hex(0x1C2A4A),
        horizon_glow: hex(0x2C3C66),
        corner: [0.70, 0.70, 0.85],
        ..LIGHT
    },
    sky_top: hex(0x0B1330),
    sky_horizon: hex(0x1E2C50),
    sky_take: 1.0,
    cloud: hex(0x39456A),
    ambient: [0.15, 0.20, 0.34],
    stars: true,
    sign_glow: 0.9,
    lamps: 1.0,
};

/// What a weather lays over any hour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Front {
    /// How far sun and shade close on each other: 1 is no direct sun at all.
    pub flat: f32,
    /// What all the light is multiplied by.
    pub dim: f32,
    pub sky_top: Rgb,
    pub sky_horizon: Rgb,
    /// How much of the hour's sky gives way to this weather's.
    pub sky_take: f32,
    pub haze: Rgb,
    pub cloud: Rgb,
    /// How far drifting cloud shadows darken the sun.
    pub cloud_shadow: f32,
    /// What the biome's haze density is multiplied by. Never below 1: the
    /// world's far edge has to stay hidden.
    pub fog: f32,
    /// How heavily rain falls, 0–1.
    pub rain: f32,
    /// How near the eye the haze begins, in metres.
    pub fog_start_m: f32,
    /// How much of the far mountains and the clouds this weather hides, 0–1.
    pub veil: f32,
    /// How far cue signs shine at least, under this weather, 0–1.
    pub sign_glow: f32,
}

pub const FRONT_CLEAR: Front = Front {
    flat: 0.0,
    dim: 1.0,
    sky_top: BASE.sky_top,
    sky_horizon: BASE.sky_horizon,
    sky_take: 0.0,
    haze: LIGHT.haze,
    cloud: BASE.cloud,
    cloud_shadow: 0.6,
    fog: 1.0,
    rain: 0.0,
    fog_start_m: crate::data::biome::FOG_START_M,
    veil: 0.0,
    sign_glow: 0.0,
};

pub const FRONT_OVERCAST: Front = Front {
    flat: 0.85,
    dim: 0.84,
    sky_top: hex(0x9AA3AE),
    sky_horizon: hex(0xC9CFD6),
    sky_take: 0.95,
    haze: hex(0xB4BCC6),
    cloud: hex(0xB8BEC6),
    cloud_shadow: 0.0,
    fog: 1.25,
    rain: 0.0,
    fog_start_m: crate::data::biome::FOG_START_M,
    veil: 0.7,
    sign_glow: 0.15,
};

pub const FRONT_RAIN: Front = Front {
    flat: 0.95,
    dim: 0.68,
    sky_top: hex(0x6C7682),
    sky_horizon: hex(0x9CA6B0),
    sky_take: 1.0,
    haze: hex(0x8E9AA8),
    cloud: hex(0x808896),
    cloud_shadow: 0.0,
    fog: 2.2,
    rain: 0.8,
    fog_start_m: 120.0,
    veil: 0.85,
    sign_glow: 0.35,
};

/// The night sky: its stars, the moon, and the moon's darker seas.
pub const STAR: Rgb = hex(0xF4F6FF);
pub const MOON: Rgb = hex(0xF2EFDC);
pub const MOON_SEA: Rgb = hex(0xC9C8BC);

/// The rain's streaks.
pub const RAIN_STREAK: Rgb = hex(0xDCE6F2);

/// The bike's lamps: white at the front, red at the back. By day they are
/// only their lenses; at night they shine by their own light.
pub const LAMP_FRONT: Rgb = hex(0xFFF6E2);
pub const LAMP_REAR: Rgb = hex(0xFF2E22);
/// The front lamp's round pool of light on the road: how bright at its
/// middle, how far ahead of the lamp that middle is, and its radius, in
/// metres. It is what shows the front lamp from the chase camera, which only
/// ever sees the bike from behind.
pub const LAMP_BEAM: f32 = 0.75;
pub const LAMP_POOL_AHEAD_M: f32 = 4.0;
pub const LAMP_POOL_RADIUS_M: f32 = 3.2;

/// Names a biome may not override: the track and the rider look the same
/// everywhere.
pub const FIXED: [&str; 16] = [
    "road",
    "road_edge",
    "road_line",
    "outline",
    "helmet",
    "hair",
    "jersey",
    "skin",
    "kit",
    "frame",
    "tyre",
    "arch",
    "banner",
    "chequer",
    "ghost",
    "ghost_trim",
];

impl Palette {
    /// The colour called `name`, for a data file to address.
    fn slot(&mut self, name: &str) -> Option<&mut Rgb> {
        Some(match name {
            "grass_low" => &mut self.grass_low,
            "grass_high" => &mut self.grass_high,
            "rock" => &mut self.rock,
            "snow" => &mut self.snow,
            "road" => &mut self.road,
            "road_edge" => &mut self.road_edge,
            "road_line" => &mut self.road_line,
            "side_road" => &mut self.side_road,
            "concrete" => &mut self.concrete,
            "water" => &mut self.water,
            "tree_a" => &mut self.tree_a,
            "tree_b" => &mut self.tree_b,
            "tree_c" => &mut self.tree_c,
            "trunk" => &mut self.trunk,
            "wall_a" => &mut self.wall_a,
            "wall_b" => &mut self.wall_b,
            "wall_c" => &mut self.wall_c,
            "roof_a" => &mut self.roof_a,
            "roof_b" => &mut self.roof_b,
            "roof_c" => &mut self.roof_c,
            "sky_top" => &mut self.sky_top,
            "sky_horizon" => &mut self.sky_horizon,
            "outline" => &mut self.outline,
            "sand" => &mut self.sand,
            "wet_sand" => &mut self.wet_sand,
            "field_wheat" => &mut self.field_wheat,
            "field_ploughed" => &mut self.field_ploughed,
            "field_green" => &mut self.field_green,
            "sea_deep" => &mut self.sea_deep,
            "sea_shallow" => &mut self.sea_shallow,
            "foam" => &mut self.foam,
            "animal_dark" => &mut self.animal_dark,
            "fleece_a" => &mut self.fleece_a,
            "fleece_b" => &mut self.fleece_b,
            "fleece_c" => &mut self.fleece_c,
            "bird" => &mut self.bird,
            "mountain" => &mut self.mountain,
            "mountain_snow" => &mut self.mountain_snow,
            "cloud" => &mut self.cloud,
            "helmet" => &mut self.helmet,
            "hair" => &mut self.hair,
            "jersey" => &mut self.jersey,
            "skin" => &mut self.skin,
            "kit" => &mut self.kit,
            "frame" => &mut self.frame,
            "tyre" => &mut self.tyre,
            "cactus" => &mut self.cactus,
            "palm_leaf" => &mut self.palm_leaf,
            "reed" => &mut self.reed,
            "cattail" => &mut self.cattail,
            "hay" => &mut self.hay,
            "barn" => &mut self.barn,
            "cow_a" => &mut self.cow_a,
            "cow_b" => &mut self.cow_b,
            "patch" => &mut self.patch,
            "deer" => &mut self.deer,
            "goat_a" => &mut self.goat_a,
            "goat_b" => &mut self.goat_b,
            "camel" => &mut self.camel,
            "duck" => &mut self.duck,
            "heron" => &mut self.heron,
            "beak" => &mut self.beak,
            "boat_a" => &mut self.boat_a,
            "boat_b" => &mut self.boat_b,
            "sail" => &mut self.sail,
            "birch_bark" => &mut self.birch_bark,
            "hut" => &mut self.hut,
            "lighthouse" => &mut self.lighthouse,
            "windmill" => &mut self.windmill,
            "dog_a" => &mut self.dog_a,
            "dog_b" => &mut self.dog_b,
            "dog_c" => &mut self.dog_c,
            "snake" => &mut self.snake,
            "rat" => &mut self.rat,
            "eagle" => &mut self.eagle,
            "gull" => &mut self.gull,
            "coat" => &mut self.coat,
            "rabbit" => &mut self.rabbit,
            "frog" => &mut self.frog,
            "tumbleweed" => &mut self.tumbleweed,
            "squirrel" => &mut self.squirrel,
            "chicken" => &mut self.chicken,
            "dolphin" => &mut self.dolphin,
            "marmot" => &mut self.marmot,
            "goose" => &mut self.goose,
            "owl" => &mut self.owl,
            "verge_grass" => &mut self.verge_grass,
            "dry_grass" => &mut self.dry_grass,
            "flower_a" => &mut self.flower_a,
            "flower_b" => &mut self.flower_b,
            "flower_c" => &mut self.flower_c,
            "butterfly_a" => &mut self.butterfly_a,
            "butterfly_b" => &mut self.butterfly_b,
            "butterfly_c" => &mut self.butterfly_c,
            "dragonfly_a" => &mut self.dragonfly_a,
            "dragonfly_b" => &mut self.dragonfly_b,
            "dragonfly_wing" => &mut self.dragonfly_wing,
            "blossom_a" => &mut self.blossom_a,
            "blossom_b" => &mut self.blossom_b,
            "leaf_gold" => &mut self.leaf_gold,
            "leaf_rust" => &mut self.leaf_rust,
            "fish" => &mut self.fish,
            "stork" => &mut self.stork,
            "stork_bill" => &mut self.stork_bill,
            "log_end" => &mut self.log_end,
            "mushroom_stem" => &mut self.mushroom_stem,
            "mushroom_red" => &mut self.mushroom_red,
            "mushroom_brown" => &mut self.mushroom_brown,
            "field_bloom" => &mut self.field_bloom,
            "lavender" => &mut self.lavender,
            "sunflower" => &mut self.sunflower,
            "sunflower_eye" => &mut self.sunflower_eye,
            "sunflower_leaf" => &mut self.sunflower_leaf,
            "poppy" => &mut self.poppy,
            "wall_stone" => &mut self.wall_stone,
            "fence_wood" => &mut self.fence_wood,
            "fountain_stone" => &mut self.fountain_stone,
            "falls" => &mut self.falls,
            "arch" => &mut self.arch,
            "banner" => &mut self.banner,
            "chequer" => &mut self.chequer,
            "ghost" => &mut self.ghost,
            "ghost_trim" => &mut self.ghost_trim,
            _ => return None,
        })
    }

    /// This palette with `name` set to `rgb`, or `None` if there is no colour
    /// of that name or it is one of the [`FIXED`] track colours.
    pub fn with(mut self, name: &str, rgb: Rgb) -> Option<Self> {
        if FIXED.contains(&name) {
            return None;
        }
        *self.slot(name)? = rgb;
        Some(self)
    }

    /// The colour called `name`, if there is one.
    pub fn named(&self, name: &str) -> Option<Rgb> {
        let mut copy = *self;
        copy.slot(name).map(|c| *c)
    }

    /// A tree crown colour, picked by `seed`.
    pub fn tree(&self, seed: u64) -> Rgb {
        [self.tree_a, self.tree_b, self.tree_c][(seed % 3) as usize]
    }
}

/// A colour the rider can pick for part of their own look (`rider::RiderLook`):
/// a stable key, stored in settings; the name shown in Preferences; the colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swatch {
    pub key: &'static str,
    pub label: &'static str,
    pub rgb: Rgb,
}

const fn swatch(key: &'static str, label: &'static str, rgb: Rgb) -> Swatch {
    Swatch { key, label, rgb }
}

/// Jerseys, and the band across one. The first is the default rider's.
pub const JERSEYS: [Swatch; 10] = [
    swatch("orange", "Orange", BASE.jersey),
    swatch("blue", "Blue", hex(0x2F6FD6)),
    swatch("sky", "Sky Blue", hex(0x5BB8F0)),
    swatch("red", "Red", hex(0xD8363A)),
    swatch("green", "Green", hex(0x2E9D5B)),
    swatch("teal", "Teal", hex(0x1FA5A0)),
    swatch("yellow", "Yellow", hex(0xF6D84A)),
    swatch("pink", "Pink", hex(0xE8609A)),
    swatch("white", "White", hex(0xF2F2EE)),
    swatch("black", "Black", hex(0x22252C)),
];

/// Helmets. The first is the default rider's.
pub const HELMETS: [Swatch; 5] = [
    swatch("yellow", "Yellow", BASE.helmet),
    swatch("white", "White", hex(0xF2F2EE)),
    swatch("black", "Black", hex(0x22252C)),
    swatch("red", "Red", hex(0xD8363A)),
    swatch("blue", "Blue", hex(0x2F6FD6)),
];

/// Shorts, which also colour the shoes, the saddle and the helmet's straps.
/// The first is the default rider's.
pub const SHORTS: [Swatch; 3] = [
    swatch("navy", "Navy", BASE.kit),
    swatch("black", "Black", hex(0x16181D)),
    swatch("blue", "Blue", hex(0x2F4F9A)),
];

/// Bike frames. The first is the default rider's.
pub const FRAMES: [Swatch; 6] = [
    swatch("red", "Red", BASE.frame),
    swatch("black", "Black", hex(0x22252C)),
    swatch("white", "White", hex(0xF2F2EE)),
    swatch("blue", "Blue", hex(0x2F6FD6)),
    swatch("sky", "Sky Blue", hex(0x5BB8F0)),
    swatch("green", "Green", hex(0x2E9D5B)),
];

/// Skin tones, light to dark. The default rider's is the second.
pub const SKINS: [Swatch; 4] = [
    swatch("light", "Light", hex(0xF1C9A8)),
    swatch("medium", "Medium", BASE.skin),
    swatch("tan", "Tan", hex(0xC98E62)),
    swatch("dark", "Dark", hex(0x7A4E33)),
];

/// Hair. The first is the default rider's.
pub const HAIRS: [Swatch; 4] = [
    swatch("brown", "Brown", BASE.hair),
    swatch("black", "Black", hex(0x231E1C)),
    swatch("blond", "Blond", hex(0xE0C070)),
    swatch("red", "Red", hex(0xB0532A)),
];

/// The Istanbul ferry, the vapur.
pub const VAPUR_WHITE: Rgb = [0.955, 0.945, 0.915];
pub const VAPUR_HULL: Rgb = [0.135, 0.150, 0.185];
pub const VAPUR_KEEL: Rgb = [0.640, 0.190, 0.160];
pub const VAPUR_FUNNEL: Rgb = [0.960, 0.710, 0.180];

/// Islands seen across the water.
pub const ISLAND_SHORE: Rgb = [0.880, 0.800, 0.610];
pub const ISLAND_GREENS: [Rgb; 3] = [
    [0.290, 0.540, 0.270],
    [0.230, 0.470, 0.250],
    [0.360, 0.600, 0.290],
];

/// Buildings beside the road (the stylized-route skill, §3), picked per building.
pub const BUILDING_WALLS: [Rgb; 5] = [
    [0.945, 0.890, 0.784],
    [0.910, 0.788, 0.651],
    [0.851, 0.886, 0.925],
    [0.925, 0.690, 0.565],
    [0.965, 0.945, 0.900],
];
pub const BUILDING_ROOFS: [Rgb; 3] = [
    [0.784, 0.333, 0.239],
    [0.549, 0.369, 0.345],
    [0.361, 0.420, 0.478],
];
pub const BUILDING_FLAT_ROOF: Rgb = [0.700, 0.680, 0.650];
pub const BUILDING_PLINTH: Rgb = [0.560, 0.530, 0.500];
pub const BUILDING_GLASS: Rgb = [0.270, 0.420, 0.560];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_hex_exactly_at_both_ends_of_a_channel() {
        assert_eq!(hex(0x000000), [0.0, 0.0, 0.0]);
        assert_eq!(hex(0xFFFFFF), [1.0, 1.0, 1.0]);
        assert_eq!(hex(0xFF0080), [1.0, 0.0, 128.0 / 255.0]);
    }

    #[test]
    fn should_hold_the_skills_values_by_name() {
        assert_eq!(BASE.grass_low, hex(0xA6EC6A));
        assert_eq!(BASE.road_edge, hex(0xF6E27A));
        assert_eq!(BASE.sky_horizon, hex(0xD8ECF7));
        assert_eq!(BASE.outline, hex(0x1E2430));
    }

    #[test]
    fn should_parse_only_six_digit_hex() {
        assert_eq!(parse("#7BC950"), Some(hex(0x7BC950)));
        assert_eq!(parse("#7bc950"), Some(hex(0x7BC950)));
        for bad in [
            "7BC950", "#7BC95", "#7BC9500", "#7BC95G", "", "#", "#+7BC95",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn should_override_a_name_and_nothing_else() {
        let red = hex(0xFF0000);
        let p = BASE.with("grass_low", red).expect("a known name");
        assert_eq!(p.grass_low, red);
        assert_eq!(p.with("grass_low", BASE.grass_low), Some(BASE));
    }

    #[test]
    fn should_reach_every_colour_by_its_name() {
        // Every field, each with a different value, set by name: a field the
        // name table forgot keeps the base value and shows here.
        const NAMES: [&str; 123] = [
            "grass_low",
            "grass_high",
            "rock",
            "snow",
            "road",
            "road_edge",
            "road_line",
            "side_road",
            "concrete",
            "water",
            "tree_a",
            "tree_b",
            "tree_c",
            "trunk",
            "wall_a",
            "wall_b",
            "wall_c",
            "roof_a",
            "roof_b",
            "roof_c",
            "sky_top",
            "sky_horizon",
            "outline",
            "sand",
            "wet_sand",
            "field_wheat",
            "field_ploughed",
            "field_green",
            "sea_deep",
            "sea_shallow",
            "foam",
            "animal_dark",
            "fleece_a",
            "fleece_b",
            "fleece_c",
            "bird",
            "mountain",
            "mountain_snow",
            "cloud",
            "helmet",
            "hair",
            "jersey",
            "skin",
            "kit",
            "frame",
            "tyre",
            "cactus",
            "palm_leaf",
            "reed",
            "cattail",
            "hay",
            "barn",
            "cow_a",
            "cow_b",
            "patch",
            "deer",
            "goat_a",
            "goat_b",
            "camel",
            "duck",
            "heron",
            "beak",
            "boat_a",
            "boat_b",
            "sail",
            "birch_bark",
            "hut",
            "lighthouse",
            "windmill",
            "dog_a",
            "dog_b",
            "dog_c",
            "snake",
            "rat",
            "eagle",
            "gull",
            "coat",
            "rabbit",
            "frog",
            "tumbleweed",
            "squirrel",
            "chicken",
            "dolphin",
            "marmot",
            "goose",
            "owl",
            "verge_grass",
            "dry_grass",
            "flower_a",
            "flower_b",
            "flower_c",
            "butterfly_a",
            "butterfly_b",
            "butterfly_c",
            "dragonfly_a",
            "dragonfly_b",
            "dragonfly_wing",
            "blossom_a",
            "blossom_b",
            "leaf_gold",
            "leaf_rust",
            "fish",
            "stork",
            "stork_bill",
            "log_end",
            "mushroom_stem",
            "mushroom_red",
            "mushroom_brown",
            "field_bloom",
            "lavender",
            "sunflower",
            "sunflower_eye",
            "sunflower_leaf",
            "poppy",
            "wall_stone",
            "fence_wood",
            "fountain_stone",
            "falls",
            "arch",
            "banner",
            "chequer",
            "ghost",
            "ghost_trim",
        ];
        assert_eq!(NAMES.len(), size_of::<Palette>() / size_of::<Rgb>());
        let mut p = BASE;
        for (k, name) in NAMES.iter().enumerate() {
            *p.slot(name).unwrap_or_else(|| panic!("{name} has no slot")) = [k as f32; 3];
        }
        let flat: [Rgb; 123] = unsafe { std::mem::transmute(p) };
        for (k, rgb) in flat.iter().enumerate() {
            assert_eq!(*rgb, [k as f32; 3], "field {k} is not reached by its name");
        }
    }

    #[test]
    fn should_refuse_an_unknown_name_or_a_track_colour() {
        assert_eq!(BASE.with("grass", [0.0; 3]), None);
        for name in FIXED {
            assert_eq!(BASE.with(name, [0.0; 3]), None, "{name}");
        }
    }

    #[test]
    fn should_pick_every_variant_by_seed() {
        let mut seen: Vec<Rgb> = (0..3).map(|s| BASE.tree(s)).collect();
        seen.dedup();
        assert_eq!(seen.len(), 3);
        assert_eq!(BASE.tree(u64::MAX), BASE.tree(u64::MAX));
    }
}
