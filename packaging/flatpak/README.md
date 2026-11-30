# Flatpak packaging

The manifest builds the v0.4.6 git tag with GNOME 51. GNOME 51 is the current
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
Each permission has a specific use:

| Finish arg | Reason |
| --- | --- |
| `--share=ipc` | WebKitGTK needs shared memory for its web processes. |
| `--socket=wayland` | Show the interface on Wayland. |
| `--socket=fallback-x11` | Show the interface when Wayland is unavailable. |
| `--device=dri` | Let WebKitGTK use GPU rendering. |
| `--talk-name=org.freedesktop.Flatpak` | Launch the selected host browser with its exact `Exec` arguments through `flatpak-spawn --host`. |
| `--filesystem=host-os:ro` | Discover host OS desktop entries and icons under `/run/host/usr/share`; a narrower grant would miss this tree. |
| `--filesystem=xdg-data/applications:ro` | Discover the user's native desktop entries. |
| `--filesystem=xdg-data/icons:ro` | Discover the user's installed application icons. |
| `--filesystem=/var/lib/flatpak/exports/share:ro` | Discover system Flatpak desktop entries and icons. |
| `--filesystem=xdg-data/flatpak/exports/share:ro` | Discover user Flatpak desktop entries and icons. |
| `--filesystem=xdg-config/mimeapps.list:ro` | Read the user's default HTTP/HTTPS handler. |
| `--filesystem=xdg-config/google-chrome-beta:ro` | Read Chrome Beta's native `Local State` browser profile list. |
| `--filesystem=xdg-config/google-chrome:ro` | Read Chrome's native `Local State` browser profile list. |
| `--filesystem=xdg-config/google-chrome-unstable:ro` | Read Chrome Dev's native `Local State` profile list. |
| `--filesystem=xdg-config/google-chrome-canary:ro` | Read Chrome Canary's native `Local State` profile list. |
| `--filesystem=xdg-config/chromium:ro` | Read Chromium's native `Local State` browser profile list. |
| `--filesystem=xdg-config/BraveSoftware/Brave-Browser:ro` | Read Brave's native `Local State` browser profile list. |
| `--filesystem=xdg-config/microsoft-edge:ro` | Read Edge's native `Local State` browser profile list. |
| `--filesystem=xdg-config/microsoft-edge-beta:ro` | Read Edge Beta's native `Local State` profile list. |
| `--filesystem=xdg-config/microsoft-edge-dev:ro` | Read Edge Dev's native `Local State` profile list. |
| `--filesystem=xdg-config/vivaldi:ro` | Read Vivaldi's native `Local State` browser profile list. |
| `--filesystem=xdg-config/opera:ro` | Read Opera's native `Local State` profile list. |
| `--filesystem=xdg-config/opera-gx:ro` | Read Opera GX's native `Local State` profile list. |
| `--filesystem=xdg-config/yandex-browser:ro` | Read Yandex Browser's native `Local State` profile list. |
| `--filesystem=xdg-config/thorium:ro` | Read Thorium's native `Local State` profile list. |
| `--filesystem=xdg-config/mozilla/firefox:ro` | Read native Firefox's XDG `profiles.ini` and profile-group catalog. |
| `--filesystem=xdg-config/librewolf/librewolf:ro` | Read native LibreWolf's XDG profile catalog. |
| `--filesystem=xdg-config/zen:ro` | Read native Zen's XDG profile catalog. |
| `--filesystem=~/.mozilla/firefox:ro` | Read native Firefox's legacy profile catalog. |
| `--filesystem=~/.librewolf:ro` | Read native LibreWolf's legacy profile catalog. |
| `--filesystem=~/.zen:ro` | Read native Zen's legacy profile catalog. |
| `--filesystem=~/snap/firefox/common/.mozilla/firefox:ro` | Read Snap Firefox's profile catalog; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/com.google.Chrome/config/google-chrome:ro` | Read Flatpak Chrome's `Local State` browser profile list. |
| `--filesystem=~/.var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser:ro` | Read Flatpak Brave's `Local State` browser profile list. |
| `--filesystem=~/.var/app/com.microsoft.Edge/config/microsoft-edge:ro` | Read Flatpak Edge's `Local State` browser profile list. |
| `--filesystem=~/.var/app/com.vivaldi.Vivaldi/config/vivaldi:ro` | Read Flatpak Vivaldi's `Local State` browser profile list. |
| `--filesystem=~/.var/app/org.chromium.Chromium/config/chromium:ro` | Read Flatpak Chromium's `Local State` browser profile list. |
| `--filesystem=~/.var/app/com.opera.Opera/config/opera:ro` | Read Flatpak Opera's `Local State` profile list; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/com.opera.opera-gx/config/opera-gx:ro` | Read Flatpak Opera GX's `Local State` profile list; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/org.mozilla.firefox/.mozilla/firefox:ro` | Read Flatpak Firefox's legacy profile catalog; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/org.mozilla.firefox/config/mozilla/firefox:ro` | Read Flatpak Firefox's XDG profile catalog; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/io.gitlab.librewolf-community/.librewolf:ro` | Read Flatpak LibreWolf's legacy profile catalog; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/io.gitlab.librewolf-community/config/librewolf/librewolf:ro` | Read Flatpak LibreWolf's XDG profile catalog; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/app.zen_browser.zen/.zen:ro` | Read Flatpak Zen's legacy profile catalog; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/app.zen_browser.zen/zen:ro` | Read Flatpak Zen's alternate legacy profile catalog; other-app data requiring Flathub review. |
| `--filesystem=~/.var/app/app.zen_browser.zen/config/zen:ro` | Read Flatpak Zen's XDG profile catalog; other-app data requiring Flathub review. |

Chromium-family browsers keep the profile list in `Local State`; Firefox-family
browsers use `profiles.ini` and, where present, `Profile Groups` SQLite data.
Every grant stops at the catalog root. Other applications' `~/.var/app` and
`~/snap` directories need explicit Flathub review. A
[published Flathub manifest](https://github.com/flathub/com.heroicgameslauncher.hgl/blob/master/com.heroicgameslauncher.hgl.yml)
uses other-app data grants, but reviewers must assess these roots on their own
merits. Run `python3 packaging/flatpak/check-profile-grants.py` whenever Linux
browser roots change; it compares roots extracted from both Linux source files
with the manifest and rejects missing, extra, or duplicate profile grants.
Absent optional browser directories are harmless: Flatpak accepts a read-only
filesystem permission for a path that does not exist.

No network grant is present: this build disables Linh's
updater, and URLs are opened by host browsers. Notifications use the portal
without an extra grant.

Flathub's linter warns about the host spawn D-Bus permission; reviewers may
also require exceptions for the read-only discovery and browser-profile grants.
Keep them until the sandbox support PR confirms the exact paths, then remove
any redundant grant. The owner must justify any remaining exception in the
Flathub submission. The current `hieutk.dev` DNS and screenshot URL also fail
lint until the owner publishes the site and real screenshots.

Linh's usual `~/.config/linh` maps to
`~/.var/app/dev.hieutk.linh/config/linh` in Flatpak. The manifest does not
grant access to the host Linh configuration.

<!-- TODO(sync with sandbox PR): Confirm the merged Rust sandbox implementation
reads /run/host/usr/share/applications and icons, xdg-data/applications and
icons, /var/lib/flatpak/exports/share, xdg-data/flatpak/exports/share,
xdg-config/mimeapps.list, and the browser Local State paths above; then narrow
or adjust finish-args to the actual paths. -->
