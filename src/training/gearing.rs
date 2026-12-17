//! Virtual gears for the trainer's single cog.
//!
//! The D500 has one Zwift Cog, so its pedals always turn the same wheel. A gear is emulated by
//! scaling what the trainer is told about the road: in a gear `k` times the reference one, the
//! rider's wheel runs `k` times faster than the trainer's, so the trainer must resist at its own
//! speed `v` as the road would at `k·v`, with the force scaled by `k` so that the power is the
//! same (`F_trainer·v = F(k·v)·k·v`). That makes grade and rolling resistance scale with `k` and
//! wind resistance with `k³` — see `training::route_engine::sim_parameters`.
//!
//! No GTK in here (CLAUDE.md §2.6): the keyboard, clicker and Di2 buttons all end in
//! [`Gearing::shift_up`] and [`Gearing::shift_down`].

/// Largest gear factor that still fits the trainer's fields: wind resistance (0.195·k³) tops out
/// at the uint8 ceiling of 2.55 kg/m at k = 2.36.
pub const MAX_GEAR_FACTOR: f32 = 2.355;

/// Smallest gear factor. Below this the road would feel like ice rather than an easy gear.
pub const MIN_GEAR_FACTOR: f32 = 0.4;

/// A chainring and a cassette, with one gear that counts as the trainer's own feel (k = 1).
#[derive(Debug, Clone, PartialEq)]
pub struct Gearing {
    chainring: u8,
    /// Cog sizes from the easiest gear (largest cog) to the hardest.
    cogs: &'static [u8],
    /// The cog whose gear is k = 1.
    reference: usize,
    /// The gear in use, an index into `cogs`.
    index: usize,
}

/// A 12-speed road cassette: 11-12-13-14-15-17-19-21-24-27-30-34, easiest first.
const ROAD_COGS: [u8; 12] = [34, 30, 27, 24, 21, 19, 17, 15, 14, 13, 12, 11];

impl Gearing {
    /// A 50-tooth ring on the 11–34 cassette, starting in the reference gear (the 17).
    pub fn road() -> Self {
        let reference = 6;
        Self {
            chainring: 50,
            cogs: &ROAD_COGS,
            reference,
            index: reference,
        }
    }

    /// Number of gears.
    pub fn gear_count(&self) -> usize {
        self.cogs.len()
    }

    /// The gear in use, counted from 1 for the easiest.
    pub fn gear_number(&self) -> usize {
        self.index + 1
    }

    /// The cog in use, in teeth.
    pub fn cog(&self) -> u8 {
        self.cogs[self.index]
    }

    /// The chainring, in teeth.
    pub fn chainring(&self) -> u8 {
        self.chainring
    }

    /// Shift to the next harder gear. Returns false, and changes nothing, on the hardest.
    pub fn shift_up(&mut self) -> bool {
        if self.index + 1 < self.cogs.len() {
            self.index += 1;
            true
        } else {
            false
        }
    }

    /// Shift to the next easier gear. Returns false, and changes nothing, on the easiest.
    pub fn shift_down(&mut self) -> bool {
        if self.index > 0 {
            self.index -= 1;
            true
        } else {
            false
        }
    }

    /// How much faster than the reference gear the wheel turns in this one.
    pub fn factor(&self) -> f32 {
        // The chainring is the same in both ratios and cancels, so the factor is exact.
        self.cogs[self.reference] as f32 / self.cogs[self.index] as f32
    }
}

impl Default for Gearing {
    fn default() -> Self {
        Self::road()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_start_in_the_reference_gear_with_a_factor_of_exactly_one() {
        let g = Gearing::road();
        assert_eq!(g.cog(), 17);
        assert_eq!(g.gear_number(), 7);
        assert_eq!(g.factor(), 1.0);
    }

    #[test]
    fn should_stop_at_the_hardest_gear() {
        let mut g = Gearing::road();
        let mut shifts = 0;
        while g.shift_up() {
            shifts += 1;
        }
        assert_eq!(shifts, 5); // 17 → 15, 14, 13, 12, 11
        assert_eq!(g.cog(), 11);
        assert!(!g.shift_up());
        assert_eq!(g.gear_number(), g.gear_count());
    }

    #[test]
    fn should_stop_at_the_easiest_gear() {
        let mut g = Gearing::road();
        let mut shifts = 0;
        while g.shift_down() {
            shifts += 1;
        }
        assert_eq!(shifts, 6); // 17 → 19, 21, 24, 27, 30, 34
        assert_eq!(g.cog(), 34);
        assert!(!g.shift_down());
        assert_eq!(g.gear_number(), 1);
    }

    #[test]
    fn should_make_every_shift_up_a_harder_gear() {
        let mut g = Gearing::road();
        let mut last = g.factor();
        while g.shift_up() {
            assert!(g.factor() > last, "cog {} is not harder", g.cog());
            last = g.factor();
        }
    }

    #[test]
    fn should_keep_every_gear_inside_the_range_the_trainer_can_be_told() {
        let mut g = Gearing::road();
        while g.shift_down() {}
        loop {
            let k = g.factor();
            assert!(
                (MIN_GEAR_FACTOR..=MAX_GEAR_FACTOR).contains(&k),
                "cog {} gives k = {k}",
                g.cog()
            );
            if !g.shift_up() {
                break;
            }
        }
    }

    #[test]
    fn should_give_the_ratio_of_the_two_gears_as_the_factor() {
        let mut g = Gearing::road();
        while g.cog() != 11 {
            g.shift_up();
        }
        // 50/11 against 50/17.
        assert_eq!(g.factor(), 17.0 / 11.0);
    }
}
