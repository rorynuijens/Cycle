//! Devices page — organised around the question "am I ready to ride?".
//!
//! A hero "Your Setup" strip shows the three sensor roles (trainer, heart
//! rate, cadence) and fills in as devices connect. Saved devices live in one
//! stable "My Devices" list whose rows only change status text — rows never
//! jump between groups. Per-device actions (rename, ERG, forget) live in a
//! detail dialog so list rows stay simple. All copy is plain language: no MAC
//! addresses or dBm outside the detail dialog.

use adw::prelude::*;
use async_channel::Sender;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use sqlx::SqlitePool;

use crate::data::db::{self, SavedDevice};
use crate::data::settings;
use crate::devices::manager::{DeviceCommand, DeviceType};
use crate::devices::peripheral::Transport;

/// How long a scan runs before giving up and telling the user nothing was found.
const SCAN_TIMEOUT: Duration = Duration::from_secs(25);

/// The same while the ride's trainer is lost: scans then alternate with direct attempts.
const TRAINER_SCAN_TIMEOUT: Duration = Duration::from_secs(15);

const ADD_DESC_IDLE: &str = "Power on your device, then scan to find it";
const ADD_DESC_SCANNING: &str = "Searching — make sure the device is on and awake";
const ADD_DESC_NOTHING_FOUND: &str =
    "Nothing found. Check the device is on and awake, then scan again.";

struct DeviceEntry {
    display_name: String,
    rssi: Option<i16>,
    transport: Transport,
    kind: DeviceType,
    saved: bool,
    connected: bool,
    /// A connect request is in flight — suppresses duplicate auto-connects.
    connecting: bool,
    /// Discovered at least once this session, so the manager can connect to it.
    seen: bool,
    erg_enabled: bool,
    /// The rider disconnected it from this page. Auto-reconnect leaves it
    /// alone until they press Connect: a disconnect that a dropout rescan
    /// quietly undoes a few seconds later is not a disconnect.
    held_off: bool,
    /// Connected at least once since the app started.
    was_connected: bool,
    row: adw::ActionRow,
    /// Status label on saved rows ("Connected" / "Searching…" / "Not connected").
    status_label: Option<gtk::Label>,
}

/// Widgets of one role card in the "Your Setup" strip.
struct SetupSlot {
    icon: gtk::Image,
    name_label: gtk::Label,
    status_label: gtk::Label,
}

struct SlotSet {
    trainer: SetupSlot,
    heart_rate: SetupSlot,
    cadence: SetupSlot,
    shifters: SetupSlot,
}

/// Everything page closures need, cloneable so each callback can own a copy.
#[derive(Clone)]
struct PageCtx {
    cmd_tx: Sender<DeviceCommand>,
    pool: SqlitePool,
    rt: tokio::runtime::Handle,
    entries: Rc<RefCell<HashMap<String, DeviceEntry>>>,
    slots: Rc<SlotSet>,
    my_devices_group: adw::PreferencesGroup,
    add_group: adw::PreferencesGroup,
    scan_btn: gtk::Button,
    scan_spinner: gtk::Spinner,
    scanning: Rc<Cell<bool>>,
    scan_generation: Rc<Cell<u32>>,
    auto_reconnect: Rc<Cell<bool>>,
    /// Auto-reconnect scans since the last dropout or, outside a ride, the last
    /// successful connection. Drives the backoff in [`reconnect_delay`].
    reconnect_attempts: Rc<Cell<u32>>,
    /// The same for the devices a ride cannot do without — see [`is_urgent`].
    urgent_attempts: Rc<Cell<u32>>,
    /// Whether the next step in getting a lost trainer back is to connect to it directly,
    /// rather than to scan for it.
    try_directly: Rc<Cell<bool>>,
    /// When the next auto-reconnect scan starts, if one is planned.
    reconnect_at: Rc<Cell<Option<Instant>>>,
    /// The one radio devices are found and connected over.
    radio: Rc<Cell<Transport>>,
    radio_row: adw::ComboRow,
    /// A ride is under way, so the radio is locked — see [`DevicesPage::set_riding`].
    riding: Rc<Cell<bool>>,
}

pub struct DevicesPage {
    root: gtk::Box,
    ctx: PageCtx,
}

impl DevicesPage {
    pub fn new(
        cmd_tx: Sender<DeviceCommand>,
        pool: SqlitePool,
        rt_handle: tokio::runtime::Handle,
        saved_devices: Vec<SavedDevice>,
        radio: Transport,
    ) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();

        let prefs_page = adw::PreferencesPage::new();

        // ── "Your Setup" hero strip ──────────────────────────────────────────
        let (strip_box, slots) = make_setup_strip();
        let strip_group = adw::PreferencesGroup::builder().title("Your Setup").build();
        strip_group.add(&strip_box);
        prefs_page.add(&strip_group);

        // ── My Devices ───────────────────────────────────────────────────────
        let my_devices_group = adw::PreferencesGroup::builder()
            .title("My Devices")
            .visible(!saved_devices.is_empty())
            .build();
        prefs_page.add(&my_devices_group);

        // ── Add a Device ─────────────────────────────────────────────────────
        let add_group = adw::PreferencesGroup::builder()
            .title("Add a Device")
            .description(ADD_DESC_IDLE)
            .build();

        let scan_controls = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .valign(gtk::Align::Center)
            .build();
        let scan_spinner = gtk::Spinner::builder().visible(false).build();
        let scan_btn = gtk::Button::builder()
            .label("Scan")
            .css_classes(["pill"])
            .tooltip_text("Scan for nearby devices")
            .build();
        scan_controls.append(&scan_spinner);
        scan_controls.append(&scan_btn);
        add_group.set_header_suffix(Some(&scan_controls));
        prefs_page.add(&add_group);

        // ── Settings ─────────────────────────────────────────────────────────
        let auto_reconnect = Rc::new(Cell::new(true));
        let settings_group = adw::PreferencesGroup::builder().title("Settings").build();
        let radio_row = adw::ComboRow::builder()
            .title("Connect Using")
            .subtitle(radio_subtitle(radio, false, None))
            .model(&gtk::StringList::new(&RADIOS.map(radio_name)))
            .selected(radio_index(radio))
            .build();
        settings_group.add(&radio_row);
        let auto_switch = adw::SwitchRow::builder()
            .title("Reconnect automatically")
            .subtitle("Connect to saved devices as soon as a scan finds them")
            .active(true)
            .build();
        let auto_reconnect_switch = Rc::clone(&auto_reconnect);
        auto_switch.connect_active_notify(move |row| {
            auto_reconnect_switch.set(row.is_active());
        });
        settings_group.add(&auto_switch);
        prefs_page.add(&settings_group);

        prefs_page.set_vexpand(true);
        root.append(&prefs_page);

        let ctx = PageCtx {
            cmd_tx,
            pool,
            rt: rt_handle,
            entries: Rc::new(RefCell::new(HashMap::new())),
            slots: Rc::new(slots),
            my_devices_group,
            add_group,
            scan_btn: scan_btn.clone(),
            scan_spinner,
            scanning: Rc::new(Cell::new(false)),
            scan_generation: Rc::new(Cell::new(0)),
            auto_reconnect,
            reconnect_attempts: Rc::new(Cell::new(0)),
            urgent_attempts: Rc::new(Cell::new(0)),
            try_directly: Rc::new(Cell::new(true)),
            reconnect_at: Rc::new(Cell::new(None)),
            radio: Rc::new(Cell::new(radio)),
            radio_row: radio_row.clone(),
            riding: Rc::new(Cell::new(false)),
        };

