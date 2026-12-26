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
pub const CHAINRING_TEETH: std::ops::RangeInclusive<u8> = 20..=70;
pub const COG_TEETH: std::ops::RangeInclusive<u8> = 9..=52;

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

/// A 12-speed road cassette: 11-12-13-14-15-16-17-19-21-24-27-30, easiest first.
const ROAD_COGS_11_30: [u8; 12] = [30, 27, 24, 21, 19, 17, 16, 15, 14, 13, 12, 11];

impl Gearing {
    /// A 50-tooth ring on the 11–34 cassette, starting in the reference gear (the 17): the
    /// drivetrain the tests of the shifting itself are written against.
    #[cfg(test)]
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

/// The Shimano Ultegra CS-R8100 cassettes, which Shimano publishes in two sizes. Cog sizes are
/// from Shimano's own parts list (EV-CS-R8100), easiest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cassette {
    /// 11-12-13-14-15-17-19-21-24-27-30-34.
    Road11To34,
    /// 11-12-13-14-15-16-17-19-21-24-27-30.
    Road11To30,
}

impl Cassette {
    /// Every cassette the rider can pick, widest first.
    pub const CHOICES: [Cassette; 2] = [Cassette::Road11To34, Cassette::Road11To30];

    /// The cogs, from the largest (easiest) to the smallest.
    pub fn cogs(self) -> &'static [u8] {
        match self {
            Cassette::Road11To34 => &ROAD_COGS,
            Cassette::Road11To30 => &ROAD_COGS_11_30,
        }
    }

    /// The name stored in the settings table.
    pub fn key(self) -> &'static str {
        match self {
            Cassette::Road11To34 => "11-34",
            Cassette::Road11To30 => "11-30",
        }
    }

    /// The choice stored as `key`; `None` for anything else, since the database is read, not
    /// trusted.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::CHOICES.into_iter().find(|c| c.key() == key)
    }

    /// The name the rider sees.
    pub fn label(self) -> &'static str {
        match self {
            Cassette::Road11To34 => "11–34 (Ultegra CS-R8100)",
            Cassette::Road11To30 => "11–30 (Ultegra CS-R8100)",
        }
    }
}

/// The rider's drivetrain as stored: one chainring, a cassette, and the cog that is the
/// trainer's own (k = 1).
///
/// The chainring is the one ridden. The front is shifted on the bike, never by the app, and the
/// trainer feels a front shift through its own wheel speed (`docs/decisions/hardware.md`), so
/// the chainring only names the gear on the HUD. The reference cog is the trainer's own cog:
/// a Zwift Cog has 14 teeth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drivetrain {
    /// The chainring in use, in teeth.
    pub chainring: u8,
    pub cassette: Cassette,
    /// The cog whose gear is k = 1, in teeth. It must be on the cassette.
    pub reference_cog: u8,
}

impl Default for Drivetrain {
    /// The rider's bike (2026-12-19): the 36-tooth small ring (the rider's crankset has a
    /// 50-tooth big ring), an 11–34 cassette, and the 14-tooth Zwift Cog.
    fn default() -> Self {
        Self {
            chainring: 36,
            cassette: Cassette::Road11To34,
            reference_cog: 14,
        }
    }
}

impl Drivetrain {
    /// The gears this drivetrain gives, starting in the reference gear.
    ///
    /// # Errors
    ///
    /// As [`Gearing::new`].
    pub fn gearing(&self) -> Result<Gearing, DrivetrainError> {
        Gearing::new(self.chainring, self.cassette.cogs(), self.reference_cog)
    }

    /// Read a drivetrain from the three stored strings. Anything unset, unreadable or not a
    /// drivetrain the trainer can be told about reads as the default, whole: a half-valid
    /// drivetrain is never mixed with the default's other parts.
    pub fn from_stored(
        chainring: Option<&str>,
        cassette: Option<&str>,
        reference_cog: Option<&str>,
    ) -> Self {
        let d = Self::default();
        let read = Self {
            chainring: chainring
                .and_then(|v| v.parse().ok())
                .unwrap_or(d.chainring),
            cassette: cassette.and_then(Cassette::from_key).unwrap_or(d.cassette),
            reference_cog: reference_cog
                .and_then(|v| v.parse().ok())
                .unwrap_or(d.reference_cog),
        };
        if read.gearing().is_ok() {
            read
        } else {
            d
        }
    }
}

