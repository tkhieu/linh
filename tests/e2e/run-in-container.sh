#!/usr/bin/env bash
set -euo pipefail
export PATH=$HOME/.cargo/bin:$PATH CARGO_BUILD_JOBS=4
export PATH=/opt/cargo/bin:$PATH
export TZ=Asia/Saigon
export CARGO_TARGET_DIR="/work/target/profiles-e2e-${E2E_IMAGE}"
export CARGO_HOME="$CARGO_TARGET_DIR/cargo-home"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_STATE_HOME="$HOME/.local/state"
mkdir -p "$HOME/.config" "$HOME/.local/share/applications" "$HOME/.local/state"
pnpm --dir ui install --frozen-lockfile --force --store-dir "$CARGO_TARGET_DIR/pnpm-store"
pnpm --dir ui build
cargo build -p linh --no-default-features

Xvfb :99 -screen 0 1280x800x24 -nolisten tcp >/tmp/xvfb.log 2>&1 &
xvfb_pid=$!
export DISPLAY=:99
openbox >/tmp/openbox.log 2>&1 &
wm_pid=$!
cleanup() {
  kill "$wm_pid" "$xvfb_pid" 2>/dev/null || true
  wait "$wm_pid" "$xvfb_pid" 2>/dev/null || true
}
trap cleanup EXIT
dbus-run-session -- python3 tests/e2e/run.py --binary "$CARGO_TARGET_DIR/debug/linh" \
  --image "$E2E_IMAGE" --filter "${E2E_FILTER:-}"