        let ctx_radio = ctx.clone();
        radio_row.connect_selected_notify(move |row| {
            if let Some(chosen) = radio_at(row.selected()) {
                switch_radio(&ctx_radio, chosen);
            }
        });

        let ctx_scan = ctx.clone();
        scan_btn.connect_clicked(move |_| begin_scan(&ctx_scan));

        // Populate saved devices.
        for saved in &saved_devices {
            let transport = Transport::from_db_str(&saved.transport);
            let mut kind = DeviceType::from_db_str(&saved.device_type);
            // Rows saved before the device_type column existed: an ANT+ device
            // can only be an FE-C trainer, so classify it without a reconnect.
            if kind == DeviceType::Unknown && transport == Transport::AntPlus {
                kind = DeviceType::FtmsTrainer;
            }
            let status = saved_status(false, false, false, false, transport, radio);
            let (row, status_label) = make_saved_row(
                &ctx,
                &saved.address,
                &saved.display_name,
                kind,
                transport,
                status,
            );
            ctx.my_devices_group.add(&row);
            ctx.entries.borrow_mut().insert(
                saved.address.clone(),
                DeviceEntry {
                    display_name: saved.display_name.clone(),
                    rssi: None,
                    transport,
                    kind,
                    saved: true,
                    connected: false,
                    connecting: false,
                    seen: false,
                    erg_enabled: saved.erg_enabled,
                    held_off: false,
                    was_connected: false,
                    row,
                    status_label: Some(status_label),
                },
            );
        }

        refresh_strip(&ctx);

        // Auto-start a scan on launch when saved devices exist so they reconnect
        // without the user having to navigate to the Devices page first.
        if has_missing_saved(&ctx) {
            begin_scan(&ctx);
        }

        Self { root, ctx }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Lock the radio while a ride is under way, so a stray tap cannot drop
    /// the trainer mid-interval, and hunt for a device it lost until it is back.
    /// Cheap to call every second.
    pub fn set_riding(&self, riding: bool) {
        if self.ctx.riding.replace(riding) == riding {
            return;
        }
        self.ctx.radio_row.set_sensitive(!riding);
        refresh_radio_subtitle(&self.ctx);
        self.ctx.reconnect_attempts.set(0);
        self.ctx.urgent_attempts.set(0);
        if has_urgent(&self.ctx) {
            schedule_reconnect_scan(&self.ctx);
        }
    }

    pub fn on_discovered(
        &mut self,
        address: String,
        name: String,
        rssi: Option<i16>,
        transport: Transport,
        kind: DeviceType,
    ) {
        // The manager only reports the radio in use; a straggler from the
        // moment of a switch must not be listed or connected.
        if transport != self.ctx.radio.get() {
            return;
        }
        let mut auto_connect = false;
        let trainer_lost = lost_trainer(&self.ctx).is_some();
        {
            let mut entries = self.ctx.entries.borrow_mut();
            if let Some(entry) = entries.get_mut(&address) {
                entry.rssi = rssi;
                entry.transport = transport;
                entry.seen = true;
                if entry.kind == DeviceType::Unknown && kind != DeviceType::Unknown {
                    entry.kind = kind;
                }
                if entry.saved {
                    if should_auto_connect(
                        entry.saved,
                        entry.connected,
                        entry.connecting,
                        entry.held_off,
                        self.ctx.auto_reconnect.get(),
                        true,
                    ) && may_connect_now(entry.kind, trainer_lost)
                    {
                        entry.connecting = true;
                        auto_connect = true;
                    }
                } else {
                    entry
                        .row
                        .set_subtitle(&add_row_subtitle(entry.kind, transport, rssi));
                }
            } else {
                let row = make_add_row(&self.ctx, &address, &name, kind, transport, rssi);
                self.ctx.add_group.add(&row);
                entries.insert(
                    address.clone(),
                    DeviceEntry {
                        display_name: name,
                        rssi,
                        transport,
                        kind,
                        saved: false,
                        connected: false,
                        connecting: false,
                        seen: true,
                        erg_enabled: true,
                        held_off: false,
                        was_connected: false,
                        row,
                        status_label: None,
                    },
                );
            }
        }

        if auto_connect {
            set_saved_status(&self.ctx, &address, RowStatus::Connecting);
            let _ = self.ctx.cmd_tx.try_send(DeviceCommand::Connect { address });
        }
    }

    pub fn on_connection_changed(
        &mut self,
        address: String,
        connected: bool,
        device_type: Option<DeviceType>,
    ) {
        let newly_saved = {
            let mut entries = self.ctx.entries.borrow_mut();
            let Some(entry) = entries.get_mut(&address) else {
                // Already forgotten (e.g. disconnect event after Forget) — nothing to update.
                return;
            };
            entry.connecting = false;
            entry.connected = connected;
            entry.was_connected |= connected;
            if let Some(t) = device_type {
                if t != DeviceType::Unknown {
                    entry.kind = t;
                }
            }
            let newly_saved = connected && !entry.saved;
            if newly_saved {
                entry.saved = true;
                self.ctx.add_group.remove(&entry.row);
            }
            newly_saved
        };

        // Rebuild the saved row so icon, subtitle, and status reflect the new state.
        rebuild_saved_row(&self.ctx, &address);
        if newly_saved {
            self.ctx.my_devices_group.set_visible(true);
        }
        refresh_strip(&self.ctx);

        if connected {
            // Something came back, so the next dropout starts from a short delay
            // rather than inheriting a backoff grown during an earlier outage. During
            // a ride that is not a reason to look again for what is switched off.
            self.ctx.urgent_attempts.set(0);
            if !self.ctx.riding.get() {
                self.ctx.reconnect_attempts.set(0);
            }

            let (display_name, transport, kind, erg_enabled) = {
                let entries = self.ctx.entries.borrow();
                let e = &entries[&address];
                (e.display_name.clone(), e.transport, e.kind, e.erg_enabled)
            };

            let pool = self.ctx.pool.clone();
            let addr = address.clone();
            self.ctx.rt.spawn(async move {
                if let Err(e) = db::save_device(
                    &pool,
                    &addr,
                    &display_name,
                    transport.as_db_str(),
                    kind.as_db_str(),
                )
                .await
                {
                    tracing::error!("save_device failed: {e}");
                }
            });

            // Sync the persisted ERG preference to the manager for trainers.
            if kind == DeviceType::FtmsTrainer {
                let _ = self
                    .ctx
                    .cmd_tx
                    .try_send(DeviceCommand::SetErgMode(erg_enabled));
            }

            // Keep searching while other saved devices are still missing (the
            // manager stops the BLE scan to connect, so it must be restarted);
            // once everything saved is connected, stop.
            if self.ctx.scanning.get() {
                if has_missing_saved(&self.ctx) {
                    let _ = self.ctx.cmd_tx.try_send(DeviceCommand::StartScan);
                } else {
                    let _ = self.ctx.cmd_tx.try_send(DeviceCommand::StopScan);
                    finish_scan(&self.ctx);
                }
            } else if kind == DeviceType::FtmsTrainer
                && self.ctx.riding.get()
                && has_missing_saved(&self.ctx)
            {
                // What had to wait for the trainer gets its turn.
                schedule_reconnect_scan(&self.ctx);
            }
        } else {
            // A saved device dropping out is the one case where reconnecting
            // matters most and nothing was watching for it: auto-reconnect only
            // fires from `on_discovered`, which needs a scan running, and no
            // scan runs during a ride. Start one so the existing path can work.
            // Not for a device the rider disconnected on purpose.
            let went_missing = self.ctx.entries.borrow().get(&address).is_some_and(|e| {
                is_missing(
                    e.saved,
                    e.connected,
                    e.held_off,
                    e.transport == self.ctx.radio.get(),
                )
            });
            if went_missing {
                self.ctx.reconnect_attempts.set(0);
                // Not left to the scan: one already running would hold it up.
                if lost_trainer(&self.ctx).as_deref() == Some(address.as_str())
                    && reconnect_trainer(&self.ctx)
                {
                    return;
                }
                schedule_reconnect_scan(&self.ctx);
            }
        }
    }

