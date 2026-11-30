#!/usr/bin/env python3
"""Keep Flatpak's read-only profile grants aligned with Linux catalog roots."""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CHROMIUM = (ROOT / "src-tauri/src/platform/linux/chromium.rs").read_text()
FIREFOX = (ROOT / "src-tauri/src/platform/linux/firefox.rs").read_text()
MANIFEST = (ROOT / "packaging/flatpak/dev.hieutk.linh.yml").read_text()


def section(source: str, start: str, end: str) -> str:
    if source.count(start) != 1 or source.count(end) != 1:
        raise ValueError(f"could not uniquely locate {start!r} or {end!r}")
    return source.split(start, 1)[1].split(end, 1)[0]


native = section(CHROMIUM, "fn native_config_subdir(", "fn flatpak_config_subdir(")
flatpak = section(CHROMIUM, "fn flatpak_config_subdir(", "#[cfg(test)]")
catalog = section(FIREFOX, "fn catalog_roots(", "fn sole_install_hash(")
chromium_path = section(CHROMIUM, "pub(super) fn local_state_path(", "fn native_config_subdir(")
if not re.search(
    r'dirs\.home\s*\.join\("\.config"\)\s*\.join\(subdir\)\s*\.join\("Local State"\)',
    chromium_path,
):
    raise ValueError("native Chromium no longer reads home/.config; update grant mapping")

required = {f"xdg-config/{p}" for p in re.findall(r'Some\("([^"]+)"\)', native)}
required |= {
    f"~/.var/app/{app}/config/{subdir}"
    for app, subdir in re.findall(r'"([^"]+)"\s*=>\s*Some\("([^"]+)"\)', flatpak)
}

home_roots = set(re.findall(r'(?<![\w])home\.join\("([^"]+)"\)', catalog))
# Zen's app_home is a parent, with three possible catalog roots below it.
zen_app = ".var/app/app.zen_browser.zen"
if zen_app not in home_roots:
    raise ValueError("Zen Flatpak app_home declaration changed; update this check")
home_roots.remove(zen_app)
required |= {f"~/{p}" for p in home_roots}
required |= {
    f"xdg-config/{p}"
    for p in re.findall(r'config_home\.join\("([^"]+)"\)', catalog)
}
zen_roots = set(re.findall(r'app_home\.join\("([^"]+)"\)', catalog))
if zen_roots != {".zen", "zen", "config/zen"}:
    raise ValueError(f"Zen Flatpak catalog roots changed: {sorted(zen_roots)}")
required |= {f"~/{zen_app}/{p}" for p in zen_roots}

if len(required) < 30:
    raise ValueError("too few roots found; check the source extraction")

finish_args = re.findall(r'^\s*- --filesystem=([^\s]+)$', MANIFEST, re.MULTILINE)
grants = [arg.rsplit(":", 1) for arg in finish_args]
profile_grants = [
    (path, mode)
    for path, mode in grants
    if path.startswith(("xdg-config/", "~/")) and path != "xdg-config/mimeapps.list"
]
actual = {path for path, mode in profile_grants if mode == "ro"}
missing = required - actual
extra = actual - required
duplicates = sorted({p for p, _ in profile_grants if sum(q == p for q, _ in profile_grants) > 1})
non_read_only = sorted({path for path, mode in profile_grants if mode != "ro"})
if missing or extra or duplicates or non_read_only:
    print(f"missing profile grants: {sorted(missing)}", file=sys.stderr)
    print(f"extra profile grants: {sorted(extra)}", file=sys.stderr)
    print(f"duplicate profile grants: {duplicates}", file=sys.stderr)
    print(f"non-read-only profile grants: {non_read_only}", file=sys.stderr)
    sys.exit(1)
print(f"{len(required)} Linux profile roots match read-only Flatpak grants")
