# Flatpak packaging

The manifest builds the v0.4.5 git tag with GNOME 51. GNOME 51 is the current
stable runtime on Flathub; its 26.08 SDK base supplies WebKitGTK 4.1 and the
Rust stable (1.98, above Linh's 1.90 minimum) and Node 24 extensions. The
bundled pnpm 12.11.2 Linux executable is checksummed and runs without Corepack
downloads.

Run `./packaging/flatpak/update-sources.sh` and commit both generated JSON
files whenever `Cargo.lock` or `ui/pnpm-lock.yaml` changes. The generator is
pinned to flatpak-builder-tools commit `9d86d336a39b9af38b86f114b6ce5820fe260f91`.
The node generator uses pnpm store v11 for the v9 lockfile and pnpm 12.

The exported desktop entry handles HTTP, HTTPS and HTML. Linh needs
`org.freedesktop.Flatpak` D-Bus access to call `flatpak-spawn --host`: a chosen
native browser's desktop `Exec` may contain a profile or private-window
argument, and the portal's generic OpenURI call cannot preserve that exact
command. A chosen Flatpak browser is launched on the host with `flatpak run`.
The read-only filesystem grants expose desktop entries, icons, Flatpak exports,
and the user's MIME preference for discovery. `host-os:ro` supplies the host
`/usr/share` tree under `/run/host/usr/share`; a narrower grant would not cover
the host OS desktop entries and icons. No network grant is present: this build
disables Linh's updater, and URLs are opened by host browsers. Notifications
use the portal without an extra grant.

Flathub's current CI linter requests exceptions for the host spawn D-Bus
permission and these read-only grants. It labels some grants "unnecessary"
because they are normally covered by Flatpak's default mappings; keep them
until the sandbox support PR confirms the exact paths, then remove any
redundant grant. The owner must justify any remaining exception in the Flathub
submission. The current `hieutk.dev` DNS and screenshot URL also fail lint
until the owner publishes the site and real screenshots.

Linh's usual `~/.config/linh` maps to
`~/.var/app/dev.hieutk.linh/config/linh` in Flatpak. The manifest does not
grant access to the host Linh configuration.

<!-- TODO(sync with sandbox PR): Confirm the Rust sandbox implementation reads
/run/host/usr/share/applications and icons, the user applications directory,
/var/lib/flatpak/exports/share, xdg-data/flatpak/exports/share, and
xdg-config/mimeapps.list; then narrow or adjust finish-args to the actual paths. -->
