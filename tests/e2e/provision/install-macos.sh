#!/usr/bin/env bash
set -uo pipefail
export PATH="$HOME/.cargo/bin:$PATH" CARGO_BUILD_JOBS=4

# Every package is optional. The runner checks the installed app at runtime.
for cask in google-chrome google-chrome@beta google-chrome@canary chromium microsoft-edge brave-browser vivaldi opera firefox librewolf zen; do
  if brew install --cask "$cask"; then
    echo "installed: $cask"
  else
    echo "unavailable: $cask"
  fi
done

# Homebrew casks carry download quarantine. Clear it on the disposable runner
# before LaunchServices opens the browsers for the first time.
for app in \
  '/Applications/Google Chrome.app' '/Applications/Google Chrome Beta.app' \
  '/Applications/Google Chrome Canary.app' '/Applications/Chromium.app' \
  '/Applications/Microsoft Edge.app' '/Applications/Brave Browser.app' \
  '/Applications/Vivaldi.app' '/Applications/Opera.app' \
  '/Applications/Firefox.app' '/Applications/LibreWolf.app' '/Applications/Zen.app'; do
  if [ -d "$app" ]; then
    xattr -dr com.apple.quarantine "$app" || true
  fi
done

# Register URL handlers before Linh asks LaunchServices for https apps.
register=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
for app in /Applications/*.app; do
  "$register" -f "$app" || true
done