impl Default for Gearing {
    /// The gears of the rider's own bike: [`Drivetrain::default`].
    fn default() -> Self {
        Drivetrain::default()
            .gearing()
            // Checked by `should_ride_the_default_drivetrain_in_the_trainer_s_own_14`.
            .expect("the default drivetrain is valid")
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
    fn should_give_the_cogs_of_each_cassette_as_shimano_lists_them() {
        assert_eq!(
            Cassette::Road11To34.cogs(),
            [34, 30, 27, 24, 21, 19, 17, 15, 14, 13, 12, 11]
        );
        assert_eq!(
            Cassette::Road11To30.cogs(),
            [30, 27, 24, 21, 19, 17, 16, 15, 14, 13, 12, 11]
        );
    }

    #[test]
    fn should_round_trip_every_cassette_through_its_key_and_refuse_any_other() {
        for c in Cassette::CHOICES {
            assert_eq!(Cassette::from_key(c.key()), Some(c));
        }
        for bad in ["", "11-28", "11–34", " 11-34", "11-34 ", "11-34\0"] {
            assert_eq!(Cassette::from_key(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn should_ride_the_default_drivetrain_in_the_trainer_s_own_14() {
        let g = Drivetrain::default().gearing().unwrap();
        assert_eq!(g.chainring(), 36);
        assert_eq!(g.cog(), 14);
        assert_eq!(g.gear_number(), 9);
        assert_eq!(g.gear_count(), 12);
        assert_eq!(g.factor(), 1.0);
    }

    #[test]
    fn should_gear_a_default_ride_with_the_default_drivetrain() {
        assert_eq!(Gearing::default(), Drivetrain::default().gearing().unwrap());
    }

    #[test]
    fn should_keep_every_gear_of_the_default_drivetrain_inside_the_trainer_range() {
        // 14 against the 34 is 0.4118, just over MIN_GEAR_FACTOR: the easiest gear.
        let mut g = Drivetrain::default().gearing().unwrap();
        while g.shift_down() {}
        assert_eq!(g.cog(), 34);
        assert_eq!(g.factor(), 14.0 / 34.0);
        assert!(g.factor() >= MIN_GEAR_FACTOR);
        while g.shift_up() {}
        assert_eq!(g.factor(), 14.0 / 11.0);
        assert!(g.factor() <= MAX_GEAR_FACTOR);
    }

    #[test]
    fn should_make_every_cassette_workable_with_the_zwift_cog() {
        for cassette in Cassette::CHOICES {
            let d = Drivetrain {
                cassette,
                ..Drivetrain::default()
            };
            assert!(d.gearing().is_ok(), "{cassette:?}");
        }
    }

    #[test]
    fn should_read_nothing_stored_as_the_default() {
        assert_eq!(
            Drivetrain::from_stored(None, None, None),
            Drivetrain::default()
        );
    }

    #[test]
    fn should_read_a_stored_drivetrain_back() {
        assert_eq!(
            Drivetrain::from_stored(Some("50"), Some("11-30"), Some("16")),
            Drivetrain {
                chainring: 50,
                cassette: Cassette::Road11To30,
                reference_cog: 16,
            }
        );
    }

    #[test]
    fn should_read_garbage_as_the_default_for_that_part_only() {
        let d = Drivetrain::default();
        assert_eq!(
            Drivetrain::from_stored(Some("fifty"), Some("11-30"), Some("14")),
            Drivetrain {
                chainring: d.chainring,
                cassette: Cassette::Road11To30,
                reference_cog: 14,
            }
        );
        assert_eq!(
            Drivetrain::from_stored(Some("-1"), None, Some("")).chainring,
            d.chainring
        );
        assert_eq!(
            Drivetrain::from_stored(Some("256"), None, None).chainring,
            d.chainring
        );
    }

    #[test]
    fn should_read_a_drivetrain_the_trainer_cannot_take_as_the_whole_default() {
        // A 34-tooth reference on the 11–34 makes the 11 a factor of 3.09: over the ceiling.
        assert_eq!(
            Drivetrain::from_stored(Some("50"), Some("11-34"), Some("34")),
            Drivetrain::default()
        );
        // A reference that is not on the cassette: the 16 is only on the 11–30.
        assert_eq!(
            Drivetrain::from_stored(Some("50"), Some("11-34"), Some("16")),
            Drivetrain::default()
        );
        // A chainring no bicycle has.
        assert_eq!(
            Drivetrain::from_stored(Some("5"), Some("11-30"), Some("14")),
            Drivetrain::default()
        );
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
