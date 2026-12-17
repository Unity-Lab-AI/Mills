---
type: doc
kind: operations
title: "VibeRoller - Deploy, autodeploy and the dev hub"
project: VibeRoller
status: draft
source: [deploy/README.md, deploy/autodeploy.sh, deploy/nightly-tests.sh, deploy/viberoller-nightly-tests.timer, bridge/test/gate.js, deploy/setup-dev.sh, deploy/trial.sh, native/build.sh, native/use-build.sh, native/keep-builds.sh, native/mark-good.sh, native/crates/vr-run/src/main.rs, native/crates/vr-hub/src/modules/mod.rs, bridge/worktree.js, bridge/restart.js, LAWS.md]
commit: a5dc002
owner: sponge
tags: [type/doc, project/viberoller, kind/operations]
---
# VibeRoller - Deploy, autodeploy and the dev hub

This page explains how a VibeRoller change travels from a person's worktree to the live hub on the lab server, and
what keeps a bad change from breaking it. The step-by-step server setup (accounts, root steps, DNS, the data hand-off)
is in [[VibeRoller - deploy - README]]; the Node version move is in [[VibeRoller - deploy - node-upgrade]]. What to do
when something goes wrong is in [[VibeRoller - docs - runbooks]].

Related pages: [[VibeRoller - docs - architecture]], [[VibeRoller - docs - js-fallback-hub]],
[[VibeRoller - docs - hub-modules]], [[VibeRoller - docs - data-files]], [[VibeRoller - LAWS]], [[VibeRoller - README]].

## The two hubs at a glance

| | Live | Dev |
|---|---|---|
| Branch it runs | Forgejo's `main` | Forgejo's `develop` |
| Port (127.0.0.1 only) | 7777 | 7778 |
| Base folder | `/srv/apps/VibeRoller` | `/srv/apps/VibeRoller/dev` |
| Hub unit | `viberoller-hub.service` | `viberoller-dev-hub.service` |
| Deploy unit + timer | `viberoller-autodeploy.service` / `.timer` | `viberoller-dev-autodeploy.service` / `.timer` |
| Deploy log | `/srv/apps/VibeRoller/autodeploy.log` | `/srv/apps/VibeRoller/dev/autodeploy.log` |
| nginx site | `deploy/nginx-portal.conf`, `deploy/nginx-viberoller.conf` | `deploy/nginx-dev-portal.conf` |

Source: the table rows come from `deploy/README.md` (sections 6 and 7), the unit files in `deploy/`, and the dev hub
law in `LAWS.md`.

All units are systemd **user** units of the hub's account, installed into `~/.config/systemd/user/` with the
`__BASE__` / `__LIVE__` / `__DEV__` placeholders filled in (`deploy/setup-server.sh`, `deploy/setup-dev.sh`).

## The branch flow

1. Each person works in their own worktree on `work/<username>` (worktree law in `LAWS.md`). A second Work session
   gets its own `work/<username>.<id>` worktree and brings its work home with
   `node bridge/worktree.js home <username> --session <id>`.
2. `node bridge/worktree.js commit <username>` then `node bridge/worktree.js merge <username>` merges
   `work/<username>` into `develop` and pushes it (`bridge/worktree.js` header). The versioning law in `LAWS.md` says to
   bump the version before this merge; `merge` refuses otherwise.
3. A new `develop` on Forgejo is deployed to the dev hub within a minute by the dev auto-deploy.
4. `node bridge/worktree.js live` merges Forgejo's `develop` into `main` in a scratch checkout and pushes `main` to
   Forgejo first. It refuses unless the dev hub has verified that exact `develop` commit (`devGate` in
   `bridge/worktree.js`: the dev base's `deploy-state/last-good`, and the dev hub's `/api/status` when it answers).
   `--skip-dev "<reason>"` goes without that check and records the reason in the merge commit.
5. A new `main` on Forgejo is deployed to the live hub within a minute by the live auto-deploy.

Forgejo is the source of truth: `merge` and `live` push to Forgejo before they change anything locally, and a failed
push changes nothing (`LAWS.md`, "Forgejo is the source of truth").

## The auto-deploy (`deploy/autodeploy.sh`)

The timers fire the one-shot service every minute (`OnUnitActiveSec=1min`; first run `OnBootSec=2min` for live,
`3min` for dev). Both services run the same script. The dev unit sets `VR_DEPLOY_BRANCH=develop` and `VR_INSTANCE=dev`;
without them the script follows `main` as the `live` instance.

