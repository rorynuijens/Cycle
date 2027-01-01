//! Trainer-specific code.
//!
//! Every Bluetooth trainer is read as the FTMS standard describes, and its readings are
//! passed on as they are. A model that needs correcting gets its own module here and a
//! [`TrainerModel`] variant that picks it by the name the trainer announces.

use std::time::Instant;

use crate::devices::ftms::IndoorBikeData;

pub mod d500;

/// Which rules a Bluetooth trainer's readings go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainerModel {
    /// Any FTMS trainer without a module of its own.
    Standard,
    /// Van Rysel D500, see [`d500`].
    D500,
}

impl TrainerModel {
    /// The model behind an announced Bluetooth `name`, such as `D500V2-7704`.
    /// A trainer with no name, or an unknown one, is [`TrainerModel::Standard`].
    pub fn from_name(name: Option<&str>) -> Self {
        let is_d500 = name
            .and_then(|n| n.get(..4))
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("D500"));
        if is_d500 {
            Self::D500
        } else {
            Self::Standard
        }
    }
}

/// Power and cadence of one packet, made fit to record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrainerEffort {
    pub power_watts: Option<u32>,
    pub cadence_rpm: Option<u32>,
    /// The flywheel is spinning down by itself, whatever the trainer reported.
    pub spinning_down: bool,
}

/// The rules of one [`TrainerModel`], for one connection.
#[derive(Debug)]
pub enum EffortFilter {
    Standard,
    D500(d500::EffortFilter),
}

impl EffortFilter {
    /// A fresh filter for a connection to a `model` trainer.
    pub fn new(model: TrainerModel) -> Self {
        match model {
            TrainerModel::Standard => Self::Standard,
            TrainerModel::D500 => Self::D500(d500::EffortFilter::default()),
        }
    }

    /// The effort to pass on for one packet arriving at `now`. `cadence` is what has been
    /// learnt about a D500, and is left untouched for any other trainer.
    pub fn update(
        &mut self,
        data: &IndoorBikeData,
        cadence: &mut d500::TrainerCadence,
        now: Instant,
    ) -> TrainerEffort {
        match self {
            Self::Standard => TrainerEffort {
                power_watts: data.power_watts,
                cadence_rpm: data.cadence_rpm,
                spinning_down: false,
            },
            Self::D500(filter) => filter.update(data, cadence, now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn should_pick_the_d500_by_the_name_it_announces() {
        for name in ["D500V2-7704", "D500-1", "d500v2", "D500"] {
            assert_eq!(
                TrainerModel::from_name(Some(name)),
                TrainerModel::D500,
                "{name}"
            );
        }
    }

    #[test]
    fn should_treat_any_other_name_as_a_standard_trainer() {
        // "D50é" has a multi-byte character across the fourth byte.
        for name in ["", "D50", "D501", "KICKR 500", "My D500", "D50é", "Unknown"] {
            assert_eq!(
                TrainerModel::from_name(Some(name)),
                TrainerModel::Standard,
                "{name}"
            );
        }
        assert_eq!(TrainerModel::from_name(None), TrainerModel::Standard);
    }

    #[test]
    fn should_pass_a_standard_trainers_readings_through_unchanged() {
        // Each of the D500 rules would change some of this: a cadence that does not
        // follow speed, 0 rpm held with power, and a slowing flywheel at low power.
        let mut rows = vec![(90, 200, 30.0); 30];
        rows.extend([(70, 200, 30.0); 5]);
        rows.extend([(0, 40, 30.0); 5]);
        rows.extend((0..10).map(|i| (60, 30, 30.0 - i as f32)));

        let mut filter = EffortFilter::new(TrainerModel::Standard);
        let mut cadence = d500::TrainerCadence::default();
        let start = Instant::now();
        for (i, (rpm, power, speed)) in rows.into_iter().enumerate() {
            let data = IndoorBikeData {
                cadence_rpm: Some(rpm),
                power_watts: Some(power),
                speed_kmh: Some(speed),
                ..Default::default()
            };
            let out = filter.update(&data, &mut cadence, start + Duration::from_secs(i as u64));
            assert_eq!(
                out,
                TrainerEffort {
                    power_watts: Some(power),
                    cadence_rpm: Some(rpm),
                    spinning_down: false,
                },
                "packet {i}"
            );
        }
    }
}
