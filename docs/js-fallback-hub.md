---
type: doc
kind: architecture
title: "VibeRoller - JavaScript fallback hub"
project: VibeRoller
status: draft
source: [bridge/server.js, bridge/run.js, native/crates/vr-run/src/main.rs, native/crates/vr-run/src/launch.rs, native/crates/vr-hub/src/front.rs, bridge/start.sh, bridge/test/js-fallback.js, bridge/test/regress.js, LAWS.md]
commit: a5dc002
owner: sponge
tags: [type/doc, project/viberoller, kind/architecture]
---
# VibeRoller - JavaScript fallback hub

`bridge/server.js` is the JavaScript hub: the whole VibeRoller hub before the Rust one (`native/crates/vr-hub`) took
over. It is now frozen and kept as the last resort. This page says how it is started, exactly when it serves, what it
shares with the Rust hub, and what does and does not work on it. The overall picture is on
[[VibeRoller - docs - architecture]].

## What it is

- One Node.js process, `http.createServer`, that serves every account (header of `bridge/server.js`). Its helpers are
  the other `bridge/*.js` files (`board.js`, `notes.js`, `guilds.js`, `calls.js`, `shares.js`, `archive.js`,
  `ai-nodes.js`, `forgejo.js`, `openai.js`, `assistant.js`, `work-state.js`, ...).
- Its version is tracked in `versions.json` (`"bridge/server.js": "4.3.6"` at this commit).
- The rule for it is in `LAWS.md`, "The JavaScript hub stays as the last fallback": *frozen, not removed*. New features
  are built in Rust and do not have to exist in JavaScript, but the JavaScript hub must keep booting and serving the
  basics (sign-in, chat, the board, Work with Claude, the AI host link) on every tree that ships, and must stay able to
  read every shared data file. It is never removed without Sponge's explicit word.
- `LAWS.md` (top) also says `LAWS.md` itself stays in the repo as what the JavaScript fallback hub gives its Work runs,
  since the Rust hub reads the laws from the Rules page.

## The three ways it can run

`server.js` decides its role from its environment (`bridge/server.js`, near `FRONT_SECRET` and `LISTEN_PORT`):

| Role | Environment | Port it listens on | Who checks sign-ins |
|---|---|---|---|
| Behind the Rust hub | `VR_BACK_PORT`, `VR_FRONT_SECRET` (32+ chars), `VR_FRONT_MODULES` | `VR_BACK_PORT` on 127.0.0.1 | the Rust hub (`X-VR-User`, trusted only with `X-VR-Front-Secret`) |
| Alone, last resort of vr-run | `MILLS_PORT`, `VR_SERVING=javascript-fallback` | `MILLS_PORT` | itself (Bearer tokens) |
| Alone, plain | none of the above | config `port` | itself |

It always binds `127.0.0.1`. Exit codes: 2 when the port is taken ("already running"), 75 for a requested restart,
0 on SIGINT / SIGTERM. A throw after start-up is logged and the process keeps serving; a throw during start-up exits 1
(`uncaughtException` handler at the end of `server.js`).

### Behind the Rust hub

When the Rust hub runs with `--back <port>`, it answers every request one of its modules claims and proxies the rest
to the JavaScript hub (`handle` in `native/crates/vr-hub/src/front.rs`, `Backend::proxy`). The JavaScript hub then:

- trusts the user named in `X-VR-User` only when `X-VR-Front-Secret` matches (`fromFront`, `sessionAccount`), and never
  reads a token itself;
- leaves the modules listed in `VR_FRONT_MODULES` alone (`FRONT_MODS`; for example `FILES_MOVED`, `CHAT_MOVED`,
  `WORK_MOVED`, the board mirror off when `board` is listed, `ai-nodes-front.js` instead of `ai-nodes.js` when
  `aihosts` is listed);
- asks the Rust hub over `/__front/*` with the shared secret when it needs one of those modules (`frontCall`).

The list comes from `vr-hub --modules` (`native_modules()` in `native/crates/vr-hub/src/modules/mod.rs`): `auth`,
`board`, `notes`, `files`, `aihosts`, `work`, `api`, `chat`, `unity`, `hyperwork`. Since 5.6.0 the CHANGELOG says only
`/api/logout` and `/api/admin/set-admin` were still answered by the JavaScript hub, and both moved to Rust then.

## How it is started

### By vr-run (the Rust supervisor)

`native/crates/vr-run/src/main.rs`, started by `vr-run start` on a PC when the checkout has kept builds
(`native/dist/<target>/current`; the legacy shim `bridge/start.sh` calls it), and by the dev hub's unit
`deploy/viberoller-dev-hub.service`:

- `Back::new` finds `bridge/server.js` and a Node.js (`VR_NODE`, else `node` on the PATH). Without both, there is no
  JavaScript fallback at all (`can_fallback`).
