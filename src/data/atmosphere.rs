//! The time of day and the weather the 3D world is painted under.
//!
//! This is light and nothing else. It reads nothing from the route and writes
//! nothing to it, so it cannot reach the road, the gradient or the ride.
//!
//! Pure: no GTK, no GL. Every colour comes by name from `data/palette.rs`.

use crate::data::course3d::Sky;
use crate::data::palette::{self, Front, Hour, Light, Rgb};

/// The time of day a ride is painted at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TimeOfDay {
    Morning,
    #[default]
    Day,
    Evening,
    Night,
}

impl TimeOfDay {
    /// Every choice, in the order the pickers show them.
    pub const CHOICES: [Self; 4] = [Self::Morning, Self::Day, Self::Evening, Self::Night];

    /// How it is stored.
    pub fn key(self) -> &'static str {
        match self {
            Self::Morning => "morning",
            Self::Day => "day",
            Self::Evening => "evening",
            Self::Night => "night",
        }
    }

    /// What the rider reads.
    pub fn label(self) -> &'static str {
        match self {
            Self::Morning => "Morning",
            Self::Day => "Day",
            Self::Evening => "Evening",
            Self::Night => "Night",
        }
    }

    /// The time of day stored under `key`, if any.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "morning" => Some(Self::Morning),
            "day" => Some(Self::Day),
            "evening" => Some(Self::Evening),
            "night" => Some(Self::Night),
            _ => None,
        }
    }

    fn hour(self) -> &'static Hour {
        match self {
            Self::Morning => &palette::HOUR_MORNING,
            Self::Day => &palette::HOUR_DAY,
            Self::Evening => &palette::HOUR_EVENING,
            Self::Night => &palette::HOUR_NIGHT,
        }
    }
}

/// The weather a ride is painted under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Weather {
    #[default]
    Clear,
    Overcast,
    Rain,
}

impl Weather {
    /// Every choice, in the order the pickers show them.
    pub const CHOICES: [Self; 3] = [Self::Clear, Self::Overcast, Self::Rain];

    /// How it is stored.
    pub fn key(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Overcast => "overcast",
            Self::Rain => "rain",
        }
    }

    /// What the rider reads.
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Overcast => "Overcast",
            Self::Rain => "Rain",
        }
    }

    /// The weather stored under `key`, if any.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "clear" => Some(Self::Clear),
            "overcast" => Some(Self::Overcast),
            "rain" => Some(Self::Rain),
            _ => None,
        }
    }

    fn front(self) -> &'static Front {
        match self {
            Self::Clear => &palette::FRONT_CLEAR,
            Self::Overcast => &palette::FRONT_OVERCAST,
            Self::Rain => &palette::FRONT_RAIN,
        }
    }
}

/// The time of day and weather a ride is painted under, fixed for the ride.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Conditions {
    pub time: TimeOfDay,
    pub weather: Weather,
}

impl Conditions {
    /// Conditions read from what is stored, without trusting it: a missing or
    /// unknown key is the default, so a clear day.
    pub fn from_keys(time: Option<&str>, weather: Option<&str>) -> Self {
        Self {
            time: time.and_then(TimeOfDay::from_key).unwrap_or_default(),
            weather: weather.and_then(Weather::from_key).unwrap_or_default(),
        }
    }
}