    /// A connect did not happen. Clear the in-flight flag so the row stops
    /// saying "Connecting…" and the next scan may try again, and start that
    /// scan on the usual back-off if the device is one being hunted for.
    pub fn on_connect_failed(&mut self, address: &str) {
        let missing = {
            let mut entries = self.ctx.entries.borrow_mut();
            let Some(entry) = entries.get_mut(address) else {
                return;
            };
            entry.connecting = false;
            is_missing(
                entry.saved,
                entry.connected,
                entry.held_off,
                entry.transport == self.ctx.radio.get(),
            )
        };
        update_saved_statuses(&self.ctx);
        refresh_strip(&self.ctx);
        if missing {
            schedule_reconnect_scan(&self.ctx);
        }
    }

    /// Return the human-readable display name for a device address, falling back to the address.
    pub fn display_name_for(&self, address: &str) -> String {
        self.ctx
            .entries
            .borrow()
            .get(address)
            .map(|e| e.display_name.clone())
            .unwrap_or_else(|| address.to_string())
    }
}

// ── Setup strip ──────────────────────────────────────────────────────────────

fn make_setup_strip() -> (gtk::Box, SlotSet) {
    let strip = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .homogeneous(true)
        .build();

    let trainer = make_slot_card(&strip, DeviceType::FtmsTrainer.icon_name(), "Trainer");
    let heart_rate = make_slot_card(
        &strip,
        DeviceType::HeartRateMonitor.icon_name(),
        "Heart rate",
    );
    let cadence = make_slot_card(&strip, DeviceType::CadenceSensor.icon_name(), "Cadence");
    let shifters = make_slot_card(&strip, DeviceType::Shifters.icon_name(), "Shifters");

    (
        strip,
        SlotSet {
            trainer,
            heart_rate,
            cadence,
            shifters,
        },
    )
}

