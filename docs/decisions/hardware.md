# Hardware

- **Trainers are read by the standard unless a model has its own module** (rider,
  2027-01-01). Any FTMS trainer's power and cadence are passed on as reported.
  Corrections live in `devices::trainers`, one module per model, picked by the Bluetooth
  name the trainer announces (`D500…`). Tested hardware is the Drivo over ANT+ and the D500
  over Bluetooth. Others should work; their owners can open an issue or a PR.
- **The Van Rysel D500 replaces the Elite Drivo.** It arrived on 2026-12-16. It reports an
  ERG range of 0–1500 W, gradients of 0–15 % and spin-down support. It has a single Zwift
  Cog, so routes need virtual shifting.
- **The trainer is the source of all data by default** (rider, 2026-12-17; made a default
  rather than a fixed rule on 2026-12-18). Preferences → Training → Sensors can give power,
  cadence or both to the rider's own sensors instead; the trainer always keeps resistance,
  ERG and SIM. Unless changed there, it outranks the pedals
  and any cadence sensor; a sensor fills only what the trainer does not send (heart rate
  from the strap, cadence beside the Drivo) or takes over when the trainer goes quiet.
  This reverses the 16 Dec rule that a separate sensor outranks the trainer: with the
  pedals connected the power readout jumped a lot, and the rider reads the D500's power,
  which equalled the ERG target most seconds, as the trainer's smoothing rather than a lie.
  That smoothing is now turned off on the trainer (2026-12-17).
- **The D500's cadence is steadied, not trusted raw.** Its own cadence runs to about
  double (90 ridden, 186 reported), for minutes on end on session 32. With a single cog
  the flywheel turns at a fixed ratio to the cranks (3.2–3.3 rpm per km/h on every ride so
  far), so `devices::trainers::d500::TrainerCadence` learns that ratio from the trainer's own readings
  and passes on ratio × speed. It takes the ratio most readings of the last five minutes
  agree on, one reading a second, and trusts it once 12 agree. The median used before
  0.27.3 failed when most readings were wrong. Twenty in a row that agree on a new ratio
  are a change of gear, followed at once. The D500's guess is seldom that steady after a
  shift, so since 0.27.7 a bigger chainring is taken when 8 of the last 12 agree on it, and
  the ring just left when 6 of the last 8 are back on it. The ratio is about 3.25 on the
  small ring and 2.2 on the big one, checked against a crank sensor on 2026-12-22. What it
  learnt is kept when the trainer reconnects.
- **No power while the D500's cranks are stopped** (rider, 2026-12-18). It reports
  30–55 W at 0 rpm while the flywheel spins down, which is not the rider's effort.
  `devices::trainers::d500::CoastingPower` zeroes it once the trainer's cadence has read 0 for
  0.8 s. A single-second cadence 0, which the D500 also sends mid-effort, keeps its power.
  So does a trainer that has reported nothing but 0 rpm since it connected, and so does
  the D500 once its speed rises again: it is slow to notice the rider pushing off, and a
  flywheel nobody drives only slows down.
  On 18 Dec, with smoothing off, power equalled the ERG target in 23 % of seconds (87 %
  on 16 Dec).
- **The D500 can miss a coast altogether** (session 34, 2026-12-27): it reported a cadence
  for 15 seconds after the rider stopped. `devices::trainers::d500::SpinDown` reads 0 for both cadence
  and power once the flywheel has slowed by 0.4 km/h a second for 3 seconds under no more
  than 55 W. The limit is absolute on purpose: a rider easing off to a lower target also
  slows for many seconds, at real power.
- **The D500's 0 rpm is not believed while the rider drives the flywheel** (rider,
  2026-12-27). A coasting flywheel makes up 55 W at most, so more than that at 0 rpm, or any
  power once it has sped up, is pedalling: cadence is then ratio × speed.
- **A trainer's echoed power is no evidence of FTP.** In ERG the D500 reported the target as
  the power, probably from its power-smoothing feature: the rider turned that off and
  updated the firmware on 2026-12-17. Whatever the cause, the FTP check-in
  leaves such intervals out and holds rather than raising FTP while any are in its window
  (`docs/ftp-detection.md`, 2026-12-17).
- **A lost Bluetooth link shows only as BlueZ's disconnect event** (session 30,
  2026-12-21). The notification streams stay open and silent, so nothing may wait for them
  to end. A silent trainer is named in the ride banner instead of the values it supplied.
- **A trainer lost during a ride comes before every other sensor** (rider, 2026-12-27). The
  app connects to it directly, calls off any other connection being made, and lets the other
  sensors wait until it is back.
- **The laptop's Bluetooth can crash under a ride** (session 32, 2026-12-22). The chip
  (Intel AX211, Wi-Fi and Bluetooth in one) reported hardware errors six times that day, the
  first before the app was opened. The cause is not proven; all six came on 2.4 GHz Wi-Fi
  and none in the 34 minutes with Wi-Fi off. The adapter can return as `hci1`, so a device's
  address never carries the adapter's own name (`devices::peripheral::stable_address`).
- **A heart rate of 0 relayed by the trainer is no heart rate**, so it cannot outrank the
  strap.
- **The Assioma pedals** connect over Bluetooth (pair the left one, `ASSIOMA…L`; the right
  one offers no power). Beside the D500 they only stand in if it goes quiet, unless the
  rider makes them the source in Preferences.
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
- **Gear presets are in Preferences → Training → Drivetrain** (from 0.27.2): the chainring
  ridden, the cassette and the trainer's cog, which is the reference gear. Page Up / Page Down from a presentation clicker
  shift too: Page Down, the clicker's "next", is harder.
- **The front ring is shifted on the bike, never by the app** (2026-12-19). The bike has a
  50-tooth big ring and a 36-tooth small ring (the rider, 2026-12-19), usually ridden on
  the small ring on the trainer, and the front Ultegra shifter moves the chain. A gear preset therefore holds one chainring, the one ridden. No button, key or
  setting reaches a second ring.
- **The derailleur must be paired** in GNOME Settings → Bluetooth. Unpaired, it drops the link
  a second after connecting. The app says so when that happens; it does not pair it itself.
- **Power match (1d) is dropped** (2026-12-17), since the trainer is the source of all
  data. See [rejected-features.md](rejected-features.md).
- **Never send a raw, unclamped ERG target** (CLAUDE.md §5.1). Clamping is already central
  in `manager.rs`, so new callers inherit it.
