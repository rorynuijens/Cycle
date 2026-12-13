# Hardware

- **The Van Rysel D500 replaces the Elite Drivo.** The Drivo is old. The D500 was expected
  in late November 2026 and had not arrived as of 2026-11-30. FTMS control can only be
  proven on hardware once it's here.
- **The Drivo is ANT+ FE-C only.** It has no BLE FTMS and no cadence on any transport.
  Cadence comes from a separate Decathlon dual-band sensor (ANT+ type 122, or BLE CSC).
- **All-Bluetooth setup on the D500.** The HR strap and the cadence sensor both work over
  Bluetooth, and Di2 D-Fly requires it. So the one-radio rule stays, with no exception:
  the Devices page connects over Bluetooth *or* ANT+, never both at once. The choice is
  app-wide and remembered across launches.
- **Power match (1d) stays in the plan.** Whether the rider's power pedals talk Bluetooth
  as well as ANT+ is unconfirmed. Check when pairing. `ant.rs` has no ANT+ power channel.
- **Never send a raw, unclamped ERG target** (CLAUDE.md §5.1). Clamping is already central
  in `manager.rs`, so new callers inherit it.