The script copies itself to `<base>/deploy-state/autodeploy.run.sh` and runs the copy, because a deploy rewrites the
script while `sh` is still reading it. Its state lives in `<base>/deploy-state/`. Each run does three things, in order.

### 1. Verify the last deploy

If `deploy-state/pending` exists (fields: new commit, old commit, deploy time, restart time, failure count):

- If the hub's `/api/status` on `127.0.0.1:<port>` names the new commit, that commit becomes `last-good` (the previous
  one moves to `last-good-2`), `pending` is removed, the commit is put first in each
  `native/dist/<target>/good` list when a build of it exists, and the log says `verified ...`.
- While `bridge/.restart` still exists and the hub has answered, the hub has not restarted yet. The script waits and
  never forces it. Every 10 minutes the log says how long it has waited and for how many runs in progress (from
  `restartPending.waitingFor` in `/api/status`).
- If the hub does not come up on the new commit within 2 minutes of its restart, or does not answer for 3 runs, the
  script rolls back. See the next section.

### 2. Roll back

On a failed verify the script:

1. writes the bad commit to `deploy-state/bad` and removes `pending`;
2. runs `git reset --hard` to the commit in `deploy-state/last-good` (or the old commit from `pending`);
3. puts the native build of that commit back in service with `native/use-build.sh` for each target that still has it;
4. writes `bridge/.restart` (graceful restart) and `bridge/.rolled-back`, a sentence the hub posts to the team chat;
5. logs `ROLLED BACK: <new> did not come up ...`.

A commit in `deploy-state/bad` is not deployed again until the branch moves on to another commit.

### 3. Build the native programs (in the background)

When the running checkout's `native/` differs from the commit recorded in
`native/dist/x86_64-unknown-linux-gnu/BUILD.json` (or nothing is built yet), and no deploy is pending, the script
starts a build in the background. Under systemd it runs as its own transient unit, `viberoller-native-build` (live) or
`viberoller-dev-native-build` (dev), so only one build runs at a time. Output goes to `<base>/native-build.log`.

The build chain is:

1. `native/build.sh` with `VR_STAGE_ONLY=1`: `cargo test --workspace`, then release builds for
   `x86_64-unknown-linux-gnu` and (when mingw-w64 is there) `x86_64-pc-windows-gnu`. The binaries (`vr-host`,
   `vr-hostw`, `vr-desktop`, `vr-hub`, `vr-run`), `BUILD.json` and `SHA256SUMS` are staged in
   `native/dist/<target>/<commit>/`, not put in service.
2. `deploy/trial.sh <vr-hub> <checkout>`: copies the settings and the small data into a private temporary folder,
   starts the new `vr-hub` there on a free side port (17901 to 17910), and expects within 30 seconds `/api/status`
   with `hub:true` and the checkout's version, `/` answering 200, and `/__vr-front` naming `vr-hub`. Then it stops
   the binary and deletes the copy.
3. On success, `native/mark-good.sh` puts the commit first in `native/dist/<target>/good`.
4. `native/use-build.sh` copies the build's files over `native/dist/<target>/` (what `run.js`, `vr-run`, the
   Downloads and the AI hosts' updates read) and calls `native/keep-builds.sh`.
5. `bridge/.restart` is written so the new Rust hub runs after a graceful restart.

`native/keep-builds.sh` keeps the current build and the two newest good ones and deletes every other build folder. It
writes `native/dist/<target>/current`. A failed build or a failed trial leaves the build in service as it is. A failed
trial also drops a note in `bridge/.announce/`, which the hub posts to the team chat.

Build caching follows the build law in `LAWS.md`: on the server `native/build.sh` sources
`/srv/apps/sharedwork/_agents/build-env.sh` (shared compile cache, kept target folder) and runs
`_agents/build-sweep.sh` afterwards. `VR_CLEAN_BUILD=1`, or a machine without `build-env.sh`, uses a temporary target
folder under `native/target/tmp` that is deleted at the end.

`native/build-products.sh` is separate: it builds the PGM products' Windows desktop apps (one `vr-desktop` per
product) into `native/dist/products/` and, unless `PUBLISH=0`, attaches them to the product's Forgejo release. The
auto-deploy does not call it.

### 4. Deploy what is new

1. `git fetch origin <branch>`. Nothing happens when the remote commit equals the local one, is already contained in
   the local checkout, or is the commit in `deploy-state/bad`.
