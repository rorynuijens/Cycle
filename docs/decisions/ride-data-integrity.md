# Ride data integrity

## Flagged rides (0.10.0)

- **A flagged ride is held back, and one click counts it.** Until the rider dismisses the
  flag, the ride is left out of TSS/CTL, the weekly total, the FIT training-load fields
  and the coach's context. The ride's own numbers are still shown.
- **The summary keeps the full-size TSS above the "not counted" notice.** The number is
  what the ride measured, and the notice says what is done with it. Dimming it and
  blanking it were both offered and declined.
- **The power-coverage threshold stays at 80 %.** 75 % and 90 % were both offered and
  declined.

## Ramp test (0.11.0)

1. **Keep the ladder and extend it.** A 10 min warm-up and +8 %/min, in 20 steps up to
   212 %. `docs/ftp-detection.md` §7 still describes 5 min / +6 % and disagrees with the
   shipped workout.
2. **The rider presses "I'm done."** There's no auto-detection: in ERG a sag is as likely
   to be a dropout as a failure.
3. **The flag lives on the ride (`sessions.is_ftp_test`), not on the workout.**
   `workout_id` is NULL on imported rides and can be cleared. The 20-minute FTP test keeps
   its own existing toast.

## Pause and resistance (0.14.0)

Paused time is subtracted from a ride's duration. Trainer resistance is released on pause,
stop and finish.
