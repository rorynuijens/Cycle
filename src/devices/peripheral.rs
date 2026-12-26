#![allow(dead_code)]
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PeripheralRole {
    SmartTrainer,
    PowerMeter,
    HeartRate,
    Cadence,
    Speed,
}

impl PeripheralRole {
    pub fn label(&self) -> &'static str {
        match self {
            Self::SmartTrainer => "Smart Trainer",
            Self::PowerMeter => "Power Meter",
            Self::HeartRate => "Heart Rate Monitor",
            Self::Cadence => "Cadence Sensor",
            Self::Speed => "Speed Sensor",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Transport {
    BluetoothLe,
    AntPlus,
}

impl Transport {
    pub fn label(&self) -> &'static str {
        match self {
            Self::BluetoothLe => "Bluetooth LE",
            Self::AntPlus => "ANT+",
        }
    }

    pub fn as_db_str(&self) -> &'static str {
        match self {
            Self::BluetoothLe => "ble",
            Self::AntPlus => "ant+",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "ant+" => Self::AntPlus,
            _ => Self::BluetoothLe,
        }
    }

    pub fn icon_name(&self) -> &'static str {
        match self {
            Self::BluetoothLe => "bluetooth-symbolic",
            Self::AntPlus => "network-wireless-symbolic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Scanning,
    Connecting,
    Connected,
    Error,
}

#[derive(Debug, Clone)]
pub struct PeripheralInfo {
    pub address: String,
    pub name: String,
    pub role: PeripheralRole,
    pub transport: Transport,
    pub state: ConnectionState,
    pub rssi: Option<i16>,
}

impl PeripheralInfo {
    pub fn signal_bars(&self) -> u8 {
        match self.rssi {
            Some(r) if r >= -55 => 4,
            Some(r) if r >= -67 => 3,
            Some(r) if r >= -80 => 2,
            Some(_) => 1,
            None => 0,
        }
    }
}

/// The address the app knows a Bluetooth device by, whichever adapter heard it.
///
/// BlueZ puts the adapter's name in front (`hci0/dev_…`), and an adapter that crashes can
/// come back as `hci1` (22 December 2026). Kept as it is, every saved sensor would turn
/// into a stranger. `hci0` is what the saved devices already say.
pub fn stable_address(id: &str) -> String {
    match id.split_once('/') {
        Some((adapter, device))
            if adapter
                .strip_prefix("hci")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) =>
        {
            format!("hci0/{device}")
        }
        _ => id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_know_a_device_by_the_same_address_on_any_adapter() {
        let saved = "hci0/dev_D3_0A_16_3B_5B_BD";
        for id in [
            saved,
            "hci1/dev_D3_0A_16_3B_5B_BD",
            "hci12/dev_D3_0A_16_3B_5B_BD",
        ] {
            assert_eq!(stable_address(id), saved);
        }
    }

    #[test]
    fn should_leave_any_other_address_alone() {
        for id in [
            "ant:12345",
            "",
            "hci/dev_AA",
            "hciX/dev_AA",
            "usb1/dev_AA",
            "hci1",
        ] {
            assert_eq!(stable_address(id), id);
        }
    }
}
