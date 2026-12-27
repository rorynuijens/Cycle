use anyhow::Result;
use async_channel::{Receiver, Sender};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::task::JoinHandle;

use btleplug::api::{
    Central, CentralEvent, Characteristic, Manager as BtleManager, Peripheral as BtlePeriph,
    ScanFilter, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;

use crate::data::session::{LiveReadings, ReadingSource};
use crate::devices::ant::{AntCommand, AntDevice};
use crate::devices::dfly::{DflyButtons, Shift, DFLY_BUTTONS_UUID, SHIMANO_SERVICE_UUID};
use crate::devices::ftms::{
    parse_csc_measurement, parse_cycling_power_measurement, parse_hr_measurement,
    parse_indoor_bike_data, set_simulation_command, set_target_power_command, CoastingPower,
    CrankCadence, SimParameters, SpinDown, TrainerCadence, CONTROL_POINT_UUID,
    CSC_MEASUREMENT_UUID, CSC_SERVICE_UUID, CYCLING_POWER_MEASUREMENT_UUID,
    CYCLING_POWER_SERVICE_UUID, FTMS_SERVICE_UUID, HR_MEASUREMENT_UUID, HR_SERVICE_UUID,
    INDOOR_BIKE_DATA_UUID, MAX_ERG_TARGET_W, MAX_PLAUSIBLE_POWER_W,
};
use crate::devices::ftms_control::{
    parse_control_response, parse_machine_status, take_control, ControlAction, ControlMessage,
    ControlMonitor, Handshake, MachineStatus, MACHINE_STATUS_UUID, REPLY_TIMEOUT,
};
use crate::devices::peripheral::{stable_address, Transport};

/// Commands sent from the UI thread to the Device Manager.
#[derive(Debug)]
pub enum DeviceCommand {
    StartScan,
    StopScan,
    Connect {
        address: String,
    },
    /// Get back the trainer a ride just lost: connect to it without waiting to hear it in a
    /// scan, and call off any other connection being made.
    Reconnect {
        address: String,
    },
    Disconnect {
        address: String,
    },
    SetTargetPower {
        watts: u16,
    },
    /// SIM mode: set the simulated road — grade, rolling and wind resistance, wind. The
    /// trainer adjusts resistance to it and the rider's power determines virtual speed.
    SetSimulation {
        params: SimParameters,
    },
    /// Enable or disable ERG mode (automatic resistance control) for the connected trainer.
    SetErgMode(bool),
    /// Use only this radio: scan and connect over it alone, and drop every
    /// device on the other.
    SetRadio(Transport),
}

/// The GATT profile a device was identified as, either from its advertised
/// services at scan time or from its characteristics at connect time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceType {
    FtmsTrainer,
    CyclingPowerMeter,
    HeartRateMonitor,
    CadenceSensor,
    /// Shimano Di2 shifters, heard through the rear derailleur (`devices::dfly`).
    Shifters,
    Unknown,
}

impl DeviceType {
    /// Plain-language name shown to the user (novice-friendly, no protocol jargon).
    pub fn label(&self) -> &'static str {
        match self {
            Self::FtmsTrainer => "Smart trainer",
            Self::CyclingPowerMeter => "Power meter",
            Self::HeartRateMonitor => "Heart rate monitor",
            Self::CadenceSensor => "Cadence sensor",
            Self::Shifters => "Shifters",
            Self::Unknown => "Sensor",
        }
    }

    /// Symbolic icon representing the device's role. All non-standard names
    /// are bundled in the app gresource (see data/icons/symbolic/README.md),
    /// so they resolve on every icon theme.
    pub fn icon_name(&self) -> &'static str {
        match self {
            Self::FtmsTrainer => "activity-cycling-indoor-symbolic",
            Self::CyclingPowerMeter => "speedometer-symbolic",
            Self::HeartRateMonitor => "heart-symbolic",
            Self::CadenceSensor => "rotate-cw-symbolic",
            Self::Shifters => "emblem-system-symbolic",
            Self::Unknown => "bluetooth-symbolic",
        }
    }

    pub fn as_db_str(&self) -> &'static str {
        match self {
            Self::FtmsTrainer => "trainer",
            Self::CyclingPowerMeter => "power",
            Self::HeartRateMonitor => "hr",
            Self::CadenceSensor => "cadence",
            Self::Shifters => "shifters",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "trainer" => Self::FtmsTrainer,
            "power" => Self::CyclingPowerMeter,
            "hr" => Self::HeartRateMonitor,
            "cadence" => Self::CadenceSensor,
            "shifters" => Self::Shifters,
            _ => Self::Unknown,
        }
    }
}

/// Events broadcast from the Device Manager back to the UI thread.
#[derive(Debug, Clone)]
pub enum DeviceEvent {
    PeripheralDiscovered {
        address: String,
        name: String,
        rssi: Option<i16>,
        transport: Transport,
        /// Role derived from the advertised GATT services (or the ANT+ profile).
        kind: DeviceType,
    },
    ConnectionChanged {
        address: String,
        connected: bool,
        /// Set when connecting; `None` on disconnect.
        device_type: Option<DeviceType>,
    },
    Readings(LiveReadings),
    /// A shifter button asked for a harder or easier virtual gear.
    Shift(Shift),
    /// A connect the UI asked for did not happen. Without this the Devices page
    /// waits on "Connecting…" for good, and skips the device on every rescan
    /// because a connect is still in flight.
    ConnectFailed {
        address: String,
    },
    Error(String),
    /// Non-fatal issue worth surfacing to the user (e.g. a trainer with no ERG control).
    Warning(String),
}

/// The ERG target actually sent to a trainer, whatever was asked for.
///
/// A trainer holds whatever resistance it is told to, so an out-of-range target
/// is not a display bug — it is a rider pushing against a wall mid-interval.
fn erg_target(watts: u16) -> u16 {
    watts.min(MAX_ERG_TARGET_W)
}

/// What the ANT thread is told when the rider connects (`connect`) or
/// disconnects one ANT+ device, or `None` when there is nothing to tell it.
///
/// Each device on the stick comes up and down on its own — dropping one must
/// not take the rest of the stick with it.
/// Whether `address` belongs to the radio in use. Every ANT+ address is a
/// synthetic `ant:` one, so anything else is Bluetooth.
fn uses_radio(radio: Transport, address: &str) -> bool {
    let is_ant = crate::devices::ant::classify_address(address).is_some();
    is_ant == (radio == Transport::AntPlus)
}

/// Whether a Bluetooth disconnect of `address` is a device in use being lost.
///
/// Not when the app let go of it itself, for by then no role holds it, and not while it is
/// being connected again: that attempt reports its own outcome.
fn link_lost(address: &str, held: &[&Option<String>], linking: bool) -> bool {
    !linking && held.iter().any(|h| h.as_deref() == Some(address))
}

fn ant_command_for(device: AntDevice, connect: bool) -> Option<AntCommand> {
    match (device, connect) {
        (AntDevice::Trainer, true) => Some(AntCommand::ConnectTrainer),
        (AntDevice::Trainer, false) => Some(AntCommand::DisconnectTrainer),
        // Broadcast-only, so live the moment it is heard; this only matters
        // for a strap the rider disconnected, whose channel has to reopen.
        (AntDevice::HeartRate, true) => Some(AntCommand::ConnectHr),
        (AntDevice::HeartRate, false) => Some(AntCommand::DisconnectHr),
        (AntDevice::Cadence, true) => Some(AntCommand::ConnectCadence),
        (AntDevice::Cadence, false) => Some(AntCommand::DisconnectCadence),
        (AntDevice::Unknown, _) => None,
    }
}

/// The notification readers currently running, one per connected address.
///
/// Each reader owns a `Peripheral` clone and forwards every packet it decodes to
/// the UI, so two readers on one device would double every reading the recorder
/// sees. Holding the handles is what makes "one reader per address" enforceable
/// in the task that owns them, instead of resting on the UI never sending a
/// second `Connect` — which it currently avoids only by tracking connection
/// state of its own.
#[derive(Default)]
struct Readers(HashMap<String, JoinHandle<()>>);

impl Readers {
    /// Register the reader for `address`, stopping whatever was reading it.
    ///
    /// Replacing rather than refusing keeps a reconnect able to heal a
    /// half-dead connection: the rider pressing Connect again gets a working
    /// device, not a second stream onto the same one.
    fn insert(&mut self, address: &str, handle: JoinHandle<()>) {
        if let Some(previous) = self.0.insert(address.to_string(), handle) {
            tracing::debug!("{address}: replacing a notification reader that was still running");
            previous.abort();
        }
    }

    /// Stop the reader for `address`, if one is running.
    ///
    /// On BlueZ a reader does not end when its peripheral disconnects: the stream just
    /// goes quiet. Without this the task, its `Peripheral` and its channel handle would
    /// stay alive for the life of the process.
    fn remove(&mut self, address: &str) {
        if let Some(handle) = self.0.remove(address) {
            handle.abort();
        }
    }

    /// Stop every reader — the manager itself is going away.
    fn shutdown(&mut self) {
        for (_, handle) in self.0.drain() {
            handle.abort();
        }
    }
}

