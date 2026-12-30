# Audio

- **The sounds are there to relax the rider** (rider, 2026-12-16). That is the test for every
  bed and call: quiet, no hiss, no gusts, nothing that startles. Judge a sound in a mix, as a
  ride would play it, not on its own: `render_biome_mixes` in `src/audio/beds.rs` renders a
  minute of every biome, day and night.
- **The beds are recorded, not synthesised.** Each biome has a bed plus random animal
  calls. Countryside, forest and coast use wind and birds, and the coast adds gulls. The
  desert uses a hawk, because vultures are nearly silent.
- **Ambient sound is on by default:** settings `sound.ambient` and `sound.ambient_volume`
  (default 70), under Preferences → Training → Sound.
- **Every recording is CC0 or public domain,** credited in `data/sounds/CREDITS.md` and in
  the About dialog. The rider listens to each one before it goes in.
- **The raw files ship in this public repository and in the Flatpak.** That rules out
  sites whose licences forbid redistributing the file on its own:
  - **Mixkit:** not usable.
  - **Pixabay:** only items with a "Published date" before 9 Jan 2019, which are CC0 under
    Pixabay's terms. Check the date before adding one.
- **The rider's own sounds, made with ElevenLabs (2026-12-13).** The rider chose ElevenLabs
  sound effects over the recordings after a listening trial. ElevenLabs' terms (ElevenCreative
  Terms, Exhibit 4 §2, and the Prohibited Use Policy §12, both updated 9 Oct 2026) forbid
  handing the output on as isolated audio files, in a collection of sounds, or under a licence
  more permissive than the rider's own. So:
  - they live only in the app's data folder, `data::paths::sounds_dir()`
    (`<data dir>/sounds/<bed>.ogg`, `<data dir>/sounds/calls/<call>_<n>.ogg`), and are made
    there with `scripts/make_local_sounds.py`;
  - they are **never committed**, and never bundled in the Flatpak;
  - the bundled CC0 recordings stay as the fallback, and are what everyone else hears;
  - a call with no bundled recording (the cow) is silent without the rider's own takes.
  - the script makes them calm: highs rolled off, gusts evened out, beds at -33 LUFS
    (insects, frogs and the alpine wind lower still) and no call louder than -20 LUFS. The
    first set, levelled by RMS like the bundled beds, was up to 7 LU louder than today's
    sound and "stressed me out".
  The rider approved the calm set on 2026-12-16, in the mixes. New sounds still need the
  rider's ear first.
- **Each biome can sound different at night:** its own bed and calls (`night` in
  `biomes.json`), used when the ride's time of day is night.
- Recordings that were tried and rejected: surf heard close up (the sea is far away in the
  coast biome), Alpine cows, and any bed with people talking.
- Playback uses the pure-Rust `pulseaudio` crate, not `cpal`, which needs ALSA headers. The
  Flatpak has `--socket=pulseaudio`.
- **Istanbul's shore (2026-12-30, awaiting review):** a Match Location ride that starts in
  Istanbul, with its map, hears faint waves (`shore.ogg`) with gulls, sparrows, a collared
  dove and a far ferry horn, in place of the biome's sound. The rider picked take 1 of each
  ElevenLabs sample on 2026-12-30. `shore`, `dove`, `sparrow` and `ferry_horn` are local only:
  without them it is the bundled wind and gulls. Not yet heard in a mix.
