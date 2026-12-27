#!/usr/bin/env bash
# Does the keyboard of this Sunshine tree leave a released key down? Builds race.cpp against the tree's own
# libvirtualhid in a temp dir, with the repeat interval Sunshine would use, and runs three copies at once.
# Nothing reaches a real input device. Usage: run.sh <Sunshine checkout with submodules> [seconds, default 20]
# Needs g++ (C++23), pkg-config and libevdev. Not part of scripts/check.sh: it needs the Sunshine source.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
sun=$(cd "${1:?usage: run.sh <Sunshine checkout> [seconds]}" && pwd) secs=${2:-20}
lvh=$sun/third-party/libvirtualhid/src
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT

ms=$(sed -n 's/^ *options\.auto_repeat_interval_ms = \([0-9]*\);.*/\1/p' "$sun/src/platform/virtualhid_input.cpp")
ms=${ms:-$(sed -n 's/.*auto_repeat_interval_ms = \([0-9]*\);.*/\1/p' "$lvh/include/libvirtualhid/types.hpp")}
[ -n "$ms" ] || { echo "no repeat interval found in $sun" >&2; exit 2; }

{ grep -rhE '^#include <[a-z_]+>' "$lvh/platform/linux" "$lvh/core" "$lvh/shared" "$lvh/include" | sort -u; echo '#include <random>'; } > "$t/std.inc"
# shellcheck disable=SC2046 # flags split on purpose
g++ -std=c++23 -O2 -w -I"$t" -I"$lvh" -I"$lvh/include" $(pkg-config --cflags libevdev) \
  "$here/race.cpp" "$lvh"/core/*.cpp -o "$t/race" $(pkg-config --libs libevdev) -pthread

pids=() bad=0
for _ in 1 2 3; do "$t/race" "$ms" "$secs" & pids+=($!); done
for p in "${pids[@]}"; do wait "$p" || bad=1; done
[ $bad = 0 ] && echo "ok: every released key went up" || echo "BUG: a released key stayed down"
exit $bad