/// Read an FTMS trainer: Indoor Bike Data, plus the Cycling Power and Heart
/// Rate characteristics some trainers also expose on the same connection. What
/// the trainer says about being controlled goes to `control_tx`.
///
/// The stream is open by the time this returns, so a command written afterwards
/// cannot be answered before anyone is listening.
///
/// `cadence` outlives the reader: what it has learnt about this trainer still holds after
/// a reconnect.
async fn spawn_trainer_reader(
    p: Peripheral,
    event_tx: Sender<DeviceEvent>,
    control_tx: tokio::sync::mpsc::Sender<ControlMessage>,
    cadence: Arc<Mutex<TrainerCadence>>,
) -> JoinHandle<()> {
    let stream = p.notifications().await;
    tokio::spawn(async move {
        let mut crank = CrankCadence::default();
        let mut coasting = CoastingPower::default();
        let mut spin_down = SpinDown::default();
        let mut logged_at: Option<std::time::Instant> = None;
        match stream {
            Ok(mut stream) => {
                while let Some(n) = stream.next().await {
                    let uuid = n.uuid.to_string();
                    let control = match uuid.as_str() {
                        CONTROL_POINT_UUID => parse_control_response(&n.value),
                        MACHINE_STATUS_UUID => parse_machine_status(&n.value),
                        _ => None,
                    };
                    if let Some(message) = control {
                        // Never wait here: readings matter more than a status
                        // message the manager is too busy to take.
                        if control_tx.try_send(message).is_err() {
                            tracing::warn!("Trainer message dropped: {message:?}");
                        }
                        continue;
                    }
                    if uuid == INDOOR_BIKE_DATA_UUID {
                        if let Some(data) = parse_indoor_bike_data(&n.value) {
                            let now = std::time::Instant::now();
                            // A coast the trainer has not noticed is passed on as the 0 rpm
                            // it should have reported.
                            let spinning_down =
                                spin_down.update(data.power_watts, data.speed_kmh, now);
                            let cadence_rpm =
                                data.cadence_rpm
                                    .map(|rpm| if spinning_down { 0 } else { rpm });
                            // What is recorded is worked out from these, so without them a
                            // wrong reading can't be traced afterwards.
                            if logged_at.is_none_or(|at| {
                                now.saturating_duration_since(at) >= Duration::from_secs(1)
                            }) {
                                logged_at = Some(now);
                                tracing::debug!(
                                    "Trainer reports {:?} rpm, {:?} W, {:?} km/h{}",
                                    data.cadence_rpm,
                                    data.power_watts,
                                    data.speed_kmh,
                                    if spinning_down { " (coasting)" } else { "" }
                                );
                            }
                            let readings = LiveReadings {
                                power_watts: coasting.update(
                                    cadence_rpm,
                                    data.power_watts,
                                    data.speed_kmh,
                                    now,
                                ),
                                heart_rate_bpm: data.heart_rate_bpm,
                                cadence_rpm: cadence
                                    .lock()
                                    .unwrap_or_else(PoisonError::into_inner)
                                    .update(cadence_rpm, data.speed_kmh, now),
                                speed_kmh: data.speed_kmh,
                                source: ReadingSource::Ble,
                                from_trainer: true,
                                ..Default::default()
                            };
                            if event_tx
                                .send(DeviceEvent::Readings(readings))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                    } else if uuid == CYCLING_POWER_MEASUREMENT_UUID {
                        if let Some(cpp) = parse_cycling_power_measurement(&n.value) {
                            let cadence = match (cpp.crank_revs, cpp.crank_event_time) {
                                (Some(revs), Some(time)) => {
                                    crank.update(revs, time, std::time::Instant::now())
                                }
                                _ => None,
                            };
                            let readings = LiveReadings {
                                power_watts: Some(
                                    cpp.power_watts.clamp(0, MAX_PLAUSIBLE_POWER_W as i32) as u32,
                                ),
                                cadence_rpm: cadence,
                                from_trainer: true,
                                ..Default::default()
                            };
                            if event_tx
                                .send(DeviceEvent::Readings(readings))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                    } else if uuid == HR_MEASUREMENT_UUID {
                        if let Some(hr) = parse_hr_measurement(&n.value) {
                            let readings = LiveReadings {
                                heart_rate_bpm: Some(hr),
                                from_trainer: true,
                                ..Default::default()
                            };
                            if event_tx
                                .send(DeviceEvent::Readings(readings))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                }
            }
            Err(e) => tracing::error!("notifications() failed: {e}"),
        }
    })
}

/// Read a standalone power meter's Cycling Power Measurement, deriving cadence
/// from its crank counters.
fn spawn_power_meter_reader(p: Peripheral, event_tx: Sender<DeviceEvent>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut crank = CrankCadence::default();
        match p.notifications().await {
            Ok(mut stream) => {
                while let Some(n) = stream.next().await {
                    if n.uuid.to_string() != CYCLING_POWER_MEASUREMENT_UUID {
                        continue;
                    }
                    let Some(cpp) = parse_cycling_power_measurement(&n.value) else {
                        continue;
                    };
                    let cadence = match (cpp.crank_revs, cpp.crank_event_time) {
                        (Some(revs), Some(time)) => {
                            crank.update(revs, time, std::time::Instant::now())
                        }
                        _ => None,
                    };
                    // Seen from Assioma pedals for a second at a time, mid-effort.
                    if cpp.power_watts <= 0 && cadence.is_some_and(|rpm| rpm > 0) {
                        tracing::debug!(
                            "Power meter says no power, cranks turning: {:02x?}",
                            n.value
                        );
                    }
                    let readings = LiveReadings {
                        power_watts: Some(
                            cpp.power_watts.clamp(0, MAX_PLAUSIBLE_POWER_W as i32) as u32
                        ),
                        cadence_rpm: cadence,
                        ..Default::default()
                    };
                    if event_tx
                        .send(DeviceEvent::Readings(readings))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
            Err(e) => {
                tracing::error!("notifications() failed: {e}")
            }
        }
    })
}

/// Read a dedicated heart rate monitor.
///
/// Unlike the others this reports the stream ending: BlueZ raises no error when
/// the strap goes away, and an unreported silence looks exactly like a rider
/// with a very steady heart rate.
fn spawn_hr_reader(
    p: Peripheral,
    event_tx: Sender<DeviceEvent>,
    stream_address: String,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        match p.notifications().await {
            Ok(mut stream) => {
                while let Some(n) = stream.next().await {
                    if n.uuid.to_string() != HR_MEASUREMENT_UUID {
                        continue;
                    }
                    if let Some(hr) = parse_hr_measurement(&n.value) {
                        let readings = LiveReadings {
                            heart_rate_bpm: Some(hr),
                            ..Default::default()
                        };
                        if event_tx
                            .send(DeviceEvent::Readings(readings))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
                // The stream ending means the peripheral went away —
                // BlueZ reports no error for this. Left unreported it
                // looks exactly like a rider with a very steady heart
                // rate, so say so and mark the device disconnected.
                tracing::warn!(
                    "HR notification stream ended for {stream_address} — monitor stopped reporting"
                );
                let _ = event_tx
                    .send(DeviceEvent::ConnectionChanged {
                        address: stream_address,
                        connected: false,
                        device_type: None,
                    })
                    .await;
            }
            Err(e) => tracing::error!("notifications() failed: {e}"),
        }
    })
}

/// Read a dedicated CSC cadence sensor, deriving rpm from successive crank
/// samples (the counters are cumulative and wrap — see ftms.rs).
fn spawn_cadence_reader(p: Peripheral, event_tx: Sender<DeviceEvent>) -> JoinHandle<()> {
    tokio::spawn(async move {
        // Cadence needs two successive crank samples; the
        // counters are cumulative and wrap (see ftms.rs).
        let mut crank = CrankCadence::default();
        match p.notifications().await {
            Ok(mut stream) => {
                while let Some(n) = stream.next().await {
                    if n.uuid.to_string() != CSC_MEASUREMENT_UUID {
                        continue;
                    }
                    let Some(csc) = parse_csc_measurement(&n.value) else {
                        continue;
                    };
                    let cadence = match (csc.crank_revs, csc.crank_event_time) {
                        (Some(revs), Some(time)) => {
                            crank.update(revs, time, std::time::Instant::now())
                        }
                        _ => None,
                    };
                    let Some(rpm) = cadence else { continue };
                    let readings = LiveReadings {
                        cadence_rpm: Some(rpm),
                        ..Default::default()
                    };
                    if event_tx
                        .send(DeviceEvent::Readings(readings))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
            Err(e) => {
                tracing::error!("notifications() failed: {e}")
            }
        }
    })
}

/// Read the Di2 hood buttons, sending one [`DeviceEvent::Shift`] per gear they ask for.
///
/// Like the heart rate reader this reports the stream ending: the derailleur goes to sleep
/// when the bike stands still, and the Devices page has to know to look for it again.
fn spawn_shifter_reader(
    p: Peripheral,
    event_tx: Sender<DeviceEvent>,
    stream_address: String,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        match p.notifications().await {
            Ok(mut stream) => {
                // A fresh link starts every channel again — see `DflyButtons`.
                let mut buttons = DflyButtons::default();
                while let Some(n) = stream.next().await {
                    if n.uuid.to_string() != DFLY_BUTTONS_UUID {
                        continue;
                    }
                    // Button presses, not personal data; the format is still being learnt.
                    tracing::debug!("D-Fly packet: {:02x?}", n.value);
                    for shift in buttons.update(&n.value) {
                        if event_tx.send(DeviceEvent::Shift(shift)).await.is_err() {
                            return;
                        }
                    }
                }
                tracing::info!("Shifter stream ended for {stream_address}");
                let _ = event_tx
                    .send(DeviceEvent::ConnectionChanged {
                        address: stream_address,
                        connected: false,
                        device_type: None,
                    })
                    .await;
            }
            Err(e) => tracing::error!("notifications() failed: {e}"),
        }
    })
}

/// What the rider is told when the derailleur will not stay connected.
const PAIR_SHIFTERS_FIRST: &str =
    "Shifters keep dropping the connection: pair them in Settings → Bluetooth first";

/// What the rider is told when the computer's Bluetooth crashed and is back.
const BLUETOOTH_RESTARTED: &str =
    "Bluetooth on this computer restarted — reconnecting your devices";

/// What the rider is told when it does not come back.
const BLUETOOTH_GONE: &str = "Bluetooth on this computer has stopped working";

/// How often the adapter is checked. One that crashes is back within about 3 s.
const ADAPTER_CHECK: Duration = Duration::from_secs(2);

/// Checks without any adapter before the rider is told it is gone: 10 s.
const ADAPTER_GONE_AFTER: u32 = 5;

/// What became of the Bluetooth adapter.
enum AdapterNews {
    /// The one in use just went, and every connection on it.
    Lost,
    /// There has been none for a while. The watch goes on.
    Gone,
    /// This one is there now, in place of the one in use or of none. With the `same_name`,
    /// whatever was started on it since it returned is good.
    Found { adapter: Adapter, same_name: bool },
}

/// What one check of the adapter means.
#[derive(Debug, PartialEq, Eq)]
enum AdapterCheck {
    Same,
    Lost,
    Missing,
    Gone,
    New,
}

/// Judge a check: `held` is the adapter in use, `present` the one BlueZ lists now, and
/// `absent` how many checks in a row found none before this one.
///
/// BlueZ failing to answer once is not a crash: the same adapter, never seen gone, stays,
/// for replacing it would drop every sensor.
fn judge_adapter(held: Option<&str>, present: Option<&str>, absent: u32) -> AdapterCheck {
    match present {
        Some(name) if held == Some(name) && absent == 0 => AdapterCheck::Same,
        Some(_) => AdapterCheck::New,
        None if held.is_some() && absent == 0 => AdapterCheck::Lost,
        None if held.is_some() && absent + 1 == ADAPTER_GONE_AFTER => AdapterCheck::Gone,
        None => AdapterCheck::Missing,
    }
}

async fn first_adapter(manager: &Manager) -> Option<Adapter> {
    match manager.adapters().await {
        Ok(adapters) => adapters.into_iter().next(),
        Err(e) => {
            tracing::debug!("Failed to list BLE adapters: {e}");
            None
        }
    }
}

/// The adapter's name, such as `hci0`, or `None` when BlueZ no longer has it.
async fn adapter_name(adapter: &Adapter) -> Option<String> {
    let info = adapter.adapter_info().await.ok()?;
    info.split_whitespace().next().map(str::to_string)
}

/// Report when the adapter in use goes, and when there is one to use instead.
///
/// It asks, because btleplug has no event for an adapter that is removed. On its own task:
/// BlueZ can take long to answer while an adapter is crashing.
async fn watch_adapter(
    manager: Manager,
    mut in_use: Option<Adapter>,
    news: tokio::sync::mpsc::Sender<AdapterNews>,
) {
    let mut held = match &in_use {
        Some(adapter) => adapter_name(adapter).await,
        None => None,
    };
    let mut absent = 0;
    while !news.is_closed() {
        tokio::time::sleep(ADAPTER_CHECK).await;
        if absent == 0 {
            if let Some(adapter) = &in_use {
                if adapter_name(adapter).await.is_some() {
                    continue;
                }
            }
        }
        let found = first_adapter(&manager).await;
        let present = match &found {
            Some(adapter) => adapter_name(adapter).await,
            None => None,
        };
        let told = match judge_adapter(held.as_deref(), present.as_deref(), absent) {
            AdapterCheck::Same => Ok(()),
            AdapterCheck::Missing => {
                absent = absent.saturating_add(1);
                Ok(())
            }
            AdapterCheck::Lost => {
                absent = 1;
                news.send(AdapterNews::Lost).await
            }
            AdapterCheck::Gone => {
                absent = absent.saturating_add(1);
                news.send(AdapterNews::Gone).await
            }
            AdapterCheck::New => {
                let Some(adapter) = found else { continue };
                absent = 0;
                let same_name = held == present;
                held = present;
                in_use = Some(adapter.clone());
                news.send(AdapterNews::Found { adapter, same_name }).await
            }
        };
        if told.is_err() {
            break;
        }
    }
}

/// Pass on what BlueZ reports about the devices of `adapter`.
async fn forward_events(adapter: Adapter, tx: tokio::sync::mpsc::Sender<CentralEvent>) {
    match adapter.events().await {
        Ok(mut stream) => {
            while let Some(event) = stream.next().await {
                if tx.send(event).await.is_err() {
                    break;
                }
            }
        }
        Err(e) => tracing::error!("BLE event stream: {e}"),
    }
}

/// Runs in a background tokio task.
/// The UI communicates exclusively via channels — GTK's main loop stays separate.
pub struct DeviceManager {
    cmd_rx: Receiver<DeviceCommand>,
    event_tx: Sender<DeviceEvent>,
}

impl DeviceManager {
    pub fn new() -> (Self, Sender<DeviceCommand>, Receiver<DeviceEvent>) {
        let (cmd_tx, cmd_rx) = async_channel::bounded(64);
        let (event_tx, event_rx) = async_channel::bounded(256);
        (Self { cmd_rx, event_tx }, cmd_tx, event_rx)
    }

    pub async fn run(self) -> Result<()> {
        tracing::info!("Device manager started");

        // Attempt to get a BLE adapter; non-fatal if the machine has none.
        let ble_manager = Manager::new()
            .await
            .inspect_err(|e| tracing::warn!("Failed to init BLE manager: {e}"))
            .ok();
        let mut adapter: Option<Adapter> = match &ble_manager {
            Some(manager) => first_adapter(manager).await,
            None => None,
        };
        if adapter.is_some() {
            tracing::info!("BLE adapter ready");
        } else {
            tracing::warn!("No BLE adapter found — BLE disabled until one appears");
        }
        let (adapter_tx, mut adapter_rx) = tokio::sync::mpsc::channel::<AdapterNews>(4);
        if let Some(manager) = ble_manager {
            tokio::spawn(watch_adapter(manager, adapter.clone(), adapter_tx));
        }

        // Internal channel: a spawned task forwards btleplug CentralEvents here.
        let (ble_tx, mut ble_rx) = tokio::sync::mpsc::channel::<CentralEvent>(64);

        // One subscription for the life of the adapter, not one per scan.
        // `adapter.events()` is a broadcast that is independent of scan state —
        // it simply goes quiet between scans — so subscribing per StartScan left
        // a task and a stream behind on every scan, and delivered every later
        // advertisement once per scan ever started, during exactly the ride where
        // the radio was already struggling.
        let mut forwarder = adapter
            .clone()
            .map(|adapter| tokio::spawn(forward_events(adapter, ble_tx.clone())));

        // State owned by the select loop (all non-Send, kept on this task).
        let mut discovered: HashMap<String, Peripheral> = HashMap::new();
        let mut trainer: Option<Peripheral> = None;
        let mut trainer_address: Option<String> = None;
        let mut ctrl_char: Option<Characteristic> = None;
        let mut power_meter: Option<Peripheral> = None;
        let mut power_meter_address: Option<String> = None;
        let mut hr_monitor: Option<Peripheral> = None;
        let mut hr_monitor_address: Option<String> = None;
        let mut cadence_sensor: Option<Peripheral> = None;
        let mut cadence_sensor_address: Option<String> = None;
        let mut shifters: Option<Peripheral> = None;
        let mut shifters_address: Option<String> = None;
        // ERG mode: only send SetTargetPower to the trainer when enabled.
        // Default true; overridden by SetErgMode commands from the UI.
        let mut erg_enabled = true;
        // The last target or gradient asked for, also while no trainer was there to hear
        // it. A trainer that lost its link still holds the one from before, so it is told
        // again when it returns: a ride paused meanwhile sends nothing itself.
        let mut last_resistance: Option<Vec<u8>> = None;
        // What the trainer says about being controlled, from its reader.
        let (control_tx, mut control_rx) = tokio::sync::mpsc::channel::<ControlMessage>(64);
        let mut control = ControlMonitor::default();
        // One notification reader per connected address — see [`Readers`].
        let mut readers = Readers::default();
        // By address, kept across reconnects: see `TrainerCadence`.
        let mut trainer_cadence: HashMap<String, Arc<Mutex<TrainerCadence>>> = HashMap::new();

        // ── ANT+ trainer support ──────────────────────────────────────────────
        // The ANT stick is driven by blocking libusb I/O, so it lives on its own
        // std::thread and communicates over channels — readings/connection events
        // come back on event_tx (shared with BLE), commands go out on ant_tx.
        let (ant_tx, ant_rx) = std::sync::mpsc::channel::<crate::devices::ant::AntCommand>();
        let ant_event_tx = self.event_tx.clone();
        std::thread::spawn(move || crate::devices::ant::run(ant_event_tx, ant_rx));
        // Tracks whether an ANT trainer is the active ERG target, so the BLE path
        // doesn't log a spurious "no trainer connected" warning every second.
        let mut ant_connected = false;
        // The one radio in use — see `DeviceCommand::SetRadio`. ANT+ until the
        // UI says otherwise, which it does before it asks for anything else.
        let mut radio = Transport::AntPlus;
        let mut disconnect_now: Vec<String> = Vec::new();
        // Connections being made, by address, and where each reports. They take
        // turns: BlueZ refuses to make two at once.
        let (link_tx, mut link_rx) = tokio::sync::mpsc::channel::<Link>(16);
        let link_turn = Arc::new(tokio::sync::Mutex::new(()));
        let mut linking: HashMap<String, JoinHandle<()>> = HashMap::new();
        // The Devices page wants a scan running: asked for, and not stopped since. It waits
        // while a connection is being made, and a new adapter takes it over from the one
        // that went.
        let mut scan_wanted = false;
        let mut scan_log = ScanLog::default();
        let mut adapter_changed = false;
        let mut forget_discovered = false;
        let mut drop_all = false;

        loop {
            // Disconnects run here, whoever asked: a radio switch, or a device whose link
            // was lost, drops each Bluetooth device exactly as the rider dropping it would.
            if std::mem::take(&mut drop_all) {
                disconnect_now.extend(linking.keys().cloned());
                disconnect_now.extend(
                    [
                        &trainer_address,
                        &power_meter_address,
                        &hr_monitor_address,
                        &cadence_sensor_address,
                        &shifters_address,
                    ]
                    .into_iter()
                    .flatten()
                    .cloned(),
                );
            }
            for address in std::mem::take(&mut disconnect_now) {
                // Each ANT+ device comes down on its own — dropping one
                // must not take the rest of the stick with it.
                if let Some(device) = crate::devices::ant::classify_address(&address) {
                    match ant_command_for(device, false) {
                        Some(cmd) => {
                            let _ = ant_tx.send(cmd);
                        }
                        None => {
                            tracing::warn!("Disconnect: unknown ANT+ address {address}");
                        }
                    }
                    if device == AntDevice::Trainer {
                        ant_connected = false;
                    }
                    continue;
                }
                if let Some(task) = linking.remove(&address) {
                    call_off(
                        task,
                        &address,
                        adapter.as_ref(),
                        &discovered,
                        &self.event_tx,
                    )
                    .await;
                }
                if trainer_address.as_deref() == Some(address.as_str()) {
                    if let Some(ref p) = trainer {
                        p.disconnect().await.ok();
                    }
                    trainer = None;
                    trainer_address = None;
                    ctrl_char = None;
                    tracing::info!("Trainer disconnected");
                } else if power_meter_address.as_deref() == Some(address.as_str()) {
                    if let Some(ref p) = power_meter {
                        p.disconnect().await.ok();
                    }
                    power_meter = None;
                    power_meter_address = None;
                    tracing::info!("Power meter disconnected");
                } else if hr_monitor_address.as_deref() == Some(address.as_str()) {
                    if let Some(ref p) = hr_monitor {
                        p.disconnect().await.ok();
                    }
                    hr_monitor = None;
                    hr_monitor_address = None;
                    tracing::info!("HR monitor disconnected");
                } else if cadence_sensor_address.as_deref() == Some(address.as_str()) {
                    if let Some(ref p) = cadence_sensor {
                        p.disconnect().await.ok();
                    }
                    cadence_sensor = None;
                    cadence_sensor_address = None;
                    tracing::info!("Cadence sensor disconnected");
                } else if shifters_address.as_deref() == Some(address.as_str()) {
                    if let Some(ref p) = shifters {
                        p.disconnect().await.ok();
                    }
                    shifters = None;
                    shifters_address = None;
                    tracing::info!("Shifters disconnected");
                }
                // Unconditional: the reader has to go whether or not the
                // address matched one of the roles above, since a device
                // that failed to bind to any of them still left one running.
                readers.remove(&address);
                let _ = self
                    .event_tx
                    .send(DeviceEvent::ConnectionChanged {
                        address,
                        connected: false,
                        device_type: None,
                    })
                    .await;
            }
            // Only now: the page has to hear that a device is gone before it hears it again.
            if std::mem::take(&mut forget_discovered) {
                discovered.clear();
            }
            if std::mem::take(&mut adapter_changed) && scan_wanted && linking.is_empty() {
                if let Some(ref adapter) = adapter {
                    start_scan(adapter, &mut discovered, &self.event_tx).await;
                }
            }

            tokio::select! {
                cmd = self.cmd_rx.recv() => {
                    let Ok(cmd) = cmd else {
                        tracing::info!("Device manager stopping");
                        let _ = ant_tx.send(crate::devices::ant::AntCommand::Shutdown);
                        readers.shutdown();
                        linking.values().for_each(JoinHandle::abort);
                        break;
                    };

                    match cmd {
                        DeviceCommand::StartScan => {
                            // One radio or the other, never both.
                            if radio == Transport::AntPlus {
                                let _ = ant_tx.send(crate::devices::ant::AntCommand::Scan);
                                continue;
                            }
                            scan_wanted = true;
                            let Some(ref adapter) = adapter else {
                                tracing::warn!("StartScan: no BLE adapter available");
                                continue;
                            };
                            // A scan slows a connection down or breaks it, so it
                            // waits until none is being made.
                            if linking.is_empty() {
                                start_scan(adapter, &mut discovered, &self.event_tx).await;
                            }
                        }

                        DeviceCommand::StopScan => {
                            scan_wanted = false;
                            // While connecting there is no scan of the rider's, only
                            // one that looks for the device being connected.
                            if !linking.is_empty() {
                                continue;
                            }
                            if let Some(ref adapter) = adapter {
                                adapter.stop_scan().await.ok();
                                tracing::info!("BLE scan stopped");
                                scan_log.finish();
                            }
                        }

                        cmd @ (DeviceCommand::Connect { .. } | DeviceCommand::Reconnect { .. }) => {
                            let (address, lost) = match cmd {
                                DeviceCommand::Reconnect { address } => (address, true),
                                DeviceCommand::Connect { address } => (address, false),
                                _ => continue,
                            };
                            if !uses_radio(radio, &address) {
                                // The Devices page should never ask, but a row left
                                // saying "Connecting…" forever would be worse than
                                // the warning.
                                tracing::warn!("Connect: {address} is not on the radio in use");
                                let _ = self.event_tx.send(DeviceEvent::ConnectFailed { address }).await;
                                continue;
                            }
                            // ANT+ devices are handled by the ANT thread, not btleplug.
                            if let Some(device) = crate::devices::ant::classify_address(&address) {
                                match ant_command_for(device, true) {
                                    Some(cmd) => {
                                        let _ = ant_tx.send(cmd);
                                    }
                                    None if device == AntDevice::Unknown => {
                                        tracing::warn!("Connect: unknown ANT+ address {address}");
                                    }
                                    None => {}
                                }
                                if device == AntDevice::Trainer {
                                    ant_connected = true;
                                }
                                continue;
                            }
                            // A reconnect re-subscribes and starts a fresh reader, so
                            // whatever was reading this address has to stop first or both
                            // will report every packet.
                            readers.remove(&address);
                            if linking.contains_key(&address) {
                                tracing::debug!("Connect: {address} is already being connected");
                                continue;
                            }
                            let Some(peripheral) = discovered.get(&address).cloned() else {
                                tracing::warn!("Connect: unknown address {address}");
                                let _ = self.event_tx.send(DeviceEvent::ConnectFailed { address }).await;
                                continue;
                            };
                            // Connections take turns, and a slow sensor holds its turn for
                            // half a minute: the ride's trainer does not wait for that.
                            for other in links_to_call_off(lost, linking.keys()) {
                                if let Some(task) = linking.remove(&other) {
                                    tracing::info!("Calling off {other}: the trainer comes first");
                                    call_off(
                                        task,
                                        &other,
                                        adapter.as_ref(),
                                        &discovered,
                                        &self.event_tx,
                                    )
                                    .await;
                                }
                            }
                            // In the background: a slow sensor takes 20 s to fail, and
                            // waiting for it here left the trainer without a new target
                            // for as long.
                            let task = {
                                let (address, adapter) = (address.clone(), adapter.clone());
                                let (turn, link_tx) = (Arc::clone(&link_turn), link_tx.clone());
                                tokio::spawn(async move {
                                    let _turn = turn.lock().await;
                                    let up = if lost {
                                        reopen_link(adapter.as_ref(), &peripheral).await
                                    } else {
                                        open_link(adapter.as_ref(), &peripheral).await
                                    };
                                    let _ = link_tx.send(Link { address, peripheral, up }).await;
                                })
                            };
                            linking.insert(address, task);
                        }

                        DeviceCommand::Disconnect { address } => disconnect_now.push(address),

                        DeviceCommand::SetRadio(chosen) => {
                            if chosen == radio {
                                continue;
                            }
                            radio = chosen;
                            tracing::info!("Device radio: {}", radio.label());
                            let _ = ant_tx.send(crate::devices::ant::AntCommand::SetEnabled(
                                radio == Transport::AntPlus,
                            ));
                            // Bluetooth has to let go of its devices itself; the ANT
                            // thread reports its own on the way down.
                            if radio == Transport::AntPlus {
                                if let Some(ref adapter) = adapter {
                                    adapter.stop_scan().await.ok();
                                }
                                scan_wanted = false;
                                drop_all = true;
                            }
                        }

                        DeviceCommand::SetTargetPower { watts } => {
                            // Clamped here, at the one place that reaches the hardware,
                            // rather than trusting every caller to have done it
                            // (CLAUDE.md §5.1). Both of today's callers do clamp; this is
                            // what stops the next one from being able to forget.
                            let watts = erg_target(watts);
                            // Forward to the ANT trainer (it applies the target only when
                            // connected and ERG is enabled).
                            let _ = ant_tx.send(
                                crate::devices::ant::AntCommand::SetTargetPower(watts),
                            );
                            let cmd = set_target_power_command(watts);
                            last_resistance = Some(cmd.clone());
                            if erg_enabled {
                                if let (Some(ref p), Some(ref ch)) = (&trainer, &ctrl_char) {
                                    tracing::debug!("ERG target: {watts}W");
                                    if let Err(e) =
                                        p.write(ch, &cmd, WriteType::WithoutResponse).await
                                    {
                                        tracing::warn!("ERG write failed: {e}");
                                    }
                                } else if !ant_connected {
                                    tracing::warn!(
                                        "ERG target {watts}W dropped — no trainer/control point connected"
                                    );
                                }
                            }
                        }

                        DeviceCommand::SetSimulation { params } => {
                            // Forward to the ANT trainer (it applies the grade only when
                            // connected and resistance control is enabled).
                            let _ = ant_tx.send(
                                crate::devices::ant::AntCommand::SetTrackResistance(
                                    params.grade_percent,
                                ),
                            );
                            let cmd = set_simulation_command(&params);
                            last_resistance = Some(cmd.clone());
                            // Same kill switch as ERG: erg_enabled is the user's
                            // "automatic resistance" toggle.
                            if erg_enabled {
                                if let (Some(ref p), Some(ref ch)) = (&trainer, &ctrl_char) {
                                    tracing::debug!(
                                        "SIM grade {:.1}%, crr {:.4}, cw {:.3}",
                                        params.grade_percent,
                                        params.crr,
                                        params.cw_kg_per_m
                                    );
                                    if let Err(e) =
                                        p.write(ch, &cmd, WriteType::WithoutResponse).await
                                    {
                                        tracing::warn!("SIM write failed: {e}");
                                    }
                                }
                            }
                        }

                        DeviceCommand::SetErgMode(enabled) => {
                            erg_enabled = enabled;
                            let _ = ant_tx
                                .send(crate::devices::ant::AntCommand::SetErgMode(enabled));
                            tracing::info!("ERG mode: {}", if enabled { "on" } else { "off" });
                        }
                    }
                }

                // A connection made in the background is up, or is not to be had.
                Some(Link { address, peripheral, up }) = link_rx.recv() => {
                    if linking.remove(&address).is_none() {
                        // Called off in the meantime: do not leave the link behind.
                        peripheral.disconnect().await.ok();
                    } else if !up {
                        // The derailleur drops any computer it is not paired with, so
                        // the connect fails without saying why. Say why.
                        if is_shifter(&peripheral).await {
                            let _ = self
                                .event_tx
                                .send(DeviceEvent::Warning(PAIR_SHIFTERS_FIRST.to_string()))
                                .await;
                        }
                        let _ = self.event_tx.send(DeviceEvent::ConnectFailed { address }).await;
                    } else {
                        let chars = peripheral.characteristics();
                        // Diagnostic: list every characteristic the device exposes so we
                        // can see why a trainer may not bind to the FTMS branch.
                        for c in &chars {
                            tracing::debug!(
                                "  char {} (service {})",
                                c.uuid, c.service_uuid
                            );
                        }
                        let data_char = chars.iter()
                            .find(|c| c.uuid.to_string() == INDOOR_BIKE_DATA_UUID)
                            .cloned();
                        let found_ctrl = chars.iter()
                            .find(|c| c.uuid.to_string() == CONTROL_POINT_UUID)
                            .cloned();
                        let hr_char = chars.iter()
                            .find(|c| c.uuid.to_string() == HR_MEASUREMENT_UUID)
                            .cloned();
                        let power_char = chars.iter()
                            .find(|c| c.uuid.to_string() == CYCLING_POWER_MEASUREMENT_UUID)
                            .cloned();
                        let csc_char = chars.iter()
                            .find(|c| c.uuid.to_string() == CSC_MEASUREMENT_UUID)
                            .cloned();
                        let dfly_char = chars.iter()
                            .find(|c| c.uuid.to_string() == DFLY_BUTTONS_UUID)
                            .cloned();

                        let mut connected_as = DeviceType::Unknown;

                        // A device is treated as a controllable trainer when it exposes the
                        // FTMS Control Point or Indoor Bike Data. Some trainers report their
                        // live data via the Cycling Power Service while staying controllable
                        // through the FTMS Control Point, so control-point detection — not the
                        // data characteristic — decides whether ERG is available.
                        if let Some(dfly_ch) = dfly_char {
                            // ── Di2 shifters (checked first: the derailleur also lists
                            // a battery service, and nothing else here) ────────────────
                            if let Err(e) = peripheral.subscribe(&dfly_ch).await {
                                tracing::warn!("subscribe(dfly_buttons) failed: {e}");
                                let _ = self
                                    .event_tx
                                    .send(DeviceEvent::Warning(PAIR_SHIFTERS_FIRST.to_string()))
                                    .await;
                                peripheral.disconnect().await.ok();
                            } else {
                                let reader = spawn_shifter_reader(
                                    peripheral.clone(),
                                    self.event_tx.clone(),
                                    address.clone(),
                                );
                                readers.insert(&address, reader);
                                shifters = Some(peripheral);
                                shifters_address = Some(address.clone());
                                connected_as = DeviceType::Shifters;
                                tracing::info!("Shifters connected: {address}");
                            }

                        } else if found_ctrl.is_some() || data_char.is_some() {
                            // ── FTMS trainer (may also carry HR / cycling-power data) ──
                            // The reader comes first, so that it hears the answers
                            // to the commands below.
                            let reader = spawn_trainer_reader(
                                peripheral.clone(),
                                self.event_tx.clone(),
                                control_tx.clone(),
                                Arc::clone(trainer_cadence.entry(address.clone()).or_default()),
                            )
                            .await;
                            readers.insert(&address, reader);
                            control = ControlMonitor::default();

                            if let Some(ref ch) = found_ctrl {
                                // Listen before asking: a trainer may refuse every
                                // command from an app that isn't.
                                if let Err(e) = peripheral.subscribe(ch).await {
                                    tracing::warn!("subscribe(control_point) failed: {e}");
                                }
                                if let Some(status) = chars
                                    .iter()
                                    .find(|c| c.uuid.to_string() == MACHINE_STATUS_UUID)
                                {
                                    if let Err(e) = peripheral.subscribe(status).await {
                                        tracing::warn!("subscribe(machine_status) failed: {e}");
                                    }
                                }
                                let outcome =
                                    take_trainer_control(&peripheral, ch, &mut control_rx).await;
                                if let Some(text) = control.on_handshake(outcome, std::time::Instant::now()) {
                                    let _ = self
                                        .event_tx
                                        .send(DeviceEvent::Warning(text.to_string()))
                                        .await;
                                }
                                if let Some(cmd) = last_resistance.as_ref().filter(|_| erg_enabled) {
                                    if let Err(e) =
                                        peripheral.write(ch, cmd, WriteType::WithoutResponse).await
                                    {
                                        tracing::warn!("Resending the resistance failed: {e}");
                                    }
                                }
                            } else {
                                tracing::warn!(
                                    "Trainer {address} exposes no Control Point — ERG mode will not work"
                                );
                                let _ = self.event_tx.send(DeviceEvent::Warning(
                                    "Trainer connected without ERG control — resistance can't be set automatically".to_string(),
                                )).await;
                            }
                            // Subscribe to whatever data the trainer offers. Prefer Indoor
                            // Bike Data; fall back to the Cycling Power Service for trainers
                            // that only report there.
                            if let Some(ref ch) = data_char {
                                if let Err(e) = peripheral.subscribe(ch).await {
                                    tracing::error!("subscribe(indoor_bike_data) failed: {e}");
                                }
                            } else if let Some(ref ch) = power_char {
                                if let Err(e) = peripheral.subscribe(ch).await {
                                    tracing::error!("subscribe(cycling_power) failed: {e}");
                                }
                            }
                            // Also subscribe to HR if the trainer exposes it directly.
                            if let Some(ref ch) = hr_char {
                                peripheral.subscribe(ch).await.ok();
                            }

                            ctrl_char = found_ctrl;
                            trainer = Some(peripheral);
                            trainer_address = Some(address.clone());
                            connected_as = DeviceType::FtmsTrainer;
                            scan_log.lost_trainer = None;
                            tracing::info!("FTMS trainer connected: {address}");

                        } else if let Some(power_ch) = power_char {
                            // ── Cycling Power Service (standalone power meter) ────────
                            if let Err(e) = peripheral.subscribe(&power_ch).await {
                                tracing::error!("subscribe(cycling_power) failed: {e}");
                            } else {
                                let p = peripheral.clone();
                                let event_tx = self.event_tx.clone();
                                let reader = spawn_power_meter_reader(p, event_tx);
                                readers.insert(&address, reader);
                                power_meter = Some(peripheral);
                                power_meter_address = Some(address.clone());
                                connected_as = DeviceType::CyclingPowerMeter;
                                tracing::info!("Cycling power meter connected: {address}");
                            }

                        } else if let Some(hr_ch) = hr_char {
                            // ── Dedicated heart rate monitor (no FTMS) ──────────────
                            if let Err(e) = peripheral.subscribe(&hr_ch).await {
                                tracing::error!("subscribe(hr_measurement) failed: {e}");
                            } else {
                                let p = peripheral.clone();
                                let event_tx = self.event_tx.clone();
                                let stream_address = address.clone();
                                let reader = spawn_hr_reader(p, event_tx, stream_address);
                                readers.insert(&address, reader);
                                hr_monitor = Some(peripheral);
                                hr_monitor_address = Some(address.clone());
                                connected_as = DeviceType::HeartRateMonitor;
                                tracing::info!("HR monitor connected: {address}");
                            }

                        } else if let Some(csc_ch) = csc_char {
                            // ── Dedicated cadence/speed sensor (CSC, no power) ──────
                            if let Err(e) = peripheral.subscribe(&csc_ch).await {
                                tracing::error!("subscribe(csc_measurement) failed: {e}");
                            } else {
                                let p = peripheral.clone();
                                let event_tx = self.event_tx.clone();
                                let reader = spawn_cadence_reader(p, event_tx);
                                readers.insert(&address, reader);
                                cadence_sensor = Some(peripheral);
                                cadence_sensor_address = Some(address.clone());
                                connected_as = DeviceType::CadenceSensor;
                                tracing::info!("Cadence sensor connected: {address}");
                            }

                        } else {
                            tracing::warn!(
                                "Connect: {address} has no FTMS, power, HR, or CSC characteristics — ignoring"
                            );
                        }

                        let _ = self.event_tx.send(DeviceEvent::ConnectionChanged {
                            address,
                            connected: true,
                            device_type: Some(connected_as),
                        }).await;
                    }
                    if linking.is_empty() && scan_wanted {
                        if let Some(ref adapter) = adapter {
                            start_scan(adapter, &mut discovered, &self.event_tx).await;
                        }
                    }
                }

                // The adapter went, or another one is there: a crashed adapter can come
                // back under a new name, and nothing made on the old one works on it.
                Some(news) = adapter_rx.recv() => match news {
                    AdapterNews::Lost => {
                        tracing::warn!("The Bluetooth adapter went away");
                        // A connection being made on it may never get an answer.
                        drop_all = true;
                    }
                    AdapterNews::Gone => {
                        tracing::error!("The Bluetooth adapter is gone");
                        if radio == Transport::BluetoothLe {
                            let _ = self
                                .event_tx
                                .send(DeviceEvent::Warning(BLUETOOTH_GONE.to_string()))
                                .await;
                        }
                    }
                    AdapterNews::Found { adapter: found, same_name } => {
                        tracing::warn!("Using a new Bluetooth adapter (same name: {same_name})");
                        // Under the same name the events keep coming, and what is connected
                        // or connecting by now was started after the loss: cancelling that
                        // left the trainer connected to nobody (22 December 2026, 17:58).
                        if !same_name {
                            let events = forward_events(found.clone(), ble_tx.clone());
                            if let Some(old) = forwarder.replace(tokio::spawn(events)) {
                                old.abort();
                            }
                            drop_all = true;
                            forget_discovered = true;
                        }
                        if adapter.replace(found).is_some() && radio == Transport::BluetoothLe {
                            let _ = self
                                .event_tx
                                .send(DeviceEvent::Warning(BLUETOOTH_RESTARTED.to_string()))
                                .await;
                        }
                        adapter_changed = true;
                    }
                },

                // The trainer answered a command, or changed something itself.
                Some(message) = control_rx.recv() => {
                    // The D500 repeats its gradient several times a second.
                    if !matches!(message, ControlMessage::Status(MachineStatus::Other(_))) {
                        tracing::debug!("Trainer: {message:?}");
                    }
                    let (Some(p), Some(ch)) = (&trainer, &ctrl_char) else { continue; };
                    let warning = match control.on_message(message, std::time::Instant::now()) {
                        ControlAction::None => None,
                        ControlAction::Warn(text) => Some(text),
                        // With automatic resistance off the rider does not want it back.
                        ControlAction::Retake if !erg_enabled => None,
                        ControlAction::Retake => {
                            tracing::warn!("Trainer control lost ({message:?}) — asking again");
                            let outcome = take_trainer_control(p, ch, &mut control_rx).await;
                            control.on_handshake(outcome, std::time::Instant::now())
                        }
                    };
                    if let Some(text) = warning {
                        let _ = self.event_tx.send(DeviceEvent::Warning(text.to_string())).await;
                    }
                }

                // Forward CentralEvents from the spawned scan task.
                Some(ble_event) = ble_rx.recv() => {
                    match ble_event {
                        // A connect that was given up can still come through. The device then
                        // goes off the air, and no scan would find it.
                        CentralEvent::DeviceDiscovered(id)
                        | CentralEvent::DeviceUpdated(id)
                        | CentralEvent::DeviceConnected(id) => {
                            // BlueZ reports devices other programs find too, so
                            // stopping our own scan is not enough to keep
                            // Bluetooth out of the list.
                            if radio != Transport::BluetoothLe {
                                continue;
                            }
                            let Some(ref adapter) = adapter else { continue; };
                            if let Ok(peripheral) = adapter.peripheral(&id).await {
                                if scan_log.is_news(&stable_address(&id.to_string())) {
                                    // Before any filter, so the log can tell a trainer that
                                    // was not on the air from one that was passed over.
                                    let props = peripheral.properties().await.ok().flatten();
                                    tracing::info!(
                                        "BlueZ reports the lost trainer: signal {:?}, {} services",
                                        props.as_ref().and_then(|p| p.rssi),
                                        props.as_ref().map_or(0, |p| p.services.len())
                                    );
                                }
                                report_if_cycling(peripheral, &mut discovered, &self.event_tx)
                                    .await;
                            }
                        }
                        // The only word of a lost link: the notification streams stay
                        // open and silent, and commands go on being written to nobody.
                        CentralEvent::DeviceDisconnected(id) => {
                            let address = stable_address(&id.to_string());
                            let held = [
                                &trainer_address,
                                &power_meter_address,
                                &hr_monitor_address,
                                &cadence_sensor_address,
                                &shifters_address,
                            ];
                            if link_lost(&address, &held, linking.contains_key(&address)) {
                                tracing::warn!("{address} dropped its link");
                                if trainer_address.as_deref() == Some(address.as_str()) {
                                    scan_log.lost_trainer = Some(address.clone());
                                }
                                disconnect_now.push(address);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        Ok(())
    }
}

/// Ask the trainer for control over its Control Point — see [`take_control`].
async fn take_trainer_control(
    trainer: &Peripheral,
    control_point: &Characteristic,
    replies: &mut tokio::sync::mpsc::Receiver<ControlMessage>,
) -> Handshake {
    take_control(
        |cmd| async move {
            trainer
                .write(control_point, &cmd, WriteType::WithResponse)
                .await
        },
        replies,
        REPLY_TIMEOUT,
    )
    .await
}

/// A connection attempt made in the background, and whether it came up with its
/// services listed.
struct Link {
    address: String,
    peripheral: Peripheral,
    up: bool,
}

/// Connect `peripheral` and list its services, returning whether both worked.
/// On failure the link is let go: BlueZ would otherwise keep it half-open, and
/// a connected sensor stops advertising, so no later scan would find it.
async fn open_link(adapter: Option<&Adapter>, peripheral: &Peripheral) -> bool {
    let address = peripheral.id();
    if let Some(adapter) = adapter {
        // Connecting during a scan is slow and unreliable.
        adapter.stop_scan().await.ok();
        if !find_again(adapter, peripheral).await {
            tracing::warn!("Connect: {address} was not heard again");
            return false;
        }
    }

    tracing::info!("Connecting to {address}");
    let mut attempt = 1;
    let mut result = peripheral.connect().await;
    while let Err(e) = &result {
        let link_up = peripheral.is_connected().await.unwrap_or(false);
        if !retry_connect(attempt, link_up) {
            break;
        }
        tracing::info!("connect() attempt {attempt}: {e} — link is up, waiting again");
        attempt += 1;
        result = peripheral.connect().await;
    }
    if let Err(e) = result {
        tracing::error!("connect() failed: {e}");
        peripheral.disconnect().await.ok();
        return false;
    }
    if let Err(e) = peripheral.discover_services().await {
        tracing::error!("discover_services() failed: {e}");
        peripheral.disconnect().await.ok();
        return false;
    }
    true
}

/// How long a lost trainer is tried directly before a scan looks for it instead. On 26
/// December 2026 the D500 was back 11 and 14 s after its power was cut.
const REOPEN_LIMIT: Duration = Duration::from_secs(20);

/// Connect to a trainer that was in use a moment ago. BlueZ waits for it to come on the air
/// and connects at its first sign of life, which a scan can miss.
async fn reopen_link(adapter: Option<&Adapter>, peripheral: &Peripheral) -> bool {
    match tokio::time::timeout(REOPEN_LIMIT, open_link(adapter, peripheral)).await {
        Ok(up) => up,
        Err(_) => {
            tracing::warn!("{} did not come back by itself", peripheral.id());
            peripheral.disconnect().await.ok();
            false
        }
    }
}

/// The connections being made that give way to a new one: all of them when it is for the
/// trainer the ride `lost`, otherwise none.
fn links_to_call_off<'a>(lost: bool, linking: impl Iterator<Item = &'a String>) -> Vec<String> {
    if lost {
        linking.cloned().collect()
    } else {
        Vec::new()
    }
}

/// Give up on a connection being made, and say so: the page waits for the outcome, and
/// never tries again without one.
async fn call_off(
    task: JoinHandle<()>,
    address: &str,
    adapter: Option<&Adapter>,
    discovered: &HashMap<String, Peripheral>,
    event_tx: &Sender<DeviceEvent>,
) {
    task.abort();
    if let Some(adapter) = adapter {
        adapter.stop_scan().await.ok();
    }
    if let Some(p) = discovered.get(address) {
        p.disconnect().await.ok();
    }
    let _ = event_tx
        .send(DeviceEvent::ConnectFailed {
            address: address.to_string(),
        })
        .await;
}

/// What the scans say about a trainer that was lost, for the log. On 27 December 2026 two
/// scans did not bring the D500 back, and nothing recorded whether they had heard it.
#[derive(Default)]
struct ScanLog {
    lost_trainer: Option<String>,
    heard: bool,
    reports: u32,
}

impl ScanLog {
    /// Count a report about `address`. Whether it is the first of this scan about the lost
    /// trainer.
    fn is_news(&mut self, address: &str) -> bool {
        self.reports = self.reports.saturating_add(1);
        self.lost_trainer.as_deref() == Some(address) && !std::mem::replace(&mut self.heard, true)
    }

    /// A scan ended: say if it missed the trainer, and count afresh.
    fn finish(&mut self) {
        if self.lost_trainer.is_some() && !self.heard {
            tracing::warn!(
                "The scan did not hear the lost trainer ({} reports of any device)",
                self.reports
            );
        }
        self.heard = false;
        self.reports = 0;
    }
}

/// Start scanning, and report the cycling devices already connected.
async fn start_scan(
    adapter: &Adapter,
    discovered: &mut HashMap<String, Peripheral>,
    event_tx: &Sender<DeviceEvent>,
) {
    // The page can ask while a scan runs, and BlueZ refuses a second one.
    adapter.stop_scan().await.ok();
    // The CentralEvent forwarder is already running — see `DeviceManager::run`.
    if let Err(e) = adapter.start_scan(ScanFilter::default()).await {
        tracing::error!("start_scan failed: {e}");
        let _ = event_tx.send(DeviceEvent::Error(e.to_string())).await;
        return;
    }
    tracing::info!("BLE scan started");
    // A sensor this computer is already connected to has stopped advertising, so
    // the scan alone never finds it — a link left behind by a failed connect, or
    // by another app.
    for p in adapter.peripherals().await.unwrap_or_default() {
        if p.is_connected().await.unwrap_or(false) {
            report_if_cycling(p, discovered, event_tx).await;
        }
    }
}

/// How long a device that BlueZ has forgotten is listened for.
const FIND_AGAIN: Duration = Duration::from_secs(10);

/// Make sure BlueZ knows `peripheral`, scanning for it if it does not. Returns
/// whether it does, with no scan running.
///
/// BlueZ forgets an unpaired device soon after the scan that found it ends,
/// while the Devices page goes on listing it. Connecting then fails with
/// `Method "Connect" … doesn't exist`, however close the device is.
async fn find_again(adapter: &Adapter, peripheral: &Peripheral) -> bool {
    // Any property will do: a forgotten device has none to read.
    if peripheral.is_connected().await.is_ok() {
        return true;
    }
    tracing::info!(
        "{} was forgotten since the last scan — looking again",
        peripheral.id()
    );
    if let Err(e) = adapter.start_scan(ScanFilter::default()).await {
        tracing::warn!("start_scan failed: {e}");
    }
    let found = tokio::time::timeout(FIND_AGAIN, async {
        while peripheral.is_connected().await.is_err() {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
    .await
    .is_ok();
    adapter.stop_scan().await.ok();
    found
}

/// How many times `connect()` is called before a device is given up on.
const CONNECT_ATTEMPTS: u32 = 4;

/// Whether to call `connect()` again after attempt number `attempt` failed.
///
/// bluez-async gives a new link 5 s to list its services, and the Decathlon
/// cadence sensor takes longer. The link stays up through that timeout, so
/// asking again simply waits another 5 s. A link that is down means the
/// device is gone, and waiting would not help.
fn retry_connect(attempt: u32, link_up: bool) -> bool {
    link_up && attempt < CONNECT_ATTEMPTS
}

/// The role a Bluetooth device plays, from the GATT services it lists, or
/// `None` when it offers nothing a ride uses.
///
/// FTMS wins over power and cadence because trainers often list all three.
fn classify_services<'a>(services: impl IntoIterator<Item = &'a str>) -> Option<DeviceType> {
    let services: Vec<&str> = services.into_iter().collect();
    let has = |uuid: &str| services.iter().any(|s| s.eq_ignore_ascii_case(uuid));
    if has(SHIMANO_SERVICE_UUID) {
        Some(DeviceType::Shifters)
    } else if has(FTMS_SERVICE_UUID) {
        Some(DeviceType::FtmsTrainer)
    } else if has(CYCLING_POWER_SERVICE_UUID) {
        Some(DeviceType::CyclingPowerMeter)
    } else if has(HR_SERVICE_UUID) {
        Some(DeviceType::HeartRateMonitor)
    } else if has(CSC_SERVICE_UUID) {
        Some(DeviceType::CadenceSensor)
    } else {
        None
    }
}

/// Whether a device is there now. BlueZ also lists the ones it remembers, and gives a
/// signal strength only for those the running scan has heard.
fn is_heard(rssi: Option<i16>, connected: bool) -> bool {
    connected || rssi.is_some()
}

/// Whether `peripheral` advertised itself as Di2 shifters.
async fn is_shifter(peripheral: &Peripheral) -> bool {
    let Ok(Some(props)) = peripheral.properties().await else {
        return false;
    };
    let services: Vec<String> = props.services.iter().map(|s| s.to_string()).collect();
    classify_services(services.iter().map(String::as_str)) == Some(DeviceType::Shifters)
}

/// Tell the UI about `peripheral` if it is a cycling device, and remember it
/// so a later Connect can find it.
///
/// A device whose advertisement has not carried its services yet is skipped;
/// it comes back as a DeviceUpdated once they arrive. So is one BlueZ only remembers:
/// connecting to a sensor that is off takes 30 s to fail, with the others waiting.
async fn report_if_cycling(
    peripheral: Peripheral,
    discovered: &mut HashMap<String, Peripheral>,
    event_tx: &Sender<DeviceEvent>,
) {
    let Ok(Some(props)) = peripheral.properties().await else {
        return;
    };
    if !is_heard(props.rssi, peripheral.is_connected().await.unwrap_or(false)) {
        return;
    }
    let services: Vec<String> = props.services.iter().map(|s| s.to_string()).collect();
    let Some(kind) = classify_services(services.iter().map(String::as_str)) else {
        return;
    };
    let address = stable_address(&peripheral.id().to_string());
    discovered.insert(address.clone(), peripheral);
    let _ = event_tx
        .send(DeviceEvent::PeripheralDiscovered {
            address,
            name: props.local_name.unwrap_or_else(|| "Unknown".into()),
            rssi: props.rssi,
            transport: Transport::BluetoothLe,
            kind,
        })
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    // ── Lost links ───────────────────────────────────────────────────────────

    #[test]
    fn should_drop_any_device_in_use_whose_link_is_lost() {
        // Session 30, 21 December 2026: the D500's link dropped and nothing noticed for
        // seven minutes, while it held a sweet spot target through a recovery.
        let (trainer, hr) = (Some("T".to_string()), Some("H".to_string()));
        assert!(link_lost("T", &[&trainer, &None, &hr], false));
        assert!(link_lost("H", &[&trainer, &None, &hr], false));
    }

    #[test]
    fn should_ignore_a_disconnect_of_a_device_not_in_use() {
        let trainer = Some("T".to_string());
        assert!(!link_lost("X", &[&trainer, &None], false));
        // The rider pressed Disconnect: the role is empty by the time BlueZ says so.
        assert!(!link_lost("T", &[&None, &None], false));
    }

    #[test]
    fn should_leave_a_device_being_connected_again_to_that_attempt() {
        let trainer = Some("T".to_string());
        assert!(!link_lost("T", &[&trainer], true));
    }

    #[test]
    fn should_call_off_a_slow_sensor_only_for_the_lost_trainer() {
        // 27 December 2026: the cadence sensor took 33 s to connect, and the trainer the
        // ride had lost waited for it.
        let linking = ["C".to_string()];
        assert_eq!(links_to_call_off(true, linking.iter()), ["C"]);
        assert!(links_to_call_off(false, linking.iter()).is_empty());
    }

    #[test]
    fn should_log_the_lost_trainer_once_per_scan() {
        let mut log = ScanLog::default();
        assert!(!log.is_news("T")); // not lost
        log.lost_trainer = Some("T".to_string());
        assert!(!log.is_news("H"));
        assert!(log.is_news("T"));
        assert!(!log.is_news("T"));
        log.finish();
        assert!(log.is_news("T"));
    }

    // ── An adapter that crashes ──────────────────────────────────────────────

    #[test]
    fn should_take_the_adapter_that_came_back_under_a_new_name() {
        // 22 December 2026, 16:14: hci0 crashed, hci1 took its place, and the app went on
        // asking hci0 to scan until it was restarted.
        assert_eq!(
            judge_adapter(Some("hci0"), Some("hci1"), 0),
            AdapterCheck::New
        );
        assert_eq!(judge_adapter(None, Some("hci0"), 40), AdapterCheck::New);
    }

    #[test]
    fn should_keep_the_adapter_when_bluez_only_failed_to_answer() {
        assert_eq!(
            judge_adapter(Some("hci0"), Some("hci0"), 0),
            AdapterCheck::Same
        );
        // Seen gone in between, it is a new one: nothing made on the old one works.
        assert_eq!(
            judge_adapter(Some("hci0"), Some("hci0"), 1),
            AdapterCheck::New
        );
    }

    #[test]
    fn should_say_once_that_the_adapter_is_gone() {
        let said: Vec<u32> = (0..100)
            .filter(|&absent| judge_adapter(Some("hci0"), None, absent) == AdapterCheck::Gone)
            .collect();
        assert_eq!(said, [ADAPTER_GONE_AFTER - 1]);
        let lost: Vec<u32> = (0..100)
            .filter(|&absent| judge_adapter(Some("hci0"), None, absent) == AdapterCheck::Lost)
            .collect();
        assert_eq!(lost, [0]);
        // A computer that never had one has not lost it.
        assert!((0..100).all(|a| judge_adapter(None, None, a) == AdapterCheck::Missing));
    }

    #[test]
    fn should_leave_a_device_bluez_only_remembers() {
        assert!(!is_heard(None, false));
        assert!(is_heard(Some(-60), false));
        // Connected, it has stopped advertising.
        assert!(is_heard(None, true));
    }

    // ── Bluetooth roles ──────────────────────────────────────────────────────

    #[test]
    fn should_wait_again_only_while_the_link_is_up() {
        assert!(retry_connect(1, true));
        assert!(!retry_connect(1, false));
    }

    #[test]
    fn should_stop_after_the_fourth_attempt() {
        // Four calls of 5 s each: 20 s before the row says it failed.
        assert!(retry_connect(3, true));
        assert!(!retry_connect(4, true));
        assert!(!retry_connect(u32::MAX, true));
    }

    #[test]
    fn should_classify_the_decathlon_sensor_as_cadence() {
        // The services the Decathlon dual-band sensor lists, read from BlueZ.
        let services = [
            "00001800-0000-1000-8000-00805f9b34fb",
            "00001801-0000-1000-8000-00805f9b34fb",
            "0000180a-0000-1000-8000-00805f9b34fb",
            "0000180f-0000-1000-8000-00805f9b34fb",
            "00001816-0000-1000-8000-00805f9b34fb",
            "8ce5cc01-0a4d-11e9-ab14-d663bd873d93",
        ];
        assert_eq!(classify_services(services), Some(DeviceType::CadenceSensor));
    }

    #[test]
    fn should_classify_the_di2_derailleur_as_shifters() {
        // What the rider's RDR8150 advertised once paired (2026-12-17), Shimano's own
        // service among the standard ones.
        let services = [
            "00001800-0000-1000-8000-00805f9b34fb",
            "00001801-0000-1000-8000-00805f9b34fb",
            "0000180a-0000-1000-8000-00805f9b34fb",
            "0000180f-0000-1000-8000-00805f9b34fb",
            SHIMANO_SERVICE_UUID,
        ];
        assert_eq!(classify_services(services), Some(DeviceType::Shifters));
        // Before pairing it advertised the Shimano service alone.
        assert_eq!(
            classify_services([SHIMANO_SERVICE_UUID]),
            Some(DeviceType::Shifters)
        );
        // Only Shimano's: the same short number on the Bluetooth base is something else.
        assert_eq!(
            classify_services(["000018ef-0000-1000-8000-00805f9b34fb"]),
            None
        );
    }

    #[test]
    fn should_save_and_load_shifters_as_shifters() {
        // A saved device's role comes back from its database string.
        assert_eq!(
            DeviceType::from_db_str(DeviceType::Shifters.as_db_str()),
            DeviceType::Shifters
        );
    }

    #[test]
    fn should_rank_trainer_over_power_over_hr_over_cadence() {
        use crate::devices::ftms::*;
        let all = [
            CSC_SERVICE_UUID,
            HR_SERVICE_UUID,
            CYCLING_POWER_SERVICE_UUID,
        ];
        assert_eq!(classify_services(all), Some(DeviceType::CyclingPowerMeter));
        let with_ftms = [
            CSC_SERVICE_UUID,
            FTMS_SERVICE_UUID,
            CYCLING_POWER_SERVICE_UUID,
        ];
        assert_eq!(classify_services(with_ftms), Some(DeviceType::FtmsTrainer));
        let hr_and_csc = [CSC_SERVICE_UUID, HR_SERVICE_UUID];
        assert_eq!(
            classify_services(hr_and_csc),
            Some(DeviceType::HeartRateMonitor)
        );
    }

    #[test]
    fn should_ignore_devices_with_no_ride_service() {
        // A mouse: generic access, device info, battery, HID.
        let mouse = [
            "00001800-0000-1000-8000-00805f9b34fb",
            "0000180a-0000-1000-8000-00805f9b34fb",
            "0000180f-0000-1000-8000-00805f9b34fb",
            "00001812-0000-1000-8000-00805f9b34fb",
        ];
        assert_eq!(classify_services(mouse), None);
        assert_eq!(classify_services([]), None);
        // One digit off the cadence service is not the cadence service.
        assert_eq!(
            classify_services(["00001817-0000-1000-8000-00805f9b34fb"]),
            None
        );
    }

    #[test]
    fn should_match_service_ids_in_upper_case() {
        assert_eq!(
            classify_services(["00001816-0000-1000-8000-00805F9B34FB"]),
            Some(DeviceType::CadenceSensor)
        );
    }

    // ── ERG target ceiling (CLAUDE.md §5.1) ──────────────────────────────────

    #[test]
    fn should_connect_only_devices_on_the_radio_in_use() {
        let ble = "hci0/dev_C0_B8_1C_6C_B5_CF";
        use crate::devices::ant::{ANT_CADENCE_ADDRESS, ANT_FEC_ADDRESS, ANT_HR_ADDRESS};
        for ant in [
            ANT_FEC_ADDRESS,
            ANT_HR_ADDRESS,
            ANT_CADENCE_ADDRESS,
            "ant:power",
        ] {
            assert!(uses_radio(Transport::AntPlus, ant), "{ant}");
            assert!(!uses_radio(Transport::BluetoothLe, ant), "{ant}");
        }
        assert!(uses_radio(Transport::BluetoothLe, ble));
        assert!(!uses_radio(Transport::AntPlus, ble));
    }

    #[test]
    fn should_send_each_ant_device_its_own_connect() {
        assert_eq!(
            ant_command_for(AntDevice::Trainer, true),
            Some(AntCommand::ConnectTrainer)
        );
        assert_eq!(
            ant_command_for(AntDevice::HeartRate, true),
            Some(AntCommand::ConnectHr)
        );
        assert_eq!(
            ant_command_for(AntDevice::Cadence, true),
            Some(AntCommand::ConnectCadence)
        );
        assert_eq!(ant_command_for(AntDevice::Unknown, true), None);
    }

    #[test]
    fn should_send_each_ant_device_its_own_disconnect() {
        assert_eq!(
            ant_command_for(AntDevice::Trainer, false),
            Some(AntCommand::DisconnectTrainer)
        );
        assert_eq!(
            ant_command_for(AntDevice::HeartRate, false),
            Some(AntCommand::DisconnectHr)
        );
        assert_eq!(
            ant_command_for(AntDevice::Cadence, false),
            Some(AntCommand::DisconnectCadence)
        );
        assert_eq!(ant_command_for(AntDevice::Unknown, false), None);
    }

    #[test]
    fn should_pass_through_a_target_a_rider_could_actually_hold() {
        assert_eq!(erg_target(250), 250);
        assert_eq!(erg_target(0), 0);
    }

    #[test]
    fn should_clamp_a_target_above_the_ceiling() {
        assert_eq!(erg_target(MAX_ERG_TARGET_W), MAX_ERG_TARGET_W);
        assert_eq!(erg_target(MAX_ERG_TARGET_W + 1), MAX_ERG_TARGET_W);
        assert_eq!(erg_target(u16::MAX), MAX_ERG_TARGET_W);
    }

    #[tokio::test]
    #[ignore = "needs Bluetooth and a device: CYCLE_TEST_BLE=AA:BB:… with no scan in the last minute"]
    async fn should_find_and_connect_a_device_bluez_has_forgotten() {
        let wanted = std::env::var("CYCLE_TEST_BLE").unwrap();
        let manager = Manager::new().await.unwrap();
        let adapter = manager.adapters().await.unwrap().remove(0);
        let find = || async {
            let known = adapter.peripherals().await.unwrap();
            known
                .into_iter()
                .find(|p| p.address().to_string() == wanted)
        };
        adapter.start_scan(ScanFilter::default()).await.unwrap();
        let mut heard = None;
        for _ in 0..80 {
            heard = find().await;
            if heard.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let heard = heard.expect("the device should be in range and awake");
        adapter.stop_scan().await.unwrap();
        for _ in 0..90 {
            if heard.is_connected().await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        assert!(
            heard.connect().await.is_err(),
            "BlueZ should have forgotten it"
        );

        assert!(find_again(&adapter, &heard).await);
        heard.connect().await.unwrap();
        heard.discover_services().await.unwrap();
        let has_power = heard
            .characteristics()
            .iter()
            .any(|c| c.uuid.to_string() == CYCLING_POWER_MEASUREMENT_UUID);
        heard.disconnect().await.unwrap();
        assert!(has_power);
    }

    // ── notification readers ─────────────────────────────────────────────────

    /// A stand-in for a notification reader: runs until aborted. The sleep is
    /// what makes it abortable — a task is only cancelled at an await point.
    fn spawn_reader() -> tokio::task::JoinHandle<()> {
        tokio::spawn(async {
            loop {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
    }

    /// Let the runtime actually carry out the aborts before asserting.
    async fn settle() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    #[tokio::test]
    async fn should_stop_the_previous_reader_when_one_address_is_connected_twice() {
        // The duplicate-reading bug: two readers on one peripheral each forward
        // every packet, so the recorder counts each reading twice.
        let mut readers = Readers::default();
        let first = spawn_reader();
        let superseded = first.abort_handle();
        readers.insert("AA:BB", first);
        readers.insert("AA:BB", spawn_reader());
        settle().await;

        assert_eq!(readers.0.len(), 1, "one address holds one reader");
        assert!(
            superseded.is_finished(),
            "the superseded reader must be stopped"
        );
        assert!(
            !readers.0["AA:BB"].is_finished(),
            "the newest reader must be the one left running"
        );
    }

    #[tokio::test]
    async fn should_leave_other_devices_alone_when_one_reconnects() {
        let mut readers = Readers::default();
        readers.insert("trainer", spawn_reader());
        readers.insert("hr-strap", spawn_reader());

        readers.insert("trainer", spawn_reader());
        settle().await;

        assert_eq!(readers.0.len(), 2);
        assert!(
            !readers.0["hr-strap"].is_finished(),
            "an unrelated sensor must keep reading"
        );
    }

    #[tokio::test]
    async fn should_stop_a_reader_that_outlives_its_disconnect() {
        // A reader normally ends when its stream closes. This is the case where
        // it does not, and would otherwise run for the life of the process.
        let mut readers = Readers::default();
        readers.insert("AA:BB", spawn_reader());
        let running = readers.0["AA:BB"].abort_handle();

        readers.remove("AA:BB");
        settle().await;

        assert!(readers.0.is_empty());
        assert!(running.is_finished(), "the reader must actually be stopped");
    }

    #[tokio::test]
    async fn should_ignore_a_disconnect_for_an_address_with_no_reader() {
        let mut readers = Readers::default();
        readers.remove("never-connected"); // must not panic
        assert!(readers.0.is_empty());
    }

    #[tokio::test]
    async fn should_stop_every_reader_when_the_manager_shuts_down() {
        let mut readers = Readers::default();
        let mut watched = Vec::new();
        for address in ["trainer", "hr-strap", "cadence"] {
            readers.insert(address, spawn_reader());
            watched.push(readers.0[address].abort_handle());
        }

        readers.shutdown();
        settle().await;

        assert!(readers.0.is_empty(), "shutdown must forget every reader");
        for handle in watched {
            assert!(handle.is_finished(), "shutdown must stop every reader");
        }
    }
}
