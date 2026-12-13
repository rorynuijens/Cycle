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

## Runtime

The GNOME 51 runtime is planned for 0.26.0 (see [../ROADMAP.md](../ROADMAP.md)).

## Data import

Importing a history replaces the database at once and then quits the app. This stays. A
deferred import was rejected.