fn make_slot_card(strip: &gtk::Box, icon_name: &str, role: &str) -> SetupSlot {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .css_classes(["card"])
        .build();

    let header = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .margin_top(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    let icon = gtk::Image::builder()
        .icon_name(icon_name)
        .css_classes(["dim-label"])
        .build();
    let role_label = gtk::Label::builder()
        .label(role)
        .css_classes(["caption-heading", "dim-label"])
        .xalign(0.0)
        .build();
    header.append(&icon);
    header.append(&role_label);
    card.append(&header);

    let name_label = gtk::Label::builder()
        .label("—")
        .css_classes(["heading"])
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .margin_start(12)
        .margin_end(12)
        .build();
    card.append(&name_label);

    let status_label = gtk::Label::builder()
        .label("—")
        .css_classes(["caption", "dim-label"])
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(12)
        .build();
    card.append(&status_label);

    strip.append(&card);
    SetupSlot {
        icon,
        name_label,
        status_label,
    }
}

/// Recompute all four role cards from the current entries.
fn refresh_strip(ctx: &PageCtx) {
    // Runs on load, on every save, forget and radio switch: each can change
    // whether Bluetooth can control the trainer.
    refresh_radio_subtitle(ctx);
    let entries = ctx.entries.borrow();
    let scanning = ctx.scanning.get();

    let slot_views: [(&SetupSlot, &[DeviceType], &str); 4] = [
        (
            &ctx.slots.trainer,
            &[DeviceType::FtmsTrainer, DeviceType::CyclingPowerMeter],
            "No trainer yet",
        ),
        (
            &ctx.slots.heart_rate,
            &[DeviceType::HeartRateMonitor],
            "No monitor yet",
        ),
        (
            &ctx.slots.cadence,
            &[DeviceType::CadenceSensor],
            "No sensor yet",
        ),
        (
            &ctx.slots.shifters,
            &[DeviceType::Shifters],
            "No shifters yet",
        ),
    ];

    for (slot, kinds, empty_name) in slot_views {
        let connected = entries
            .values()
            .find(|e| e.saved && e.connected && kinds.contains(&e.kind));
        // A device on the radio in use first: it is the one that can connect.
        let radio = ctx.radio.get();
        let saved = entries
            .values()
            .filter(|e| e.saved && kinds.contains(&e.kind))
            .min_by_key(|e| e.transport != radio);

        match (connected, saved) {
            (Some(e), _) => set_slot(slot, &e.display_name, "Connected", true),
            (None, Some(e)) => {
                let status =
                    match saved_status(false, false, e.held_off, scanning, e.transport, radio) {
                        RowStatus::Searching => "Searching…".to_string(),
                        RowStatus::OtherRadio(needs) => format!("Needs {}", radio_name(needs)),
                        _ => "Not connected".to_string(),
                    };
                set_slot(slot, &e.display_name, &status, false);
            }
            (None, None) => set_slot(slot, empty_name, "Scan to add one", false),
        }
    }
}

fn set_slot(slot: &SetupSlot, name: &str, status: &str, connected: bool) {
    slot.name_label.set_label(name);
    slot.status_label.set_label(status);
    if connected {
        slot.icon.set_css_classes(&["success"]);
        slot.status_label.set_css_classes(&["caption", "success"]);
    } else {
        slot.icon.set_css_classes(&["dim-label"]);
        slot.status_label.set_css_classes(&["caption", "dim-label"]);
    }
}

// ── Scanning ─────────────────────────────────────────────────────────────────

/// Whether hearing from a saved device should connect it without the rider
/// asking.
fn should_auto_connect(
    saved: bool,
    connected: bool,
    connecting: bool,
    held_off: bool,
    auto_reconnect: bool,
    on_radio: bool,
) -> bool {
    saved && !connected && !connecting && !held_off && auto_reconnect && on_radio
}

/// Whether a saved device counts as missing — what the reconnect scans are
/// looking for, and what keeps them going. A device on the radio not in use
/// is not missing: no scan could find it.
fn is_missing(saved: bool, connected: bool, held_off: bool, on_radio: bool) -> bool {
    saved && !connected && !held_off && on_radio
}

/// What a saved device's row says, given the radio in use.
fn saved_status(
    connected: bool,
    connecting: bool,
    held_off: bool,
    scanning: bool,
    transport: Transport,
    radio: Transport,
) -> RowStatus {
    if connected {
        RowStatus::Connected
    } else if transport != radio {
        RowStatus::OtherRadio(transport)
    } else if connecting {
        RowStatus::Connecting
    } else if scanning && !held_off {
        RowStatus::Searching
    } else {
        RowStatus::Idle
    }
}

/// Whether a missing device is one the ride is losing data or resistance to, so that the
/// hunt for it goes on until it is back. One that never connected this session is more
/// likely off for the day, and the derailleur drops out whenever it falls asleep: those
/// are not worth keeping the radio busy for.
fn is_urgent(riding: bool, missing: bool, was_connected: bool, kind: DeviceType) -> bool {
    riding && missing && was_connected && kind != DeviceType::Shifters
}

/// How long to wait before the `attempt`-th consecutive auto-reconnect scan.
///
/// The first is immediate — a trainer that browned out is usually back within
/// seconds — and later ones back off so a device that is off for the evening is
/// not hunted continuously. Returns `None` once we give up, which keeps a radio
/// scan from running for the rest of a long ride; the banner stays up and the
/// Scan button still works. For an `urgent` device it never does: the rider is on
/// the bike and cannot press Scan.
fn reconnect_delay(attempt: u32, urgent: bool) -> Option<Duration> {
    const SCHEDULE_SECS: [u64; 5] = [0, 30, 60, 120, 300];
    const URGENT_SECS: [u64; 5] = [0, 5, 15, 30, 60];
    let attempt = attempt as usize;
    let secs = if urgent {
        Some(URGENT_SECS[attempt.min(URGENT_SECS.len() - 1)])
    } else {
        SCHEDULE_SECS.get(attempt).copied()
    };
    secs.map(Duration::from_secs)
}

/// Whether a scan at `wanted` should replace the one already planned.
///
/// Five devices that drop out together ask for five scans. One serves them all; counting
/// five would use up every attempt at once (22 December 2026, 16:10).
fn replaces_planned(planned: Option<Instant>, wanted: Instant) -> bool {
    planned.is_none_or(|at| at > wanted)
}

/// Queue the next auto-reconnect scan, if there is one left to run.
fn schedule_reconnect_scan(ctx: &PageCtx) {
    if !ctx.auto_reconnect.get() || ctx.scanning.get() {
        return;
    }
    let urgent = has_urgent(ctx);
    let attempts = if urgent {
        &ctx.urgent_attempts
    } else {
        &ctx.reconnect_attempts
    };
    let attempt = attempts.get();
    let trainer_lost = lost_trainer(ctx).is_some();
    let Some(delay) = (if trainer_lost {
        // Each step lasts many seconds by itself, and the ride has no resistance.
        Some(Duration::ZERO)
    } else {
        reconnect_delay(attempt, urgent)
    }) else {
        tracing::info!("auto-reconnect gave up after {attempt} scans — use Scan to retry");
        return;
    };
    let at = Instant::now() + delay;
    if !replaces_planned(ctx.reconnect_at.get(), at) {
        return;
    }
    attempts.set(attempt.saturating_add(1));
    ctx.reconnect_at.set(Some(at));

    let ctx = ctx.clone();
    glib::timeout_add_local_once(delay, move || {
        if ctx.reconnect_at.get() != Some(at) {
            return; // an earlier scan took its place
        }
        ctx.reconnect_at.set(None);
        // Conditions are rechecked at fire time: the device may have come back
        // on its own, or the rider may have switched auto-reconnect off.
        if ctx.auto_reconnect.get() && has_missing_saved(&ctx) {
            if ctx.try_directly.get() && reconnect_trainer(&ctx) {
                return;
            }
            begin_scan(&ctx);
        }
    });
}

/// Connect to the trainer the ride lost without scanning for it first. Returns whether
/// that was started; the next step after it is a scan.
fn reconnect_trainer(ctx: &PageCtx) -> bool {
    if !ctx.auto_reconnect.get() {
        return false;
    }
    let Some(address) = lost_trainer(ctx) else {
        return false;
    };
    {
        let mut entries = ctx.entries.borrow_mut();
        let Some(entry) = entries.get_mut(&address) else {
            return false;
        };
        if std::mem::replace(&mut entry.connecting, true) {
            return false;
        }
    }
    ctx.try_directly.set(false);
    set_saved_status(ctx, &address, RowStatus::Connecting);
    let sent = ctx.cmd_tx.try_send(DeviceCommand::Reconnect {
        address: address.clone(),
    });
    if let Err(e) = sent {
        tracing::warn!("Reconnecting the trainer was not sent: {e}");
        if let Some(entry) = ctx.entries.borrow_mut().get_mut(&address) {
            entry.connecting = false;
        }
        return false;
    }
    true
}

fn begin_scan(ctx: &PageCtx) {
    if ctx.scanning.get() {
        return;
    }
    ctx.scanning.set(true);
    let generation = ctx.scan_generation.get().wrapping_add(1);
    ctx.scan_generation.set(generation);

    let _ = ctx.cmd_tx.try_send(DeviceCommand::StartScan);
    ctx.scan_spinner.set_visible(true);
    ctx.scan_spinner.start();
    ctx.scan_btn.set_sensitive(false);
    ctx.scan_btn.set_label("Scanning…");
    ctx.add_group.set_description(Some(ADD_DESC_SCANNING));
    update_saved_statuses(ctx);
    refresh_strip(ctx);

    // Give up after a while so a fruitless scan ends with guidance, not silence.
    let timeout = if lost_trainer(ctx).is_some() {
        TRAINER_SCAN_TIMEOUT
    } else {
        SCAN_TIMEOUT
    };
    let ctx_timeout = ctx.clone();
    glib::timeout_add_local_once(timeout, move || {
        if !ctx_timeout.scanning.get() || ctx_timeout.scan_generation.get() != generation {
            return; // scan already ended, or a newer scan is running
        }
        let _ = ctx_timeout.cmd_tx.try_send(DeviceCommand::StopScan);
        ctx_timeout.try_directly.set(true);
        finish_scan(&ctx_timeout);
        let found_any_new = ctx_timeout.entries.borrow().values().any(|e| !e.saved);
        if !found_any_new {
            ctx_timeout
                .add_group
                .set_description(Some(ADD_DESC_NOTHING_FOUND));
        }
        // A saved device still missing means this scan did not do its job — try
        // again after the backoff rather than leaving the rider stranded.
        if has_missing_saved(&ctx_timeout) {
            schedule_reconnect_scan(&ctx_timeout);
        }
    });
}

fn finish_scan(ctx: &PageCtx) {
    ctx.scanning.set(false);
    ctx.scan_spinner.stop();
    ctx.scan_spinner.set_visible(false);
    ctx.scan_btn.set_sensitive(true);
    ctx.scan_btn.set_label("Scan");
    ctx.add_group.set_description(Some(ADD_DESC_IDLE));
    update_saved_statuses(ctx);
    refresh_strip(ctx);
}

/// Whether a device the ride cannot do without is missing — see [`is_urgent`].
fn has_urgent(ctx: &PageCtx) -> bool {
    let radio = ctx.radio.get();
    ctx.entries.borrow().values().any(|e| {
        let missing = is_missing(e.saved, e.connected, e.held_off, e.transport == radio);
        is_urgent(ctx.riding.get(), missing, e.was_connected, e.kind)
    })
}

/// Whether a device of this `kind` may be connected while the ride's trainer is
/// `trainer_lost`. Connections take turns, so any other would hold the trainer up.
fn may_connect_now(kind: DeviceType, trainer_lost: bool) -> bool {
    !trainer_lost || kind == DeviceType::FtmsTrainer
}

/// The address of the trainer the ride under way has lost, if it has.
fn lost_trainer(ctx: &PageCtx) -> Option<String> {
    let radio = ctx.radio.get();
    ctx.entries.borrow().iter().find_map(|(address, e)| {
        let missing = is_missing(e.saved, e.connected, e.held_off, e.transport == radio);
        let lost = e.kind == DeviceType::FtmsTrainer
            // An ANT+ trainer is heard by its own thread, which needs no turn.
            && e.transport == Transport::BluetoothLe
            && is_urgent(ctx.riding.get(), missing, e.was_connected, e.kind);
        lost.then(|| address.clone())
    })
}

fn has_missing_saved(ctx: &PageCtx) -> bool {
    let radio = ctx.radio.get();
    ctx.entries
        .borrow()
        .values()
        .any(|e| is_missing(e.saved, e.connected, e.held_off, e.transport == radio))
}

/// Refresh status text on every saved-but-not-connected row.
fn update_saved_statuses(ctx: &PageCtx) {
    let scanning = ctx.scanning.get();
    let radio = ctx.radio.get();
    let entries = ctx.entries.borrow();
    for entry in entries.values() {
        if !entry.saved || entry.connected {
            continue;
        }
        let status = saved_status(
            entry.connected,
            entry.connecting,
            entry.held_off,
            scanning,
            entry.transport,
            radio,
        );
        if let Some(label) = &entry.status_label {
            apply_status(label, status);
        }
        dim_if_unavailable(&entry.row, status);
    }
}

// ── Row construction ─────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
enum RowStatus {
    Connected,
    Connecting,
    Searching,
    Idle,
    /// On the radio not in use: it cannot connect until the rider switches.
    OtherRadio(Transport),
}

fn apply_status(label: &gtk::Label, status: RowStatus) {
    let text = match status {
        RowStatus::Connected => "Connected".to_string(),
        RowStatus::Connecting => "Connecting…".to_string(),
        RowStatus::Searching => "Searching…".to_string(),
        RowStatus::Idle => "Not connected".to_string(),
        RowStatus::OtherRadio(needs) => format!("Needs {}", radio_name(needs)),
    };
    let classes: &[&str] = match status {
        RowStatus::Connected => &["caption", "success"],
        _ => &["caption", "dim-label"],
    };
    label.set_label(&text);
    label.set_css_classes(classes);
}

/// Dim a saved row that cannot connect on the radio in use. Kept listed, not
/// hidden: the rider can still see it, rename it or forget it.
fn dim_if_unavailable(row: &adw::ActionRow, status: RowStatus) {
    if matches!(status, RowStatus::OtherRadio(_)) {
        row.add_css_class("dim-label");
    } else {
        row.remove_css_class("dim-label");
    }
}

// ── Radio ────────────────────────────────────────────────────────────────────

/// The choices, in the order the row lists them.
const RADIOS: [Transport; 2] = [Transport::AntPlus, Transport::BluetoothLe];

/// What the rider calls each radio. `Transport::label` says "Bluetooth LE",
/// which belongs in a device's details, not in a choice between two radios.
fn radio_name(radio: Transport) -> &'static str {
    match radio {
        Transport::AntPlus => "ANT+",
        Transport::BluetoothLe => "Bluetooth",
    }
}