2. A checkout with uncommitted changes is not deployed (`live checkout has uncommitted changes`).
3. If there is no `last-good` yet, the running commit becomes it when the hub answers on it.
4. A data snapshot is written to `<base>/snapshots/data-<time>-<commit>.tar.gz` (owner-only, the last 10 kept). It
   holds the same data files `vr-data pack` (and its legacy shim `deploy/pack-data.sh`) packs: accounts, chat, board, notes, rules, keys, profiles and so
   on (the full list is in the script). A failed snapshot is logged and the deploy goes on.
5. `git merge --ff-only origin/<branch>`. Anything but a fast-forward stops the deploy.
6. `node --check` on every `bridge/*.js`. A syntax error resets to the old commit and marks the new one bad.
7. `bridge/.restart` is written and `deploy-state/pending` records the deploy. The next runs verify it (step 1).

The hub's data is never touched: it is gitignored, and neither a fast-forward nor a hard reset deletes ignored files.

## What runs the hub, and the fallback chain

`deploy/viberoller-hub.service` (as tracked in the repo) starts `node run.js --no-tunnel` and keeps the `vr-run`
start line as a comment, to be switched on deliberately. `deploy/viberoller-dev-hub.service` already starts
`native/dist/x86_64-unknown-linux-gnu/vr-run --root <app>/bridge --port 7778 --builds <dist>`. Which one the live
server runs right now is not verified here; `/api/status` shows `supervised` and `serving`.

`vr-run` (`native/crates/vr-run/src/main.rs`) checks `/api/status` every 10 seconds. Three crashes within a minute, or
three missed health checks in a row, mark a build bad. It then starts the previous good build (`rust-fallback-1`),
then the one before (`rust-fallback-2`). Only when every kept Rust build fails does the frozen JavaScript hub
(`bridge/server.js`) take the port alone (`javascript-fallback`). It writes `bridge/.fell-back` and a team chat note in
`bridge/.announce/`, and tries the newest build again after `--retry-after` seconds (default 600), then hourly. The
JavaScript fallback is described in [[VibeRoller - docs - js-fallback-hub]].

So there are two independent safety nets:

- the auto-deploy rolls back the **checkout** (and its build) when a new commit does not come up;
- `vr-run` falls back to an older **build** when the running build crashes or hangs.

## Graceful restarts

A graceful restart is a file: `bridge/.restart` with a timestamp. The hub restarts itself on the same address as soon
as no reply is in progress, and nobody is signed out. The auto-deploy, `native/build.sh` via the deploy chain,
`setup-dev.sh pair`, `setup-headroom.sh` and `setup-cache-proxy.sh` all request restarts this way.
`node bridge/restart.js` does the same by hand. Its `--hard` and `--stop` modes close the hub window and relaunch
`start.bat` / `start.sh` (legacy shims of `vr-run start`); they are meant for a hub on a PC, not for the systemd service.
On a PC, `vr-run start | stop | status | autostart` is the launcher (`native/crates/vr-run/src/launch.rs`).

The restart rule: a hub restart or go-live happens at a quiet moment (`/api/status` says `busy: false`, no shared Work
session) and is **announced in the team chat first** (`LAWS.md`, "Going live never cuts anyone off" and "Finish the
whole job ... go live once"). The live hub is never restarted to try something; changes are tried in the regression
suite's scratch hubs (`node bridge/test/regress.js --no-prod`, normal and `--rust-hub`; the tiers and the gates are in
`bridge/test/README.md`).

## The nightly tests

`deploy/nightly-tests.sh` runs at 03:17 every night (systemd user timer `viberoller-nightly-tests.timer`) as the hub's
account. It resets a scratch checkout (`/srv/apps/VibeRoller/nightly-tests/repo`) to Forgejo's `develop` and runs
`node bridge/test/gate.js --full` there: the whole regression suite in both modes at once (not the archive) and
`cargo test` for every crate. Then it builds vr-hub / vr-host the way a release is built (without the test-only hooks
of the cargo feature `test-hooks`) and runs the smoke tier against that build in Rust mode, so the shipped build is
exercised too. It never touches the live or dev checkout, their data or their hubs: the suite starts its own
throw-away hubs on ports of its own.

