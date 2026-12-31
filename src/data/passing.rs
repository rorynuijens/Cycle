//! How an animal by the road sounds from the bike: quieter the further off it
//! is, from its own side, and higher as it nears than as it falls behind.
//!
//! Pure arithmetic: `encounters` says where the animal is, the audio module
//! plays what this works out.

/// How strong the Doppler shift is against the real thing: 1 is real physics,
/// barely heard at riding speed. The rider chose three times that by ear.
pub const DOPPLER_SCALE: f32 = 3.0;
/// The speed of sound, in m/s.
const SOUND_MS: f32 = 343.0;
/// Nothing nears or leaves faster than this, in m/s: more is an animal that
/// was put somewhere else, not one that moved.
const MAX_CLOSING_MS: f32 = 40.0;
/// How fast loudness falls with distance: 1 is open air, and leaves an animal
/// in the next field unheard under the wind.
const FALL_OFF: f32 = 0.7;
/// Not heard at all from here on, in metres; it fades over the last half.
const SILENT_M: f32 = 300.0;
/// Closer than this, in metres, a sound moves over the rider's head rather
/// than jumping from ear to ear.
const OVERHEAD_M: f32 = 4.0;
/// Never wholly in one ear.
const WIDEST_PAN: f32 = 0.85;
/// Two looks further apart than this, in seconds, say nothing about speed.
const STALE_S: f32 = 0.5;

/// Where the rider is, in scene space, and which way they face, in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listener {
    pub pos: [f32; 3],
    pub yaw: f32,
}

/// How a sound is heard now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hearing {
    /// From 0 to 1.
    pub gain: f32,
    /// From -1 (left) to 1 (right).
    pub pan: f32,
    /// How fast it plays: above 1 is higher.
    pub rate: f32,
}

/// Follows one animal at a time, to know how fast it nears.
#[derive(Debug, Clone, Copy)]
pub struct Ear {
    doppler: f32,
    /// Which animal, how far off it was, and when, in µs.
    last: Option<(u32, f32, i64)>,
}

impl Ear {
    /// An ear with the Doppler shift at `doppler` times the real one.
    pub fn new(doppler: f32) -> Self {
        Self {
            doppler,
            last: None,
        }
    }

