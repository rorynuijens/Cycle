# Hardware

- **The Van Rysel D500 replaces the Elite Drivo.** It arrived on 2026-12-16. It reports an
  ERG range of 0–1500 W, gradients of 0–15 % and spin-down support. It has a single Zwift
  Cog, so routes need virtual shifting.
- **The D500's own readings are not to be trusted in ERG.** It reports the target as the
  rider's power (87 % of seconds to the watt), and its cadence reads double for seconds at a
  time. So any separate sensor outranks the trainer, for power, cadence and heart rate.
- **Power and cadence come from the Favero Assioma pedals,** over Bluetooth. Pair the left
  one (`ASSIOMA…L`): the right one offers no power.
- **The Drivo is ANT+ FE-C only.** It has no BLE FTMS and no cadence on any transport.
  Cadence comes from a separate Decathlon dual-band sensor (ANT+ type 122, or BLE CSC).
- **All-Bluetooth setup on the D500.** The HR strap and the cadence sensor both work over
  Bluetooth, and Di2 D-Fly requires it. So the one-radio rule stays, with no exception:
  the Devices page connects over Bluetooth *or* ANT+, never both at once. The choice is
  app-wide and remembered across launches.
- **Virtual gears are shifted with the Di2 hood buttons** (`devices/dfly.rs`), read from the
  rear derailleur (`RDR8150`) over Bluetooth. Right is harder, left is easier, and a hold
  shifts once as it begins and once more each second it is held (the rider's choices,
  2026-12-17). The `[` / `]` keys do the same, for a ride without the Di2. The gear shows as
  a reading beside cadence, with no mouse buttons for it (2026-12-17).
- **Gear presets come in 0.27.1** (2026-12-17), as the brief describes: chainring and
  cassette in Preferences → Training, and the reference gear. Until then the drivetrain is a
  fixed 50 × 11–34 with the 17 as reference. Page Up / Page Down from a presentation clicker
  shift too: Page Down, the clicker's "next", is harder.
- **The derailleur must be paired** in GNOME Settings → Bluetooth. Unpaired, it drops the link
  a second after connecting. The app says so when that happens; it does not pair it itself.
- **Power match (1d) stays in the plan,** over Bluetooth.
- **Never send a raw, unclamped ERG target** (CLAUDE.md §5.1). Clamping is already central
  in `manager.rs`, so new callers inherit it.