- Not alone: `Back::start` runs `node server.js --no-tunnel` behind the Rust build with `VR_BACK_PORT`,
  `VR_FRONT_SECRET`, `VR_FRONT_MODULES`, and `Back::keep` restarts it when it exits (75 at once, anything else after 5 s).
- Alone (`--alone`, or config `"rustHub": { "alone": true }` in `config.local.json` before `config.json`,
  `alone_in_config`): it is not run behind, but stays known as the last resort. The flag is read again whenever a
  build exits 75, so switching between the two is a config change and a graceful restart (R195).

### By run.js (the JavaScript supervisor)

`bridge/run.js` is what `vr-run start` runs when the checkout has no kept Rust builds (and what the legacy shim
`bridge/start.sh` still runs, frozen, where vr-run is not built), and what the repo's live unit template
`deploy/viberoller-hub.service` runs (`node run.js --no-tunnel`). It starts vr-hub in front and `server.js` behind
(`startFront`, `startApp`). It runs `server.js` alone, on config `port`, when:

- config `"rustHub": false` or `{ "enabled": false }`, or a profile argument is given;
- no `vr-hub` binary is found (`VR_HUB_BIN`, `native/dist/<target>/`, `native/target/release/`);
- vr-hub stops 3 times within a minute, or exits 2 (port taken): "the JavaScript hub takes port ... back by itself".

With `rustHub.alone` set, run.js never starts `server.js` and just restarts a failing vr-hub after 5 s.

### By hand

`node bridge/server.js` works for local use, without a tunnel or self-restart (it says so in its log).

## Exactly when it serves on its own (vr-run)

The order of service is a pure function, `decide` / `serving_label` in `native/crates/vr-run/src/main.rs`:

1. `rust`: the newest build (`native/dist/<target>/current`).
2. `rust-fallback-1`, `rust-fallback-2`: the good builds listed in `native/dist/<target>/good`, newest first.
3. `javascript-fallback`: only when every kept Rust build has failed, or none exists.

A Rust build counts as failed (`run_build`, `Outcome::Bad`) after 3 crashes within 60 s, after 3 missed health checks
in a row (GET `/api/status` on 127.0.0.1, every `--health-every` s, default 10, timeout `--health-timeout`, default 5),
or when it cannot be started. Each step down writes `bridge/.fell-back` (`{from, to, why, at}`) and a line in
`bridge/.announce/` for the team chat (`fell_back`).

When all Rust builds failed and the JavaScript hub can run:

- vr-run logs `SERVING javascript-fallback`, writes `bridge/.announce/js-alone-<time>.txt` ("The basics work (sign-in,
  chat, the board, Work with Claude, the AI host link); newer features need the Rust hub"), and starts
  `node server.js --no-tunnel` with `MILLS_PORT=<front port>` and `VR_SERVING=javascript-fallback` (`start_alone`).
- `/api/status`, asked from the machine itself, shows `serving: "javascript-fallback"`.
- A crash of the JavaScript hub restarts it after 5 s. Its exit 75 (a restart was asked for, so new code may be there)
  makes vr-run try the Rust builds again at once.
- Otherwise the Rust chain is tried again after `--retry-after` (default 600 s, capped at 600 the first time) and then
  hourly.

## Rollback of a deploy (not the same thing)

`deploy/autodeploy.sh` rolls back code, not the hub type. If the hub does not answer `/api/status` with the new commit
within 2 minutes of its restart (or does not answer at all within 3 runs), the checkout is reset to `last-good`, that
commit's kept Rust build is put back in service with `native/use-build.sh`, a restart is requested, and
`bridge/.rolled-back` holds the message. `server.js` posts that message to the chat when it starts (end of
`server.js`); the Rust hub has its own announcement path (not read in detail here). Builds reach `good` only after
`deploy/trial.sh` passed and `native/mark-good.sh` ran; `native/keep-builds.sh` always keeps the current plus 2 good
builds, which is what makes the Rust part of the chain two deep. See [[VibeRoller - docs - deploy]] and
[[VibeRoller - docs - runbooks]].

## What it shares with the Rust hub

- **The page.** It serves `web/` itself (`WEB_DIR`): `index.html` with `__MILLS_SERVED__` filled in and every script
  and stylesheet given `?v=<build>`, other files as they are. The page's newer screens are in `web/` too, but their APIs
  are not (next sections).
- **The config.** `bridge/config.json` overlaid with `bridge/config.local.json` (`loadProfile` in `bridge/common.js`;
  the Rust hub uses the same overlay, `pgm_core_internal::config::Config`).
- **The data files.** Accounts (`bridge/auth.json`, `bridge/profiles/`), chat (`Chat/`), the board, notes,
  `work.json`, `ai-hosts.json` and others. `LAWS.md` requires that a shared file only gains fields, so the JavaScript
  hub can still read it; Rust-only files are allowed. See [[VibeRoller - docs - data-files]].
- **The Work tool relay secret.** The Rust hub's `/internal/{pc-tool,board,team}` passes a request it does not
  recognise on, as the JavaScript hub's own shared secret "stays while it is the last fallback" (`modules/mod.rs`).

