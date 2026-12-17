//! ANT+ FE-C (Fitness Equipment Control) trainer support over a USB ANT stick.
//!
//! Trainers that predate Bluetooth FTMS (e.g. the original Elite Drivo) can still
//! be controlled over ANT+ using the standardised FE-C profile. This module talks
//! to a Garmin/Dynastream ANT USB stick via libusb (`rusb`), brings up an ANT+
//! slave channel paired to an FE-C trainer, parses live data, and sends ERG target
//! power.
//!
//! Architecture: `rusb` is blocking, so [`run`] executes on a dedicated `std::thread`
//! (never the GLib or tokio loops). It speaks to the rest of the app exclusively via
//! channels — readings/connection events go out on the shared [`DeviceEvent`] sender,
//! commands come in on a plain `mpsc` receiver — mirroring the BLE manager boundary
//! (see CLAUDE.md §2.3). This file imports no GTK.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use async_channel::Sender;

use crate::data::session::{LiveReadings, ReadingSource};
use crate::devices::ftms::{
    CrankCadence, MAX_PLAUSIBLE_CADENCE_RPM, MAX_PLAUSIBLE_HR_BPM, MAX_PLAUSIBLE_POWER_W,
    MAX_PLAUSIBLE_SPEED_KMH,
};
use crate::devices::manager::{DeviceEvent, DeviceType};
use crate::devices::peripheral::Transport;

/// Supported ANT USB stick USB IDs (Dynastream/Garmin).
const ANT_VID: u16 = 0x0fcf;
const ANT_PIDS: [u16; 2] = [0x1008, 0x1009]; // ANTUSB2, ANTUSB-m

/// Synthetic device address used so the ANT trainer flows through the same
/// discovery/connect pipeline as BLE devices in the Devices page.
pub const ANT_FEC_ADDRESS: &str = "ant:fec";

/// Synthetic device address for a heart rate monitor found on the ANT+ HR
/// channel, so it appears in the Devices page like any other sensor.
pub const ANT_HR_ADDRESS: &str = "ant:hr";

/// Synthetic device address for a cadence-only sensor found on the ANT+ Bike
/// Cadence channel.
pub const ANT_CADENCE_ADDRESS: &str = "ant:cadence";

/// Which ANT+ device a synthetic address refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AntDevice {
    /// FE-C trainer: connectable, and the only controllable ANT+ device.
    Trainer,
    /// Heart rate strap: broadcast-only, live whenever it is heard.
    HeartRate,
    /// Cadence-only sensor: broadcast-only, live whenever it is heard.
    Cadence,
    /// An `ant:` address this build does not recognise.
    Unknown,
}

/// Classify a device address, or `None` if it is not an ANT+ address at all and
/// belongs to the BLE path.
///
/// Routing must go by exact address and never by the `ant:` prefix. One stick
/// carries several independent devices, so treating them alike made connecting
/// the HR strap report the trainer as connected, and disconnecting the strap
/// tear the trainer down with it.
pub fn classify_address(address: &str) -> Option<AntDevice> {
    match address {
        ANT_FEC_ADDRESS => Some(AntDevice::Trainer),
        ANT_HR_ADDRESS => Some(AntDevice::HeartRate),
        ANT_CADENCE_ADDRESS => Some(AntDevice::Cadence),
        _ if address.starts_with("ant:") => Some(AntDevice::Unknown),
        _ => None,
    }
}

// ── ANT Message Protocol ─────────────────────────────────────────────────────
const ANT_SYNC: u8 = 0xA4;

const MSG_RESET_SYSTEM: u8 = 0x4A;
const MSG_SET_NETWORK_KEY: u8 = 0x46;
const MSG_UNASSIGN_CHANNEL: u8 = 0x41;
const MSG_ASSIGN_CHANNEL: u8 = 0x42;
const MSG_SET_CHANNEL_ID: u8 = 0x51;
const MSG_SET_CHANNEL_RF_FREQ: u8 = 0x45;
const MSG_SET_CHANNEL_PERIOD: u8 = 0x43;
const MSG_SET_SEARCH_TIMEOUT: u8 = 0x44;
const MSG_OPEN_CHANNEL: u8 = 0x4B;
const MSG_CLOSE_CHANNEL: u8 = 0x4C;
const MSG_BROADCAST_DATA: u8 = 0x4E;
const MSG_ACKNOWLEDGED_DATA: u8 = 0x4F;
/// The stick's channel response message — it answers commands on this id, and
/// also volunteers channel events (a search giving up, a channel closing).
const MSG_CHANNEL_RESPONSE: u8 = 0x40;

/// High-priority search timeout, in 2.5 s units. 0xFF means "search forever".
///
/// The stick's own default is 10, i.e. 25 seconds, after which the channel
/// stops listening and closes itself. That default is wrong for every sensor
/// here: an ANT+ trainer only starts broadcasting once it is woken, which is
/// routinely minutes after the app is launched, and a rider is not expected to
/// have their trainer spinning before they open the app.
const SEARCH_TIMEOUT_INFINITE: u8 = 0xFF;

/// A channel response frame carries this in its message-id byte when the stick
/// is reporting an event rather than answering a command we sent.
const RESPONSE_IS_EVENT: u8 = 0x01;
/// The channel searched for its allotted time, heard nothing, and gave up.
const EVENT_RX_SEARCH_TIMEOUT: u8 = 0x01;
/// The channel is now closed and will hear nothing further.
const EVENT_CHANNEL_CLOSED: u8 = 0x07;

/// ANT+ managed network key (public, published by Garmin for ANT+ device profiles).
const ANT_PLUS_NETWORK_KEY: [u8; 8] = [0xB9, 0xA5, 0x21, 0xFB, 0xBD, 0x72, 0xC3, 0x45];

const NETWORK_NUMBER: u8 = 0x00;
/// Bidirectional slave (receive) — lets us read broadcasts and send acknowledged control.
const CHANNEL_TYPE_SLAVE: u8 = 0x00;
const RF_FREQUENCY: u8 = 0x39; // 57 → 2457 MHz (ANT+)

/// Channel 0 — FE-C (Fitness Equipment Control): live data + ERG control.
const FEC_CHANNEL: u8 = 0x00;
const FEC_DEVICE_TYPE: u8 = 0x11; // 17 = Fitness Equipment Control
const FEC_CHANNEL_PERIOD: u16 = 8192; // 4 Hz (32768 / 8192)

/// How long to wait before retrying a channel configuration that failed.
const CHANNEL_RETRY_INTERVAL: Duration = Duration::from_secs(5);

/// How long the FE-C channel may stay silent before the trainer is treated as
/// gone. ANT+ has no disconnect to observe — a trainer that is switched off
/// simply stops broadcasting — so absence is the only signal there is. FE-C
/// broadcasts at 4 Hz, so this is a very generous allowance for dropped frames.
const FEC_SILENCE_TIMEOUT: Duration = Duration::from_secs(10);

const HR_CHANNEL: u8 = 0x02;
const HR_DEVICE_TYPE: u8 = 0x78; // 120 = Heart Rate Monitor
const HR_CHANNEL_PERIOD: u16 = 8070; // ANT+ HR profile period (~4.06 Hz)

/// Channel 1 — Bike Speed & Cadence: some trainers (e.g. Elite Drivo) report a
/// bogus cadence of 0 in both the FE-C and Bike Power pages, so we open this
/// dedicated channel and derive cadence from its crank-revolution counter.
const CADENCE_CHANNEL: u8 = 0x01;
const SC_DEVICE_TYPE: u8 = 0x79; // 121 = Bike Speed and Cadence (combined)
const SC_CHANNEL_PERIOD: u16 = 8086; // ANT+ combined Speed & Cadence period

/// Channel 3 — Bike Cadence: a cadence-only sensor on the crank. Such a sensor
/// is a different device type from Speed & Cadence, so channel 1 never hears it.
const BC_CHANNEL: u8 = 0x03;
const BC_DEVICE_TYPE: u8 = 0x7A; // 122 = Bike Cadence
const BC_CHANNEL_PERIOD: u16 = 8102; // ANT+ Bike Cadence period (~4.04 Hz)

// FE-C data page numbers
const PAGE_GENERAL_FE: u8 = 0x10; // 16
const PAGE_SPECIFIC_TRAINER: u8 = 0x19; // 25
const PAGE_TARGET_POWER: u8 = 0x31; // 49
const PAGE_TRACK_RESISTANCE: u8 = 0x33; // 51

/// Commands sent from the device manager to the ANT thread.
#[derive(Debug, PartialEq)]
pub enum AntCommand {
    Scan,
    /// Go live with the FE-C trainer. Named for the trainer specifically: the
    /// stick can carry several devices, and only this one is controllable.
    ConnectTrainer,
    DisconnectTrainer,
    /// Bring back a heart rate strap the rider disconnected.
    ConnectHr,
    /// Drop the heart rate strap alone, leaving the trainer running.
    DisconnectHr,
    /// Bring back a cadence sensor the rider disconnected.
    ConnectCadence,
    /// Drop the cadence sensor alone.
    DisconnectCadence,
    SetTargetPower(u16),
    /// SIM mode: set the simulated road gradient in percent.
    SetTrackResistance(f32),
    SetErgMode(bool),
    /// Whether ANT+ is the radio in use. Off, the stick is released and its
    /// devices reported gone, and nothing opens it again until this is on.
    SetEnabled(bool),
    Shutdown,
}

/// XOR checksum over every byte (including the sync byte) — the ANT frame trailer.
fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |acc, b| acc ^ b)
}

/// Encode an ANT message: `A4 | len | id | data… | checksum`.
fn encode_message(msg_id: u8, data: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(data.len() + 4);
    msg.push(ANT_SYNC);
    msg.push(data.len() as u8);
    msg.push(msg_id);
    msg.extend_from_slice(data);
    let cs = checksum(&msg);
    msg.push(cs);
    msg
}

/// Build the FE-C Data Page 49 (Target Power) payload for ERG mode.
///
/// Target power is transmitted in 0.25 W units (watts × 4) as a little-endian u16
/// in the last two bytes; bytes 1–5 are reserved (0xFF).
fn build_target_power_page(watts: u16) -> [u8; 8] {
    let quarter_watts = watts.saturating_mul(4);
    let [lsb, msb] = quarter_watts.to_le_bytes();
    [PAGE_TARGET_POWER, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, lsb, msb]
}

/// Build the FE-C Data Page 51 (Track Resistance) payload for SIM mode.
///
/// Grade is a little-endian u16 in 0.01 % units with a −200 % offset
/// (so 0 % ⇒ 20000 = 0x4E20). The final byte is the rolling resistance
/// coefficient in 5×10⁻⁵ units — 80 ⇒ 0.004, matching the virtual-speed
/// physics model. Grade is clamped to ±20 % — never trust raw route data
/// (CLAUDE.md §5.1).
fn build_track_resistance_page(grade_percent: f32) -> [u8; 8] {
    let raw = ((grade_percent.clamp(-20.0, 20.0) + 200.0) * 100.0).round() as u16;
    let [lsb, msb] = raw.to_le_bytes();
    [PAGE_TRACK_RESISTANCE, 0xFF, 0xFF, 0xFF, 0xFF, lsb, msb, 80]
}