fn radio_index(radio: Transport) -> u32 {
    RADIOS.iter().position(|r| *r == radio).unwrap_or(0) as u32
}

fn radio_at(index: u32) -> Option<Transport> {
    RADIOS.get(index as usize).copied()
}

fn radio_subtitle(radio: Transport, riding: bool, ant_only_trainer: Option<&str>) -> String {
    if riding {
        return "Can’t be changed during a ride".to_string();
    }
    match (radio, ant_only_trainer) {
        (Transport::AntPlus, _) => "Through the ANT+ USB stick".to_string(),
        (Transport::BluetoothLe, None) => "Through this computer’s Bluetooth".to_string(),
        (Transport::BluetoothLe, Some(trainer)) => format!(
            "Through this computer’s Bluetooth. {trainer} can’t set resistance over \
             Bluetooth, so ERG workouts need ANT+"
        ),
    }
}

/// The name of the saved trainer that only ANT+ can control, when the rider
/// has no trainer saved that Bluetooth can control instead.
///
/// The Elite Drivo is the case this exists for: over Bluetooth it shows up as
/// a power meter and nothing more, so Bluetooth mode quietly drops every ERG
/// target. A trainer saved over Bluetooth is one Bluetooth found controllable
/// (power meters are saved as `CyclingPowerMeter`), and then there is no warning.
fn ant_only_trainer<'a>(
    saved: impl IntoIterator<Item = (&'a str, Transport, DeviceType)>,
) -> Option<&'a str> {
    let mut ant_trainer = None;
    for (name, transport, kind) in saved {
        if kind != DeviceType::FtmsTrainer {
            continue;
        }
        match transport {
            Transport::BluetoothLe => return None,
            Transport::AntPlus => ant_trainer = ant_trainer.or(Some(name)),
        }
    }
    ant_trainer
}

/// Set the "Connect Using" subtitle from the radio, the ride, and the saved trainers.
fn refresh_radio_subtitle(ctx: &PageCtx) {
    let entries = ctx.entries.borrow();
    let trainer = ant_only_trainer(
        entries
            .values()
            .filter(|e| e.saved)
            .map(|e| (e.display_name.as_str(), e.transport, e.kind)),
    );
    ctx.radio_row
        .set_subtitle(&radio_subtitle(ctx.radio.get(), ctx.riding.get(), trainer));
}

/// Move every device over to `radio`: the manager drops what is on the other
/// one, and a scan starts for the saved devices on this one.
fn switch_radio(ctx: &PageCtx, radio: Transport) {
    if ctx.radio.get() == radio {
        return;
    }
    if ctx.riding.get() {
        // The row is insensitive during a ride; this is only the belt to that.
        ctx.radio_row.set_selected(radio_index(ctx.radio.get()));
        return;
    }
    let left = ctx.radio.replace(radio);
    tracing::info!("Devices now use {}", radio_name(radio));
    let _ = ctx.cmd_tx.try_send(DeviceCommand::SetRadio(radio));

    let pool = ctx.pool.clone();
    ctx.rt.spawn(async move {
        if let Err(e) = settings::set_device_radio(&pool, radio).await {
            tracing::error!("Could not save the device radio: {e}");
        }
    });

    if ctx.scanning.get() {
        let _ = ctx.cmd_tx.try_send(DeviceCommand::StopScan);
        finish_scan(ctx);
    }
    {
        let mut entries = ctx.entries.borrow_mut();
        // Found-but-unsaved devices on the radio just left can no longer be added.
        entries.retain(|_, e| {
            let keep = e.saved || e.transport != left;
            if !keep {
                ctx.add_group.remove(&e.row);
            }
            keep
        });
        // The manager no longer knows them, so nothing on that radio is
        // connectable until a scan on it finds them again.
        for e in entries.values_mut().filter(|e| e.transport == left) {
            e.seen = false;
            e.connecting = false;
        }
    }
    ctx.reconnect_attempts.set(0);
    update_saved_statuses(ctx);
    refresh_strip(ctx);
    if has_missing_saved(ctx) {
        begin_scan(ctx);
    }
}

