#!/usr/bin/env bash
set -euo pipefail
export PATH=$HOME/.cargo/bin:$PATH CARGO_BUILD_JOBS=4

# Docker cannot keep the host UID mapped to the image's named user like
# Podman's --userns=keep-id. Create a passwd entry so Firefox and D-Bus can
# resolve the UID while all build artifacts retain host ownership.
uid=${E2E_HOST_UID:?}
gid=${E2E_HOST_GID:?}
if ! getent group "$gid" >/dev/null; then
  printf 'linh-e2e:x:%s:\n' "$gid" >> /etc/group
fi
if ! getent passwd "$uid" >/dev/null; then
  printf 'linh-e2e:x:%s:%s::%s:/bin/bash\n' "$uid" "$gid" "$HOME" >> /etc/passwd
fi
mkdir -p "$HOME"
chown "$uid:$gid" "$HOME"
if [[ $# -eq 0 ]]; then
  set -- bash /work/tests/e2e/run-in-container.sh
fi
exec setpriv --reuid="$uid" --regid="$gid" --clear-groups "$@"