    /// How animal number `id` at `source` sounds at `now_us`. It is at full
    /// loudness within `near_m`.
    pub fn listen(
        &mut self,
        id: u32,
        source: [f32; 3],
        near_m: f32,
        from: &Listener,
        now_us: i64,
    ) -> Hearing {
        let to: [f32; 3] = std::array::from_fn(|i| source[i] - from.pos[i]);
        let off = to.iter().map(|d| d * d).sum::<f32>().sqrt();
        if !(off.is_finite() && from.yaw.is_finite()) {
            self.last = None;
            return Hearing {
                gain: 0.0,
                pan: 0.0,
                rate: 1.0,
            };
        }
        let closing = match self.last {
            Some((was, before, at)) if was == id && now_us > at => {
                let dt = (now_us - at) as f32 / 1e6;
                if dt < STALE_S {
                    ((before - off) / dt).clamp(-MAX_CLOSING_MS, MAX_CLOSING_MS)
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        self.last = Some((id, off, now_us));
        let near = if near_m.is_finite() {
            near_m.clamp(1.0, SILENT_M)
        } else {
            1.0
        };
        let fade = ((SILENT_M - off) / (SILENT_M / 2.0)).clamp(0.0, 1.0);
        // Right of the way they face: (cos, sin) turned a quarter to the right.
        let right = to[2] * from.yaw.cos() - to[0] * from.yaw.sin();
        Hearing {
            gain: (near / off.max(near)).powf(FALL_OFF) * fade,
            pan: WIDEST_PAN * (right / off.max(OVERHEAD_M)).clamp(-1.0, 1.0),
            rate: (SOUND_MS / (SOUND_MS - self.doppler * closing).max(1.0)).clamp(0.5, 2.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Facing north: scene x is to the right, z is behind.
    const NORTH: Listener = Listener {
        pos: [0.0; 3],
        yaw: -std::f32::consts::FRAC_PI_2,
    };

    fn once(source: [f32; 3]) -> Hearing {
        Ear::new(1.0).listen(1, source, 8.0, &NORTH, 0)
    }

    #[test]
    fn should_hear_an_animal_from_its_own_side() {
        assert!((once([20.0, 0.0, 0.0]).pan - WIDEST_PAN).abs() < 1e-5);
        assert!((once([-20.0, 0.0, 0.0]).pan + WIDEST_PAN).abs() < 1e-5);
        assert!(once([0.0, 0.0, -20.0]).pan.abs() < 1e-5);
        // Facing east, what is north is on the left.
        let east = Listener { yaw: 0.0, ..NORTH };
        let h = Ear::new(1.0).listen(1, [0.0, 0.0, -20.0], 8.0, &east, 0);
        assert!((h.pan + WIDEST_PAN).abs() < 1e-5);
    }

    #[test]
    fn should_be_full_within_its_reach_and_fall_to_nothing() {
        assert_eq!(once([8.0, 0.0, 0.0]).gain, 1.0);
        assert_eq!(once([0.0; 3]).gain, 1.0);
        assert!(once([8.5, 0.0, 0.0]).gain < 1.0);
        assert_eq!(once([SILENT_M, 0.0, 0.0]).gain, 0.0);
        let mut last = 1.0;
        for m in 9..300 {
            let g = once([m as f32, 0.0, 0.0]).gain;
            assert!(g < last, "at {m} m");
            last = g;
        }
    }

    #[test]
    fn should_shift_the_pitch_by_the_speed_it_nears_at() {
        // 10 m/s nearer over a tenth of a second, then as fast away.
        let mut ear = Ear::new(1.0);
        assert_eq!(ear.listen(1, [0.0, 0.0, -50.0], 8.0, &NORTH, 0).rate, 1.0);
        let near = ear.listen(1, [0.0, 0.0, -49.0], 8.0, &NORTH, 100_000).rate;
        assert!((near - 343.0 / 333.0).abs() < 1e-4, "{near}");
        let away = ear.listen(1, [0.0, 0.0, -50.0], 8.0, &NORTH, 200_000).rate;
        assert!((away - 343.0 / 353.0).abs() < 1e-4, "{away}");
        // Another animal starts afresh, and so does one not looked at lately.
        assert_eq!(
            ear.listen(2, [0.0, 0.0, -20.0], 8.0, &NORTH, 300_000).rate,
            1.0
        );
        assert_eq!(
            ear.listen(2, [0.0, 0.0, -10.0], 8.0, &NORTH, 900_000).rate,
            1.0
        );
        // No Doppler at all when it is turned off.
        let mut off = Ear::new(0.0);
        off.listen(1, [0.0, 0.0, -50.0], 8.0, &NORTH, 0);
        assert_eq!(
            off.listen(1, [0.0, 0.0, -49.0], 8.0, &NORTH, 100_000).rate,
            1.0
        );
    }

    #[test]
    fn should_stay_in_range_whatever_it_is_given() {
        let bad = [f32::NAN, f32::INFINITY, -1e30, 0.0, 1e30];
        for x in bad {
            for near in bad {
                for scale in bad {
                    let mut ear = Ear::new(scale);
                    for now in [0, 0, 1, i64::MAX] {
                        let h = ear.listen(1, [x, 1.0, 0.0], near, &NORTH, now);
                        assert!((0.0..=1.0).contains(&h.gain), "{h:?}");
                        assert!((-1.0..=1.0).contains(&h.pan), "{h:?}");
                        assert!((0.5..=2.0).contains(&h.rate), "{h:?}");
                    }
                }
            }
        }
    }
}
