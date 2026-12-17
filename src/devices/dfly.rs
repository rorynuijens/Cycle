//! Shimano Di2 hood buttons, over the derailleur's own Bluetooth (D-Fly).
//!
//! Read from the rider's Ultegra Di2 (`RDR8150`) on 2026-12-17, not from a spec: Shimano
//! publishes none, and the open-source notes this started from were facts to check, not code
//! to copy (`docs/ROADMAP.md`, 0.27.0).
//!
//! - The derailleur keeps a link only to a computer it is **paired** with. Unpaired, it drops
//!   the link about a second after connecting, before anything can subscribe.
//! - The buttons arrive as indications on [`DFLY_BUTTONS_UUID`], five bytes each:
//!   a message counter, then one byte for each of the four D-Fly channels.
//! - A channel byte's high nibble says what happened, its low nibble counts that channel's
//!   events and wraps from `f` to `0`: `1` or `4` a press, `2` a hold beginning, `3` still held
//!   (about once a second), `0` let go after a hold. Presses come as `1` and `4` mixed, fast
//!   or slow; what tells them apart is not known, and both are one press. A double press is two
//!   `1`s. `f0` is a channel with no event since the derailleur woke.
//! - Every message carries all four channels, so only a byte that changed is an event.
//! - **The counters outlive the link.** A reconnect starts where the last link left off, so
//!   the first message on a link can't say which of its bytes are new. It is taken as the
//!   starting point and shifts nothing, which costs the first press after a connect.
//!
//! On the rider's bike the left hood button is channel 1 and the right is channel 2. Right
//! shifts to a harder gear and left to an easier one (the rider's choice, 2026-12-17), and a
//! hold shifts once as it begins and once more for each second it is held.
//!
//! No GTK in here (CLAUDE.md §2.6).

/// The Shimano service the derailleur advertises, which marks it as a set of shifters.
pub const SHIMANO_SERVICE_UUID: &str = "000018ef-5348-494d-414e-4f5f424c4500";

/// The characteristic whose indications carry the D-Fly button state.
pub const DFLY_BUTTONS_UUID: &str = "00002ac2-5348-494d-414e-4f5f424c4500";

/// What a button press asks of the virtual gears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Harder,
    Easier,
}

/// The D-Fly channel of the left hood button, counted from 1.
const LEFT_CHANNEL: usize = 1;
/// The D-Fly channel of the right hood button, counted from 1.
const RIGHT_CHANNEL: usize = 2;

/// The button state last heard on one link. Start a new one for every connection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DflyButtons {
    /// `None` until the link's first message, which only sets this.
    last: Option<[u8; 4]>,
}

impl DflyButtons {
    /// Read one indication and return the shifts it asks for, left channel first.
    ///
    /// A packet that is too short is ignored and logged: it comes from hardware and is never
    /// trusted (CLAUDE.md §5.1). A counter that jumped means a message was missed; the event the
    /// packet does carry is still acted on once, since what was missed can't be known.
    pub fn update(&mut self, packet: &[u8]) -> Vec<Shift> {
        let Some(channels) = packet.get(1..5) else {
            tracing::warn!("D-Fly packet too short: {packet:02x?}");
            return Vec::new();
        };
        let mut now = [0u8; 4];
        now.copy_from_slice(channels);
        let Some(last) = self.last.replace(now) else {
            // Left over from an earlier link, or new: no way to tell — see the module notes.
            tracing::debug!("D-Fly: first message on this link, taken as the starting point");
            return Vec::new();
        };
        let mut shifts = Vec::new();
        for (i, &byte) in now.iter().enumerate() {
            if byte == last[i] {
                continue;
            }
            let shift = match i + 1 {
                LEFT_CHANNEL => Shift::Easier,
                RIGHT_CHANNEL => Shift::Harder,
                // Channels 3 and 4 are buttons the rider has not been given a job for.
                _ => continue,
            };
            if shifts_gear(byte) {
                shifts.push(shift);
            }
        }
        shifts
    }
}