fn make_saved_row(
    ctx: &PageCtx,
    address: &str,
    display_name: &str,
    kind: DeviceType,
    transport: Transport,
    status: RowStatus,
) -> (adw::ActionRow, gtk::Label) {
    let row = adw::ActionRow::builder()
        .title(display_name)
        .subtitle(format!("{} · {}", kind.label(), transport.label()))
        .activatable(true)
        .tooltip_text("Open device details")
        .build();

    row.add_prefix(
        &gtk::Image::builder()
            .icon_name(kind.icon_name())
            .css_classes(["dim-label"])
            .valign(gtk::Align::Center)
            .build(),
    );

    let status_label = gtk::Label::builder().valign(gtk::Align::Center).build();
    apply_status(&status_label, status);
    dim_if_unavailable(&row, status);
    row.add_suffix(&status_label);
    row.add_suffix(
        &gtk::Image::builder()
            .icon_name("go-next-symbolic")
            .css_classes(["dim-label"])
            .valign(gtk::Align::Center)
            .build(),
    );

    let ctx_dialog = ctx.clone();
    let addr = address.to_string();
    row.connect_activated(move |row| {
        open_device_dialog(&ctx_dialog, &addr, row);
    });

    (row, status_label)
}

/// Tear down and re-add a saved device's row so it reflects the entry's state.
fn rebuild_saved_row(ctx: &PageCtx, address: &str) {
    let Some((old_row, display_name, kind, transport, status)) = ({
        let entries = ctx.entries.borrow();
        entries.get(address).map(|e| {
            let status = saved_status(
                e.connected,
                e.connecting,
                e.held_off,
                ctx.scanning.get(),
                e.transport,
                ctx.radio.get(),
            );
            (
                e.row.clone(),
                e.display_name.clone(),
                e.kind,
                e.transport,
                status,
            )
        })
    }) else {
        return;
    };

    let (new_row, status_label) =
        make_saved_row(ctx, address, &display_name, kind, transport, status);
    // A device saved just now has its old row in "Add a Device", already
    // taken out by the caller; removing it from here too is a GTK critical.
    if old_row.is_ancestor(&ctx.my_devices_group) {
        ctx.my_devices_group.remove(&old_row);
    }
    ctx.my_devices_group.add(&new_row);

    if let Some(entry) = ctx.entries.borrow_mut().get_mut(address) {
        entry.row = new_row;
        entry.status_label = Some(status_label);
    }
}

fn add_row_subtitle(kind: DeviceType, transport: Transport, rssi: Option<i16>) -> String {
    match signal_text(rssi) {
        Some(signal) => format!("{} · {} · {}", kind.label(), transport.label(), signal),
        None => format!("{} · {}", kind.label(), transport.label()),
    }
}

fn make_add_row(
    ctx: &PageCtx,
    address: &str,
    name: &str,
    kind: DeviceType,
    transport: Transport,
    rssi: Option<i16>,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(name)
        .subtitle(add_row_subtitle(kind, transport, rssi))
        .build();

    row.add_prefix(
        &gtk::Image::builder()
            .icon_name(kind.icon_name())
            .css_classes(["dim-label"])
            .valign(gtk::Align::Center)
            .build(),
    );

    let add_btn = gtk::Button::builder()
        .label("Add")
        .css_classes(["pill", "suggested-action"])
        .valign(gtk::Align::Center)
        .tooltip_text("Connect and save this device")
        .build();

    let addr = address.to_string();
    let ctx_add = ctx.clone();
    add_btn.connect_clicked(move |btn| {
        btn.set_sensitive(false);
        btn.set_label("Connecting…");
        if let Some(e) = ctx_add.entries.borrow_mut().get_mut(&addr) {
            e.connecting = true;
            e.held_off = false;
        }
        let _ = ctx_add.cmd_tx.try_send(DeviceCommand::Connect {
            address: addr.clone(),
        });
    });

    row.add_suffix(&add_btn);
    row
}

// ── Device detail dialog ─────────────────────────────────────────────────────

fn open_device_dialog(ctx: &PageCtx, address: &str, parent: &impl IsA<gtk::Widget>) {
    // Snapshot the entry — the dialog shows state as of opening.
    let Some((display_name, kind, transport, rssi, connected, seen, erg_enabled)) = ({
        let entries = ctx.entries.borrow();
        entries.get(address).map(|e| {
            (
                e.display_name.clone(),
                e.kind,
                e.transport,
                e.rssi,
                e.connected,
                e.seen,
                e.erg_enabled,
            )
        })
    }) else {
        return;
    };

    let dialog = adw::Dialog::builder()
        .title(&display_name)
        .content_width(420)
        .build();

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();

    // ── Name + trainer options ───────────────────────────────────────────────
    let options_group = adw::PreferencesGroup::new();

    let name_row = adw::EntryRow::builder()
        .title("Name")
        .text(&display_name)
        .show_apply_button(true)
        .build();
    let ctx_rename = ctx.clone();
    let addr_rename = address.to_string();
    name_row.connect_apply(move |row| {
        let new_name = row.text().to_string();
        if new_name.is_empty() {
            return;
        }
        if let Some(e) = ctx_rename.entries.borrow_mut().get_mut(&addr_rename) {
            e.display_name = new_name.clone();
            e.row.set_title(&new_name);
        }
        refresh_strip(&ctx_rename);
        let pool = ctx_rename.pool.clone();
        let addr = addr_rename.clone();
        ctx_rename.rt.spawn(async move {
            if let Err(e) = db::rename_device(&pool, &addr, &new_name).await {
                tracing::error!("rename_device failed: {e}");
            }
        });
    });
    options_group.add(&name_row);

    if kind == DeviceType::FtmsTrainer {
        let erg_row = adw::SwitchRow::builder()
            .title("Automatic resistance (ERG)")
            .subtitle("The trainer adjusts itself to match each interval's target power")
            .active(erg_enabled)
            .build();
        let ctx_erg = ctx.clone();
        let addr_erg = address.to_string();
        erg_row.connect_active_notify(move |sw| {
            let enabled = sw.is_active();
            if let Some(e) = ctx_erg.entries.borrow_mut().get_mut(&addr_erg) {
                e.erg_enabled = enabled;
            }
            let _ = ctx_erg.cmd_tx.try_send(DeviceCommand::SetErgMode(enabled));
            let pool = ctx_erg.pool.clone();
            let addr = addr_erg.clone();
            ctx_erg.rt.spawn(async move {
                if let Err(e) = db::set_device_erg_enabled(&pool, &addr, enabled).await {
                    tracing::error!("set_device_erg_enabled failed: {e}");
                }
            });
        });
        options_group.add(&erg_row);
    }
    content.append(&options_group);

    // ── Details ──────────────────────────────────────────────────────────────
    let details_group = adw::PreferencesGroup::builder().title("Details").build();
    details_group.add(&property_row("Type", kind.label()));
    details_group.add(&property_row("Connection", transport.label()));
    if let Some(signal) = signal_text(rssi) {
        details_group.add(&property_row("Signal", signal));
    }
    details_group.add(&property_row("Address", address));
    content.append(&details_group);

    // ── Actions ──────────────────────────────────────────────────────────────
    let actions = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(6)
        .build();

    if connected {
        let disconnect_btn = gtk::Button::builder()
            .label("Disconnect")
            .css_classes(["pill"])
            .tooltip_text("Disconnect this device but keep it saved")
            .build();
        let ctx_disc = ctx.clone();
        let addr_disc = address.to_string();
        // Weak: this button is inside the dialog (CLAUDE.md §2.4).
        disconnect_btn.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                if let Some(e) = ctx_disc.entries.borrow_mut().get_mut(&addr_disc) {
                    e.held_off = true;
                }
                let _ = ctx_disc.cmd_tx.try_send(DeviceCommand::Disconnect {
                    address: addr_disc.clone(),
                });
                dialog.close();
            }
        ));
        actions.append(&disconnect_btn);
    } else if transport != ctx.radio.get() {
        let hint = gtk::Label::builder()
            .label(format!(
                "Set Connect Using to {} to use this device",
                radio_name(transport)
            ))
            .css_classes(["caption", "dim-label"])
            .wrap(true)
            .build();
        actions.append(&hint);
    } else if seen {
        let connect_btn = gtk::Button::builder()
            .label("Connect")
            .css_classes(["pill", "suggested-action"])
            .tooltip_text("Connect to this device")
            .build();
        let ctx_conn = ctx.clone();
        let addr_conn = address.to_string();
        // Weak: this button is inside the dialog (CLAUDE.md §2.4).
        connect_btn.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                if let Some(e) = ctx_conn.entries.borrow_mut().get_mut(&addr_conn) {
                    e.connecting = true;
                    e.held_off = false;
                }
                set_saved_status(&ctx_conn, &addr_conn, RowStatus::Connecting);
                let _ = ctx_conn.cmd_tx.try_send(DeviceCommand::Connect {
                    address: addr_conn.clone(),
                });
                dialog.close();
            }
        ));
        actions.append(&connect_btn);
    } else {
        // Never discovered this session — the manager can't connect to it yet.
        let hint = gtk::Label::builder()
            .label("Turn the device on and scan to connect")
            .css_classes(["caption", "dim-label"])
            .build();
        actions.append(&hint);
    }

    let forget_btn = gtk::Button::builder()
        .label("Forget This Device…")
        .css_classes(["pill", "destructive-action"])
        .tooltip_text("Remove this device from your saved devices")
        .build();
    let ctx_forget = ctx.clone();
    let addr_forget = address.to_string();
    // Weak: this button is inside the dialog (CLAUDE.md §2.4).
    forget_btn.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            confirm_forget(&ctx_forget, &addr_forget, &dialog);
        }
    ));
    actions.append(&forget_btn);
    content.append(&actions);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(parent));
}

