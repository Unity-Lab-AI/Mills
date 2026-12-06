---
type: doc
kind: architecture
title: "VibeRoller - Architecture"
project: VibeRoller
status: draft
source: [native/crates/vr-hub/src/main.rs, native/crates/vr-hub/src/front.rs, native/crates/vr-hub/src/modules/mod.rs, bridge/server.js, bridge/run.js, native/crates/vr-run/src/main.rs, native/crates/NAMES.md, deploy/autodeploy.sh]
commit: a5dc002
owner: sponge
tags: [type/doc, project/viberoller, kind/architecture]
---
# VibeRoller - Architecture

This page is the big picture: which programs make up VibeRoller, who answers a request, and how the pieces fall back
on each other. Details live on the linked pages. Everything here is read from the code at commit `a5dc002`; where a
statement could not be checked against the code it says so.

## The parts at a glance

| Part | Where | What it is |
|---|---|---|
| Rust hub | `native/crates/vr-hub` | The hub: one HTTP server for every account, the page, the APIs, the AI host link |
| JavaScript hub | `bridge/server.js` | The older hub, frozen; the last fallback (see [[VibeRoller - docs - js-fallback-hub]]) |
| Supervisors | `native/crates/vr-run`, `bridge/run.js` | Start the hub(s), restart them, fall back to an older build |
| The page | `web/` | The browser app, served by whichever hub answers |
| AI hosts | `native/crates/vr-host`, `bridge/ai-node.js` | Machines that lend their AI to the hub over `/node/*` |
| Desktop app | `native/crates/vr-desktop` | Tauri window around the hub's page, plus a local Tools window |
| PGM libraries | `native/crates/pgm-*-internal` | Reusable Rust libraries the programs are built on |

## The Rust hub (vr-hub)

`native/crates/vr-hub/src/main.rs` parses the command line and starts one Tokio runtime. Its modes:

- `vr-hub --port <front> --back <port> --root <bridge folder>`: in front of the JavaScript hub.
- `vr-hub --port <front> --alone --root <bridge folder>`: no JavaScript hub behind it (FR6, 5.6.0).
- `--selftest`, `--version`, and `--modules` (prints the module names it answers, from `modules::native_modules()`).

It always listens on `127.0.0.1` (`front::serve` in `native/crates/vr-hub/src/front.rs`); nginx or a tunnel brings
outside traffic to that port. A port already taken ends it with exit code 2; a requested restart ends it with exit
code 75 (`modules::site::restart_when_asked`), which the supervisors read as "start again on the new code".

### How a request is handled (front.rs)

1. `guarded` wraps every request: a panic inside one request answers that request 500 and is logged; the hub goes on.
   Every answer gets an `x-request-id`, and on the dev hub an `x-robots-tag: noindex, nofollow`.
