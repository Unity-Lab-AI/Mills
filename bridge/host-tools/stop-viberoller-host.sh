#!/usr/bin/env sh
# VibeRoller AI host on Linux: stop (the old knife). The control app does it all now: sh host-tools/viberoller-host-control.sh
# (status, start / stop / restart / pause, update, every setting, start at boot). This stays for scripts and old shortcuts.
# It stops as soon as nothing is in flight; --now stops at once.
cd "$(dirname "$0")/.." || exit 1
# LEGACY SHIM (T-455): `vr-host stop` (the native host next to it) when it is here, else the JavaScript control app.
[ -x ./vr-host ] && exec ./vr-host stop --config "$(pwd)/ai-node.json" "$@"
exec node vr-host.js stop "$@"