One difference to know: sign-in sessions. The Rust hub keeps them in `bridge/front-sessions.json`
(`pgm-identity-internal`, `sessions_file`), which it took over once from `hub-state.json`; `server.js` alone reads and
writes `bridge/hub-state.json`. By the code, sessions made on the Rust hub are therefore not known to the JavaScript
hub, so people would have to sign in again after a fall to `javascript-fallback` (not verified by a test).

## What still works on it

Checked by `bridge/test/js-fallback.js` (R192), which starts the real `server.js` alone the way vr-run does, in a
temporary copy with a fake Claude, and probes:

- `/api/status` (must say `serving: "javascript-fallback"` and a version) and the page (`/`);
- the sign-in gate (`/api/room/messages` without a token is 401) and sign-in (`/api/login`);
- the chat room (`/api/room/messages`);
- the board (`/api/board`);
- one Work run with Claude (`/api/chat`, streamed events from the fake Claude);
- the PC tools through the browser (a `pc_tool` event answered via `/api/pc-result`);
- no linked-machine features: `/api/machines` and `/api/machine/poll` must not answer 200;
- the AI host link (`/node/hello` with the right host secret is 200, a wrong one 401, and the answer has no `machine`
  field, so a desktop app stays a plain AI host against this hub).

Its route table also still has, by reading `server.js` (not all covered by a test): admin account management
(`/api/admin/*`), profiles and avatars, prefs, presence, servers / channels / groups (`guilds.route`), team notes
(`notes.route`), past sessions (`archive.route`), shared Work sessions and the Work queue (`shares.route`,
`workState.route`), calls (`calls.route`), providers, usage, the code library, Forgejo connect, the OpenAI-compatible
`/v1` API (`openai.handle`), Unity's assistant (`assistant.route`), and the `/llm/` relay.

## What does not work on it

Anything built after the freeze is the Rust hub's only. Unknown `/api/` paths answer 404 `Unknown endpoint` (end of
the request handler in `server.js`). Known gaps, from the code and the CHANGELOG:

- **The docs wiki**: no `/api/docs/*` in `server.js` (`native/crates/vr-hub/src/modules/docs.rs` only).
- **Knowledge lookup and the Rules page**: no `/api/knowledge/*` or `/api/rules*` in `server.js`.
- **Hyper Workflows**: `/api/hyperwork/*` answers 404 (CHANGELOG 5.5.0; R445 checked it until 5.90, the suite cleanup).
- **Agent-to-agent** (`/api/agents/*`): Rust only, 404 (CHANGELOG).
- **Reverse-engineering containers**: the `re_*` tools answer "not available on this hub" (CHANGELOG, `bridge/team.js`).
- **The prompt enhancer** (`POST /api/work/enhance`): Rust only (CHANGELOG).
- **Downloads and native releases**: `/api/downloads*`, `/api/native`, `/api/native/file` answer 503 "Downloads come
  from the Rust hub"; `/api/pub/*` answers 410.
- **The page's security log for admins** (R524: "the JavaScript hub has none") and the site roles routes
  (`bridge/test/regress.js`: "the JavaScript hub has none of these routes").
- **Linked machines** (`/api/machines`, `/api/machine/*`): absent, and R192 checks that they stay absent.
- Not in `server.js` by grep, so not served alone: device sign-in and device lists (`/api/device/*`, `/api/devices`),
  transfers (`/api/transfers`), app sign-in (`/api/app-signin/*`), releases, install
  codes, the PGM Gateway (`/internal/gateway/`, `/p/`), the data bridge (`/__sync/*`), the Jcode PGM Server (`/pgm`),
  MCP connectors, `/metrics`.
- **Dev-hub job switches**: `server.js` has no reference to config `instance` or `devAllow`, so the `Instance` rules
  of `modules/mod.rs` do not apply to it.

## The regression checks

- **R192** (`bridge/test/regress.js`, T-157): the fallback chain names itself in `/api/status` (`rust`,
  `rust-fallback-1`, `rust-fallback-2`, `javascript-fallback`, also with `--alone`), `keep-builds.sh` keeps two good
  builds, and `bridge/test/js-fallback.js` passes: the real JavaScript hub started alone boots and serves the basics.
  Runnable alone: `node bridge/test/js-fallback.js`. `LAWS.md` says it must stay green.
- **R177**: vr-run's fallback from a crashing or hanging build to the previous good one, and the JavaScript hub taking
  the port alone when every build is bad.
- **R195**: switching `rustHub.alone` on and off with a graceful restart.

## See also

[[VibeRoller - docs - architecture]], [[VibeRoller - docs - hub-modules]], [[VibeRoller - docs - data-files]],
[[VibeRoller - docs - deploy]], [[VibeRoller - docs - runbooks]], [[VibeRoller - LAWS]], [[VibeRoller - README]]