/// Whether a channel's new byte is an event that shifts: a press (`1` or `4`), a hold
/// beginning, or a hold going on. Letting go after a hold does not, nor does anything not seen
/// on the real buttons.
fn shifts_gear(byte: u8) -> bool {
    match byte >> 4 {
        1..=4 => true,
        0 | 0xf => false,
        other => {
            tracing::warn!("D-Fly: unknown button event {other:#x}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link whose first message was `first`: what comes after it is read against that.
    fn after(first: [u8; 5]) -> DflyButtons {
        let mut buttons = DflyButtons::default();
        assert!(buttons.update(&first).is_empty());
        buttons
    }

    /// Feed the packets in order after `first`, collecting every shift.
    fn shifts_after(first: [u8; 5], packets: &[[u8; 5]]) -> Vec<Shift> {
        let mut buttons = after(first);
        packets.iter().flat_map(|p| buttons.update(p)).collect()
    }

    // Every packet below is one the rider's derailleur sent on 2026-12-17.

    #[test]
    fn should_not_shift_on_the_first_message_after_a_reconnect() {
        // The first message of the second ride: left still at 17 from the morning, right at
        // 11. Read against f0 this was one easier and one harder shift, cancelling out.
        let mut buttons = DflyButtons::default();
        assert!(buttons.update(&[0x28, 0x17, 0x11, 0xf0, 0xf0]).is_empty());
        // And it is the starting point: the next right press is one harder shift.
        assert_eq!(
            buttons.update(&[0x29, 0x17, 0x12, 0xf0, 0xf0]),
            vec![Shift::Harder]
        );
    }

    #[test]
    fn should_not_shift_on_the_first_message_of_a_fresh_link_either() {
        // This morning's first message was a real press; it is lost, as the cost of never
        // shifting on a byte left over from an earlier link.
        assert!(DflyButtons::default()
            .update(&[0x20, 0xf0, 0x11, 0xf0, 0xf0])
            .is_empty());
    }

    #[test]
    fn should_shift_harder_for_each_right_press() {
        let shifts = shifts_after(
            [0x20, 0xf0, 0x11, 0xf0, 0xf0],
            &[
                [0x21, 0xf0, 0x12, 0xf0, 0xf0],
                [0x22, 0xf0, 0x13, 0xf0, 0xf0],
            ],
        );
        assert_eq!(shifts, vec![Shift::Harder; 2]);
    }

    #[test]
    fn should_shift_easier_for_each_left_press_and_leave_the_right_alone() {
        // The right channel stays at 13 throughout: it must not shift again.
        let shifts = shifts_after(
            [0x22, 0xf0, 0x13, 0xf0, 0xf0],
            &[
                [0x23, 0x11, 0x13, 0xf0, 0xf0],
                [0x24, 0x12, 0x13, 0xf0, 0xf0],
                [0x25, 0x13, 0x13, 0xf0, 0xf0],
            ],
        );
        assert_eq!(shifts, vec![Shift::Easier; 3]);
    }

    #[test]
    fn should_shift_for_a_press_reported_as_kind_four() {
        // The fast right presses that did nothing on the second ride: all kind 4.
        let shifts = shifts_after(
            [0x26, 0x07, 0x1f, 0xf0, 0xf0],
            &[
                [0x27, 0x07, 0x40, 0xf0, 0xf0],
                [0x28, 0x07, 0x41, 0xf0, 0xf0],
                [0x29, 0x07, 0x42, 0xf0, 0xf0],
                [0x2a, 0x07, 0x43, 0xf0, 0xf0],
            ],
        );
        assert_eq!(shifts, vec![Shift::Harder; 4]);
    }

    #[test]
    fn should_shift_once_per_press_when_kinds_one_and_four_are_mixed() {
        // A fast run of right presses: 16 17 48 19 4a 1b — six presses, six gears.
        let shifts = shifts_after(
            [0x2f, 0x1a, 0x45, 0xf0, 0xf0],
            &[
                [0x20, 0x1a, 0x16, 0xf0, 0xf0],
                [0x21, 0x1a, 0x17, 0xf0, 0xf0],
                [0x22, 0x1a, 0x48, 0xf0, 0xf0],
                [0x23, 0x1a, 0x19, 0xf0, 0xf0],
                [0x24, 0x1a, 0x4a, 0xf0, 0xf0],
                [0x25, 0x1a, 0x1b, 0xf0, 0xf0],
            ],
        );
        assert_eq!(shifts, vec![Shift::Harder; 6]);
    }

    #[test]
    fn should_shift_twice_for_a_double_press() {
        // Left, double press: two kind-1 events 0.4 s apart, the counter wrapping 1f → 10.
        let shifts = shifts_after(
            [0x20, 0x1e, 0x12, 0xf0, 0xf0],
            &[
                [0x21, 0x1f, 0x12, 0xf0, 0xf0],
                [0x22, 0x10, 0x12, 0xf0, 0xf0],
            ],
        );
        assert_eq!(shifts, vec![Shift::Easier; 2]);
    }

    #[test]
    fn should_shift_once_as_a_hold_begins_and_once_a_second_but_not_on_release() {
        // Right held on the second ride: begins (28), held (39, 3a, 3b), let go (0c).
        let mut buttons = after([0x23, 0x1c, 0x17, 0xf0, 0xf0]);
        let mut shifts = Vec::new();
        for p in [
            [0x24, 0x1c, 0x28, 0xf0, 0xf0],
            [0x25, 0x1c, 0x39, 0xf0, 0xf0],
            [0x26, 0x1c, 0x3a, 0xf0, 0xf0],
            [0x27, 0x1c, 0x3b, 0xf0, 0xf0],
        ] {
            shifts.extend(buttons.update(&p));
        }
        assert_eq!(shifts, vec![Shift::Harder; 4]);
        assert!(buttons.update(&[0x28, 0x1c, 0x0c, 0xf0, 0xf0]).is_empty());
    }

    #[test]
    fn should_not_shift_when_a_packet_repeats_the_last_state() {
        let p = [0x21, 0xf0, 0x12, 0xf0, 0xf0];
        assert!(shifts_after(p, &[p]).is_empty());
    }

    #[test]
    fn should_still_act_once_when_a_message_was_missed() {
        // 11 → 13: the press counted as 12 never arrived. One shift, for the one we heard.
        let shifts = shifts_after(
            [0x20, 0xf0, 0x11, 0xf0, 0xf0],
            &[[0x22, 0xf0, 0x13, 0xf0, 0xf0]],
        );
        assert_eq!(shifts, vec![Shift::Harder]);
    }

    #[test]
    fn should_shift_both_ways_when_both_buttons_change_in_one_packet() {
        let shifts = shifts_after(
            [0x20, 0x11, 0x11, 0xf0, 0xf0],
            &[[0x21, 0x12, 0x12, 0xf0, 0xf0]],
        );
        assert_eq!(shifts, vec![Shift::Easier, Shift::Harder]);
    }

    #[test]
    fn should_ignore_channels_three_and_four() {
        let shifts = shifts_after(
            [0x20, 0xf0, 0xf0, 0xf0, 0xf0],
            &[[0x21, 0xf0, 0xf0, 0x11, 0x11]],
        );
        assert!(shifts.is_empty());
    }

    #[test]
    fn should_ignore_an_event_kind_never_seen_on_the_buttons() {
        let shifts = shifts_after(
            [0x20, 0xf0, 0x11, 0xf0, 0xf0],
            &[[0x21, 0xf0, 0x52, 0xf0, 0xf0]],
        );
        assert!(shifts.is_empty());
    }

    #[test]
    fn should_ignore_a_packet_too_short_to_carry_both_buttons() {
        let mut buttons = after([0x20, 0xf0, 0x11, 0xf0, 0xf0]);
        assert!(buttons.update(&[]).is_empty());
        assert!(buttons.update(&[0x21, 0x12]).is_empty());
        assert!(buttons.update(&[0x21, 0xf0, 0x12, 0xf0]).is_empty());
        // And nothing was half-applied: the full packet still shifts.
        assert_eq!(
            buttons.update(&[0x21, 0xf0, 0x12, 0xf0, 0xf0]),
            vec![Shift::Harder]
        );
    }

    #[test]
    fn should_not_take_a_short_first_packet_as_the_starting_point() {
        let mut buttons = DflyButtons::default();
        assert!(buttons.update(&[0x20, 0x11]).is_empty());
        // The first full message is still the starting point.
        assert!(buttons.update(&[0x21, 0xf0, 0x11, 0xf0, 0xf0]).is_empty());
    }

    #[test]
    fn should_read_a_longer_packet_by_its_first_five_bytes() {
        let shifts = shifts_after(
            [0x20, 0xf0, 0x11, 0xf0, 0xf0],
            &[[0x21, 0xf0, 0x12, 0xf0, 0xf0]],
        );
        let mut buttons = after([0x20, 0xf0, 0x11, 0xf0, 0xf0]);
        assert_eq!(
            buttons.update(&[0x21, 0xf0, 0x12, 0xf0, 0xf0, 0x51, 0x51]),
            shifts
        );
    }

    #[test]
    fn should_never_panic_on_any_packet() {
        // Every length up to 8 and a spread of bytes: hardware is untrusted (CLAUDE.md §5.1).
        let mut buttons = DflyButtons::default();
        for len in 0..=8usize {
            for seed in 0u8..=255 {
                let packet: Vec<u8> = (0..len)
                    .map(|i| seed.wrapping_mul(31).wrapping_add(i as u8))
                    .collect();
                assert!(buttons.update(&packet).len() <= 2);
            }
        }
    }
}
