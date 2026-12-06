#!/bin/sh
# The cache proxy for a hub (VibeRoller 5.81.1 for dev, T-402 / T-403; 5.91.0 for live, T-460; plans/pgm-cache-proxy.md,
# Jcode PGM's pgm/CACHE-PROXY.md). Jcode PGM's `jcodepgm proxy serve` as a user service of the hub's account bound to
# 127.0.0.1; the hub's OpenRouter address (config openrouter.baseUrl) points at it, so every OpenRouter call of that hub
# (its own, /v1, a Work run's /or-relay, and its Jcode PGM Server's, which takes the address from the hub's route) goes
# through it: passed on byte for byte, written to its cache ledger, a returning session kept warm 15 minutes at most.
# Cache entries are per request prefix; nothing of one person's conversation is served to another. No root.
#
#   sh deploy/setup-cache-proxy.sh [dev|live]       install (or repair) its service, point that hub's OpenRouter at it
#                                                  (default dev, as before 5.91.0)
#   sh deploy/setup-cache-proxy.sh [dev|live] off   stop it and take openrouter.baseUrl out of that hub's settings
#                                                  (calls go straight to OpenRouter again; nothing is uninstalled)
#   (the old form `sh deploy/setup-cache-proxy.sh off` still means dev)
# Environment: VR_LIVE_BASE (default /srv/apps/VibeRoller), VR_DEV_BASE (default $VR_LIVE_BASE/dev), VR_CACHE_PROXY_PORT
#   (default 7789 for dev, 7786 for live; Headroom has 7787), VR_DEV_UNITS (default the account home .config/systemd/user;
#   empty = no services).
# Needs that hub's jcodepgm at <base>/tools/jcodepgm/jcodepgm (1.2.1 or newer). The hub reads openrouter.baseUrl at
# start: this asks it for a graceful restart (on live: announce it in the chat first, at a quiet moment).
set -eu
which=dev
case "${1:-}" in dev|live) which=$1; shift ;; esac
LIVE=${VR_LIVE_BASE:-/srv/apps/VibeRoller}
DEV=${VR_DEV_BASE:-$LIVE/dev}
if [ "$which" = live ]; then BASE=$LIVE; DPORT=7786; UNIT=viberoller-cache-proxy.service; WHO=live-hub
else BASE=$DEV; DPORT=7789; UNIT=viberoller-dev-cache-proxy.service; WHO=dev-hub; fi
PORT=${VR_CACHE_PROXY_PORT:-$DPORT}
UHOME=$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f6); UHOME=${UHOME:-$HOME}
UNITS=${VR_DEV_UNITS-$UHOME/.config/systemd/user}
DCFG=$BASE/app/bridge/config.local.json
BIN=$BASE/tools/jcodepgm/jcodepgm
NODE=$LIVE/node/current/bin/node; [ -x "$NODE" ] || NODE=node
here=$(cd "$(dirname "$0")" && pwd)
say() { echo "setup-cache-proxy ($which): $*"; }
[ -f "$DCFG" ] || { say "no hub settings at $DCFG"; exit 1; }
# the hub's openrouter.baseUrl: set (url) or taken out (""), the other openrouter settings kept, the file owner-only
setcfg() {
  "$NODE" -e '
    const fs = require("fs"), [f, url] = process.argv.slice(1);
    const c = JSON.parse(fs.readFileSync(f, "utf8"));
    const o = (c.openrouter && typeof c.openrouter === "object") ? c.openrouter : {};
    if (url) o.baseUrl = url; else delete o.baseUrl;
    if (Object.keys(o).length) c.openrouter = o; else delete c.openrouter;
    fs.writeFileSync(f + ".tmp", JSON.stringify(c, null, 2) + "\n", { mode: 0o600 }); fs.renameSync(f + ".tmp", f);
  ' "$DCFG" "$1"
  date -u +%FT%TZ > "$BASE/app/bridge/.restart"
}
if [ "${1:-}" = off ]; then
  [ -z "$UNITS" ] || systemctl --user disable --now "$UNIT" 2>/dev/null || true
  setcfg ""; say "off: the hub calls OpenRouter directly again (graceful restart asked)"; exit 0
fi
[ -x "$BIN" ] || { say "no jcodepgm at $BIN"; exit 1; }
"$BIN" proxy serve --help >/dev/null 2>&1 || { say "$BIN has no 'proxy serve' (Jcode PGM 1.2.0 or newer needed)"; exit 1; }
mkdir -p "$BASE/cache-proxy"
[ -n "$UNITS" ] || { say "no services (VR_DEV_UNITS empty): done"; exit 0; }
mkdir -p "$UNITS"
# one template for both hubs (__BASE__ = the hub's base folder, __PORT__, __WHO__ = whose ledger, __NAME__ = which hub)
sed -e "s|__BASE__|$BASE|g" -e "s|__PORT__|$PORT|g" -e "s|__WHO__|$WHO|g" -e "s|__NAME__|$(echo "$which" | tr a-z A-Z)|g" "$here/viberoller-cache-proxy.service" > "$UNITS/$UNIT"
systemctl --user daemon-reload
systemctl --user enable --now "$UNIT"
systemctl --user restart "$UNIT"
ok=""; for i in $(seq 1 30); do if curl -fsS -m 2 "http://127.0.0.1:$PORT/__proxy/status" >/dev/null 2>&1; then ok=1; break; fi; sleep 1; done
[ -n "$ok" ] || { say "the proxy did not answer on 127.0.0.1:$PORT; the hub is left as it was ($BASE/cache-proxy/proxy.log)"; exit 1; }
setcfg "http://127.0.0.1:$PORT/v1"
say "on: the hub's OpenRouter calls go through the cache proxy on 127.0.0.1:$PORT (graceful restart asked)"