2. `handle` sends `/pgm` and `/pgm/*` (the Jcode PGM Server) straight to `modules::pgm::forward`, streamed.
3. Other requests are read in full (up to 32 MB, `MAX_BODY`). A browser `Origin` that is not allowed gets 403
   (`Hub::allowed_origin`: config `allowedOrigins`, the machine's own addresses, config `publicUrl`). The key-based APIs
   (`/v1`, `/node/`, `/llm/`, `/internal/`, the MCP connector paths) skip that origin check.
4. `modules::route` (`native/crates/vr-hub/src/modules/mod.rs`) decides: `Answer` (a module answered), `SignedIn`
   (a sign-in succeeded), `Pass` (let it through, perhaps with extra headers such as `x-vr-user`) or `No`.
5. Not answered here: alone, an `/api/` path without a sign-in is 401 and anything else 404. With a JavaScript hub
   behind, the request is proxied there (`Backend::proxy`, with the shared secret header `x-vr-front-secret`); a
   caller's own `x-vr-user` and `x-vr-front-*` headers are stripped first.
6. Every answer carries `x-vr-by` (`rust` or `node`: who answered) and `x-vr-front` (the vr-hub version). `/api/`
   answers carry `x-vr-version`, always the Rust hub's build, so a page is not offered a different build by an older
   JavaScript hub behind it.

The server kit itself (request reading, CORS, hardening, the reverse proxy) is `pgm-net-internal`'s
(`pgm_net_internal::http`), see [[pgm-libs - docs - pgm-net-internal]].

### Modules

Each file under `native/crates/vr-hub/src/modules/` owns its routes and its data files (`modules/mod.rs` header). The
module list for the supervisors is `native_modules()`: `auth`, `board`, `notes`, `files`, `aihosts`, `work`, `api`,
`chat`, `unity`, `hyperwork`. Many more files exist (docs, knowledge, rules, forgejo, sync, gateway, re, connectors,
machines, storyboard (T-461: `/api/storyboard/*` over the session's worktree), ...). `modules::start_background` starts the background jobs (among them the Forgejo poll, the files sweep, the AI hosts state push, the board archive
sweep, the knowledge index, the notes watch and the docs watch). The
per-module reference is [[VibeRoller - docs - hub-modules]].

### Live hub and dev hub inside the code

`modules::Instance` (in `modules/mod.rs`) reads config `"instance": "dev"`. On the dev hub the jobs in `DEV_JOBS`
(`mirror`, `triggers`, `agents`, `gateway`, `hostUpdates`, `sweep`, `docs`) are off unless config `devAllow` names
them, so a job does not run twice on two hubs that share data.

## The page (web/)

The page is plain files in `web/` (`index.html`, `app.js`, one script per screen such as `board.js`, `docs.js`,
`hyperwork.js`). The Rust hub serves it from `modules/site.rs`: any GET that is not `/api/` maps to `web/<path>`
(`index.html` for `/`), confined to `web/`, with the hub's values filled into `index.html`. The JavaScript hub serves
the same folder (`WEB_DIR` in `bridge/server.js`). The page always talks to the hub that served it.

## The JavaScript hub and the fallback chain

`bridge/server.js` was the whole hub before the Rust one. Today it is frozen and kept as the last resort
(`LAWS.md`, "The JavaScript hub stays as the last fallback"). Full detail, including what still works on it, is on
[[VibeRoller - docs - js-fallback-hub]]. In short:

- **vr-run** (`native/crates/vr-run/src/main.rs`) runs the kept Rust builds under `native/dist/<target>/<commit>/`.
  Order of service (`decide`, `serving_label`): the newest build (`rust`), then the previous good builds
  (`rust-fallback-1`, `rust-fallback-2`), and only when all of them fail, the JavaScript hub alone
  (`javascript-fallback`). A build is "bad" after 3 crashes within a minute or 3 missed health checks in a row
  (GET `/api/status` every 10 s, 5 s timeout by default).
- **run.js** (`bridge/run.js`), the older JavaScript supervisor, starts vr-hub in front and `server.js` behind it.
  If vr-hub is missing, or stops 3 times within a minute, or exits 2, the JavaScript hub takes the front port back.
- **Builds**: `native/build.sh` stages a build; `deploy/trial.sh` tries it on a side port against a copy of the data;
  `native/mark-good.sh` adds it to `native/dist/<target>/good`; `native/use-build.sh` puts it in service;
  `native/keep-builds.sh` keeps the current build plus the 2 newest good ones and deletes the rest.
- **Deploys**: `deploy/autodeploy.sh` (a systemd timer, every minute) fast-forwards the checkout, asks for a graceful
  restart (`bridge/.restart`) and rolls back to the last good commit, with its kept build, if the hub does not answer
  `/api/status` with the new commit within 2 minutes.

Which supervisor a machine uses: on a PC the launcher `vr-run start` (T-455) runs the supervisor itself when
`native/dist/<target>/current` exists, else `node run.js`; the legacy shim `bridge/start.sh` calls it, or runs its
frozen launcher where vr-run is not built. The dev hub's unit (`deploy/viberoller-dev-hub.service`) runs vr-run. The
live unit template in the repo (`deploy/viberoller-hub.service`) still has `node run.js --no-tunnel` with the vr-run
line commented out; whether the live server's installed unit was switched is not visible in the repo (not verified).
Deploy steps are on [[VibeRoller - docs - deploy]] and [[VibeRoller - deploy - README]].

## AI hosts and the /node/* link

An AI host is a machine that lends its AI (a Claude Code login, API keys, local models, Unity's engines) to the hub,
so no personal login sits on the server (README, "AI hosts"). Two implementations share the same folder and
`ai-node.json`:

- `bridge/ai-node.js`, the JavaScript host.
- `native/crates/vr-host`, the native host and its control app (`vr-host run`, `doctor`, `install`, `mcp pc|board|team`,
  `machine ...`; see the header of `native/crates/vr-host/src/main.rs`).

The host connects out to the hub over HTTPS and long-polls for jobs on `/node/*`. On the Rust hub, `/node/*` is
handled in `modules::route` by `hub.mods.ai.route`; `/node/job/<id>/internal/{pc-tool,board,team}` carries a Work
run's tool calls with the job's own token; `/node/update` is refused on the dev hub (`hostUpdates`). The protocol is
described on [[VibeRoller - docs - ai-host-protocol]].

## Dev hub and live hub

`LAWS.md` ("Dev hub law") and `deploy/setup-dev.sh` describe two hubs on one server:

- **live**: Forgejo's `main`, port 7777.
- **dev**: Forgejo's `develop`, port 7778, its own base folder, config `"instance": "dev"`, its own back port
  (`setup-dev.sh` sets `rustHub.backPort` to 7781).

Each has its own checkout, data copy, unit and auto-deploy (`deploy/viberoller-dev-autodeploy.service` runs the same
`deploy/autodeploy.sh` with `VR_DEPLOY_BRANCH=develop` and `VR_INSTANCE=dev`). `setup-dev.sh pair` switches on the
data bridge between them, which is `modules/sync.rs` on top of `pgm-sync-internal` (routes `/__sync/*`, this machine
only, shared secret). The plan behind it is the team note `plans/dev-hub.md`, which is not in this repo.

## Forgejo

The repos live on Forgejo (README: `git.unityailab.com`). Two pieces talk to it:

- People's personal Forgejo tokens and the board-to-issues mirror. In the Rust hub this is
  `native/crates/vr-hub/src/modules/forgejo.rs`, which re-exports `pgm_collab_internal::forgejo`; the Forgejo poll is
  started in `modules::start_background` (live only, job `mirror`). The JavaScript version is `bridge/forgejo.js`; behind
  the Rust hub `server.js` turns its mirror off when the Rust hub owns the board (`mirror: !FRONT_MODS.has('board')`).
- `bridge/fj.js`, the Forgejo CLI that Work runs use, signed in as the person.

## The vault and the docs wiki

`native/crates/vr-hub/src/modules/docs.rs` serves each project's wiki in the PsyGraphMedia-Vault
(`Projects/<P>/docs/`) on `/api/docs/*` and as the `docs_*` agent tools. Each hub works in its own vault clone
(`<hub root>/vault`, cloned from config `docs.remote` or the shared checkout's origin; config `vaultDir` overrides).
The live hub pushes each change; the dev hub commits locally only (job `docs`). Scaffolding and mirroring repo docs
run on the live hub for the projects in config `docs.projects` (default VibeRoller). The vault logic is
`pgm_collab_internal::{vault, docs}`. The knowledge lookup (`modules/knowledge.rs`, on `pgm-rag-internal`) indexes the
Rules store, the team notes and the vault. The JavaScript hub has no docs routes.

## The data folder

The hub's root is `bridge/` (`ROOT` in `bridge/common.js`; `--root` for vr-hub), and the larger data folders sit one
level up in the checkout (`Chat`, `Board`, `Notes`, `Rules`, `Archive`, `Avatars`, `Images`, `Api`). All of it is
gitignored, and a deploy never touches it; `deploy/autodeploy.sh` lists the files it snapshots before each deploy.
Both hubs read the shared files; `LAWS.md` requires a shared file to only gain fields. File-by-file reference:
[[VibeRoller - docs - data-files]].

## native/crates layout

`native/Cargo.toml` is one workspace. Two kinds of crate (`native/crates/NAMES.md`):

- `pgm-*-internal`: the PGM libraries, reusable in any project and unaware of VibeRoller's hub. Examples:
  `pgm-core-internal` (errors, crypto, JSON files, the security log), `pgm-net-internal` (HTTP kit, reverse proxy, host
  link), `pgm-identity-internal` (accounts, sessions), `pgm-collab-internal` (board, notes, Forgejo, vault, docs),
  `pgm-ai-internal` (AI hosts, Work runs, providers), `pgm-sync-internal`, `pgm-rag-internal`, the workflow crates.
  Dependency order per NAMES.md: Core, then Platform and Net, then Identity, Collab, Dist, then HCom and AI. They are
  also kept in their own repository, pgm-libs; see e.g. [[pgm-libs - docs - pgm-core-internal]].
- `vr-*`: the VibeRoller programs: `vr-hub` (the hub), `vr-run` (the supervisor), `vr-host` (the AI host),
  `vr-desktop` (the desktop app), and `vr-core`, the old shared crate, which now only re-exports from the PGM libraries.

## The desktop app (vr-desktop)

`native/crates/vr-desktop/src/main.rs` is a Tauri app with two windows. "main" shows the hub's own page and may ask the
app only for harmless things (version, notifications, unread count, opening the Tools window, the AI host switch).
"tools" is the app's own built-in page: local projects folder, terminal, build runner, git with Forgejo sign-in, a
local API proxy, the AI host switch, updates, and linking the computer as a machine. Updates are signed with
VibeRoller's release key (`update.rs`). `native/smoke-desktop.sh` exists for a smoke test (not read in detail).

## See also

- [[VibeRoller - docs - js-fallback-hub]]: the JavaScript hub and the fallback chain in detail
- [[VibeRoller - docs - hub-modules]], [[VibeRoller - docs - ai-host-protocol]], [[VibeRoller - docs - data-files]]
- [[VibeRoller - docs - deploy]], [[VibeRoller - docs - runbooks]]
- [[VibeRoller - README]], [[VibeRoller - LAWS]], [[VibeRoller - native - README]]