/// Parse an 8-byte FE-C Specific Trainer Data page (0x19) into readings.
///
/// Instantaneous power is a 12-bit field; 0xFFF marks it invalid. Cadence 0xFF is
/// invalid, and so is 0: a trainer that measures no cadence (the Elite Drivo)
/// sends 0 at every power, and as a live trainer value that 0 outranks a real
/// cadence sensor on BLE. Returns `None` for the wrong page or a short payload.
fn parse_specific_trainer(payload: &[u8]) -> Option<LiveReadings> {
    if payload.len() < 8 || payload[0] != PAGE_SPECIFIC_TRAINER {
        return None;
    }
    let cadence = match payload[2] {
        0x00 | 0xFF => None,
        rpm => Some((rpm as u32).min(MAX_PLAUSIBLE_CADENCE_RPM)), // CLAUDE.md §5.1
    };
    let inst_power = (payload[5] as u16) | (((payload[6] & 0x0F) as u16) << 8);
    let power = if inst_power == 0x0FFF {
        None
    } else {
        Some((inst_power as u32).min(MAX_PLAUSIBLE_POWER_W)) // CLAUDE.md §5.1
    };
    Some(LiveReadings {
        power_watts: power,
        cadence_rpm: cadence,
        from_trainer: true,
        source: ReadingSource::Ant,
        ..Default::default()
    })
}

/// Parse an 8-byte FE-C General FE Data page (0x10) for speed (0.001 m/s → km/h)
/// and heart rate. Returns `None` for the wrong page or a short payload.
fn parse_general_fe(payload: &[u8]) -> Option<LiveReadings> {
    if payload.len() < 8 || payload[0] != PAGE_GENERAL_FE {
        return None;
    }
    let speed_raw = (payload[4] as u32) | ((payload[5] as u32) << 8);
    let speed_kmh = if speed_raw == 0xFFFF {
        None
    } else {
        Some(speed_raw as f64 * 0.001 * 3.6)
    };
    // CLAUDE.md §5.1 — the same ceiling the BLE path applies, so a trainer
    // cannot report a different maximum depending on which radio it is on.
    let speed_kmh = speed_kmh.map(|s| (s as f32).min(MAX_PLAUSIBLE_SPEED_KMH));
    let heart_rate_bpm = match payload[6] {
        0x00 | 0xFF => None,
        hr => Some((hr as u32).min(MAX_PLAUSIBLE_HR_BPM)), // CLAUDE.md §5.1
    };
    Some(LiveReadings {
        speed_kmh,
        heart_rate_bpm,
        from_trainer: true,
        source: ReadingSource::Ant,
        ..Default::default()
    })
}

/// Computed heart rate from an ANT+ HR page (device type 120).
///
/// Every HR data page carries the computed heart rate in the last byte, whatever
/// the page number, so the page type never has to be decoded. Zero means the
/// monitor has no reading yet.
fn parse_ant_heart_rate(payload: &[u8]) -> Option<u32> {
    if payload.len() < 8 {
        return None;
    }
    match payload[7] {
        0 => None,
        bpm => Some((bpm as u32).min(MAX_PLAUSIBLE_HR_BPM)), // CLAUDE.md §5.1
    }
}

/// ANT+ Bike Speed & Cadence page (device type 121). Cadence is bytes 0–3:
/// event time (1/1024 s) then revolution count, both little-endian. Cadence rpm is
/// derived from successive samples via [`CrankCadence`].
fn parse_speed_cadence(payload: &[u8]) -> Option<(u16, u16)> {
    if payload.len() < 8 {
        return None;
    }
    let event_time = u16::from_le_bytes([payload[0], payload[1]]);
    let revolutions = u16::from_le_bytes([payload[2], payload[3]]);
    Some((revolutions, event_time))
}

/// ANT+ Bike Cadence page (device type 122): every page, whatever its number,
/// ends with the last crank event time (1/1024 s) and the cumulative crank
/// revolutions, both little-endian. Returns `(revolutions, event_time)`.
fn parse_bike_cadence(payload: &[u8]) -> Option<(u16, u16)> {
    if payload.len() < 8 {
        return None;
    }
    let event_time = u16::from_le_bytes([payload[4], payload[5]]);
    let revolutions = u16::from_le_bytes([payload[6], payload[7]]);
    Some((revolutions, event_time))
}

// ── USB thread ───────────────────────────────────────────────────────────────

/// Endpoints + handle for an opened ANT stick.
struct AntStick {
    handle: rusb::DeviceHandle<rusb::GlobalContext>,
    in_ep: u8,
    out_ep: u8,
}

impl AntStick {
    /// Find and open the first ANT USB stick. Returns `None` if no stick is
    /// present or it can't be claimed (e.g. missing udev permissions).
    fn open() -> Option<Self> {
        let devices = rusb::devices().ok()?;
        for device in devices.iter() {
            let desc = match device.device_descriptor() {
                Ok(d) => d,
                Err(_) => continue,
            };
            if desc.vendor_id() != ANT_VID || !ANT_PIDS.contains(&desc.product_id()) {
                continue;
            }
            let handle = match device.open() {
                Ok(h) => h,
                Err(e) => {
                    tracing::warn!(
                        "ANT stick found ({:04x}:{:04x}) but could not be opened: {e} \
                         — check udev permissions",
                        desc.vendor_id(),
                        desc.product_id()
                    );
                    return None;
                }
            };

            // Locate bulk IN/OUT endpoints on the first interface.
            let (mut in_ep, mut out_ep) = (0x81u8, 0x01u8);
            if let Ok(config) = device.active_config_descriptor() {
                if let Some(iface) = config.interfaces().next() {
                    if let Some(desc) = iface.descriptors().next() {
                        for ep in desc.endpoint_descriptors() {
                            if ep.transfer_type() == rusb::TransferType::Bulk {
                                match ep.direction() {
                                    rusb::Direction::In => in_ep = ep.address(),
                                    rusb::Direction::Out => out_ep = ep.address(),
                                }
                            }
                        }
                    }
                }
            }

            let _ = handle.set_auto_detach_kernel_driver(true);
            if let Err(e) = handle.claim_interface(0) {
                tracing::warn!("ANT stick claim_interface failed: {e}");
                return None;
            }
            tracing::info!(
                "ANT stick opened ({:04x}:{:04x}) in=0x{in_ep:02x} out=0x{out_ep:02x}",
                desc.vendor_id(),
                desc.product_id()
            );
            return Some(Self {
                handle,
                in_ep,
                out_ep,
            });
        }
        None
    }

    /// Send one ANT message. Returns false if it could not be written — most often
    /// because another process is holding the stick, which shows up as a timeout.
    fn write(&self, msg: &[u8]) -> bool {
        match self
            .handle
            .write_bulk(self.out_ep, msg, Duration::from_millis(200))
        {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("ANT write failed: {e}");
                false
            }
        }
    }

    /// Read whatever bytes are available.
    ///
    /// `Ok(0)` means the read timed out with nothing to report, which is the
    /// normal idle case and paces the loop. An error means the stick itself is
    /// gone — the caller must stop reading rather than ask again, since a failing
    /// read returns instantly and would spin the thread flat out.
    fn read(&self, buf: &mut [u8]) -> Result<usize, rusb::Error> {
        match self
            .handle
            .read_bulk(self.in_ep, buf, Duration::from_millis(50))
        {
            Ok(n) => Ok(n),
            Err(rusb::Error::Timeout) => Ok(0),
            Err(e) => Err(e),
        }
    }

    /// Configure and open one ANT+ slave channel, paired by wildcard to any device
    /// of `device_type`.
    fn open_channel(&self, channel: u8, device_type: u8, period: u16) -> bool {
        // A closed channel is still *assigned*, and ANT rejects a second ASSIGN
        // on one. Reopening a single channel after a per-device disconnect
        // therefore has to unassign first; on a channel that was never assigned
        // the stick just answers with an error code we do not read.
        self.write(&encode_message(MSG_UNASSIGN_CHANNEL, &[channel]));
        let mut ok = self.write(&encode_message(
            MSG_ASSIGN_CHANNEL,
            &[channel, CHANNEL_TYPE_SLAVE, NETWORK_NUMBER],
        ));
        // Device number 0,0 = wildcard.
        ok &= self.write(&encode_message(
            MSG_SET_CHANNEL_ID,
            &[channel, 0x00, 0x00, device_type, 0x00],
        ));
        ok &= self.write(&encode_message(
            MSG_SET_CHANNEL_RF_FREQ,
            &[channel, RF_FREQUENCY],
        ));
        let [plsb, pmsb] = period.to_le_bytes();
        ok &= self.write(&encode_message(
            MSG_SET_CHANNEL_PERIOD,
            &[channel, plsb, pmsb],
        ));
        // Search until the device turns up, however long that takes — see
        // `SEARCH_TIMEOUT_INFINITE`. Without this the stick gives the trainer
        // 25 seconds and then shuts the channel behind our back.
        ok &= self.write(&encode_message(
            MSG_SET_SEARCH_TIMEOUT,
            &[channel, SEARCH_TIMEOUT_INFINITE],
        ));
        ok & self.write(&encode_message(MSG_OPEN_CHANNEL, &[channel]))
    }

    /// Reset the stick and bring up both the FE-C control channel and the Bike Power
    /// channel (the latter only to recover cadence on trainers that omit it from FE-C).
    /// Configure and open every channel. Returns false if any message failed to
    /// reach the stick, in which case the channels are in an unknown state and the
    /// caller must try again rather than assume they are searching.
    fn open_channels(&self) -> bool {
        let mut ok = self.write(&encode_message(MSG_RESET_SYSTEM, &[0x00]));
        std::thread::sleep(Duration::from_millis(600));
        let mut key = vec![NETWORK_NUMBER];
        key.extend_from_slice(&ANT_PLUS_NETWORK_KEY);
        ok &= self.write(&encode_message(MSG_SET_NETWORK_KEY, &key));
        ok &= self.open_channel(FEC_CHANNEL, FEC_DEVICE_TYPE, FEC_CHANNEL_PERIOD);
        ok &= self.open_channel(CADENCE_CHANNEL, SC_DEVICE_TYPE, SC_CHANNEL_PERIOD);
        ok &= self.open_channel(HR_CHANNEL, HR_DEVICE_TYPE, HR_CHANNEL_PERIOD);
        ok &= self.open_channel(BC_CHANNEL, BC_DEVICE_TYPE, BC_CHANNEL_PERIOD);
        if ok {
            tracing::info!("ANT channels opened (FE-C + Speed/Cadence + HR + Cadence, searching)");
        } else {
            tracing::warn!(
                "ANT channels could not be configured — the stick did not accept every \
                 message. Another copy of the app may still be holding it. Will retry."
            );
        }
        ok
    }

    fn close_channels(&self) {
        self.close_channel(FEC_CHANNEL);
        self.close_channel(CADENCE_CHANNEL);
        self.close_channel(HR_CHANNEL);
        self.close_channel(BC_CHANNEL);
    }

    /// Close a single channel, leaving the others searching. Disconnecting one
    /// ANT+ device must not take the rest of the rider's sensors down with it.
    fn close_channel(&self, channel: u8) {
        self.write(&encode_message(MSG_CLOSE_CHANNEL, &[channel]));
    }

    fn send_target_power(&self, watts: u16) {
        // Never send an unclamped ERG target (CLAUDE.md §5.1). The manager already
        // clamps at the boundary; this keeps the guarantee local to the write, and
        // shares the BLE path's ceiling so the two transports cannot drift apart.
        let clamped = watts.min(crate::devices::ftms::MAX_ERG_TARGET_W);
        let page = build_target_power_page(clamped);
        let mut data = Vec::with_capacity(9);
        data.push(FEC_CHANNEL);
        data.extend_from_slice(&page);
        self.write(&encode_message(MSG_ACKNOWLEDGED_DATA, &data));
        tracing::debug!("ANT ERG target: {clamped}W");
    }

    fn send_track_resistance(&self, grade_percent: f32) {
        let page = build_track_resistance_page(grade_percent);
        let mut data = Vec::with_capacity(9);
        data.push(FEC_CHANNEL);
        data.extend_from_slice(&page);
        self.write(&encode_message(MSG_ACKNOWLEDGED_DATA, &data));
        tracing::debug!("ANT SIM grade: {grade_percent:.1}%");
    }
}