/// Read-only "Title: value" row for the detail dialog.
fn property_row(title: &str, value: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .title(title)
        .subtitle(value)
        .css_classes(["property"])
        .subtitle_selectable(true)
        .build()
}

fn confirm_forget(ctx: &PageCtx, address: &str, device_dialog: &adw::Dialog) {
    let confirm = adw::AlertDialog::builder()
        .heading("Forget Device?")
        .body("This device will be removed from your saved devices. You can add it again with a scan.")
        .build();
    confirm.add_response("cancel", "_Cancel");
    confirm.add_response("forget", "_Forget");
    confirm.set_response_appearance("forget", adw::ResponseAppearance::Destructive);
    confirm.set_close_response("cancel");

    let ctx = ctx.clone();
    let address = address.to_string();
    let dialog_to_close = device_dialog.clone();
    confirm.connect_response(None, move |_, resp| {
        if resp != "forget" {
            return;
        }
        let removed = ctx.entries.borrow_mut().remove(&address);
        if let Some(entry) = removed {
            if entry.saved {
                ctx.my_devices_group.remove(&entry.row);
            } else {
                ctx.add_group.remove(&entry.row);
            }
            if entry.connected {
                // on_connection_changed will be a no-op: the entry is gone.
                let _ = ctx.cmd_tx.try_send(DeviceCommand::Disconnect {
                    address: address.clone(),
                });
            }
        }
        let any_saved = ctx.entries.borrow().values().any(|e| e.saved);
        ctx.my_devices_group.set_visible(any_saved);
        refresh_strip(&ctx);

        let pool = ctx.pool.clone();
        let addr = address.clone();
        ctx.rt.spawn(async move {
            if let Err(e) = db::delete_device(&pool, &addr).await {
                tracing::error!("delete_device failed: {e}");
            }
        });
        dialog_to_close.close();
    });

    confirm.present(Some(device_dialog));
}

// ── Helpers ──────────────────────────────────────────────────────────────────

fn set_saved_status(ctx: &PageCtx, address: &str, status: RowStatus) {
    let entries = ctx.entries.borrow();
    if let Some(label) = entries.get(address).and_then(|e| e.status_label.as_ref()) {
        apply_status(label, status);
    }
}

