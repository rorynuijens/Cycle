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

/// Fewest and most gears a cassette may have.
const MIN_GEARS: usize = 2;
const MAX_GEARS: usize = 13;

/// Teeth a chainring or a cog may have. Wide enough for every road, gravel and track drivetrain,
/// tight enough that a typo (a cog of 0, a ring of 255) is refused instead of ridden.
const CHAINRING_TEETH: std::ops::RangeInclusive<u8> = 20..=70;
const COG_TEETH: std::ops::RangeInclusive<u8> = 9..=52;

/// Why a drivetrain was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrivetrainError {
    /// The chainring has a tooth count no bicycle has.
    ChainringOutOfRange(u8),
    /// The cassette has fewer than two gears or more than thirteen.
    GearCountOutOfRange(usize),
    /// A cog has a tooth count no cassette has.
    CogOutOfRange(u8),
    /// The cogs are not listed from the largest to the smallest, each different.
    CogsNotDescending,
    /// The reference gear is not a cog on the cassette.
    ReferenceNotOnCassette(u8),
    /// A gear would need a trainer setting outside what the trainer's fields can carry.
    GearOutsideTrainerRange(u8),
}

impl std::fmt::Display for DrivetrainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ChainringOutOfRange(n) => write!(f, "A chainring of {n} teeth is not possible"),
            Self::GearCountOutOfRange(n) => write!(f, "A cassette of {n} gears is not possible"),
            Self::CogOutOfRange(n) => write!(f, "A cog of {n} teeth is not possible"),
            Self::CogsNotDescending => write!(f, "List the cogs from the largest to the smallest"),
            Self::ReferenceNotOnCassette(n) => {
                write!(f, "The reference cog {n} is not on the cassette")
            }
            Self::GearOutsideTrainerRange(n) => {
                write!(
                    f,
                    "The {n}-tooth cog is too far from the reference gear for the trainer"
                )
            }
        }
    }
}

impl std::error::Error for DrivetrainError {}

