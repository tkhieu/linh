#!/usr/bin/env bash
set -uo pipefail
export PATH="$HOME/.cargo/bin:$PATH" CARGO_BUILD_JOBS=4

# Every package is optional. The runner checks the installed app at runtime.
for cask in google-chrome google-chrome@beta google-chrome@canary chromium microsoft-edge brave-browser vivaldi opera firefox librewolf zen; do
  if brew install --cask --no-quarantine "$cask"; then
    echo "installed: $cask"
  else
    echo "unavailable: $cask"
  fi
done

# Register URL handlers before Linh asks LaunchServices for https apps.
register=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
for app in /Applications/*.app; do
  "$register" -f "$app" || true
done
