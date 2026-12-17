#!/usr/bin/env sh
# Starts this machine's VibeRoller AI node (bridge/ai-node.js): it lends Unity's local engines and its AI to the hub
# named in bridge/ai-node.json, connecting out. A second copy waits for the first. To run it at boot, use
# viberoller.service with ExecStart=/usr/bin/env node ai-node.js instead of run.js (same steps as in that file).
# Exit codes: 0 = stopped (ends this script); 2 = another copy runs in this folder: look again in 30 seconds (it may be
# one that is ending, or a lock left by a power-off), like the native host's supervisor; 3 = new code or an update
# arrived: start again at once; anything else = it crashed: start again after 10 seconds. Ctrl+C stops it.
cd "$(dirname "$0")" || exit 1
# LEGACY SHIM (T-455): the native AI host's `vr-host run` does this now (same folder, same ai-node.json, the same restart
# rules). An install that still starts this file (an old Startup launcher, the JavaScript control app) gets the native
# host when `vr-host install` put it in this folder; else the frozen JavaScript host below runs, as before.
[ -x ./vr-host ] && exec ./vr-host run --config "$(pwd)/ai-node.json"
command -v node >/dev/null || { echo "Node.js is required: https://nodejs.org"; exit 1; }
[ -f ai-node.json ] || { echo "bridge/ai-node.json is missing: copy ai-node.example.json to ai-node.json and fill in the hub, name and token."; exit 1; }
while :; do
  node ai-node.js; rc=$?
  case $rc in
    0) exit 0 ;;
    2) echo "Another AI node runs in this folder; looking again in 30 seconds (Ctrl+C stops it)."; sleep 30 ;;
    3) ;;
    *) echo "The AI node stopped with an error ($rc); starting it again in 10 seconds (Ctrl+C stops it)."; sleep 10 ;;
  esac
done
