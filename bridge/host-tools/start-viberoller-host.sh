#!/usr/bin/env sh
# VibeRoller AI host on Linux: start (the old heart). The control app does it all now: sh host-tools/viberoller-host-control.sh
# (status, start / stop / restart / pause, update, every setting, start at boot). This stays for scripts and old shortcuts.
cd "$(dirname "$0")/.." || exit 1
# LEGACY SHIM (T-455): `vr-host start` (the native host next to it) when it is here, else the JavaScript control app.
[ -x ./vr-host ] && exec ./vr-host start --config "$(pwd)/ai-node.json"
exec node vr-host.js start
