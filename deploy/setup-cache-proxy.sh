#!/bin/sh
# The cache proxy for the dev hub (VibeRoller 5.81.1, T-402 / T-403; plans/pgm-cache-proxy.md, Jcode PGM's
# pgm/CACHE-PROXY.md). Jcode PGM's `jcodepgm proxy serve` as a user service of the hub's account bound to 127.0.0.1; the
# dev hub's OpenRouter address (config openrouter.baseUrl) points at it, so every OpenRouter call of the dev hub (its own,
# a Work run's /or-relay, and the dev Jcode PGM Server's, which takes the address from the hub's route) goes through it:
# passed on byte for byte, written to its cache ledger, a returning session kept warm 15 minutes at most. No root.
#
#   sh deploy/setup-cache-proxy.sh         install (or repair) its service, point the dev hub's OpenRouter at it
#   sh deploy/setup-cache-proxy.sh off     stop it and take openrouter.baseUrl out of the dev hub's settings (calls go
#                                          straight to OpenRouter again; nothing is uninstalled)
# Environment: VR_LIVE_BASE (default /srv/apps/VibeRoller), VR_DEV_BASE (default $VR_LIVE_BASE/dev), VR_CACHE_PROXY_PORT
#   (default 7789; Headroom has 7787), VR_DEV_UNITS (default the account home .config/systemd/user).
# Needs the dev jcodepgm at $DEV/tools/jcodepgm/jcodepgm (1.2.1 or newer). The dev hub reads openrouter.baseUrl at
# start: this asks it for a graceful restart.
set -eu
LIVE=${VR_LIVE_BASE:-/srv/apps/VibeRoller}
DEV=${VR_DEV_BASE:-$LIVE/dev}
PORT=${VR_CACHE_PROXY_PORT:-7789}
UHOME=$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f6); UHOME=${UHOME:-$HOME}
UNITS=${VR_DEV_UNITS-$UHOME/.config/systemd/user}
DCFG=$DEV/app/bridge/config.local.json
BIN=$DEV/tools/jcodepgm/jcodepgm
NODE=$LIVE/node/current/bin/node; [ -x "$NODE" ] || NODE=node
here=$(cd "$(dirname "$0")" && pwd)
say() { echo "setup-cache-proxy: $*"; }
[ -f "$DCFG" ] || { say "no dev hub settings at $DCFG (deploy/setup-dev.sh first)"; exit 1; }
# the dev hub's openrouter.baseUrl: set (url) or taken out (""), the other openrouter settings kept, the file owner-only
setcfg() {
  "$NODE" -e '
    const fs = require("fs"), [f, url] = process.argv.slice(1);
    const c = JSON.parse(fs.readFileSync(f, "utf8"));
    const o = (c.openrouter && typeof c.openrouter === "object") ? c.openrouter : {};
    if (url) o.baseUrl = url; else delete o.baseUrl;
    if (Object.keys(o).length) c.openrouter = o; else delete c.openrouter;
    fs.writeFileSync(f + ".tmp", JSON.stringify(c, null, 2) + "\n", { mode: 0o600 }); fs.renameSync(f + ".tmp", f);
  ' "$DCFG" "$1"
  date -u +%FT%TZ > "$DEV/app/bridge/.restart"
}
if [ "${1:-}" = off ]; then
  [ -z "$UNITS" ] || systemctl --user disable --now viberoller-dev-cache-proxy.service 2>/dev/null || true
  setcfg ""; say "off: the dev hub calls OpenRouter directly again (graceful restart asked)"; exit 0
fi
[ -x "$BIN" ] || { say "no jcodepgm at $BIN"; exit 1; }
"$BIN" proxy serve --help >/dev/null 2>&1 || { say "$BIN has no 'proxy serve' (Jcode PGM 1.2.0 or newer needed)"; exit 1; }
mkdir -p "$DEV/cache-proxy"
[ -n "$UNITS" ] || { say "no services (VR_DEV_UNITS empty): done"; exit 0; }
mkdir -p "$UNITS"
sed -e "s|__DEV__|$DEV|g" -e "s|__PORT__|$PORT|g" "$here/viberoller-dev-cache-proxy.service" > "$UNITS/viberoller-dev-cache-proxy.service"
systemctl --user daemon-reload
systemctl --user enable --now viberoller-dev-cache-proxy.service
systemctl --user restart viberoller-dev-cache-proxy.service
ok=""; for i in $(seq 1 30); do if curl -fsS -m 2 "http://127.0.0.1:$PORT/__proxy/status" >/dev/null 2>&1; then ok=1; break; fi; sleep 1; done
[ -n "$ok" ] || { say "the proxy did not answer on 127.0.0.1:$PORT; the dev hub is left as it was ($DEV/cache-proxy/proxy.log)"; exit 1; }
setcfg "http://127.0.0.1:$PORT/v1"
say "on: the dev hub's OpenRouter calls go through the cache proxy on 127.0.0.1:$PORT (graceful restart asked)"