- **The result goes to the team chat:** the script leaves a note in the live checkout's `bridge/.announce/`, and the
  hub posts it as VibeRoller within 10 seconds: "Nightly tests on develop <commit> (<version>): all green", or the
  parts that failed and the first failures. `nightly-tests/last.json` keeps the last result (date, commit, version,
  ok, summary) for the go-live (runbook d).
- **Logs:** `nightly-tests/logs/<date>/` (the suite's log per mode, cargo's, the release build's and its smoke run,
  the traces and a refreshed impact map); the last 14 nights are kept. `nightly-tests/nightly.log` has one line per
  night. When the refreshed impact map differs from develop's, the chat line says so: commit
  `logs/<date>/impact-map.json` as `bridge/test/impact-map.json`.
- **By hand:** `sh deploy/nightly-tests.sh /srv/apps/VibeRoller/app` (one run at a time: a second start while one runs
  does nothing).
- **Install** (once, as the hub's account; `BASE=/srv/apps/VibeRoller`):

      sed "s#__BASE__#$BASE#g" deploy/viberoller-nightly-tests.service > ~/.config/systemd/user/viberoller-nightly-tests.service
      cp deploy/viberoller-nightly-tests.timer ~/.config/systemd/user/
      systemctl --user daemon-reload && systemctl --user enable --now viberoller-nightly-tests.timer
      systemctl --user list-timers viberoller-nightly-tests

## The dev hub

`deploy/setup-dev.sh` (no root, safe to run again) sets it up:

1. clones `develop` from live's origin into `/srv/apps/VibeRoller/dev/app`;
2. copies live's data once (marker `dev/.seeded`), leaving out sign-in sessions, device unlocks and AI-host sessions;
3. writes the dev `bridge/config.local.json` from live's: port 7778, `rustHub.backPort` 7781, `instance: "dev"`,
   its own `publicUrl` and `allowedOrigins`, an empty `aiNodes`, and `hubRepo` pointing at the live checkout (so the
   shared worktrees are the same on both hubs). An existing `sync` or `devAllow` setting is kept;
4. copies live's native builds to start with;
5. refuses to start unless develop's `vr-hub` source knows `"instance"`, then builds develop's own native programs,
   runs `deploy/trial.sh`, marks and puts the build in service, enables `viberoller-dev-hub.service` and the dev
   auto-deploy timer, waits for `127.0.0.1:7778/api/status`, and records the commit as `dev/deploy-state/last-good`.

`sh deploy/setup-dev.sh pair` writes a bridge secret (`/srv/apps/VibeRoller/sync.secret`, mode 600) and a `sync`
setting into both hubs' `config.local.json`, then asks both for a graceful restart. After that the bridge keeps the
two copies of the data in step both ways (`LAWS.md`, dev hub law). `--no-start` installs without starting.

### Jobs that run on live only

`Instance` in `native/crates/vr-hub/src/modules/mod.rs` reads config `instance`. On the dev hub these background jobs
are off unless config `devAllow` names them (`"*"` turns all on): `mirror` (Forgejo board mirror), `triggers` (Hyper
Workflow triggers), `agents` (Unity and chat agents), `gateway` (PGM product requests and registrations),
`hostUpdates` (AI host updates), `sweep` (board archive sweep) and `docs` (wiki push, scaffolding and repo mirroring).
The dev hub logs which are off at start, and `node bridge/worktree.js dev` lists them under "off on dev".

AI hosts connect to live; the dev hub borrows them over the bridge (`LAWS.md`, dev hub law).

### Dev-only helper services

| Service | Installed by | What it does |
|---|---|---|
| `viberoller-dev-headroom.service` | `deploy/setup-headroom.sh` | Headroom context-compression proxy on 127.0.0.1 (default port 7787), upstream the dev hub's `/llm-relay`; the dev hub's config `headroom.url` points at it. Telemetry off, offline model hub. |
| `viberoller-dev-cache-proxy.service` | `deploy/setup-cache-proxy.sh` (or `… dev`) | `jcodepgm proxy serve` on 127.0.0.1 (default port 7789), passing the dev hub's OpenRouter calls through with a cache ledger and a 15-minute keep-warm; the dev hub's `openrouter.baseUrl` points at it. Log `dev/cache-proxy/proxy.log`, status `/__proxy/status`. |

Both scripts take `off` to stop the service and remove the setting again, and both ask the dev hub for a graceful
restart.

### The live hub's cache proxy (5.91.0, T-460)

`sh deploy/setup-cache-proxy.sh live` installs the same proxy for the live hub as `viberoller-cache-proxy.service`
(default port 7786, the same unit template `deploy/viberoller-cache-proxy.service`), and points live's
`openrouter.baseUrl` at it: every OpenRouter call of live (its own, `/v1`, a Work run's `/or-relay`, the Jcode PGM
Server's) then gets the cache ledger and keep-warm, including the calls of people a key is shared with. It uses live's
`tools/jcodepgm/jcodepgm`, logs to `cache-proxy/proxy.log` under the live base, and asks live for a graceful restart, so
run it at a quiet moment and announce it first. `sh deploy/setup-cache-proxy.sh live off` sends live straight to
OpenRouter again.

**Since 5.98.0 the cache hit machinery is the jcode / OpenRouter side only** (Sponge, 2026-12-13: it was running on the
Claude subscription and eating Gee's windows): a Claude Code run (`work-claude`, `host-claude`, Unity's `claude-cli`)
writes no `cache-ledger.jsonl` row (its `window-ledger.jsonl` readings stay: one line per change, no tokens, and the
fit they feed runs only in the analysis view), and the cache view (`/api/cache-stats`) leaves
the Claude rows it already holds out. An admin sees them for the one-off analysis with `claude=1` (the page's "Claude
Code rows (analysis only)" tick), and config `cache.recordClaude: true` starts recording them again. The proxy's
keep-warm never ran on a subscription login (`--keep-warm-subscription` is off by default), and the hub's own keep-warm
budget is 100 pings a day (was 500) so it stays a short-pause saving, not a background loop across the team. Reinstall
the unit (`sh deploy/setup-cache-proxy.sh [dev|live]`) for a changed `ExecStart` to take effect.

## Settings: `deploy/config.local.example.json`

`deploy/setup-server.sh` writes `bridge/config.local.json` from this file, with a fresh node secret. It is laid over
`bridge/config.json` key by key (nested objects one level deep). It is gitignored. The keys:

| Key | Meaning |
|---|---|
| `port` | the hub's local port (7777) |
| `tunnel` | `false`: no tunnel on the server |
| `publicUrl` | the address people use |
| `behindProxy` | the hub sits behind nginx |
| `allowedOrigins` | the other names the page may be opened under |
| `worktreeRoot` | where VibeRoller worktrees live (`/srv/apps/sharedwork/VibeRoller`) |
| `projectsRoot` | the shared projects area (`/srv/apps/sharedwork`) |
| `forgejoUrl` | the Forgejo address |
| `hubClaude` | `false`: the server has no Claude login of its own |
| `defaultProvider` | the default AI (an AI host, `host:<user>`) |
| `hostGroup` | the people that host serves |
| `hubRepoUrl` | the hub repo's clone address |
| `projectsGitBase` | the git base for the projects area |
| `aiNodes` | legacy engines-only node secrets (placeholder in the example; never commit a real one) |
| `allowedTools` | the tools a Work run may use on the server (includes `Bash`) |
| `work.maxConcurrentSubagents` | how many `Agent` subagents one Work run's Claude Code may have running at once: 5 by default (Claude Code's own is 20), `0` keeps Claude Code's own |
| `assistant.via` | `node`: the assistant runs through the AI node |

The dev hub adds `instance`, `rustHub.backPort`, `sync`, `devAllow`, and optionally `headroom` and `openrouter.baseUrl`
(see above). `bridge/worktree.js` also reads `devBase` and `devPort` when set.

## nginx

nginx terminates TLS and forwards to the hub on 127.0.0.1. `deploy/nginx-portal.conf` serves `portal.unityailab.com`
and `portal.git.unityailab.com`. `deploy/nginx-viberoller.conf` serves the plain name and reuses the portal file's
Connection map, so install both together. `deploy/nginx-dev-portal.conf` serves the dev name on port 7778, with its own
map and limit-zone names because nginx refuses a name defined twice. The files contain per-address rate limits for
sign-ins and requests, a connection limit, WebSocket upgrade and unbuffered streaming, HSTS, and the block on
`/internal/`. Installing them is a root step; copies wait in `/srv/apps/VibeRoller/deploy-ready/`, and the steps are
at the top of each file.

## Optional: the Forgejo Actions deploy

`.forgejo/workflows/deploy.yml` is an alternative for a server where the timer cannot run. It is off unless the repo
variable `VIBEROLLER_DEPLOY` is `on` (`deploy/README.md`).
