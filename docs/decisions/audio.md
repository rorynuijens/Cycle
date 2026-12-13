# Audio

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
- Recordings that were tried and rejected: surf heard close up (the sea is far away in the
  coast biome), Alpine cows, and any bed with people talking.
- Playback uses the pure-Rust `pulseaudio` crate, not `cpal`, which needs ALSA headers. The
  Flatpak has `--socket=pulseaudio`.
