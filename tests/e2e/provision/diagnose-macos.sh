#!/usr/bin/env bash
set -uo pipefail
export PATH="$HOME/.cargo/bin:$PATH" CARGO_BUILD_JOBS=4

echo '=== Aqua session ==='
who
launchctl print "gui/$(id -u)" 2>&1 | sed -n '1,25p'

probe_dir=$(mktemp -d "${RUNNER_TEMP:-/tmp}/linh-open-probe.XXXXXX")
mkdir -p "$probe_dir/chromium" "$probe_dir/firefox"
for app in '/Applications/Brave Browser.app' '/Applications/Firefox.app'; do
  echo "=== $app attributes before first direct open ==="
  xattr -l "$app" 2>&1 || true
done

python3 - "$probe_dir" <<'PY'
from pathlib import Path
import os
import signal
import subprocess
import sys
import time

root = Path(sys.argv[1])
for name, app, args in (
    ("brave", "/Applications/Brave Browser.app",
     [f"--user-data-dir={root / 'chromium'}", "--profile-directory=Default", "about:blank"]),
    ("firefox", "/Applications/Firefox.app",
     ["--profile", str(root / "firefox"), "-url", "about:blank"]),
):
    command = ["/usr/bin/open", "-n", "-a", app, "--args", *args]
    print(f"direct {name} command: {command!r}", flush=True)
    start = time.monotonic()
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=45)
        print(f"direct {name}: exit={done.returncode} elapsed={time.monotonic()-start:.1f}s "
              f"stdout={done.stdout[-300:]!r} stderr={done.stderr[-300:]!r}", flush=True)
    except subprocess.TimeoutExpired as error:
        print(f"direct {name}: timeout after {time.monotonic()-start:.1f}s "
              f"stdout={error.stdout!r} stderr={error.stderr!r}", flush=True)
        (root / "failed").touch()
    matches = subprocess.run(["ps", "-axo", "pid,command"], capture_output=True,
                             text=True, check=True).stdout.splitlines()
    print(f"direct {name} processes: {[line for line in matches if str(root) in line][:8]!r}",
          flush=True)
    for line in matches:
        if str(root) not in line:
            continue
        pid = int(line.strip().split(None, 1)[0])
        if pid != os.getpid():
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
PY

for app in '/Applications/Brave Browser.app' '/Applications/Firefox.app'; do
  echo "=== $app assessment after direct open ==="
  spctl --assess -vv "$app" 2>&1 || true
done

echo '=== LaunchServices and syspolicyd recent log ==='
log show --last 2m --style compact --predicate 'subsystem == "com.apple.launchservices" OR process == "syspolicyd"' 2>&1 | tail -40
if [ -f "$probe_dir/failed" ]; then
  echo 'Direct open timed out outside Linh; stopping before profile scenarios.'
  exit 1
fi