/// Iterate complete ANT frames in `buf`, invoking `f(msg_id, data)` for each.
fn for_each_frame(buf: &[u8], mut f: impl FnMut(u8, &[u8])) {
    let mut i = 0;
    while i + 3 < buf.len() {
        if buf[i] != ANT_SYNC {
            i += 1;
            continue;
        }
        let len = buf[i + 1] as usize;
        let total = len + 4; // sync + len + id + data + checksum
        if i + total > buf.len() {
            break;
        }
        let frame = &buf[i..i + total];
        if checksum(&frame[..total - 1]) == frame[total - 1] {
            f(frame[2], &frame[3..3 + len]);
        }
        i += total;
    }
}

/// The device type and messaging period a channel is configured with, so a
/// channel that has stopped listening can be brought back up exactly as it was.
/// `None` for a channel number this build never opens.
fn channel_config(channel: u8) -> Option<(u8, u16)> {
    match channel {
        FEC_CHANNEL => Some((FEC_DEVICE_TYPE, FEC_CHANNEL_PERIOD)),
        CADENCE_CHANNEL => Some((SC_DEVICE_TYPE, SC_CHANNEL_PERIOD)),
        HR_CHANNEL => Some((HR_DEVICE_TYPE, HR_CHANNEL_PERIOD)),
        BC_CHANNEL => Some((BC_DEVICE_TYPE, BC_CHANNEL_PERIOD)),
        _ => None,
    }
}

/// The channel number from a channel response frame that says the channel has
/// stopped listening, or `None` for any other response.
///
/// A channel that times out its search, or is closed, is inert: it will never
/// report a device again, and the stick says so only through this one message.
/// Ignoring it is how a trainer switched on late stays invisible for the rest
/// of the run.
fn dead_channel_event(data: &[u8]) -> Option<u8> {
    if data.len() < 3 || data[1] != RESPONSE_IS_EVENT {
        return None;
    }
    matches!(data[2], EVENT_RX_SEARCH_TIMEOUT | EVENT_CHANNEL_CLOSED).then_some(data[0])
}

/// Something the connection state asks of the stick or the app.
#[derive(Debug)]
enum Effect {
    /// Bring a channel up (or back up) exactly as it is configured at startup.
    Open(u8),
    /// Shut one channel, leaving the others searching.
    Close(u8),
    /// Tell the rest of the app.
    Emit(DeviceEvent),
}

/// Which ANT+ devices are announced, live, or shut off by the rider — the part
/// of the ANT thread that decides what the app is told, kept apart from the USB
/// I/O so it can be tested without a stick.
///
/// Every method returns what has to happen as a result; [`run`] carries it out.
/// Time is passed in rather than read, so the silence rules can be tested on
/// their boundaries.
#[derive(Debug, Default)]
struct AntLink {
    /// Announced to the Devices page as *present*. A scan clears these so a
    /// rescan re-lists what is out there. The `*_connected` flags below are
    /// deliberately kept separate and survive a rescan: re-announcing a live
    /// sensor as freshly connected toasts the rider once per broadcast.
    discovered: bool,
    /// The ANT+ HR strap is announced separately from the trainer — it is a
    /// different device on its own channel.
    hr_discovered: bool,
    /// Reported to the rest of the app as connected.
    connected: bool,
    hr_connected: bool,
    /// The rider has asked for the trainer, but no FE-C page has arrived yet.
    connect_requested: bool,
    /// Channels closed by a per-device disconnect. They stay shut — through
    /// scans, and through the stick being unplugged and replugged — until the
    /// rider connects that device again. A scan cannot be read as asking for
    /// them back: the Devices page starts one on its own after every
    /// disconnect, which used to undo the disconnect within seconds.
    fec_muted: bool,
    hr_muted: bool,
    /// The cadence sensor, kept like the strap: announced, live, or shut off.
    cad_discovered: bool,
    cad_connected: bool,
    cad_muted: bool,
    /// The cadence sensor's crank, as far as its pages have told. Cleared
    /// whenever the sensor may have been away, so no rate spans the gap.
    crank: CrankCadence,
    /// When the FE-C channel last spoke — see `FEC_SILENCE_TIMEOUT`.
    last_fec_seen: Option<Instant>,
}

fn trainer_changed(connected: bool) -> Effect {
    Effect::Emit(DeviceEvent::ConnectionChanged {
        address: ANT_FEC_ADDRESS.to_string(),
        connected,
        device_type: connected.then_some(DeviceType::FtmsTrainer),
    })
}

fn cadence_changed(connected: bool) -> Effect {
    Effect::Emit(DeviceEvent::ConnectionChanged {
        address: ANT_CADENCE_ADDRESS.to_string(),
        connected,
        device_type: connected.then_some(DeviceType::CadenceSensor),
    })
}

fn strap_changed(connected: bool) -> Effect {
    Effect::Emit(DeviceEvent::ConnectionChanged {
        address: ANT_HR_ADDRESS.to_string(),
        connected,
        device_type: connected.then_some(DeviceType::HeartRateMonitor),
    })
}

impl AntLink {
    /// The rider pressed Scan, with the stick present. `channels_up` says
    /// whether the channels are already searching; if not, the caller opens
    /// them all itself.
    fn scan(&mut self, channels_up: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        // Re-list whatever is found, but leave the channels alone if they are
        // already up: reopening restarts the ANT search and throws away sensors
        // already paired.
        self.discovered = false;
        self.hr_discovered = false;
        self.cad_discovered = false;
        if channels_up && !self.connected && !self.fec_muted {
            // Pressing Scan with no trainer found is the rider saying "look
            // again", so re-arm the FE-C search on its own. The other channels
            // keep whatever they have already paired: restarting those would
            // throw away a live strap.
            out.push(Effect::Open(FEC_CHANNEL));
        }
        out
    }

    /// The rider asked to connect the trainer.
    fn connect_trainer(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.fec_muted {
            self.fec_muted = false;
            out.push(Effect::Open(FEC_CHANNEL));
        }
        // A USB stick is not a trainer. Going live waits for an actual FE-C
        // page, so a trainer that is switched off is never reported as
        // connected — otherwise the app shows a dead trainer as ready and
        // accepts ERG targets for it.
        self.connect_requested = true;
        // Listed is not the same as there: a trainer found and then switched
        // off before the rider pressed Connect is still listed. Only a recent
        // page counts — otherwise the silence check takes it straight back down.
        let heard_recently = self
            .last_fec_seen
            .is_some_and(|t| now.saturating_duration_since(t) < FEC_SILENCE_TIMEOUT);
        if self.discovered && heard_recently && !self.connected {
            self.connected = true;
            out.push(trainer_changed(true));
            tracing::info!("ANT FE-C trainer connected");
        } else if !self.connected {
            tracing::info!("ANT FE-C connect requested — waiting for the trainer to broadcast");
        }
        out
    }

    /// The rider disconnected the trainer from the Devices page.
    fn disconnect_trainer(&mut self) -> Vec<Effect> {
        self.fec_muted = true;
        self.connected = false;
        self.connect_requested = false;
        self.discovered = false;
        self.last_fec_seen = None;
        vec![Effect::Close(FEC_CHANNEL), trainer_changed(false)]
    }

    /// The rider asked to connect the heart rate strap. Only a strap they
    /// disconnected needs anything doing: a live one is already connected, and
    /// one not yet heard announces itself when it is.
    fn connect_hr(&mut self) -> Vec<Effect> {
        if !self.hr_muted {
            return Vec::new();
        }
        self.hr_muted = false;
        vec![Effect::Open(HR_CHANNEL)]
    }

    /// The rider disconnected the strap alone, leaving the trainer running.
    fn disconnect_hr(&mut self) -> Vec<Effect> {
        let mut out = vec![Effect::Close(HR_CHANNEL)];
        self.hr_muted = true;
        self.hr_discovered = false;
        if self.hr_connected {
            self.hr_connected = false;
            out.push(strap_changed(false));
        }
        out
    }

    /// The stick has gone — unplugged, or taken by another process. Every
    /// sensor on it went with it, not just the trainer. What the rider
    /// disconnected stays disconnected when it comes back.
    fn stick_lost(&mut self) -> Vec<Effect> {
        let mut out = Vec::new();
        self.connect_requested = false;
        self.discovered = false;
        self.hr_discovered = false;
        self.last_fec_seen = None;
        if self.connected {
            self.connected = false;
            out.push(trainer_changed(false));
        }
        if self.hr_connected {
            self.hr_connected = false;
            out.push(strap_changed(false));
        }
        self.cad_discovered = false;
        self.crank = CrankCadence::default();
        if self.cad_connected {
            self.cad_connected = false;
            out.push(cadence_changed(false));
        }
        out
    }

    /// A trainer that is switched off mid-ride stops broadcasting and says
    /// nothing else, so silence is the only disconnect there is to observe.
    fn check_silence(&mut self, now: Instant) -> Vec<Effect> {
        let silent = self
            .last_fec_seen
            .is_some_and(|t| now.saturating_duration_since(t) >= FEC_SILENCE_TIMEOUT);
        if !(self.connected && silent) {
            return Vec::new();
        }
        tracing::info!("ANT FE-C trainer went silent — reporting it disconnected");
        self.connected = false;
        self.connect_requested = false;
        self.discovered = false;
        self.last_fec_seen = None;
        vec![trainer_changed(false)]
    }

    /// The stick says `channel` has stopped listening. It is dead until it is
    /// opened again and nothing else will mention it, so reopen it — unless the
    /// rider shut it by disconnecting that device.
    fn channel_dead(&self, channel: u8) -> Vec<Effect> {
        let muted = match channel {
            FEC_CHANNEL => self.fec_muted,
            HR_CHANNEL => self.hr_muted,
            BC_CHANNEL => self.cad_muted,
            _ => false,
        };
        if muted || channel_config(channel).is_none() {
            return Vec::new();
        }
        vec![Effect::Open(channel)]
    }