/// Everything the renderer needs from one time of day under one weather.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Atmosphere {
    pub sun: [f32; 3],
    pub light: Light,
    pub cloud: Rgb,
    pub cloud_shadow: f32,
    /// How heavily rain falls, 0–1.
    pub rain: f32,
    /// How near the eye the haze begins, in metres.
    pub fog_start_m: f32,
    /// How much of the far mountains and the clouds is hidden, 0–1.
    pub veil: f32,
    /// Whether the moon and stars are out.
    pub stars: bool,
    /// How far cue signs shine by their own light, 0–1.
    pub sign_glow: f32,
    /// Whether the bike's lamps are on, 0–1. The hour's alone: a lamp is
    /// for the dark, not for a grey afternoon.
    pub lamps: f32,
    sky_top: Rgb,
    sky_horizon: Rgb,
    sky_take: f32,
    fog: f32,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self::of(TimeOfDay::default(), Weather::default())
    }
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn scaled(a: Rgb, k: f32) -> Rgb {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn tinted(a: Rgb, by: Rgb) -> Rgb {
    [a[0] * by[0], a[1] * by[1], a[2] * by[2]]
}

impl Atmosphere {
    /// The light of `time` under `weather`.
    pub fn of(time: TimeOfDay, weather: Weather) -> Self {
        let hour = time.hour();
        let front = weather.front();
        // A weather's greys are as bright as the hour lets them be.
        let grey = |c: Rgb| tinted(c, hour.ambient);
        let light = &hour.light;
        // Under cloud, sun and shade close on the same soft light.
        let soft = mix(light.sunlit, light.shade, 0.5);
        Self {
            sun: hour.sun,
            light: Light {
                sunlit: scaled(mix(light.sunlit, soft, front.flat), front.dim),
                shade: scaled(mix(light.shade, soft, front.flat), front.dim),
                rim: scaled(light.rim, 1.0 - front.flat),
                haze: mix(light.haze, grey(front.haze), front.sky_take),
                horizon_glow: mix(light.horizon_glow, grey(front.sky_horizon), front.sky_take),
                ..*light
            },
            cloud: mix(hour.cloud, grey(front.cloud), front.sky_take),
            cloud_shadow: front.cloud_shadow,
            rain: front.rain,
            fog_start_m: front.fog_start_m,
            veil: front.veil,
            stars: hour.stars && front.veil == 0.0,
            sign_glow: hour.sign_glow.max(front.sign_glow),
            lamps: hour.lamps,
            sky_top: mix(hour.sky_top, grey(front.sky_top), front.sky_take),
            sky_horizon: mix(hour.sky_horizon, grey(front.sky_horizon), front.sky_take),
            sky_take: 1.0 - (1.0 - hour.sky_take) * (1.0 - front.sky_take),
            fog: front.fog.max(1.0),
        }
    }

    /// A biome's `sky` as this atmosphere paints it. Its horizon's mountains
    /// stay as they stand.
    pub fn sky(&self, sky: Sky) -> Sky {
        Sky {
            top: mix(sky.top, self.sky_top, self.sky_take),
            horizon: mix(sky.horizon, self.sky_horizon, self.sky_take),
            fog_density: sky.fog_density * self.fog,
            ..sky
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMES: [TimeOfDay; 4] = [
        TimeOfDay::Morning,
        TimeOfDay::Day,
        TimeOfDay::Evening,
        TimeOfDay::Night,
    ];
    const WEATHERS: [Weather; 3] = [Weather::Clear, Weather::Overcast, Weather::Rain];

    fn luma(c: Rgb) -> f32 {
        0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
    }

    #[test]
    fn should_leave_a_clear_day_exactly_as_the_world_was_painted_before() {
        let a = Atmosphere::of(TimeOfDay::Day, Weather::Clear);
        assert_eq!(a.light, palette::LIGHT);
        assert_eq!(a.sun, [-0.45, 0.85, 0.40]);
        assert_eq!(a.cloud, palette::BASE.cloud);
        assert_eq!(a.cloud_shadow, 0.6);
        assert_eq!(a.rain, 0.0);
        assert_eq!(a.fog_start_m, crate::data::biome::FOG_START_M);
        assert_eq!(a.veil, 0.0);
        assert_eq!(a.sign_glow, 0.0);
        assert_eq!(a.lamps, 0.0);
        let sky = Sky::default();
        assert_eq!(a.sky(sky), sky);
    }

    #[test]
    fn should_keep_the_sun_above_the_land_at_every_hour() {
        for t in TIMES {
            assert!(t.hour().sun[1] > 0.0, "{t:?}");
        }
    }

    #[test]
    fn should_never_thin_the_haze_that_hides_the_world_s_edge() {
        let sky = Sky::default();
        for t in TIMES {
            for w in WEATHERS {
                assert!(Atmosphere::of(t, w).sky(sky).fog_density >= sky.fog_density);
            }
        }
    }

    #[test]
    fn should_take_the_direct_sun_away_under_rain() {
        for t in TIMES {
            let clear = Atmosphere::of(t, Weather::Clear).light;
            let rain = Atmosphere::of(t, Weather::Rain).light;
            let gap = |l: &Light| luma(l.sunlit) - luma(l.shade);
            assert!(gap(&rain) < 0.15 * gap(&clear), "{t:?}");
            assert!(luma(rain.sunlit) < luma(clear.sunlit), "{t:?}");
        }
    }

    #[test]
    fn should_make_rain_fall_only_in_the_rain() {
        for t in TIMES {
            for w in WEATHERS {
                assert_eq!(Atmosphere::of(t, w).rain > 0.0, w == Weather::Rain);
            }
        }
    }

    #[test]
    fn should_show_the_moon_and_stars_only_on_a_clear_night() {
        for t in TIMES {
            for w in WEATHERS {
                let wanted = t == TimeOfDay::Night && w == Weather::Clear;
                assert_eq!(Atmosphere::of(t, w).stars, wanted, "{t:?} {w:?}");
            }
        }
    }

    #[test]
    fn should_stand_the_moon_where_the_rider_can_see_it() {
        let [x, y, z] = palette::HOUR_NIGHT.sun;
        let degrees = (y / (x * x + y * y + z * z).sqrt()).asin().to_degrees();
        // Clear of the tallest horizon's usual height, inside the view's top.
        assert!((18.0..=32.0).contains(&degrees), "{degrees}°");
    }

    #[test]
    fn should_light_cue_signs_most_at_night_and_never_lose_it_to_the_weather() {
        for w in WEATHERS {
            assert!(
                Atmosphere::of(TimeOfDay::Night, w).sign_glow >= 0.8,
                "{w:?}"
            );
        }
        let rain = Atmosphere::of(TimeOfDay::Day, Weather::Rain).sign_glow;
        assert!(rain > 0.0 && rain < 0.8, "{rain}");
    }

    #[test]
    fn should_light_the_bike_at_night_in_any_weather_and_only_at_night() {
        for w in WEATHERS {
            for t in TIMES {
                let lamps = Atmosphere::of(t, w).lamps;
                let want = if t == TimeOfDay::Night { 1.0 } else { 0.0 };
                assert_eq!(lamps, want, "{t:?} {w:?}");
            }
        }
    }

    #[test]
    fn should_keep_a_cloudy_night_blue_not_brown() {
        for w in [Weather::Overcast, Weather::Rain] {
            let sky = Atmosphere::of(TimeOfDay::Night, w).sky(Sky::default());
            assert!(
                sky.horizon[2] > sky.horizon[0] * 1.5,
                "{w:?} {:?}",
                sky.horizon
            );
            assert!(sky.top[2] > sky.top[0] * 1.5, "{w:?} {:?}", sky.top);
        }
    }

    #[test]
    fn should_store_every_choice_under_a_key_it_reads_back() {
        for t in TimeOfDay::CHOICES {
            assert_eq!(TimeOfDay::from_key(t.key()), Some(t));
        }
        for w in Weather::CHOICES {
            assert_eq!(Weather::from_key(w.key()), Some(w));
        }
    }

    #[test]
    fn should_read_missing_or_unknown_stored_conditions_as_a_clear_day() {
        let clear_day = Conditions {
            time: TimeOfDay::Day,
            weather: Weather::Clear,
        };
        assert_eq!(Conditions::default(), clear_day);
        assert_eq!(Conditions::from_keys(None, None), clear_day);
        // Mist was removed; a stored value of it must not fail a route.
        assert_eq!(Conditions::from_keys(Some("noon"), Some("mist")), clear_day);
        assert_eq!(
            Conditions::from_keys(Some("night"), Some("rain")),
            Conditions {
                time: TimeOfDay::Night,
                weather: Weather::Rain,
            }
        );
    }

    #[test]
    fn should_read_only_known_keys() {
        assert_eq!(TimeOfDay::from_key("night"), Some(TimeOfDay::Night));
        assert_eq!(TimeOfDay::from_key("noon"), None);
        assert_eq!(Weather::from_key("rain"), Some(Weather::Rain));
        assert_eq!(Weather::from_key("mist"), None);
        assert_eq!(Weather::from_key(""), None);
    }
}
