#!/usr/bin/env bash
# Run a heavy command (eval, perf, convert of a large image, heavy tests, sweeps) without
# endangering the machine: a hard memory cap per process with no swap, the lowest CPU and I/O
# priority, and at most SAFE_RUN_SLOTS such commands at once (docs/research/09-memory.md).
#
#   scripts/safe-run.sh cargo run --release -p openvectorizer-cli -- eval testdata
#   SAFE_RUN_MEMORY=1G scripts/safe-run.sh target/release/openvectorizer convert big.jpg
#
# SAFE_RUN_MEMORY   cap of the command's memory (default and maximum 3G; it can only be lowered).
# SAFE_RUN_SLOTS    commands allowed at once, all users of this script together (default and
#                   maximum 2). A command waits for a free slot.
# An out-of-memory kill (exit status 137) is the expected outcome of a command that needs more:
# lower the load, never raise the cap.
#
# With systemd (a user session), the command runs in its own scope with MemoryMax and
# MemorySwapMax=0. Without it, the fallback caps the address space with prlimit, which is
# stricter: programs that reserve large virtual ranges (node and its WASM memory) may fail under it.
# A command started from inside another safe-run command is already capped: it runs as it is.
set -euo pipefail

if [[ $# -eq 0 ]]; then
  echo "usage: scripts/safe-run.sh COMMAND [ARGS…]" >&2
  exit 2
fi
if [[ -n "${SAFE_RUN_ACTIVE:-}" ]]; then
  exec "$@"
fi

MAX_BYTES=$((3 * 1024 * 1024 * 1024))
MAX_SLOTS=2
memory="${SAFE_RUN_MEMORY:-3G}"
slots="${SAFE_RUN_SLOTS:-$MAX_SLOTS}"

to_bytes() {
  local v="${1^^}"
  case "$v" in
    *K) echo $(( ${v%K} * 1024 )) ;;
    *M) echo $(( ${v%M} * 1024 * 1024 )) ;;
    *G) echo $(( ${v%G} * 1024 * 1024 * 1024 )) ;;
    *[0-9]) echo "$v" ;;
    *) return 1 ;;
  esac
}
bytes=$(to_bytes "$memory") || { echo "safe-run: SAFE_RUN_MEMORY=$memory is not a size (e.g. 2G, 512M)" >&2; exit 2; }
if (( bytes > MAX_BYTES )); then
  echo "safe-run: SAFE_RUN_MEMORY=$memory is above 3G; the cap can only be lowered" >&2
  exit 2
fi
if ! [[ "$slots" =~ ^[1-9][0-9]*$ ]] || (( slots > MAX_SLOTS )); then
  echo "safe-run: SAFE_RUN_SLOTS=$slots must be 1 to $MAX_SLOTS" >&2
  exit 2
fi

# One lock file per slot, in the build directory; the lock is held by the command itself (the
# descriptor is inherited) and released when it exits.
lockdir="$(cd "$(dirname "$0")/.." && pwd)/target/.safe-run"
mkdir -p "$lockdir"
exec 9>/dev/null
waited=0
command -v flock >/dev/null || { echo "safe-run: flock unavailable; no limit on concurrent commands" >&2; waited=-1; }
while (( waited >= 0 )); do
  for k in $(seq 1 "$slots"); do
    exec 9>"$lockdir/slot$k"
    if flock -n 9; then
      break 2
    fi
  done
  if (( waited == 0 )); then
    echo "safe-run: $slots heavy commands already running; waiting for a slot" >&2
    waited=1
  fi
  sleep 2
done

export SAFE_RUN_ACTIVE=1
if command -v systemd-run >/dev/null && systemd-run --user --scope --quiet true 2>/dev/null; then
  exec systemd-run --user --scope --quiet -p MemoryMax="$bytes" -p MemorySwapMax=0 \
    nice -n 19 ionice -c3 "$@"
fi
io=(); command -v ionice >/dev/null && io=(ionice -c3)
if command -v prlimit >/dev/null; then
  echo "safe-run: systemd-run unavailable; capping the address space with prlimit" >&2
  exec prlimit --as="$bytes" nice -n 19 "${io[@]}" "$@"
fi
echo "safe-run: neither systemd-run nor prlimit available; running without a memory cap" >&2
exec nice -n 19 "${io[@]}" "$@"