    /// The channels the rider has shut, which must stay shut when every
    /// channel is opened together.
    fn muted_channels(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.fec_muted {
            out.push(FEC_CHANNEL);
        }
        if self.hr_muted {
            out.push(HR_CHANNEL);
        }
        if self.cad_muted {
            out.push(BC_CHANNEL);
        }
        out
    }

    /// A heart rate reading arrived on the HR channel.
    fn hr_heard(&mut self, bpm: u32) -> Vec<Effect> {
        if self.hr_muted {
            return Vec::new(); // rider disconnected the strap; its channel should be shut
        }
        let mut out = Vec::new();
        // Announce the strap the first time it reports, so it shows up in the
        // Devices page. A scan clears this to re-list it.
        if !self.hr_discovered {
            self.hr_discovered = true;
            out.push(Effect::Emit(DeviceEvent::PeripheralDiscovered {
                address: ANT_HR_ADDRESS.to_string(),
                name: "ANT+ Heart Rate".to_string(),
                rssi: None,
                transport: Transport::AntPlus,
                kind: DeviceType::HeartRateMonitor,
            }));
        }
        // A broadcast sensor has nothing to connect to, so it counts as
        // connected the moment it is heard — but only say so once. A strap that
        // never went away must not be re-announced by every rescan: each
        // announcement is a toast, and a scan restarted by one of those toasts
        // announces it again, 4× a second.
        if !self.hr_connected {
            self.hr_connected = true;
            out.push(strap_changed(true));
            tracing::info!("ANT+ heart rate monitor found");
        }
        out.push(Effect::Emit(DeviceEvent::Readings(LiveReadings {
            heart_rate_bpm: Some(bpm),
            source: ReadingSource::Ant,
            ..Default::default()
        })));
        out
    }

    /// A page arrived on the cadence channel, carrying the sensor's crank
    /// counters. Announced and connected on the first page, as the strap is;
    /// a cadence follows from the second.
    fn cadence_page(&mut self, revolutions: u16, event_time: u16, now: Instant) -> Vec<Effect> {
        if self.cad_muted {
            return Vec::new(); // rider disconnected it; its channel should be shut
        }
        let mut out = Vec::new();
        if !self.cad_discovered {
            self.cad_discovered = true;
            out.push(Effect::Emit(DeviceEvent::PeripheralDiscovered {
                address: ANT_CADENCE_ADDRESS.to_string(),
                name: "ANT+ Cadence".to_string(),
                rssi: None,
                transport: Transport::AntPlus,
                kind: DeviceType::CadenceSensor,
            }));
        }
        if !self.cad_connected {
            self.cad_connected = true;
            out.push(cadence_changed(true));
            tracing::info!("ANT+ cadence sensor found");
        }
        let rpm = self.crank.update(revolutions, event_time, now);
        if let Some(rpm) = rpm {
            out.push(Effect::Emit(DeviceEvent::Readings(LiveReadings {
                cadence_rpm: Some(rpm),
                source: ReadingSource::Ant,
                ..Default::default()
            })));
        }
        out
    }

    /// The rider asked to connect the cadence sensor. As with the strap, only
    /// one they disconnected needs anything doing.
    fn connect_cadence(&mut self) -> Vec<Effect> {
        if !self.cad_muted {
            return Vec::new();
        }
        self.cad_muted = false;
        vec![Effect::Open(BC_CHANNEL)]
    }

    /// The rider disconnected the cadence sensor alone.
    fn disconnect_cadence(&mut self) -> Vec<Effect> {
        let mut out = vec![Effect::Close(BC_CHANNEL)];
        self.cad_muted = true;
        self.cad_discovered = false;
        self.crank = CrankCadence::default();
        if self.cad_connected {
            self.cad_connected = false;
            out.push(cadence_changed(false));
        }
        out
    }

    /// A page arrived on the FE-C channel. Afterwards, `connected` says whether
    /// its readings should be passed on.
    fn fec_heard(&mut self, now: Instant) -> Vec<Effect> {
        if self.fec_muted {
            // The rider disconnected it; a page already in flight when the
            // channel closed must not list it again.
            return Vec::new();
        }
        let mut out = Vec::new();
        self.last_fec_seen = Some(now);
        if !self.discovered {
            self.discovered = true;
            out.push(Effect::Emit(DeviceEvent::PeripheralDiscovered {
                address: ANT_FEC_ADDRESS.to_string(),
                name: "ANT+ Trainer (FE-C)".to_string(),
                rssi: None,
                transport: Transport::AntPlus,
                // FE-C is by definition a controllable trainer.
                kind: DeviceType::FtmsTrainer,
            }));
        }
        // The connect the rider asked for completes here, not when the command
        // arrived: this page is the first evidence there is a trainer on the
        // other end of the stick.
        if self.connect_requested && !self.connected {
            self.connected = true;
            out.push(trainer_changed(true));
            tracing::info!("ANT FE-C trainer connected");
        }
        out
    }
}

/// Carry out what [`AntLink`] asked for. Stick operations are skipped when
/// there is no stick; there is nothing to open or close.
fn apply(stick: Option<&AntStick>, event_tx: &Sender<DeviceEvent>, effects: Vec<Effect>) {
    for effect in effects {
        match effect {
            Effect::Open(channel) => {
                if let (Some(s), Some((device_type, period))) = (stick, channel_config(channel)) {
                    s.open_channel(channel, device_type, period);
                }
            }
            Effect::Close(channel) => {
                if let Some(s) = stick {
                    s.close_channel(channel);
                }
            }
            Effect::Emit(event) => {
                let _ = event_tx.send_blocking(event);
            }
        }
    }
}

