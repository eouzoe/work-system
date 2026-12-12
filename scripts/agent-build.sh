#!/bin/sh
# Build the product as an ephemeral agent workspace over the real tree.
#
# Concept (borrowed, not imported): the source tree is a shared base, each
# agent gets a disposable writable overlay at one fixed path, and compile
# artifacts come from the shared content-addressed sccache store. Fixed
# mount path matters: cargo dep-info and sccache keys embed absolute
# paths, so every agent must build at the same address or hits vanish.
#
# Usage: scripts/agent-build.sh [cargo build args...]
# Env:   WS_MOUNT_PATH  fixed mount path (default /tmp/ws-work-system-rust)
#        SCCACHE_DIR    shared cache dir (default: sccache's own)
set -eu

REAL_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
MOUNT_PATH=${WS_MOUNT_PATH:-/tmp/ws-work-system-rust}
AGENT_TAG=${USER:-agent}
UPPER=$(mktemp -d "${TMPDIR:-/tmp}/ws-upper-${AGENT_TAG}.XXXXXX")
WORKDIR=$(mktemp -d "${TMPDIR:-/tmp}/ws-work-${AGENT_TAG}.XXXXXX")
mkdir -p "$MOUNT_PATH" "$UPPER" "$WORKDIR"

cleanup() {
    if [ "${WS_AGENT_KEEP:-0}" != "1" ]; then
        rm -rf "$UPPER" "$WORKDIR"
    else
        echo "agent workspace kept: upper=$UPPER work=$WORKDIR" >&2
    fi
}
trap cleanup EXIT INT TERM

if [ "$#" -eq 0 ]; then
    set -- cargo build
fi

# No exec here: the parent shell must outlive the child so the EXIT trap
# actually runs cleanup (exec would replace this shell and skip the trap,
# leaking UPPER/WORKDIR on every run - measured in dash).
set +e
unshare --user --map-root-user --mount sh -c '
    set -eu
    mount -t overlay overlay \
        -o "lowerdir=$1,upperdir=$2,workdir=$3" "$4"
    MNT=$4
    shift 4
    cd "$MNT"
    exec "$@"
' sh "$REAL_ROOT" "$UPPER" "$WORKDIR" "$MOUNT_PATH" "$@"
STATUS=$?
set -e
exit "$STATUS"