/// A chainring and a cassette, with one gear that counts as the trainer's own feel (k = 1).
#[derive(Debug, Clone, PartialEq)]
pub struct Gearing {
    chainring: u8,
    /// Cog sizes from the easiest gear (largest cog) to the hardest.
    cogs: Vec<u8>,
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
        Self::new(50, &ROAD_COGS, 17).expect("the road drivetrain is valid")
    }

    /// A drivetrain of one chainring and a cassette, starting in the reference gear.
    ///
    /// `cogs` run from the largest (easiest) to the smallest. `reference_cog` is the cog whose
    /// gear the trainer's own feel stands for (k = 1).
    ///
    /// # Errors
    ///
    /// Refuses a drivetrain no bicycle has, and one with a gear the trainer cannot be told about:
    /// every gear's factor must stay within [`MIN_GEAR_FACTOR`]..=[`MAX_GEAR_FACTOR`].
    pub fn new(chainring: u8, cogs: &[u8], reference_cog: u8) -> Result<Self, DrivetrainError> {
        if !CHAINRING_TEETH.contains(&chainring) {
            return Err(DrivetrainError::ChainringOutOfRange(chainring));
        }
        if !(MIN_GEARS..=MAX_GEARS).contains(&cogs.len()) {
            return Err(DrivetrainError::GearCountOutOfRange(cogs.len()));
        }
        if let Some(&bad) = cogs.iter().find(|c| !COG_TEETH.contains(c)) {
            return Err(DrivetrainError::CogOutOfRange(bad));
        }
        if cogs.windows(2).any(|w| w[0] <= w[1]) {
            return Err(DrivetrainError::CogsNotDescending);
        }
        let Some(reference) = cogs.iter().position(|&c| c == reference_cog) else {
            return Err(DrivetrainError::ReferenceNotOnCassette(reference_cog));
        };
        for &cog in cogs {
            let k = reference_cog as f32 / cog as f32;
            if !(MIN_GEAR_FACTOR..=MAX_GEAR_FACTOR).contains(&k) {
                return Err(DrivetrainError::GearOutsideTrainerRange(cog));
            }
        }
        Ok(Self {
            chainring,
            cogs: cogs.to_vec(),
            reference,
            index: reference,
        })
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
    fn should_refuse_a_chainring_no_bicycle_has_at_both_edges() {
        let cogs = [34, 30, 27, 24, 21, 19, 17, 15, 14, 13, 12, 11];
        assert_eq!(
            Gearing::new(19, &cogs, 17),
            Err(DrivetrainError::ChainringOutOfRange(19))
        );
        assert_eq!(
            Gearing::new(71, &cogs, 17),
            Err(DrivetrainError::ChainringOutOfRange(71))
        );
        assert!(Gearing::new(20, &cogs, 17).is_ok());
        assert!(Gearing::new(70, &cogs, 17).is_ok());
    }

    #[test]
    fn should_refuse_a_cassette_of_the_wrong_size() {
        assert_eq!(
            Gearing::new(50, &[], 17),
            Err(DrivetrainError::GearCountOutOfRange(0))
        );
        assert_eq!(
            Gearing::new(50, &[17], 17),
            Err(DrivetrainError::GearCountOutOfRange(1))
        );
        let fourteen = [40, 36, 32, 28, 25, 22, 20, 18, 16, 15, 14, 13, 12, 11];
        assert_eq!(
            Gearing::new(50, &fourteen, 18),
            Err(DrivetrainError::GearCountOutOfRange(14))
        );
        assert!(Gearing::new(50, &[17, 15], 17).is_ok());
    }

    #[test]
    fn should_refuse_cogs_out_of_order_or_repeated() {
        assert_eq!(
            Gearing::new(50, &[11, 17], 17),
            Err(DrivetrainError::CogsNotDescending)
        );
        assert_eq!(
            Gearing::new(50, &[17, 17, 15], 17),
            Err(DrivetrainError::CogsNotDescending)
        );
    }

    #[test]
    fn should_refuse_a_cog_no_cassette_has() {
        assert_eq!(
            Gearing::new(50, &[17, 8], 17),
            Err(DrivetrainError::CogOutOfRange(8))
        );
        assert_eq!(
            Gearing::new(50, &[53, 17], 17),
            Err(DrivetrainError::CogOutOfRange(53))
        );
    }

    #[test]
    fn should_refuse_a_reference_that_is_not_on_the_cassette() {
        assert_eq!(
            Gearing::new(50, &[34, 17, 11], 16),
            Err(DrivetrainError::ReferenceNotOnCassette(16))
        );
    }

    #[test]
    fn should_refuse_a_gear_the_trainer_cannot_be_told_about() {
        // 11 against a reference of 34 is k = 34/11 = 3.09, over MAX_GEAR_FACTOR.
        assert_eq!(
            Gearing::new(50, &[34, 11], 34),
            Err(DrivetrainError::GearOutsideTrainerRange(11))
        );
        // 34 against a reference of 11 is k = 0.32, under MIN_GEAR_FACTOR.
        assert_eq!(
            Gearing::new(50, &[34, 11], 11),
            Err(DrivetrainError::GearOutsideTrainerRange(34))
        );
    }

    #[test]
    fn should_accept_the_nearest_gear_inside_the_trainer_ceiling() {
        // Whole teeth cannot land on 2.355 itself: 47/20 = 2.35 is the nearest ratio inside
        // the ceiling and 52/22 = 2.364 the nearest outside it.
        assert!(Gearing::new(50, &[47, 20], 20).is_ok());
        assert_eq!(
            Gearing::new(50, &[52, 22], 52),
            Err(DrivetrainError::GearOutsideTrainerRange(22))
        );
    }

    #[test]
    fn should_start_a_new_drivetrain_in_its_reference_gear() {
        let g = Gearing::new(46, &[32, 28, 25, 22, 19, 17, 15, 13, 11], 19).unwrap();
        assert_eq!(g.chainring(), 46);
        assert_eq!(g.cog(), 19);
        assert_eq!(g.gear_number(), 5);
        assert_eq!(g.gear_count(), 9);
        assert_eq!(g.factor(), 1.0);
    }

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