/// ANT thread entry point. Runs until a `Shutdown` command or the channel closes.
pub fn run(event_tx: Sender<DeviceEvent>, cmd_rx: Receiver<AntCommand>) {
    let mut stick: Option<AntStick> = None;
    let mut link = AntLink::default();
    let mut channel_open = false;
    let mut erg_enabled = true;
    // Whether ANT+ is the radio in use — see `AntCommand::SetEnabled`.
    let mut enabled = true;
    // Set once the Speed & Cadence channel supplies cadence; thereafter FE-C cadence
    // is ignored (some trainers report a bogus 0 there).
    let mut got_ant_cadence = false;
    // Previous (revolutions, event_time) sample from the cadence channel.
    let mut trainer_crank = CrankCadence::default();
    let mut buf = [0u8; 512];
    // Paced retries of a failed channel open — see the loop below.
    let mut last_open_attempt = Instant::now();

    // Open every channel, then shut again whichever the rider has disconnected:
    // opening all of them together is the only way the stick is set up, and it
    // would otherwise bring a muted device straight back.
    let open_all = |s: &AntStick, link: &AntLink| -> bool {
        let ok = s.open_channels();
        for channel in link.muted_channels() {
            s.close_channel(channel);
        }
        ok
    };

    loop {
        // Drain pending commands first.
        loop {
            match cmd_rx.try_recv() {
                Ok(AntCommand::Scan) => {
                    if !enabled {
                        continue;
                    }
                    if stick.is_none() {
                        stick = AntStick::open();
                    }
                    match &stick {
                        Some(s) => {
                            let effects = link.scan(channel_open);
                            apply(Some(s), &event_tx, effects);
                            if !channel_open {
                                channel_open = open_all(s, &link);
                            }
                        }
                        None => tracing::warn!("ANT scan requested but no stick available"),
                    }
                }
                Ok(AntCommand::ConnectTrainer) => {
                    if !enabled {
                        continue;
                    }
                    if stick.is_none() {
                        stick = AntStick::open();
                    }
                    if let Some(s) = &stick {
                        // The user may connect a saved ANT device without scanning first,
                        // so make sure the FE-C channel is up before going live.
                        if !channel_open {
                            channel_open = open_all(s, &link);
                        }
                        let effects = link.connect_trainer(Instant::now());
                        apply(Some(s), &event_tx, effects);
                    } else {
                        tracing::warn!("ANT connect requested but no stick available");
                    }
                }
                Ok(AntCommand::DisconnectTrainer) => {
                    let effects = link.disconnect_trainer();
                    apply(stick.as_ref(), &event_tx, effects);
                }
                Ok(AntCommand::ConnectHr) => {
                    let effects = link.connect_hr();
                    apply(stick.as_ref(), &event_tx, effects);
                }
                Ok(AntCommand::DisconnectHr) => {
                    let effects = link.disconnect_hr();
                    apply(stick.as_ref(), &event_tx, effects);
                }
                Ok(AntCommand::ConnectCadence) => {
                    let effects = link.connect_cadence();
                    apply(stick.as_ref(), &event_tx, effects);
                }
                Ok(AntCommand::DisconnectCadence) => {
                    let effects = link.disconnect_cadence();
                    apply(stick.as_ref(), &event_tx, effects);
                }
                Ok(AntCommand::SetTargetPower(watts)) => {
                    if link.connected && erg_enabled {
                        if let Some(s) = &stick {
                            s.send_target_power(watts);
                        }
                    }
                }
                Ok(AntCommand::SetTrackResistance(grade_percent)) => {
                    // Gated on the same "automatic resistance" switch as ERG —
                    // it is the user's kill switch for trainer control.
                    if link.connected && erg_enabled {
                        if let Some(s) = &stick {
                            s.send_track_resistance(grade_percent);
                        }
                    }
                }
                Ok(AntCommand::SetErgMode(on)) => {
                    erg_enabled = on;
                    tracing::info!("ANT ERG mode: {}", if on { "on" } else { "off" });
                }
                Ok(AntCommand::SetEnabled(on)) => {
                    if on == enabled {
                        continue;
                    }
                    enabled = on;
                    if on {
                        tracing::info!("ANT+ in use — opening the stick");
                        last_open_attempt = Instant::now();
                        stick = AntStick::open();
                        if let Some(s) = &stick {
                            channel_open = open_all(s, &link);
                        }
                    } else {
                        // Released, not just closed, so the stick is free for
                        // anything else while Bluetooth is in use.
                        tracing::info!("ANT+ not in use — releasing the stick");
                        if let Some(s) = &stick {
                            s.close_channels();
                        }
                        stick = None;
                        channel_open = false;
                        let effects = link.stick_lost();
                        apply(None, &event_tx, effects);
                    }
                }
                Ok(AntCommand::Shutdown) => {
                    if let Some(s) = &stick {
                        s.close_channels();
                    }
                    tracing::info!("ANT thread stopping");
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    tracing::info!("ANT command channel closed");
                    return;
                }
            }
        }

        // Pump USB if a channel is up; otherwise idle, retrying the open so a
        // stick plugged in later is picked up without restarting the app.
        let Some(s) = &stick else {
            std::thread::sleep(Duration::from_millis(100));
            if enabled && last_open_attempt.elapsed() >= CHANNEL_RETRY_INTERVAL {
                last_open_attempt = Instant::now();
                stick = AntStick::open();
                if stick.is_some() {
                    tracing::info!("ANT stick reappeared");
                    channel_open = false; // configured by the retry below
                }
            }
            continue;
        };

        // Retry a failed channel configuration on our own schedule. Opening can
        // fail while another copy of the app still holds the stick, and without
        // this nothing would try again until the rider happened to start a scan —
        // leaving the trainer permanently undiscoverable.
        if !channel_open && last_open_attempt.elapsed() >= CHANNEL_RETRY_INTERVAL {
            last_open_attempt = Instant::now();
            channel_open = open_all(s, &link);
        }
        let n = match s.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                // Drop the stick so the loop idles instead of spinning on a read
                // that fails instantly, and let the retry above pick it up again.
                tracing::warn!("ANT stick lost ({e}) — waiting for it to return");
                stick = None;
                channel_open = false;
                let effects = link.stick_lost();
                apply(None, &event_tx, effects);
                continue;
            }
        };

        // Checked before the `n == 0` idle path below, because silence is
        // exactly the case this has to catch.
        let effects = link.check_silence(Instant::now());
        apply(Some(s), &event_tx, effects);

        if n == 0 {
            continue;
        }
        for_each_frame(&buf[..n], |msg_id, data| {
            // A channel that has given up searching is dead until it is opened
            // again, and nothing else on the stick will mention it. Reopen it
            // here or the device on that channel is lost for the whole run.
            if msg_id == MSG_CHANNEL_RESPONSE {
                if let Some(channel) = dead_channel_event(data) {
                    let effects = link.channel_dead(channel);
                    if !effects.is_empty() {
                        tracing::info!(
                            "ANT ch{channel} stopped listening (event 0x{:02x}) — reopening",
                            data[2]
                        );
                    }
                    apply(Some(s), &event_tx, effects);
                }
                return;
            }
            if msg_id != MSG_BROADCAST_DATA || data.len() < 9 {
                return;
            }
            // data[0] = channel number, data[1..9] = 8-byte ANT+ page.
            let channel = data[0];
            let payload = &data[1..9];
            tracing::debug!(
                "ANT ch{channel} page 0x{:02x}: {:02x?}",
                payload[0],
                payload
            );

            // Heart rate channel — independent of the trainer, so it reports
            // whether or not an FE-C trainer has been found.
            if channel == HR_CHANNEL {
                if let Some(bpm) = parse_ant_heart_rate(payload) {
                    let effects = link.hr_heard(bpm);
                    apply(Some(s), &event_tx, effects);
                }
                return;
            }

            // Cadence-only sensor — like the strap, its own device, reported
            // whether or not a trainer has been found.
            if channel == BC_CHANNEL {
                if let Some((revs, time)) = parse_bike_cadence(payload) {
                    let effects = link.cadence_page(revs, time, Instant::now());
                    apply(Some(s), &event_tx, effects);
                }
                return;
            }

            // Speed & Cadence channel — used to recover cadence on trainers that
            // omit it from the FE-C trainer page. Cadence is derived from the change
            // in crank revolutions between samples.
            if channel == CADENCE_CHANNEL {
                if link.connected {
                    if let Some((revs, time)) = parse_speed_cadence(payload) {
                        if let Some(rpm) = trainer_crank.update(revs, time, Instant::now()) {
                            got_ant_cadence = true;
                            let _ = event_tx.send_blocking(DeviceEvent::Readings(LiveReadings {
                                cadence_rpm: Some(rpm),
                                source: ReadingSource::Ant,
                                ..Default::default()
                            }));
                        }
                    }
                }
                return;
            }

            // FE-C channel: discovery + power / speed / HR.
            let effects = link.fec_heard(Instant::now());
            apply(Some(s), &event_tx, effects);
            if !link.connected {
                return;
            }
            if let Some(mut readings) =
                parse_specific_trainer(payload).or_else(|| parse_general_fe(payload))
            {
                // Once a sensor on the crank supplies cadence, defer to it.
                if got_ant_cadence || link.cad_connected {
                    readings.cadence_rpm = None;
                }
                let _ = event_tx.send_blocking(DeviceEvent::Readings(readings));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Connection state (AntLink) ──────────────────────────────────────────
    // The two `run()` loops had no tests at all. These pin what the link tells
    // the app before 0.14.0 changed any of it, then the changes, each written
    // first and watched failing.

    fn connection_changes(effects: &[Effect]) -> Vec<(&str, bool)> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Emit(DeviceEvent::ConnectionChanged {
                    address, connected, ..
                }) => Some((address.as_str(), *connected)),
                _ => None,
            })
            .collect()
    }

    fn discoveries(effects: &[Effect]) -> Vec<&str> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Emit(DeviceEvent::PeripheralDiscovered { address, .. }) => {
                    Some(address.as_str())
                }
                _ => None,
            })
            .collect()
    }

    fn opened(effects: &[Effect]) -> Vec<u8> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Open(ch) => Some(*ch),
                _ => None,
            })
            .collect()
    }

    fn closed(effects: &[Effect]) -> Vec<u8> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Close(ch) => Some(*ch),
                _ => None,
            })
            .collect()
    }

    /// A link with the trainer connected and broadcasting as of `now`.
    fn trainer_live(now: Instant) -> AntLink {
        let mut link = AntLink::default();
        link.connect_trainer(now);
        link.fec_heard(now);
        assert!(link.connected);
        link
    }

    /// A link with the trainer and the strap both live.
    fn both_live(now: Instant) -> AntLink {
        let mut link = trainer_live(now);
        link.hr_heard(140);
        assert!(link.hr_connected);
        link
    }

    #[test]
    fn should_wait_for_a_page_before_calling_the_trainer_connected() {
        let now = Instant::now();
        let mut link = AntLink::default();
        assert!(connection_changes(&link.connect_trainer(now)).is_empty());
        assert!(!link.connected);
        let heard = link.fec_heard(now);
        assert_eq!(connection_changes(&heard), vec![(ANT_FEC_ADDRESS, true)]);
    }

    #[test]
    fn should_connect_at_once_to_a_trainer_heard_a_moment_ago() {
        let now = Instant::now();
        let mut link = AntLink::default();
        link.fec_heard(now);
        let effects = link.connect_trainer(now + Duration::from_secs(1));
        assert_eq!(connection_changes(&effects), vec![(ANT_FEC_ADDRESS, true)]);
    }

    #[test]
    fn should_not_call_a_trainer_that_went_quiet_before_connecting_connected() {
        // Found and listed, then switched off before the rider pressed
        // Connect. Going live on the old sighting flapped Connected and then
        // Disconnected inside one loop, and accepted ERG targets in between.
        let now = Instant::now();
        let mut link = AntLink::default();
        link.fec_heard(now);
        let effects = link.connect_trainer(now + FEC_SILENCE_TIMEOUT);
        assert!(connection_changes(&effects).is_empty());
        assert!(!link.connected);
        // It still connects the moment the trainer speaks again.
        let heard = link.fec_heard(now + FEC_SILENCE_TIMEOUT + Duration::from_secs(5));
        assert_eq!(connection_changes(&heard), vec![(ANT_FEC_ADDRESS, true)]);
    }

    #[test]
    fn should_keep_the_trainer_until_it_has_been_silent_for_the_whole_timeout() {
        let now = Instant::now();
        let mut link = trainer_live(now);
        let just_short = FEC_SILENCE_TIMEOUT - Duration::from_millis(1);
        assert!(link.check_silence(now + just_short).is_empty());
        assert!(link.connected);
    }

    #[test]
    fn should_report_the_trainer_gone_once_silent_for_the_timeout() {
        let now = Instant::now();
        let mut link = trainer_live(now);
        let effects = link.check_silence(now + FEC_SILENCE_TIMEOUT);
        assert_eq!(connection_changes(&effects), vec![(ANT_FEC_ADDRESS, false)]);
        assert!(!link.connected);
        // Once, not every loop after.
        assert!(link.check_silence(now + FEC_SILENCE_TIMEOUT * 2).is_empty());
    }

    #[test]
    fn should_leave_the_strap_connected_when_the_trainer_goes_silent() {
        let now = Instant::now();
        let mut link = both_live(now);
        let effects = link.check_silence(now + FEC_SILENCE_TIMEOUT);
        assert_eq!(connection_changes(&effects), vec![(ANT_FEC_ADDRESS, false)]);
        assert!(link.hr_connected);
    }

    #[test]
    fn should_not_time_out_a_trainer_that_was_never_connected() {
        let now = Instant::now();
        let mut link = AntLink::default();
        link.fec_heard(now);
        assert!(link
            .check_silence(now + FEC_SILENCE_TIMEOUT * 10)
            .is_empty());
    }

    #[test]
    fn should_not_time_out_when_the_clock_reads_earlier_than_the_last_page() {
        let now = Instant::now() + Duration::from_secs(60);
        let mut link = trainer_live(now);
        assert!(link.check_silence(now - Duration::from_secs(30)).is_empty());
    }

    #[test]
    fn should_reconnect_a_silent_trainer_only_when_asked_again() {
        // Silence clears the request: getting the trainer back is the Devices
        // page's call (auto-reconnect, or the rider), not the link's.
        let now = Instant::now();
        let mut link = trainer_live(now);
        link.check_silence(now + FEC_SILENCE_TIMEOUT);
        let back = link.fec_heard(now + FEC_SILENCE_TIMEOUT * 2);
        assert!(connection_changes(&back).is_empty());
        assert_eq!(discoveries(&back), vec![ANT_FEC_ADDRESS]);
    }

    #[test]
    fn should_leave_the_trainer_connected_when_the_strap_is_disconnected() {
        let now = Instant::now();
        let mut link = both_live(now);
        let effects = link.disconnect_hr();
        assert_eq!(connection_changes(&effects), vec![(ANT_HR_ADDRESS, false)]);
        assert_eq!(closed(&effects), vec![HR_CHANNEL]);
        assert!(link.connected);
    }

    #[test]
    fn should_leave_the_strap_connected_when_the_trainer_is_disconnected() {
        let now = Instant::now();
        let mut link = both_live(now);
        let effects = link.disconnect_trainer();
        assert_eq!(connection_changes(&effects), vec![(ANT_FEC_ADDRESS, false)]);
        assert_eq!(closed(&effects), vec![FEC_CHANNEL]);
        assert!(link.hr_connected);
    }

    #[test]
    fn should_announce_a_strap_once_however_often_it_is_heard() {
        let mut link = AntLink::default();
        let first = link.hr_heard(120);
        let second = link.hr_heard(121);
        assert_eq!(connection_changes(&first), vec![(ANT_HR_ADDRESS, true)]);
        assert!(connection_changes(&second).is_empty());
    }

    #[test]
    fn should_relist_a_live_strap_after_a_scan_without_reconnecting_it() {
        let now = Instant::now();
        let mut link = both_live(now);
        link.scan(true);
        let heard = link.hr_heard(130);
        assert_eq!(discoveries(&heard), vec![ANT_HR_ADDRESS]);
        assert!(connection_changes(&heard).is_empty());
    }

    #[test]
    fn should_rearm_only_the_trainer_search_when_scanning_without_a_trainer() {
        let mut link = AntLink::default();
        link.hr_heard(120);
        assert_eq!(opened(&link.scan(true)), vec![FEC_CHANNEL]);
    }

    #[test]
    fn should_not_restart_a_connected_trainer_on_scan() {
        let now = Instant::now();
        let mut link = trainer_live(now);
        assert!(opened(&link.scan(true)).is_empty());
    }

    #[test]
    fn should_report_every_device_gone_when_the_stick_is_lost() {
        let now = Instant::now();
        let mut link = both_live(now);
        let effects = link.stick_lost();
        assert_eq!(
            connection_changes(&effects),
            vec![(ANT_FEC_ADDRESS, false), (ANT_HR_ADDRESS, false)]
        );
    }

    #[test]
    fn should_reopen_a_dead_channel_the_rider_did_not_shut() {
        let link = AntLink::default();
        assert_eq!(opened(&link.channel_dead(FEC_CHANNEL)), vec![FEC_CHANNEL]);
        assert_eq!(opened(&link.channel_dead(HR_CHANNEL)), vec![HR_CHANNEL]);
        assert!(link.channel_dead(0x07).is_empty());
    }

    #[test]
    fn should_leave_a_trainer_channel_the_rider_shut_dead() {
        let mut link = trainer_live(Instant::now());
        link.disconnect_trainer();
        assert!(link.channel_dead(FEC_CHANNEL).is_empty());
        // The strap's channel was not shut, so it still comes back.
        assert_eq!(opened(&link.channel_dead(HR_CHANNEL)), vec![HR_CHANNEL]);
    }

    #[test]
    fn should_pass_on_the_heart_rate_the_strap_sent() {
        let mut link = AntLink::default();
        let effects = link.hr_heard(142);
        let readings: Vec<&LiveReadings> = effects
            .iter()
            .filter_map(|e| match e {
                Effect::Emit(DeviceEvent::Readings(r)) => Some(r),
                _ => None,
            })
            .collect();
        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].heart_rate_bpm, Some(142));
        assert!(matches!(readings[0].source, ReadingSource::Ant));
    }

    #[test]
    fn should_leave_a_channel_the_rider_shut_dead() {
        let mut link = both_live(Instant::now());
        link.disconnect_hr();
        assert!(link.channel_dead(HR_CHANNEL).is_empty());
    }

    // A disconnect the rider asked for has to stay done. Every one of these
    // used to be undone within seconds: the dropout rescan the Devices page
    // starts on any disconnect reopened the muted channel.

    #[test]
    fn should_keep_a_disconnected_strap_off_through_a_scan() {
        let mut link = both_live(Instant::now());
        link.disconnect_hr();
        let effects = link.scan(true);
        assert!(!opened(&effects).contains(&HR_CHANNEL));
        assert!(
            link.hr_heard(140).is_empty(),
            "a muted strap must stay quiet"
        );
    }

    #[test]
    fn should_keep_a_disconnected_trainer_off_through_a_scan() {
        let now = Instant::now();
        let mut link = trainer_live(now);
        link.disconnect_trainer();
        let effects = link.scan(true);
        assert!(!opened(&effects).contains(&FEC_CHANNEL));
        assert!(link.muted_channels().contains(&FEC_CHANNEL));
    }

    #[test]
    fn should_ignore_a_page_from_a_trainer_the_rider_disconnected() {
        // One may already be in flight when the channel is closed.
        let now = Instant::now();
        let mut link = trainer_live(now);
        link.disconnect_trainer();
        let late = link.fec_heard(now + Duration::from_millis(100));
        assert!(late.is_empty());
        assert!(!link.connected);
    }

    #[test]
    fn should_bring_a_disconnected_strap_back_when_asked() {
        let mut link = both_live(Instant::now());
        link.disconnect_hr();
        assert_eq!(opened(&link.connect_hr()), vec![HR_CHANNEL]);
        let heard = link.hr_heard(140);
        assert_eq!(connection_changes(&heard), vec![(ANT_HR_ADDRESS, true)]);
    }

    #[test]
    fn should_not_restart_a_live_strap_when_asked_to_connect_it() {
        let mut link = both_live(Instant::now());
        assert!(link.connect_hr().is_empty());
    }

    // ── Cadence sensor (device type 122) ────────────────────────────────────
    // A cadence-only sensor, such as the rider's Decathlon one, is not a
    // Speed & Cadence sensor (121): the 121 channel never hears it.

    /// `secs` into a test's own clock.
    fn t(secs: f32) -> Instant {
        static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *BASE.get_or_init(Instant::now) + Duration::from_secs_f32(secs)
    }

    fn cadence_readings(effects: &[Effect]) -> Vec<u32> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Emit(DeviceEvent::Readings(r)) => {
                    assert_eq!(r.source, ReadingSource::Ant);
                    r.cadence_rpm
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn should_search_for_cadence_only_sensors_on_their_own_channel() {
        // ANT+ Bike Cadence profile: device type 122, period 8102.
        assert_eq!(BC_DEVICE_TYPE, 122);
        assert_eq!(channel_config(BC_CHANNEL), Some((122, 8102)));
        let taken = [FEC_CHANNEL, CADENCE_CHANNEL, HR_CHANNEL];
        assert!(!taken.contains(&BC_CHANNEL));
    }

    #[test]
    fn should_read_crank_time_and_revolutions_from_the_back_half_of_a_cadence_page() {
        // Bytes 4–5 event time (1/1024 s), 6–7 cumulative revolutions. The
        // front half differs by page, so it must never be read for cadence.
        let page = [0x00, 0xAA, 0xBB, 0xCC, 0x00, 0x04, 0x64, 0x00];
        assert_eq!(parse_bike_cadence(&page), Some((100, 0x0400)));
        // Background pages with the page-change toggle set carry the same data.
        let battery = [0x84, 0xFF, 0x12, 0x34, 0x00, 0x04, 0x64, 0x00];
        assert_eq!(parse_bike_cadence(&battery), Some((100, 0x0400)));
        assert_eq!(parse_bike_cadence(&[0x00; 7]), None);
    }

    #[test]
    fn should_announce_a_cadence_sensor_on_its_first_page() {
        let mut link = AntLink::default();
        let first = link.cadence_page(10, 0, t(0.0));
        assert_eq!(discoveries(&first), vec![ANT_CADENCE_ADDRESS]);
        assert_eq!(
            connection_changes(&first),
            vec![(ANT_CADENCE_ADDRESS, true)]
        );
        // One page is not a rate: there is nothing to compare it with yet.
        assert!(cadence_readings(&first).is_empty());
        let second = link.cadence_page(11, 1024, t(0.0));
        assert!(connection_changes(&second).is_empty());
        assert!(discoveries(&second).is_empty());
    }

    #[test]
    fn should_derive_cadence_from_successive_cadence_pages() {
        let mut link = AntLink::default();
        link.cadence_page(100, 0x0400, t(0.0));
        // 3 revs in 2048 ticks (2 s) = 90 rpm.
        assert_eq!(
            cadence_readings(&link.cadence_page(103, 0x0C00, t(0.0))),
            vec![90]
        );
    }

    #[test]
    fn should_derive_cadence_across_the_counter_wrap() {
        let mut link = AntLink::default();
        link.cadence_page(0xFFFF, 0xFC00, t(0.0));
        // 1 rev, 1 s later, with both counters wrapping through zero.
        assert_eq!(
            cadence_readings(&link.cadence_page(0x0000, 0x0000, t(0.0))),
            vec![60]
        );
    }

    #[test]
    fn should_report_no_cadence_while_the_cranks_are_still() {
        // A sensor repeats its last crank event until the next one, so an
        // unchanged event time is no new information — not 0 rpm, yet.
        let mut link = AntLink::default();
        link.cadence_page(50, 0x2000, t(0.0));
        assert!(cadence_readings(&link.cadence_page(50, 0x2000, t(0.25))).is_empty());
    }

    #[test]
    fn should_report_zero_cadence_when_the_rider_coasts() {
        // Pedalling at 60, then coasting: the sensor goes on sending the
        // same crank event four times a second. That is 0 rpm, not a held
        // 60 for ten seconds and then a sensor taken for lost.
        let mut link = AntLink::default();
        link.cadence_page(10, 0, t(0.0));
        assert_eq!(
            cadence_readings(&link.cadence_page(11, 1024, t(1.0))),
            vec![60]
        );
        let mut coasting = Vec::new();
        let mut s = 1.25;
        while s <= 6.0 {
            coasting.extend(cadence_readings(&link.cadence_page(11, 1024, t(s))));
            s += 0.25;
        }
        assert_eq!(coasting.first(), Some(&0), "{coasting:?}");
        assert!(coasting.iter().all(|&rpm| rpm == 0), "{coasting:?}");
        // From 4 s — three seconds after the last turn — every page says so.
        assert_eq!(coasting.len(), 9, "{coasting:?}");
    }

    #[test]
    fn should_report_cadence_without_a_trainer() {
        // A broadcast sensor of its own, like the strap.
        let mut link = AntLink::default();
        assert!(!link.connected);
        link.cadence_page(0, 0, t(0.0));
        assert_eq!(
            cadence_readings(&link.cadence_page(1, 1024, t(0.0))),
            vec![60]
        );
    }

    #[test]
    fn should_leave_the_trainer_and_strap_alone_when_cadence_is_disconnected() {
        let now = Instant::now();
        let mut link = both_live(now);
        link.cadence_page(0, 0, t(0.0));
        let effects = link.disconnect_cadence();
        assert_eq!(closed(&effects), vec![BC_CHANNEL]);
        assert_eq!(
            connection_changes(&effects),
            vec![(ANT_CADENCE_ADDRESS, false)]
        );
        assert!(link.connected && link.hr_connected);
    }

    #[test]
    fn should_keep_a_disconnected_cadence_sensor_quiet_and_shut() {
        let mut link = AntLink::default();
        link.cadence_page(0, 0, t(0.0));
        link.disconnect_cadence();
        assert!(link.cadence_page(1, 1024, t(0.0)).is_empty());
        assert!(!opened(&link.scan(true)).contains(&BC_CHANNEL));
        assert!(link.muted_channels().contains(&BC_CHANNEL));
        assert!(link.channel_dead(BC_CHANNEL).is_empty());
    }

    #[test]
    fn should_bring_a_disconnected_cadence_sensor_back_without_a_stale_rate() {
        let mut link = AntLink::default();
        link.cadence_page(0, 0, t(0.0));
        link.disconnect_cadence();
        assert_eq!(opened(&link.connect_cadence()), vec![BC_CHANNEL]);
        // The first page back pairs with nothing from before the disconnect:
        // 500 revs across the gap is not a cadence.
        let back = link.cadence_page(500, 2048, t(0.0));
        assert_eq!(connection_changes(&back), vec![(ANT_CADENCE_ADDRESS, true)]);
        assert!(cadence_readings(&back).is_empty());
    }

    #[test]
    fn should_not_restart_a_live_cadence_sensor_when_asked_to_connect_it() {
        let mut link = AntLink::default();
        link.cadence_page(0, 0, t(0.0));
        assert!(link.connect_cadence().is_empty());
    }

    #[test]
    fn should_reopen_a_cadence_channel_that_stopped_listening() {
        let link = AntLink::default();
        assert_eq!(opened(&link.channel_dead(BC_CHANNEL)), vec![BC_CHANNEL]);
    }

    #[test]
    fn should_report_the_cadence_sensor_gone_with_the_stick() {
        let mut link = AntLink::default();
        link.cadence_page(0, 0, t(0.0));
        let effects = link.stick_lost();
        assert_eq!(
            connection_changes(&effects),
            vec![(ANT_CADENCE_ADDRESS, false)]
        );
        // And no rate across the gap when it returns.
        assert!(cadence_readings(&link.cadence_page(400, 4096, t(0.0))).is_empty());
        assert_eq!(
            cadence_readings(&link.cadence_page(401, 5120, t(0.0))),
            vec![60]
        );
    }

    #[test]
    fn should_relist_a_live_cadence_sensor_after_a_scan_without_reconnecting_it() {
        let mut link = AntLink::default();
        link.cadence_page(0, 0, t(0.0));
        link.scan(true);
        let heard = link.cadence_page(1, 1024, t(0.0));
        assert_eq!(discoveries(&heard), vec![ANT_CADENCE_ADDRESS]);
        assert!(connection_changes(&heard).is_empty());
    }

    #[test]
    fn should_classify_the_cadence_address_as_its_own_sensor() {
        assert_eq!(
            classify_address(ANT_CADENCE_ADDRESS),
            Some(AntDevice::Cadence)
        );
    }

    #[test]
    fn should_bring_a_disconnected_trainer_back_when_asked() {
        let now = Instant::now();
        let mut link = trainer_live(now);
        link.disconnect_trainer();
        assert_eq!(opened(&link.connect_trainer(now)), vec![FEC_CHANNEL]);
        let heard = link.fec_heard(now + Duration::from_secs(1));
        assert_eq!(connection_changes(&heard), vec![(ANT_FEC_ADDRESS, true)]);
    }

    #[test]
    fn should_keep_the_riders_disconnects_when_the_stick_comes_back() {
        let mut link = both_live(Instant::now());
        link.disconnect_hr();
        link.disconnect_trainer();
        link.stick_lost();
        assert_eq!(link.muted_channels(), vec![FEC_CHANNEL, HR_CHANNEL]);
    }

    // ── Channel recovery ────────────────────────────────────────────────────
    // A channel that stops searching is inert, and the stick reports that once
    // and never again. Missing it left a trainer switched on late invisible for
    // the rest of the run.

    #[test]
    fn should_report_the_channel_when_its_search_times_out() {
        let data = [FEC_CHANNEL, RESPONSE_IS_EVENT, EVENT_RX_SEARCH_TIMEOUT];
        assert_eq!(dead_channel_event(&data), Some(FEC_CHANNEL));
    }

    #[test]
    fn should_report_the_channel_when_it_is_closed() {
        let data = [HR_CHANNEL, RESPONSE_IS_EVENT, EVENT_CHANNEL_CLOSED];
        assert_eq!(dead_channel_event(&data), Some(HR_CHANNEL));
    }

    #[test]
    fn should_ignore_an_event_that_leaves_the_channel_listening() {
        // 0x03 = EVENT_TX, which says nothing about the channel being alive or
        // dead. Reopening on it would restart the search on a working channel.
        let data = [FEC_CHANNEL, RESPONSE_IS_EVENT, 0x03];
        assert_eq!(dead_channel_event(&data), None);
    }

    #[test]
    fn should_ignore_a_reply_to_a_command_rather_than_an_event() {
        // Message id 0x51 = our own SET_CHANNEL_ID being acknowledged. Only a
        // message id of 0x01 marks the frame as an event.
        let data = [FEC_CHANNEL, MSG_SET_CHANNEL_ID, 0x00];
        assert_eq!(dead_channel_event(&data), None);
    }

    #[test]
    fn should_ignore_a_truncated_channel_response() {
        assert_eq!(dead_channel_event(&[]), None);
        assert_eq!(dead_channel_event(&[FEC_CHANNEL]), None);
        assert_eq!(dead_channel_event(&[FEC_CHANNEL, RESPONSE_IS_EVENT]), None);
    }

    #[test]
    fn should_know_how_to_reopen_every_channel_it_opens() {
        assert_eq!(
            channel_config(FEC_CHANNEL),
            Some((FEC_DEVICE_TYPE, FEC_CHANNEL_PERIOD))
        );
        assert_eq!(
            channel_config(CADENCE_CHANNEL),
            Some((SC_DEVICE_TYPE, SC_CHANNEL_PERIOD))
        );
        assert_eq!(
            channel_config(HR_CHANNEL),
            Some((HR_DEVICE_TYPE, HR_CHANNEL_PERIOD))
        );
    }

    #[test]
    fn should_not_reopen_a_channel_this_build_never_opened() {
        assert_eq!(channel_config(0x07), None);
    }

    #[test]
    fn should_ask_the_stick_to_search_forever() {
        // 0xFF is the only value that means "no timeout"; the stick's default
        // of 10 gives the trainer 25 seconds and then shuts the channel.
        assert_eq!(SEARCH_TIMEOUT_INFINITE, 0xFF);
        let msg = encode_message(
            MSG_SET_SEARCH_TIMEOUT,
            &[FEC_CHANNEL, SEARCH_TIMEOUT_INFINITE],
        );
        assert_eq!(
            msg[..4],
            [ANT_SYNC, 0x02, MSG_SET_SEARCH_TIMEOUT, FEC_CHANNEL]
        );
        assert_eq!(msg[4], 0xFF);
    }

    // ── Address routing ─────────────────────────────────────────────────────
    // The HR strap and the trainer share a stick but nothing else. Conflating
    // them reported a trainer that was switched off as connected.

    #[test]
    fn should_classify_the_fec_address_as_the_trainer() {
        assert_eq!(classify_address(ANT_FEC_ADDRESS), Some(AntDevice::Trainer));
    }

    #[test]
    fn should_classify_the_hr_address_as_a_broadcast_strap_not_the_trainer() {
        assert_eq!(classify_address(ANT_HR_ADDRESS), Some(AntDevice::HeartRate));
    }

    #[test]
    fn should_classify_an_unrecognised_ant_address_as_unknown() {
        assert_eq!(classify_address("ant:power"), Some(AntDevice::Unknown));
    }

    #[test]
    fn should_not_classify_a_bluetooth_address_as_ant() {
        assert_eq!(classify_address("C4:2F:90:1A:BB:07"), None);
        // A BLE name that merely starts with the same letters is not an address.
        assert_eq!(classify_address("antique-trainer"), None);
    }

    #[test]
    fn should_compute_xor_checksum() {
        // A4 ^ 01 ^ 4A ^ 00 = 0xEF
        assert_eq!(checksum(&[0xA4, 0x01, 0x4A, 0x00]), 0xEF);
    }

    #[test]
    fn should_encode_message_with_sync_len_and_checksum() {
        // Reset System: A4 01 4A 00 EF
        let msg = encode_message(MSG_RESET_SYSTEM, &[0x00]);
        assert_eq!(msg, vec![0xA4, 0x01, 0x4A, 0x00, 0xEF]);
    }

    #[test]
    fn should_build_target_power_page_in_quarter_watts() {
        // 200 W → 800 = 0x0320 little-endian
        let page = build_target_power_page(200);
        assert_eq!(page, [0x31, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x20, 0x03]);
    }

    #[test]
    fn should_build_track_resistance_page_for_flat_road() {
        // 0% → (0 + 200) × 100 = 20000 = 0x4E20 LE; Crr byte 80 = 0.004
        let page = build_track_resistance_page(0.0);
        assert_eq!(page, [0x33, 0xFF, 0xFF, 0xFF, 0xFF, 0x20, 0x4E, 80]);
    }

    #[test]
    fn should_build_track_resistance_page_for_climb_and_descent() {
        // 6% → 20600 = 0x5078 LE
        assert_eq!(
            build_track_resistance_page(6.0),
            [0x33, 0xFF, 0xFF, 0xFF, 0xFF, 0x78, 0x50, 80]
        );
        // −5% → 19500 = 0x4C2C LE
        assert_eq!(
            build_track_resistance_page(-5.0),
            [0x33, 0xFF, 0xFF, 0xFF, 0xFF, 0x2C, 0x4C, 80]
        );
    }

    #[test]
    fn should_clamp_track_resistance_grade() {
        // 45% clamps to 20% → 22000 = 0x55F0 LE
        assert_eq!(
            build_track_resistance_page(45.0),
            [0x33, 0xFF, 0xFF, 0xFF, 0xFF, 0xF0, 0x55, 80]
        );
    }

    #[test]
    fn should_parse_power_and_cadence_from_specific_trainer_page() {
        // page 25, cadence 90, accumulated 0, instantaneous power 250 (0x0FA)
        let payload = [0x19, 0x05, 0x5A, 0x00, 0x00, 0xFA, 0x00, 0x00];
        let r = parse_specific_trainer(&payload).unwrap();
        assert_eq!(r.power_watts, Some(250));
        assert_eq!(r.cadence_rpm, Some(90));
    }

    #[test]
    fn should_treat_invalid_power_and_cadence_as_none() {
        // cadence 0xFF (invalid), instantaneous power 0xFFF (invalid)
        let payload = [0x19, 0x05, 0xFF, 0x00, 0x00, 0xFF, 0x0F, 0x00];
        let r = parse_specific_trainer(&payload).unwrap();
        assert_eq!(r.power_watts, None);
        assert_eq!(r.cadence_rpm, None);
    }

    #[test]
    fn should_treat_a_trainer_cadence_of_zero_as_no_reading() {
        // A real page from an Elite Drivo at 68 W (2026-10-23). The Drivo measures
        // no cadence and sends 0 rather than 0xFF, at every power.
        let payload = [0x19, 0x55, 0x00, 0xCC, 0x00, 0x44, 0x00, 0x30];
        let r = parse_specific_trainer(&payload).unwrap();
        assert_eq!(r.power_watts, Some(68));
        assert_eq!(r.cadence_rpm, None);
    }

    #[test]
    fn should_keep_a_trainer_cadence_of_one_rpm() {
        // The other side of the zero boundary: 1 rpm is a measurement.
        let payload = [0x19, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00];
        let r = parse_specific_trainer(&payload).unwrap();
        assert_eq!(r.cadence_rpm, Some(1));
    }

    #[test]
    fn should_show_a_bluetooth_cadence_sensor_beside_a_trainer_that_sends_zero() {
        // Ride #20 recorded 0 rpm for all 2,820 s: the Drivo's 0 arrived over
        // ANT+ four times a second, and ANT+ outranks a BLE sensor in the merge.
        use crate::data::session::ReadingsTracker;
        let mut tracker = ReadingsTracker::default();
        let now = Instant::now();
        let drivo = [0x19, 0x55, 0x00, 0xCC, 0x00, 0x44, 0x00, 0x30];
        tracker.merge(parse_specific_trainer(&drivo).unwrap(), now);
        tracker.merge(
            LiveReadings {
                cadence_rpm: Some(88),
                source: ReadingSource::Ble,
                ..Default::default()
            },
            now,
        );
        tracker.merge(parse_specific_trainer(&drivo).unwrap(), now);
        assert_eq!(tracker.current(now).cadence_rpm, Some(88));
    }

    #[test]
    fn should_label_trainer_pages_as_ant() {
        // The merge ranks readings by radio, so an unlabelled FE-C page would
        // be taken for BLE and lose to whatever else is connected.
        let specific = [0x19, 0x00, 0x5A, 0x00, 0x00, 0xFA, 0x00, 0x00];
        let general = [0x10, 0x19, 0x00, 0x00, 0x10, 0x27, 0x8C, 0x24];
        assert_eq!(
            parse_specific_trainer(&specific).unwrap().source,
            ReadingSource::Ant
        );
        assert_eq!(
            parse_general_fe(&general).unwrap().source,
            ReadingSource::Ant
        );
    }

    #[test]
    fn should_convert_general_fe_speed_to_kmh() {
        // 0x2710 = 10,000 mm/s = 36 km/h.
        let general = [0x10, 0x19, 0x00, 0x00, 0x10, 0x27, 0x8C, 0x24];
        let speed = parse_general_fe(&general).unwrap().speed_kmh.unwrap();
        assert!((speed - 36.0).abs() < 1e-3, "speed {speed}");
    }

    #[test]
    fn should_reconstruct_12bit_power() {
        // power = 0x123 = 291: lsb 0x23, msb nibble 0x1
        let payload = [0x19, 0x00, 0x50, 0x00, 0x00, 0x23, 0x01, 0x00];
        let r = parse_specific_trainer(&payload).unwrap();
        assert_eq!(r.power_watts, Some(291));
    }

    #[test]
    fn should_reject_wrong_page_for_specific_trainer() {
        assert!(parse_specific_trainer(&[0x10, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert!(parse_specific_trainer(&[0x19, 0, 0]).is_none());
    }

    #[test]
    fn should_extract_revs_and_time_from_speed_cadence_page() {
        // cadence event time 0x0400 (LE), cadence revs 0x0064 (LE) = 100
        let payload = [0x00, 0x04, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(parse_speed_cadence(&payload), Some((100, 0x0400)));
    }

    #[test]
    fn should_derive_60_rpm_from_one_rev_per_second() {
        // 1 revolution in 1024 ticks (1 s) → 60 rpm, via compute_cadence_rpm
        let (r0, t0) = parse_speed_cadence(&[0x00, 0x00, 0x63, 0x00, 0, 0, 0, 0]).unwrap();
        let (r1, t1) = parse_speed_cadence(&[0x00, 0x04, 0x64, 0x00, 0, 0, 0, 0]).unwrap();
        assert_eq!(
            crate::devices::ftms::compute_cadence_rpm(r0, t0, r1, t1),
            Some(60)
        );
    }

    #[test]
    fn should_parse_computed_heart_rate_from_an_ant_hr_page() {
        // Every HR page carries computed HR in the last byte, whatever the page.
        let page = [0x04, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x8c];
        assert_eq!(parse_ant_heart_rate(&page), Some(140));
    }

    #[test]
    fn should_ignore_an_ant_hr_page_with_no_reading_yet() {
        let page = [0x00, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(parse_ant_heart_rate(&page), None);
        assert_eq!(parse_ant_heart_rate(&[0x04]), None);
    }

    #[test]
    fn should_clamp_an_implausible_ant_heart_rate() {
        let page = [0x04, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff];
        assert_eq!(parse_ant_heart_rate(&page), Some(250));
    }

    #[test]
    fn should_parse_heart_rate_from_general_page() {
        // page 16, speed invalid, HR 140
        let payload = [0x10, 0x19, 0x00, 0x00, 0xFF, 0xFF, 0x8C, 0x00];
        let r = parse_general_fe(&payload).unwrap();
        assert_eq!(r.heart_rate_bpm, Some(140));
        assert_eq!(r.power_watts, None);
    }

    #[test]
    fn should_extract_two_frames_from_one_buffer() {
        let mut buf = encode_message(MSG_RESET_SYSTEM, &[0x00]);
        buf.extend(encode_message(MSG_OPEN_CHANNEL, &[0x00]));
        let mut ids = Vec::new();
        for_each_frame(&buf, |id, _| ids.push(id));
        assert_eq!(ids, vec![MSG_RESET_SYSTEM, MSG_OPEN_CHANNEL]);
    }

    #[test]
    fn should_clamp_an_implausible_ant_cadence() {
        // Specific Trainer page, cadence 0xFE = 254 rpm. 0xFF means "invalid",
        // so 254 is the highest a trainer can claim — and the BLE path has
        // clamped it to 250 all along.
        let page = [PAGE_SPECIFIC_TRAINER, 0x00, 0xFE, 0, 0, 0, 0, 0];
        let readings = parse_specific_trainer(&page).unwrap();
        assert_eq!(readings.cadence_rpm, Some(MAX_PLAUSIBLE_CADENCE_RPM));
    }

    #[test]
    fn should_clamp_an_implausible_ant_speed() {
        // General FE page, speed 0xFFFE mm/s = 235.9 km/h. 0xFFFF is the
        // "invalid" marker, so this is the fastest a trainer can report.
        let page = [PAGE_GENERAL_FE, 0, 0, 0, 0xFE, 0xFF, 0x00, 0];
        let readings = parse_general_fe(&page).unwrap();
        assert_eq!(readings.speed_kmh, Some(MAX_PLAUSIBLE_SPEED_KMH));
    }

    #[test]
    fn should_clamp_an_implausible_general_fe_heart_rate() {
        // The FE-C page carries its own HR field, separate from the strap's,
        // and it was the one reading on either transport still unclamped.
        let page = [PAGE_GENERAL_FE, 0, 0, 0, 0, 0, 0xFB, 0];
        let readings = parse_general_fe(&page).unwrap();
        assert_eq!(readings.heart_rate_bpm, Some(MAX_PLAUSIBLE_HR_BPM));
    }
}

/// Generative tests over the ANT+ parsing and command boundary.
///
/// The stick hands over whatever arrived on the air, so both layers here are
/// untrusted: the byte stream frames are cut out of, and the 8-byte pages
/// inside them. See the module note on `ftms::property_tests` for why these sit
/// alongside the example-based tests rather than replacing them.
#[cfg(test)]
mod property_tests {
    use super::*;
    use proptest::prelude::*;

    /// A USB read as it arrives: mostly noise, but with sync bytes often enough
    /// that whole frames really are cut out and handed to the page parsers.
    fn any_usb_read() -> impl Strategy<Value = Vec<u8>> {
        let byte = prop_oneof![3 => Just(ANT_SYNC), 1 => Just(0u8), 8 => any::<u8>()];
        proptest::collection::vec(byte, 0..64)
    }

    /// An 8-byte page, weighted so the pages this app decodes actually turn up.
    fn any_page() -> impl Strategy<Value = Vec<u8>> {
        let first = prop_oneof![
            1 => Just(PAGE_GENERAL_FE),
            1 => Just(PAGE_SPECIFIC_TRAINER),
            1 => any::<u8>(),
        ];
        (first, proptest::collection::vec(any::<u8>(), 7))
            .prop_map(|(head, rest)| std::iter::once(head).chain(rest).collect())
    }

    fn any_grade() -> impl Strategy<Value = f32> {
        prop_oneof![
            8 => -100.0f32..100.0f32,
            1 => Just(f32::NAN),
            1 => Just(f32::INFINITY),
            1 => Just(f32::NEG_INFINITY),
            1 => Just(f32::MAX),
            1 => Just(f32::MIN),
        ]
    }

    proptest! {
        /// Framing never panics, and never hands out a slice it invented: a
        /// frame body has to have come from inside the buffer it was cut from.
        #[test]
        fn should_frame_any_usb_read_without_panicking(buf in any_usb_read()) {
            let mut lengths = Vec::new();
            for_each_frame(&buf, |_id, data| lengths.push(data.len()));
            for len in lengths {
                prop_assert!(len <= buf.len(), "frame body {len} exceeds buffer {}", buf.len());
            }
        }

        /// Every page parser survives arbitrary bytes at every length, not only
        /// the 8 the callers happen to pass.
        #[test]
        fn should_never_panic_on_any_page(page in proptest::collection::vec(any::<u8>(), 0..16)) {
            let _ = parse_specific_trainer(&page);
            let _ = parse_general_fe(&page);
            let _ = parse_ant_heart_rate(&page);
            let _ = parse_speed_cadence(&page);
            let _ = parse_bike_cadence(&page);
            let _ = dead_channel_event(&page);
        }

        /// The ANT+ path applies the same ceilings as the BLE path.
        ///
        /// It did not: a Specific Trainer page reported cadence up to 254 rpm
        /// where FTMS clamped at 250, and General FE speed was unclamped
        /// entirely. A rider's numbers should not depend on which radio the
        /// trainer happened to connect over.
        #[test]
        fn should_clamp_every_ant_reading(page in any_page()) {
            for readings in [parse_specific_trainer(&page), parse_general_fe(&page)]
                .into_iter()
                .flatten()
            {
                if let Some(w) = readings.power_watts {
                    prop_assert!(w <= MAX_PLAUSIBLE_POWER_W, "power {w}");
                }
                if let Some(c) = readings.cadence_rpm {
                    prop_assert!(c <= MAX_PLAUSIBLE_CADENCE_RPM, "cadence {c}");
                }
                if let Some(v) = readings.speed_kmh {
                    prop_assert!(v.is_finite(), "speed {v} is not finite");
                    prop_assert!((0.0..=MAX_PLAUSIBLE_SPEED_KMH).contains(&v), "speed {v}");
                }
                if let Some(h) = readings.heart_rate_bpm {
                    prop_assert!(h <= MAX_PLAUSIBLE_HR_BPM, "hr {h}");
                }
            }
            if let Some(bpm) = parse_ant_heart_rate(&page) {
                prop_assert!(bpm <= MAX_PLAUSIBLE_HR_BPM, "hr {bpm}");
            }
        }

        /// Track Resistance stays inside ±20 % for any grade, so a broken route
        /// can never ask the trainer for a wall.
        #[test]
        fn should_clamp_every_track_resistance_grade(grade in any_grade()) {
            let page = build_track_resistance_page(grade);
            prop_assert_eq!(page[0], PAGE_TRACK_RESISTANCE);
            let raw = u16::from_le_bytes([page[6], page[7]]);
            prop_assert!((18_000..=22_000).contains(&raw), "grade encoded as {}", raw);
        }

        /// Target power encodes in 0.25 W units without wrapping, for every
        /// target inside the ceiling the manager clamps to.
        #[test]
        fn should_encode_every_erg_target_in_quarter_watts(
            watts in 0u16..=crate::devices::ftms::MAX_ERG_TARGET_W,
        ) {
            let page = build_target_power_page(watts);
            prop_assert_eq!(page[0], PAGE_TARGET_POWER);
            prop_assert_eq!(u16::from_le_bytes([page[6], page[7]]), watts * 4);
        }

        /// A message survives its own framing: what `encode_message` writes is
        /// exactly what `for_each_frame` reads back, for any payload.
        #[test]
        fn should_round_trip_any_message_through_framing(
            id in any::<u8>(),
            payload in proptest::collection::vec(any::<u8>(), 0..64),
        ) {
            let encoded = encode_message(id, &payload);
            let mut seen = Vec::new();
            for_each_frame(&encoded, |msg_id, data| seen.push((msg_id, data.to_vec())));
            prop_assert_eq!(seen, vec![(id, payload)]);
        }
    }
}
