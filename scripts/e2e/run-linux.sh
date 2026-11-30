#!/usr/bin/env bash
set -euo pipefail
export PATH=$HOME/.cargo/bin:$PATH CARGO_BUILD_JOBS=4

image=${1:?usage: run-linux.sh <fedora-44|ubuntu-24.04> [scenario-filter]}
filter=${2:-}
case "$image" in
  fedora-44|ubuntu-24.04) ;;
  *) echo "unknown image: $image" >&2; exit 2 ;;
esac
root=$(git rev-parse --show-toplevel)
if [[ ${E2E_CONTAINER_ENGINE:-} == docker ]]; then
  engine=docker
elif [[ ${E2E_CONTAINER_ENGINE:-} == podman ]]; then
  engine=podman
elif command -v podman >/dev/null 2>&1; then
  engine=podman
elif command -v docker >/dev/null 2>&1; then
  engine=docker
else
  echo 'podman or docker is required' >&2
  exit 2
fi
tag="linh-profiles-e2e:$image"
if [[ ${E2E_PREBUILT_IMAGE:-0} != 1 ]]; then
  "$engine" build -f "$root/tests/e2e/images/$image.Containerfile" -t "$tag" "$root"
fi

mount="$root:/work"
run_args=()
if [[ $engine == podman ]]; then
  mount="$mount:Z"
  run_args+=(--userns=keep-id)
else
  # GitHub's runner UID may not exist in the image's passwd database.
  # Firefox profile remoting needs a resolvable user, so add that entry
  # before dropping to the host UID that owns the bind-mounted worktree.
  run_args+=(--user 0:0 -e HOME=/tmp/linh-e2e-build -e "E2E_HOST_UID=$(id -u)" -e "E2E_HOST_GID=$(id -g)")
fi
container_script=/work/tests/e2e/run-in-container.sh
if [[ $engine == docker ]]; then
  container_script=/work/tests/e2e/run-docker-as-host-user.sh
fi
"$engine" run --rm --init --shm-size=1g "${run_args[@]}" -v "$mount" -w /work \
  -e "E2E_IMAGE=$image" -e "E2E_FILTER=$filter" "$tag" \
  bash "$container_script"
