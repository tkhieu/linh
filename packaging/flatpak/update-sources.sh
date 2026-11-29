#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
tools_commit=9d86d336a39b9af38b86f114b6ce5820fe260f91
work_dir="$(mktemp -d)"
trap 'rm -rf "$work_dir"' EXIT

git clone --quiet https://github.com/flatpak/flatpak-builder-tools.git "$work_dir/tools"
git -C "$work_dir/tools" checkout --quiet "$tools_commit"
python3 -m venv "$work_dir/venv"
"$work_dir/venv/bin/pip" install --quiet tomlkit aiohttp "$work_dir/tools/node"

"$work_dir/venv/bin/python" "$work_dir/tools/cargo/flatpak-cargo-generator.py" \
  "$repo_root/Cargo.lock" -o "$repo_root/packaging/flatpak/cargo-sources.json"
"$work_dir/venv/bin/flatpak-node-generator" pnpm \
  "$repo_root/ui/pnpm-lock.yaml" --pnpm-store-version v11 \
  --node-sdk-extension org.freedesktop.Sdk.Extension.node24//26.08 \
  -o "$repo_root/packaging/flatpak/node-sources.json"
