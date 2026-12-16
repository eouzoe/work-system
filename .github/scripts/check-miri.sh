#!/bin/sh
# Run the pure-logic lib tests under Miri on the date-pinned nightly.
# The stable product toolchain stays untouched: nightly is a tool-only
# toolchain invoked through the rustup proxy, which works both bare and
# inside the devenv shell (where the overlay cargo is not a proxy).
set -eu
cd "$(dirname "$0")/../.."

TOOLCHAIN="nightly-2026-12-15"

# First run builds Miri's custom libstd sysroot for this exact toolchain.
rustup run "$TOOLCHAIN" cargo miri setup

if [ "$#" -gt 0 ]; then
    exec rustup run "$TOOLCHAIN" cargo miri test --lib -- "$@"
fi

# Default scope: pure-logic tests that do not need host FS/network, which
# Miri's isolation does not provide. Broader runs hit unsupported-operation
# errors by design; pass filters to widen deliberately.
exec rustup run "$TOOLCHAIN" cargo miri test --lib -- model::tests router::tests hmac_sha256