/// Signal strength in words — thresholds match `PeripheralInfo::signal_bars`.
fn signal_text(rssi: Option<i16>) -> Option<&'static str> {
    Some(match rssi? {
        r if r >= -55 => "Excellent signal",
        r if r >= -67 => "Good signal",
        r if r >= -80 => "Fair signal",
        _ => "Weak signal",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANT: Transport = Transport::AntPlus;
    const BLE: Transport = Transport::BluetoothLe;

    // ── A disconnect the rider asked for ────────────────────────────────────
    // Pressing Disconnect on a saved device used to be undone within seconds:
    // the disconnect looked like a dropout, a reconnect scan started, the
    // device was heard again and auto-connect took it straight back.

    #[test]
    fn should_auto_connect_a_saved_device_that_dropped_out() {
        assert!(should_auto_connect(true, false, false, false, true, true));
    }

    #[test]
    fn should_not_auto_connect_a_device_the_rider_disconnected() {
        assert!(!should_auto_connect(true, false, false, true, true, true));
    }

    #[test]
    fn should_not_auto_connect_with_auto_reconnect_off() {
        assert!(!should_auto_connect(true, false, false, false, false, true));
    }

    #[test]
    fn should_not_auto_connect_twice_while_a_connect_is_in_flight() {
        assert!(!should_auto_connect(true, false, true, false, true, true));
    }

    #[test]
    fn should_not_auto_connect_a_device_that_was_never_saved() {
        assert!(!should_auto_connect(false, false, false, false, true, true));
    }

    #[test]
    fn should_count_a_saved_device_that_dropped_out_as_missing() {
        assert!(is_missing(true, false, false, true));
    }

    #[test]
    fn should_not_hunt_for_a_device_the_rider_disconnected() {
        assert!(!is_missing(true, false, true, true));
    }

    #[test]
    fn should_not_count_a_connected_device_as_missing() {
        assert!(!is_missing(true, true, false, true));
    }

    #[test]
    fn should_not_say_searching_for_a_device_the_rider_disconnected() {
        assert!(saved_status(false, false, true, true, BLE, BLE) == RowStatus::Idle);
    }

    #[test]
    fn should_say_searching_for_a_missing_device_during_a_scan() {
        assert!(saved_status(false, false, false, true, BLE, BLE) == RowStatus::Searching);
    }

    #[test]
    fn should_say_connecting_once_the_rider_presses_connect() {
        assert!(saved_status(false, true, false, true, BLE, BLE) == RowStatus::Connecting);
    }

    // ── One radio at a time ─────────────────────────────────────────────────

    #[test]
    fn should_not_auto_connect_a_device_on_the_radio_not_in_use() {
        assert!(!should_auto_connect(true, false, false, false, true, false));
    }

    #[test]
    fn should_not_hunt_for_a_device_on_the_radio_not_in_use() {
        // Otherwise a saved Bluetooth device keeps reconnect scans going for
        // as long as ANT+ is in use, and no scan can ever find it.
        assert!(!is_missing(true, false, false, false));
    }

    #[test]
    fn should_say_which_radio_a_device_needs() {
        assert_eq!(
            saved_status(false, false, false, true, BLE, ANT),
            RowStatus::OtherRadio(BLE)
        );
        assert_eq!(
            saved_status(false, true, false, true, ANT, BLE),
            RowStatus::OtherRadio(ANT)
        );
    }

    #[test]
    fn should_keep_saying_connected_until_the_other_radio_lets_go() {
        // Between the switch and the manager's disconnect, the truth is
        // that it is still connected.
        assert_eq!(
            saved_status(true, false, false, false, BLE, ANT),
            RowStatus::Connected
        );
    }

    #[test]
    fn should_list_ant_first_and_map_both_ways() {
        assert_eq!(radio_at(0), Some(ANT));
        assert_eq!(radio_at(1), Some(BLE));
        assert_eq!(radio_at(2), None);
        for r in RADIOS {
            assert_eq!(radio_at(radio_index(r)), Some(r));
        }
    }

    #[test]
    fn should_call_bluetooth_bluetooth_in_the_choice() {
        assert_eq!(radio_name(BLE), "Bluetooth");
        assert_eq!(radio_name(ANT), "ANT+");
    }

    #[test]
    fn should_say_the_radio_is_locked_during_a_ride() {
        let drivo = Some("Elite Drivo");
        assert_eq!(
            radio_subtitle(ANT, true, None),
            "Can’t be changed during a ride"
        );
        assert_eq!(
            radio_subtitle(BLE, true, drivo),
            "Can’t be changed during a ride"
        );
        assert_ne!(
            radio_subtitle(ANT, false, None),
            radio_subtitle(BLE, false, None)
        );
    }

    #[test]
    fn should_name_the_trainer_that_bluetooth_cannot_control() {
        let drivo = Some("Elite Drivo");
        assert_eq!(
            radio_subtitle(BLE, false, drivo),
            "Through this computer’s Bluetooth. Elite Drivo can’t set resistance over \
             Bluetooth, so ERG workouts need ANT+"
        );
        // On ANT+ the trainer is controlled, so there is nothing to warn about.
        assert_eq!(
            radio_subtitle(ANT, false, drivo),
            "Through the ANT+ USB stick"
        );
    }

    #[test]
    fn should_find_the_ant_only_trainer_among_the_saved_devices() {
        use DeviceType::*;
        // The rider's own saved list: the Drivo on ANT+, and the same Drivo
        // on Bluetooth, where it is only a power meter.
        let saved = [
            ("Xand HR Band", ANT, HeartRateMonitor),
            ("Elite Drivo", ANT, FtmsTrainer),
            ("Cadence", BLE, CadenceSensor),
            ("DR", BLE, CyclingPowerMeter),
        ];
        assert_eq!(ant_only_trainer(saved), Some("Elite Drivo"));
    }

    #[test]
    fn should_not_warn_when_a_bluetooth_trainer_is_saved() {
        use DeviceType::*;
        let both = [
            ("Elite Drivo", ANT, FtmsTrainer),
            ("Kickr", BLE, FtmsTrainer),
        ];
        assert_eq!(ant_only_trainer(both), None);
        // Order must not matter: the Bluetooth trainer listed first still wins.
        let reversed = [
            ("Kickr", BLE, FtmsTrainer),
            ("Elite Drivo", ANT, FtmsTrainer),
        ];
        assert_eq!(ant_only_trainer(reversed), None);
        assert_eq!(
            ant_only_trainer([("Xand HR Band", ANT, HeartRateMonitor)]),
            None
        );
        assert_eq!(ant_only_trainer([]), None);
    }

    #[test]
    fn should_retry_immediately_on_the_first_dropout() {
        // A trainer that browned out is usually back within seconds.
        assert_eq!(reconnect_delay(0, false), Some(Duration::ZERO));
        assert_eq!(reconnect_delay(0, true), Some(Duration::ZERO));
    }

    #[test]
    fn should_back_off_between_successive_reconnect_scans() {
        let delays: Vec<u64> = (0..5)
            .map(|a| {
                reconnect_delay(a, false)
                    .expect("first five attempts are scheduled")
                    .as_secs()
            })
            .collect();
        assert_eq!(delays, vec![0, 30, 60, 120, 300]);
        // Strictly increasing, so a device that is off for the evening is not
        // hunted at a constant rate.
        assert!(delays.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn should_give_up_after_the_last_scheduled_attempt() {
        assert_eq!(reconnect_delay(5, false), None);
        assert_eq!(reconnect_delay(99, false), None);
    }

    #[test]
    fn should_never_give_up_on_a_device_the_ride_lost() {
        let delays: Vec<u64> = (0..6)
            .filter_map(|a| reconnect_delay(a, true))
            .map(|d| d.as_secs())
            .collect();
        assert_eq!(delays, [0, 5, 15, 30, 60, 60]);
        assert_eq!(
            reconnect_delay(u32::MAX, true),
            Some(Duration::from_secs(60))
        );
    }

    #[test]
    fn should_hunt_on_only_for_what_the_ride_lost() {
        use DeviceType::*;
        assert!(is_urgent(true, true, true, FtmsTrainer));
        assert!(is_urgent(true, true, true, HeartRateMonitor));
        // Not riding, not missing, never there today, and the sleeping derailleur.
        assert!(!is_urgent(false, true, true, FtmsTrainer));
        assert!(!is_urgent(true, false, true, FtmsTrainer));
        assert!(!is_urgent(true, true, false, HeartRateMonitor));
        assert!(!is_urgent(true, true, true, Shifters));
    }

    #[test]
    fn should_hold_other_sensors_back_while_the_trainer_is_lost() {
        use DeviceType::*;
        assert!(may_connect_now(FtmsTrainer, true));
        assert!(!may_connect_now(CadenceSensor, true));
        assert!(!may_connect_now(HeartRateMonitor, true));
        assert!(may_connect_now(CadenceSensor, false));
    }

    #[test]
    fn should_plan_one_scan_for_devices_that_drop_out_together() {
        let now = Instant::now();
        let later = now + Duration::from_secs(30);
        assert!(replaces_planned(None, now));
        assert!(!replaces_planned(Some(now), now));
        assert!(!replaces_planned(Some(now), later));
        // A trainer lost while the watch is hunted for must not wait for its turn.
        assert!(replaces_planned(Some(later), now));
    }

    #[test]
    fn should_keep_total_reconnect_effort_under_ten_minutes() {
        // Bounded so a radio scan cannot run for the rest of a long ride.
        let total: u64 = (0..)
            .map_while(|a| reconnect_delay(a, false))
            .map(|d| d.as_secs())
            .sum();
        assert_eq!(total, 510);
    }
}
