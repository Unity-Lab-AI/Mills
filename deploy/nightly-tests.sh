#!/usr/bin/env sh
# VibeRoller's nightly full test run (testing law): the whole regression suite in both modes (not the archive),
# `cargo test` for every crate, and the smoke tier once more against the release build of vr-hub / vr-host (built
# without the test-only hooks, as shipped), on a scratch checkout of Forgejo's develop, at 03:17 every night
# (deploy/viberoller-nightly-tests.timer). The summary and every failure go to the team chat: the script leaves a note
# in the live hub's bridge/.announce/, which the hub posts as VibeRoller within 10 seconds.
#
#   sh deploy/nightly-tests.sh [app dir]     by hand; APP (the live checkout) defaults to the folder this script is in
#
# Under __BASE__/nightly-tests/: repo/ (the scratch checkout, reset to origin/develop each night), logs/<date>/ (the
# suite's and cargo's logs, the traces and a refreshed impact map; the last 14 nights are kept) and last.json
# ({ date, commit, version, ok, summary }: what the go-live checks before shipping). It never touches the live or dev
# checkout, their data or their hubs: the suite starts its own throw-away hubs on ports of its own.
set -u
APP=${1:-$(cd "$(dirname "$0")/.." && pwd)}
BASE=$(cd "$APP/.." && pwd)
WORK=$BASE/nightly-tests
DAY=$(date '+%Y-%m-%d')
LOGS=$WORK/logs/$DAY
mkdir -p "$LOGS"
say() { printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*" >> "$WORK/nightly.log"; }
announce() { mkdir -p "$APP/bridge/.announce" && printf '%s\n' "$1" > "$APP/bridge/.announce/nightly-tests-$(date +%s).txt"; }
# one run at a time
LOCK=$WORK/run.pid
if [ -f "$LOCK" ] && kill -0 "$(cat "$LOCK")" 2>/dev/null; then say "a nightly run is still going (pid $(cat "$LOCK")): not starting another"; exit 0; fi
echo $$ > "$LOCK"; trap 'rm -f "$LOCK"' EXIT

# the scratch checkout: Forgejo's develop exactly (local changes and untracked files are thrown away: it is ours alone)
ORIGIN=$(git -C "$APP" remote get-url origin 2>/dev/null)
if [ -z "$ORIGIN" ]; then say "the live checkout $APP has no origin remote"; announce "**The nightly tests did not run.** The live checkout has no origin remote to take develop from."; exit 1; fi
if [ ! -d "$WORK/repo/.git" ]; then rm -rf "$WORK/repo"; git clone -q "$ORIGIN" "$WORK/repo" >> "$LOGS/git.log" 2>&1 || { say "clone failed"; announce "**The nightly tests did not run.** Cloning develop from Forgejo failed (see $LOGS/git.log on the server)."; exit 1; }; fi
cd "$WORK/repo" || exit 1
# a timer's service has no git identity of its own (the account's ~/.gitconfig names none), and the suite commits in
# its scratch repos (R41, R59, a new project): give it one, unless the account already has one
# (as a config file of its own: environment variables would beat the per-person identity the hub gives git with -c, R227)
if [ -z "$(git config user.name)" ]; then
  printf '[user]\n\tname = VibeRoller nightly\n\temail = nightly@viberoller.invalid\n' > "$WORK/gitconfig"
  export GIT_CONFIG_GLOBAL="$WORK/gitconfig"
fi
git remote set-url origin "$ORIGIN"
if ! git fetch -q origin develop >> "$LOGS/git.log" 2>&1; then say "fetch failed"; announce "**The nightly tests did not run.** Fetching develop from Forgejo failed (see $LOGS/git.log on the server)."; exit 1; fi
git checkout -q -f --detach origin/develop && git clean -q -fdx >> "$LOGS/git.log" 2>&1
COMMIT=$(git rev-parse --short HEAD)
VERSION=$(sed -n 's/.*"project"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' versions.json | head -n 1)
say "develop $COMMIT ($VERSION): running the full suite in both modes and cargo test"
T0=$(date +%s)

# the run: bridge/test/gate.js --full (both modes at once, then cargo test for every crate); the production checks
# compare with the live checkout (VIBEROLLER_HUB_REPO), as they would in a worktree of it
VIBEROLLER_HUB_REPO="$APP" VR_GATE_LOGS="$LOGS" VR_TEST_TRACE_DIR="$LOGS" nice -n 10 node bridge/test/gate.js --full > "$LOGS/gate.log" 2>&1
CODE=$?
# the shipped build too: the suite's own builds carry the test-only hooks (cargo feature test-hooks), the release build
# does not. Build vr-hub / vr-host the way a release is built (no features) into a kept target of the nightly's own and
# run the smoke tier against it in Rust mode (VR_NATIVE_PREBUILT: the suite uses those binaries instead of building).
# The smoke tier needs no hook; R174 (the /__vr-test/panic route, hooks only) is not in it.
RT=$WORK/release-target
KEY=$(sed -n "s/^const TEST_RELEASE_KEY = .*public: '\([0-9a-f]*\)'.*/\1/p" bridge/test/regress.js | head -n 1)
BENV=''; [ -f /srv/apps/sharedwork/_agents/build-env.sh ] && BENV='. /srv/apps/sharedwork/_agents/build-env.sh;'
if (cd native && sh -c "$BENV export CARGO_TARGET_DIR='$RT' VR_RELEASE_PUBKEY='$KEY' VR_VERSION='$VERSION'; nice -n 10 cargo build --release -q -p vr-host -p vr-core -p vr-hub -p vr-setup --examples --bins") > "$LOGS/release-build.log" 2>&1; then
  VIBEROLLER_HUB_REPO="$APP" VR_NATIVE_PREBUILT="$RT" nice -n 10 node bridge/test/regress.js --no-prod --rust-hub --tier smoke > "$LOGS/release-smoke.log" 2>&1
  RCODE=$?
  RSUM=$(grep -E '^[0-9]+ passed, [0-9]+ failed' "$LOGS/release-smoke.log" | tail -n 1)
  if [ "$RCODE" = 0 ]; then echo "OK   smoke tier against the release build (no test hooks): $RSUM" >> "$LOGS/gate.log"
  else echo "FAIL smoke tier against the release build (no test hooks): ${RSUM:-no summary} — $LOGS/release-smoke.log" >> "$LOGS/gate.log"; grep -E '^FAIL ' "$LOGS/release-smoke.log" | cut -c1-300 | sed 's/^/       /' >> "$LOGS/gate.log"; CODE=1; fi
else
  echo "FAIL the release build (no test hooks) did not build — $LOGS/release-build.log" >> "$LOGS/gate.log"; CODE=1
fi
MIN=$(( ($(date +%s) - T0 + 59) / 60 ))
# the impact map from tonight's traces (bridge/test/impact-refresh.js): when it differs from develop's, say so
MAPNOTE=''
if [ -f "$LOGS/trace-js.json" ] && [ -f "$LOGS/trace-rust.json" ] && cp bridge/test/impact-map.json "$LOGS/impact-map.json" 2>/dev/null \
   && node bridge/test/impact-refresh.js "$LOGS/trace-js.json" "$LOGS/trace-rust.json" --out "$LOGS/impact-map.json" > "$LOGS/impact.log" 2>&1; then
  grep -q '(changed)' "$LOGS/impact.log" && MAPNOTE=" The suite's impact map changed: $LOGS/impact-map.json on the server can be committed as bridge/test/impact-map.json."
fi

# the build law's caps (R-0bcb81): what a day of builds left is swept, and folders nothing has used go (the server's
# own script, so a machine without it still runs the night)
SWEEP=/srv/apps/sharedwork/_agents/build-sweep.sh
if [ -f "$SWEEP" ]; then
  sh "$SWEEP" /srv/apps/sharedwork/_agents/targets/VibeRoller 2>&1 | while read -r l; do say "$l"; done || true
fi

# the summary for the team chat
LINES=$(grep -E '^(OK  |FAIL) ' "$LOGS/gate.log" | sed 's/ — .*//' | sed 's/^/- /')
FAILS=$(grep -E '^ {7}' "$LOGS/gate.log" | sed 's/^ *//' | cut -c1-220 | head -n 15 | sed 's/^/  - /')
if [ "$CODE" = 0 ]; then
  TEXT="**Nightly tests on develop $COMMIT ($VERSION): all green** in $MIN min.
$LINES$MAPNOTE"
else
  TEXT="**Nightly tests on develop $COMMIT ($VERSION) found failures** ($MIN min). Fix them before the next go-live (testing law: a red check is fixed the same day).
$LINES
$FAILS
Logs on the server: $LOGS$MAPNOTE"
fi
announce "$TEXT"
SUM=$(grep -E '^(OK  |FAIL) ' "$LOGS/gate.log" | sed 's/ — .*//' | tr '\n' ' ' | sed 's/"/\\"/g')
printf '{ "date": "%s", "commit": "%s", "version": "%s", "ok": %s, "minutes": %s, "summary": "%s", "logs": "%s" }\n' "$DAY" "$COMMIT" "$VERSION" "$([ "$CODE" = 0 ] && echo true || echo false)" "$MIN" "$SUM" "$LOGS" > "$WORK/last.json"
say "develop $COMMIT: $([ "$CODE" = 0 ] && echo green || echo "FAILED (exit $CODE)") in $MIN min"
# keep the last 14 nights of logs
ls -1d "$WORK/logs/"*/ 2>/dev/null | sort | head -n -14 | while read -r d; do rm -rf "$d"; done
[ -s "$WORK/nightly.log" ] && [ "$(wc -l < "$WORK/nightly.log")" -gt 400 ] && tail -n 200 "$WORK/nightly.log" > "$WORK/nightly.log.tmp" && mv "$WORK/nightly.log.tmp" "$WORK/nightly.log"
exit "$CODE"
