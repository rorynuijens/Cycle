# Platform and packaging

## Name (0.16.1)

The display name is **Tour du Salon**. Only the display name changed. **Don't "finish"
the rename.** These deliberately still say Cycle:

- the app ID `io.github.rorynuijens.Cycle`
- the binary (`Exec=cycle`) and the `cycle` crate
- the data directories `cycle` and `cycle-dev`
- the gresource paths
- the GitHub repository and Pages URLs
- the GPG key uid
- the `Cycle` toolbox
- the `Starting Cycle` log line, which verification recipes grep for

A new app ID would be a different Flatpak, with no update path, and it would orphan the
data directory and the keyring secrets.

## Licence (decided 2026-12-03)

- **GPL-3.0-or-later.** `Cargo.toml`, `meson.build`, the metainfo and `LICENSE` must all
  say the same thing, and `scripts/preflight.sh` fails a release if they don't. At one
  point the metainfo and meson said MIT while `LICENSE` was the GPL text.
- `deny.toml` keeps `private = { ignore = true }`. **Never add GPL to the dependency
  allow-list**: that would let GPL-licensed dependencies in as well.
- Bundled assets keep their own terms: CC0 or public-domain sounds, the Fredoka font under
  OFL 1.1, and CC0 GNOME icons. See the README's Licence section.

## Distribution

The app is published as a Flatpak from this repository's own remote (GitHub Pages).
**Flathub is not a target.** It doesn't accept AI-written projects.

## Flatpak permissions

| Permission | Why |
|---|---|
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc` | Display |
| `--device=all` | Raw USB for the ANT+ stick through libusb, which `--device=dri` can't give |
| `--system-talk-name=org.bluez` | BLE trainers and sensors |
| `--talk-name=org.freedesktop.secrets` | Keyring for API keys |
| `--share=network` | Anthropic, Intervals.icu, Garmin, OSM tiles for the 2D map |
| `--socket=pulseaudio` | Ambient sound |

- **There is no `--filesystem=` entry of any kind, on purpose.** Files are opened through
  the portal, one at a time. Any `--filesystem=` entry, even `xdg-run/gvfsd`, made GNOME
  Software rate the app as having "Full File System Read/Write Access." Don't add one back.
- Check the permissions an installed app actually has with
  `flatpak info --show-permissions`, not by reading the manifest. Overrides can add to it.
- `--device=all` stays until the USB portal is proven to work for the ANT+ stick
  (`--device-if=…:has-usb-portal`, and libusb opening a file descriptor the portal hands
  over). A spike in 0.37.0 decides whether to switch, and the switch needs the rider's
  go-ahead.

## Runtime

The app moves to the GNOME 51 runtime in 0.26.0 (see [../ROADMAP.md](../ROADMAP.md)).

## Data import

Importing a history replaces the database at once and then quits the app. This stays. A
deferred import was rejected.
