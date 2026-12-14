---
type: doc
kind: architecture
title: "VibeRoller - Rust hub modules"
project: VibeRoller
status: draft
source: [native/crates/vr-hub/src/modules/mod.rs, native/crates/vr-hub/src/main.rs]
commit: a5dc002
owner: sponge
tags: [type/doc, project/viberoller, kind/architecture]
---
# VibeRoller - Rust hub modules

This page describes the Rust hub (`native/crates/vr-hub`): how a request gets to a module, what each module file in
`native/crates/vr-hub/src/modules/` does, and which PGM library holds the real work. The big picture is in
[[VibeRoller - docs - architecture]]; the JavaScript hub behind it is in [[VibeRoller - docs - js-fallback-hub]]; the
data files named here are listed in [[VibeRoller - docs - data-files]]; the AI host link is in
[[VibeRoller - docs - ai-host-protocol]]. See also [[VibeRoller - README]] and [[VibeRoller - native - README]].

A generated Reference page (auto-documentation, board T-424) is planned: it will list modules, routes, tools and config
keys from the code. Its spec (T-433) is not written yet. This page is the prose around that future page; it does not
try to be a full route table. When the two disagree, the code wins.

## main.rs: the program

`native/crates/vr-hub/src/main.rs` is the entry point.

- Flags: `--selftest`, `--version`, `--modules` (prints `modules::native_modules()`, which `bridge/run.js` passes to the
  JavaScript hub so it leaves those modules alone), `--root <bridge folder>`, `--port <front>`, `--back <port>` (the
  JavaScript hub on 127.0.0.1) or `--alone` (no JavaScript hub; whatever has no module answers 404).
- It loads config with `modules::Config::load(&root)` (that is `pgm_core_internal::config::Config`: `bridge/config.json`
  overlaid with `bridge/config.local.json`), builds a tokio runtime, makes `front::Hub::new` and runs `front::serve` on
  127.0.0.1.
- On exit it calls `pgm_core_internal::store::global().shutdown()` so the write buffer reaches disk (T-331).
- `VERSION` is `VR_VERSION` at build time, else the crate version.

## front.rs: the front server

`native/crates/vr-hub/src/front.rs` is one HTTP/1.1 server. The server kit (request reading, JSON answers, CORS,
hardening headers, the reverse proxy `Backend`) comes from `pgm_net_internal::http`.

- `struct Hub` is the shared state every module sees: `root` (the bridge folder), `cfg`, `mods: modules::Modules`, the
  optional `backend` (the JavaScript hub) and a weak self pointer (`me()`, `me_hub()`) for library work that outlives a
  call.
- `Hub::new` starts the structured log (`pgm_core_internal::obs::init`, `bridge/logs/hub-YYYY-MM-DD.jsonl`), notes the
  start in the security log (`modules::audit::started`), builds `Modules::new`, and sets up the backend with the
  header `x-vr-front-secret`.
- `Hub::allows(job)` and `Hub::is_dev()` ask `Modules.instance` (live or dev hub, see below).
- `serve` accepts connections, starts `modules::start_background`, and stops on a signal (exit 0) or when
  `modules::site::restart_when_asked` returns (exit 75, so `bridge/run.js` starts both hubs again).
- `guarded` wraps each request: a panic answers that request 500 and is logged; every answer gets an `x-request-id`,
  request counts and timings go to `pgm_core_internal::obs`; the dev hub adds `x-robots-tag: noindex, nofollow`.
- `handle` does, in order: `/pgm` and `/pgm/*` go to `modules::pgm::forward` before the body is read; the body is read
  with a 32 MB cap (`MAX_BODY`); the origin check (`Hub::allowed_origin`, config `allowedOrigins` and `publicUrl`)
  except for MCP, internal and key-based APIs; then `modules::route`. Its result is one of `Routed::Answer`,
  `Routed::Pass(headers)`, `Routed::SignedIn {..}` or `Routed::No`.
- What no module answered is proxied to the JavaScript hub with the extra headers (for example `x-vr-user`); a caller's
  own `x-vr-front-*` and `x-vr-user` headers are stripped. The answer header `x-vr-by` says `rust` or `node`. For
  `/api/` answers, `x-vr-version` is always this hub's build (`hub.mods.build`).
- For a few paths (`modules::wants_after`) the JavaScript hub's answer is read whole and passed to `modules::after`
  (for example `/api/check` gets the Work fields, `/api/admin/accounts` gets lock and sign-in fields).
- `front::internal` is how a module asks the JavaScript hub (`/internal/front/...` with the front secret).

## modules/mod.rs: registration, routing, shared state

`native/crates/vr-hub/src/modules/mod.rs` declares every module (`pub mod ...`; `traits` is private) and holds the
glue.

### The shared state: `Modules`

`struct Modules` holds one value per module, built once in `Modules::new(root, cfg)`: `auth`, `board`, `mirror`
(Forgejo), `notes`, `rules`, `knowledge`, `docs`, `files`, `ai` (AI hosts), `native` (native releases), `work`, `api`
(openai), `chat`, `unity`, `unity_room`, `build`, `downloads`, `releases`, `install`, `gateway`, `re`, `mcp`
(connectors), `hyperwork`, `instance`, `sync` (a `OnceLock`, set only when config `sync` names a peer), `pgm`, plus the
`front_secret` (env `VR_FRONT_SECRET` when 32+ characters, else random) and `mills` (the folder above `bridge/`, where
`Board/`, `Notes/`, `Rules/`, `Chat/` and so on live).

Helpers on it: `public_url`, `name_of` (nickname from `state.json` prefs, else the display name), `has`, `board_op`
(a board operation, then the outbound Forgejo mirror when `instance.allows("mirror")`).

### Live or dev: `Instance`

`Instance::from_cfg` reads config `instance` (`"dev"` makes the dev hub) and `devAllow`. On the dev hub the jobs in
`DEV_JOBS` (`mirror`, `triggers`, `agents`, `gateway`, `hostUpdates`, `sweep`, `docs`) are off unless `devAllow` names
them (or `"*"`). On the live hub everything runs. See [[VibeRoller - docs - deploy]].

### Routing: `route`

`pub async fn route(hub, r) -> Routed` is the route table. In order:

1. `/__vr-test/panic` (only in a build with the cargo feature `test-hooks`, the regression suite's, and with env
   `VR_TEST_HOOKS=1`; a release build has no such route).
2. A linked machine's bearer token may only reach `machine_token_may` paths (`/api/machine/poll`, `reply`, `unlink`,
   `/api/machine/transfer/*`); anything else is 403.
3. `connectors::early` (MCP endpoints, OAuth, linked-computer poll).
4. `/__vr-front` (who answers, version, module list), `/__sync/*` (`sync::route`), `/__pgm/*` (`pgm::api`).
5. `/__front/*`: the JavaScript hub asking (checked by `from_front`: loopback and the front secret). Sub-paths:
   `board/tool`, `notes/tool`, `files/attach`, `files/gone`, `files/all-gone`, `files/work-message`, `ai/*`
   (`ai_serve`), `chat/*` (`chat::front`).
6. AI host and run tools: `/node/job/<id>/internal/{pc-tool,board,team}` and `/internal/{pc-tool,board,team}` (a Work
   run's MCP relay, checked by `work.job_caller` / `work.relay_auth`; `team_or_work` sends `hyperwork_*` team tools to
   `hyperwork::tool`).
7. `/internal/gateway/*` (`gateway::route`, live only), `/p/*` (`gateway::serve`), `/llm/*`, `/llm-relay/*`,
   `/or-relay/*` (work), `/hooks/hyperwork/<id>`, `/internal/hyperwork/event`, `/internal/assistant-tool` (Unity),
   `/v1*` (`openai::v1`), `/node/*` (`ai.route`; `/node/update*` is refused on the dev hub).
8. `/metrics` (Prometheus text, loopback only), `/install/*` (`install::public`).
9. Not `/api/`: a GET goes to `site::page`, anything else passes through.
10. `/api/status` (`site::status`); while `bridge/.maintenance` exists most POSTs answer 503 ("moved").
11. Sign-in: `/api/login` (`auth.login`), `/api/device/start|poll`, `/api/app-signin/check|exchange`; then
    `downloads::gone`, the session user (`auth.session_user`), `/api/releases/file?ticket=`, a 401 for download routes
    without a session, `/api/logout`, `/api/admin/audit`, device approve / deny / list / revoke,
    `/api/app-signin/authorize`, `machines::route`.
12. `/api/board*` (`board_http`), `/api/notes*` (`notes_http`), `/api/rules*`, `/api/knowledge/*`, `/api/docs/*`,
    file routes (`files_http`: `/api/room/file*`, `/api/work/file*`, `/api/library*`).
13. Signed in with an account, tried in this order: `hyperwork::route`, `storyboard::route` (T-461), `agents::route`, `work::route`,
    `openai::openrouter_async`, `openai::route`, `/api/admin/room/clear`, `chat::route`, `unity_routes::route`,
    `/api/check`, `siteadmin::route`, `/api/version`, `profile::route`, `admin::route`, `re::route`,
    `connectors::route`, `gateway::admin`, `downloads::route`, `releases::route`, `install::route`,
    `/api/admin/unity-tools`.
14. `/api/hosts/status`, `/api/hosts/control`, `/api/hosts/{new,rename,remove,share,scope,config}`,
    `/api/admin/metrics`, `/api/admin/trace`, `/api/admin/{password,unlock,allow-device,signout}`.
15. Anything else: `Routed::Pass` with `x-vr-notes-ver` and `x-vr-user`, to the JavaScript hub.

Admin checks use `siteadmin::need(hub, user, perm)` with permissions from `pgm_identity_internal::siteroles`
(`MANAGE_HUB`, `MANAGE_AI`, `VIEW_HEALTH`, `MANAGE_ACCOUNTS`).

### Background jobs: `start_background`

`start_background` starts each loop with `forever(name, f)`, which restarts a loop 5 s after a panic. It runs: the
Forgejo poll (when `mirror` is allowed), the hourly files sweep, the AI hosts watch and the state push to the
JavaScript hub (`push_ai_state`, `/internal/front/hosts-state`), `work::start`, `hyperwork::start`, `chat::start`,
`unity_brain::start`, `re::start`, `connectors::start`, `sync::start`, the board archive sweep (config
`board.archiveAfterHours` 48, `board.deleteAfterDays` 30, `board.sweepSeconds` 600; only when `sweep` is allowed), the
offline handoffs (`offline_handoffs`, after `board.offlineGraceSeconds` 120), the knowledge index refresh (every 30 s),
the notes watch, `docs::start` and the docs watch.

### Automatic handoffs

`run_left_claims`, `session_handoff` and `offline_handoffs` write board handoff notes (T-266, T-375) through
`board.auto_handoff`. `uncommitted` counts `git status --porcelain` lines for the state line.

### Other functions

`board_presence` / `board_op_presence` add `holder`, `assigneeStatus` and `people` to board answers (T-262).
`ai_serve` serves the AI hosts to a second hub (the JavaScript hub on `/__front/ai/*`, the dev hub on `/__sync/ai/*`):
`state`, `fetch`, `work`, `cancel`, `pc-tool`. `native_modules()` returns `auth, board, notes, files, aihosts, work,
api, chat, unity, hyperwork`.

## traits.rs: what the libraries need from the hub

`native/crates/vr-hub/src/modules/traits.rs` implements two library traits on `front::Hub`, so the libraries never
know the hub:

- `pgm_hcom_internal::chat::ChatHost`: the chat and files objects, accounts, `name_of`, root and config, Work shares and
  usage, the notes and docs versions, AI host status, `agent_called` (the chat's agent answers only when `agents` is
  allowed), who is working and where, and the task someone holds (`board.held_by`).
- `pgm_ai_internal::hub::AiHub`: config, root, `mills_dir`, `public_url`, the AI hosts, Work, API, Unity objects,
  accounts and admins, `work_message`, `board_tool`, `run_left_claims`, `session_handoff`, `notes_tool`, `team_tool`,
  `rules_tool` (with a security log entry for `rules_propose`), `rules_prompt`, `knowledge_tool`, `docs_tool` (run on
  a blocking thread), `knowledge_for_turn`, `re_tool`, `machines_of`, `pgm_server`, chat helpers for the agent
  (`agent_say`, `agent_blocks`, `note_agent_run` and others), `internal` and `push_ai_state`.

`NAMES.md` says why: HCom and AI do not use each other; what one needs from the other goes through the hub.

## The module files

Each section: where the logic is, what it serves, and the data it touches when the code says so. "Re-export" means the
file is `pub use <crate>::<module>::*` and nothing more.

### admin
`modules/admin.rs`, the hub's own code. Routes: `/api/admin/accounts`, `/api/admin/create`, `/api/admin/delete`
(the profile moves to `bridge/profiles-deleted/`), `/api/admin/set-admin`, `/api/admin/stop`, `/api/admin/restart`
(writes `bridge/.restart`), and "My Forgejo": `/api/forgejo/me|connect|disconnect` (tokens in
`bridge/forgejo-users.json`, Forgejo address from `bridge/forgejo.json`). `accounts_changed` tells the JavaScript hub
(`/internal/front/accounts-changed`).

### agents
`modules/agents.rs`: entry point only; the logic is `pgm_ai_internal::agents` (agent to agent, T-296). Routes
`/api/agents/*` (in the library: `send`, `reply`, `inbox`, `threads`, `read`, `list`, `settings`, `held`, `reopen`,
`stop`). Storage per the library header: `<profile>/agents/settings.json`, `<profile>/agents/threads/`,
`Chat/agent-audit.ndjson`.

### ai_hosts
Re-export of `pgm_ai_internal::ai_hosts`: machines that lend their AI by connecting out. Routes `/node/hello`, `poll`,
`reply`, `stream`, `events`, `status`, `update*` (through `ai.route` in `mod.rs`). Files per the library:
`bridge/ai-hosts.json`, `bridge/ai-host-sessions.json`. Details: [[VibeRoller - docs - ai-host-protocol]].

### audit
`modules/audit.rs`, the hub's side of the security log (the hash chain is `pgm_core_internal::audit`). File
`bridge/security/audit.jsonl`. `started` records a start, `watched` / `actor` / `note` record chosen fields of
admin and other sensitive requests (never a password, token or key), `route` serves `GET /api/admin/audit`.

### auth
`modules/auth.rs`: a thin wrapper `Auth` around `pgm_identity_internal::Auth` (sign-in with scrypt, device locks,
sessions in `bridge/front-sessions.json`, devices). Adds config `defaultUsername`, `behindProxy`,
`appSignin.codeSeconds`, and the "moved" refusal in `login`. Re-exports `hash_password`, `new_password`, `token_key`,
`Account` and others.

### board
Re-export of `pgm_collab_internal::board`. File `Board/board.json` (next to `bridge/`). Routes via `board_http` in
`mod.rs`: `GET /api/board` (a long poll with `wait=1&ver=N`) and the operations named by `board::route_op`
(`/api/board/create`, `update`, `move`, `claim`, `release`, `complete`, `delete`, `task`, `new`, `archive`,
`archive-done`, `archived`, `restore`).

### chat
`modules/chat.rs`: entry points (`route`, `start`, `front`); the logic is `pgm_hcom_internal::chat` (end-to-end
encrypted messages, presence, calls, servers). Routes in the library include `/api/room/*`, `/api/guilds*`,
`/api/presence*`, `/api/call/*`, `/api/coview/*`. Files per the library: `Chat/messages.jsonl`, `keys.json`,
`seen.json`, `guilds.json`, `agent-key.json`.

### connectors
`modules/connectors.rs`, the hub's own code (MCP connectors, T-412). Answers MCP at `/mcp/<id>`, OAuth at
`/mcp-oauth/*`, the computer link at `/mcp-link/*`, metadata under `/.well-known/`, and the page's `/api/mcp/*`.
`server` connectors run in a container through `pgm_sandbox_internal`. Store: `Mcp/connectors.json` (secrets kept only
as hashes).

### docs
`modules/docs.rs`: routes, tools and jobs of the docs wiki (T-423) over `pgm_collab_internal::vault` and
`pgm_collab_internal::docs`. Routes `/api/docs/projects`, `tree`, `read`, `history`, `version`, `search`, `changes`,
and POST `write`, `move`, `delete`, `restore`, `pickup`. Works in the hub's own vault clone (`<hub root>/vault`, or
config `vaultDir`); only the live hub pushes and runs scaffold and mirror (`docs` job).

### downloads
`modules/downloads.rs`: the Download panel. Routes `GET /api/downloads`, `/api/downloads/<id>.zip`, `/api/native`,
`/api/native/file`; `/api/pub/*` answers 410 (`gone`). Reads `native/dist/<target>/`; zips with
`pgm_dist_internal::zip`.

### downloads_text
`modules/downloads_text.rs`: the READMEs and launcher texts put in download zips (`app_readme`, `host_readme`). No
routes.

### files
Re-export of `pgm_hcom_internal::files`: chat attachments (ciphertext, `Chat/files/<id>`), Work uploads
(`<profile>/uploads-index.json`) and the Files library. Routes via `files_http` in `mod.rs`; the JavaScript hub uses
`/__front/files/*`.

### forgejo
Re-export of `pgm_collab_internal::forgejo`: the board and Forgejo issues mirror (config file `bridge/forgejo.json`).
Polled by the "Forgejo poll" background job; outbound changes through `Modules::board_op`.

### gateway
`modules/gateway.rs`, the hub's own code (PGM Gateway). Product requests at `/internal/gateway/*`, signed with
`pgm_net_internal::product`; products served at `/p/<id>/`; admin routes `/api/admin/gateway/products` and
`/products/remove`. Files `bridge/gateway/products.json`, `bridge/gateway/<id>.secret`,
`bridge/gateway/links/<id>.json`. Off on the dev hub unless `gateway` is allowed.

### guilds
Re-export of `pgm_hcom_internal::guilds`: servers, channels and groups (`Chat/guilds.json`). Used by the chat; `mod.rs`
calls `guilds.drop_user` when an account is deleted.

### hyperwork
`modules/hyperwork.rs`: Hyper Workflows on the hub over `pgm_workflow_engine_internal::service::Service`. Routes
`/api/hyperwork/*` (handled by the service), `/internal/gateway/hyperwork/*` (`via_gateway`),
`POST /hooks/hyperwork/<id>` (webhooks), `POST /internal/hyperwork/event` (config `hyperworkEventSecret`). Team tools
`hyperwork_list` / `hyperwork_run` (`tool`). `HubDir` implements `Directory`, `HubHost` implements `WorkflowHost`.
Data: `Hyperwork/`. Timers run only when `triggers` is allowed.

### storyboard
`modules/storyboard.rs` (T-461): PGM Storyboard on the hub over `pgm_storyboard_internal::Service`, mounted per request on
the Work session's worktree (`?session=` / body `session`, resolved by `sessions::resolve` + `Work::session_wt`; never a
path from the request). Routes `/api/storyboard/*`: the library's own (`boards`, `boards/new|delete|rename`, `board`,
`board/apply|propose|accept|reject`, `board/watch` on a blocking thread, `file`, `files`, `breakdown`, `search`,
`outline`, `export/workflow|markdown`), plus `GET tools` (the tool set) and `POST ask` (the person's AI through
`openai::answer_for`, the library's prompt and parser; the commands are only dry-run, the answer carries `by` =
`<harness>:<model>@<provider>`; `noAi` when the person has no AI). Any signed-in account, outside the team too. The Work
tools `storyboard_*` are dispatched in `pgm-ai-internal` `work.rs` (`tool_inner`) to the library's `call_tool` on the
run's session worktree, `by` = the run's model (`Work::storyboard_by`). Data: `<worktree>/.storyboard/<name>.board.json`
(the worktree's, not the hub's).

### install
`modules/install.rs`: one-command installs. `POST /api/install/code` (signed in, a single-use code kept as a hash in
memory) and the public `/install/<code>.sh|.ps1`, `/install/<code>/file`, `/install/file`, `/install/<code>/done`,
`/install/done`. Script templates are `install/*.tmpl` in this crate.

### knowledge
`modules/knowledge.rs`: the knowledge lookup (T-398) over `pgm_rag_internal`. Indexes the Rules store, the team notes
(`Notes/`) and the vault (config `vaultDir`, default under `<projectsRoot>/PsyGraphMedia-Vault/_repo`, or the hub's
own docs clone). Routes `GET /api/knowledge/search`, `/api/knowledge/read`; tools `knowledge_search` /
`knowledge_read`; `for_turn` adds matches to each Work turn.

### machines
`modules/machines.rs`: linked machines (T-309). The machine's own calls `POST /api/machine/poll`, `reply`, `unlink`,
`transfer/*`; owner routes `/api/machines*`; the admin's `/api/machines/count`; `/api/device/peek`, `/api/transfers*`.
Records are `pgm_identity_internal::devices`; jobs and transfers use `pgm_ai_internal::ai_hosts` and
`pgm_ai_internal::machine_transfer`.

### native_releases
Re-export of `pgm_dist_internal::releases`: signed manifests of `native/dist/<target>/`, the release key in
`bridge/release-key.json`. Used by downloads and by `/node/update` in `ai.route`.

### notes
Re-export of `pgm_collab_internal::notes`: markdown in `Notes/` (who saved last: `Notes/.index.json`). Routes via
`notes_http` in `mod.rs`: `GET /api/notes`, `/api/notes/read`, `/api/notes/search`, POST `write`, `delete`, `move`,
`folder`.

### openai
`modules/openai.rs`: entry points; the logic is `pgm_ai_internal::openai`, `openrouter`, `openrouter_catalog` and
`openrouter_team`. `/v1/*` (OpenAI- and Anthropic-compatible API with per-person keys) and, signed in, `/api/apikey*`,
`/api/providers*`, `/api/openrouter/*`, `/api/hosts`.

### perms
Re-export of `pgm_hcom_internal::perms`: the chat servers' permission model. No routes of its own.

### pgm
`modules/pgm.rs`: the Jcode PGM Server next to the hub (T-376). `/pgm/*` is forwarded to config `pgmServer.url`
(streamed, needs a sign-in except `GET /pgm/info`); `/__pgm/*` is the server asking the hub (`whoami`, `models`,
`route`, `charge`, `sessions/report`; secret `bridge/pgm-server.secret`). `check_field` adds `pgmServer` to
`/api/check`.

### profile
`modules/profile.rs`: profiles and settings. Routes `/api/profile`, `/api/prefs`, `/api/profile/avatar`,
`/api/profile/avatar/remove`. Writes `<profile>/state.json` (`profile`, `prefs`) and `Avatars/<username>.<ext>`.

### re
`modules/re.rs`: RE containers (T-303) over `pgm_sandbox_internal::Manager`. Routes `/api/re/list`, `status`, `skill`,
`tools`, `start`, `exec`, `stop`, `call`, `put`, `get`; agent tools through `AiHub::re_tool`. Config `re`; exchange
folder default `Re/`. `start` reconciles running copies and ticks every 30 s.

### releases
`modules/releases.rs`: the team's product releases from Forgejo (T-250). Routes `GET /api/releases`,
`/api/releases/file`, `/api/releases/latest`, `/api/releases/ticket`, and the one-time link
`/api/releases/file?ticket=` (`by_ticket`). Config `releases`; the Forgejo token comes from env `VR_FORGEJO_TOKEN`,
`forgejo.json` or the person's own, and stays in the hub.

### rules
`modules/rules.rs`: rules and knowledge (T-396) over `pgm_collab_internal::rules`, store `Rules/` (first filled from
`LAWS.md` and `CLAUDE.md`, see `Modules::new`). Routes `/api/rules`, `read`, `proposals`, `export`, `prompt`, and POST
`save`, `remove`, `revert`, `reorder`, `propose`, `decide`, `import-memory`. Editors: config `rulesEditors` plus admins
(`is_editor`). Changes go to the security log.

### site
`modules/site.rs`: the page itself. `page` serves `web/` (index.html with this hub's values, a CSP with hashes of
inline scripts, a DEV band on the dev hub), `status` (`/api/status`), `check` (`/api/check`), `Build` (the build name
from `pgm_dist_internal::version`), and `restart_when_asked` (watches `bridge/.restart`, ends the hub with 75 when
nobody is busy and `MILLS_SUPERVISED` is set).

### siteadmin
`modules/siteadmin.rs`: Site admin and AI Admin (T-379) over `pgm_identity_internal::siteroles`. Routes
`/api/admin/roles`, `roles/assign`, `roles/save`, `roles/delete`, `/api/admin/site-settings`, `/api/admin/ai`,
`/api/admin/ai/default` (writes `defaultProvider` into `bridge/config.local.json`). `need` and `may_act` are the
permission checks other routes use.

### sync
`modules/sync.rs`: the data bridge between the live and dev hub (T-324) over `pgm_sync_internal`. The hub's `Kind`
adapters: board tasks, activity, boards, notes, chat messages, keys, seen, accounts, device locks, avatars, Work
archive, site, rules. Routes `/__sync/*` (gated: this machine, shared secret) and `/__sync/ai/*` (lending AI hosts,
config `sync.shareAi`). Config `sync: { peer, secretFile, name }`; its own files in `bridge/sync/`.

### traits
See the traits.rs section above.

### unity, unity_brain, unity_routes, unity_time, unity_web
Unity, the assistant, all in `pgm_ai_internal`:
- `unity.rs`: re-export of `pgm_ai_internal::unity` (per account `<profile>/assistant.json` and `<profile>/unity.json`).
- `unity_brain.rs`: re-export plus `start`, which calls `pgm_ai_internal::unity_brain::start` with the hub as `AiHub`.
- `unity_routes.rs`: entry points `route` (`/api/assistant/*`), `internal` (`/internal/assistant-tool`) and
  `signed_in` (the greeting after a sign-in, called by `front::handle`).
- `unity_time.rs`, `unity_web.rs`: re-exports (clock and calculator; web tools).

### usage
Re-export of `pgm_ai_internal::usage`: 5-hour / 7-day windows per Claude account, state in `bridge/usage.json`.
`Modules::new` builds it first and backfills the cache ledger from Work journals in a thread (T-400). Since 5.98.0 the
cache ledger and the cache view are the Jcode PGM / OpenRouter side only: a Claude Code run writes no row and old Claude
rows are shown only with `?claude=1` (config `cache.recordClaude` records them again).

### work
`modules/work.rs`: entry points (`route`, `tool_for`, `llm`, `llm_relay`, `or_relay`, `start`); the logic is
`pgm_ai_internal::work`. Routes in the library include `/api/chat`, `/api/stop`, `/api/pc-result`, `/api/model`,
`/api/projects*`, `/api/usage`, `/api/work/*`, `/api/archive/*`, `/api/activity*`. Per person `<profile>/work.json`.

### worktree
Re-export of `pgm_collab_internal::worktree`: projects (`<projects root>/<project>/_repo`) and one worktree per person.
Used by Work and by docs.

## The libraries it uses

The hub's `native/crates/vr-hub/Cargo.toml` depends on twelve `pgm-*-internal` crates and on `vr-core` (VibeRoller's
older shared crate, which per `NAMES.md` now only re-exports from these). `native/crates/NAMES.md` lists every library
with its short name, full name and what it holds, and the order in which they may use each other.

The crates in `native/crates/` are the truth: the pgm-libs repository mirrors them, and its `scripts/mirrors.txt` says
"VibeRoller is the truth: it is what runs" and lists the crates kept identical (checked by
`scripts/check-mirrors.sh`). `pgm-rag-internal` is not in that list: it exists only in VibeRoller.

- **pgm-core-internal** (`native/crates/pgm-core-internal/src/lib.rs`): the basics. The hub takes `config::Config`,
  the security log (`audit`), logs and metrics (`obs`), the write buffer (`store`), `crypto`, `json`, `fs`, `time` and
  `now_ms`. [[pgm-libs - docs - pgm-core-internal]]
- **pgm-platform-internal** (`native/crates/pgm-platform-internal/src/lib.rs`): processes, folders, services. Listed
  in the hub's Cargo.toml, but no file in `vr-hub/src` names it; `pgm-ai-internal` depends on it.
  [[pgm-libs - docs - pgm-platform-internal]]
- **pgm-net-internal** (`native/crates/pgm-net-internal/src/lib.rs`): the HTTP server kit and reverse proxy used by
  `front.rs` (`http`), the product link of the gateway (`product`), linked-machine types (`machine`, `compat`).
  [[pgm-libs - docs - pgm-net-internal]]
- **pgm-identity-internal** (`native/crates/pgm-identity-internal/src/lib.rs`): accounts, passwords, sessions, device
  locks, devices and linked machines, site roles (`siteroles`); wrapped by `auth.rs`, used by `machines.rs` and
  `siteadmin.rs`. [[pgm-libs - docs - pgm-identity-internal]]
- **pgm-collab-internal** (`native/crates/pgm-collab-internal/src/lib.rs`): board, notes, worktree, Forgejo mirror,
  rules store, vault and docs wiki layout. [[pgm-libs - docs - pgm-collab-internal]]
- **pgm-rag-internal** (`native/crates/pgm-rag-internal/src/lib.rs`): the lookup index without a language model
  (BM25F, typos, LSA, link graph), used by `knowledge.rs`. VibeRoller only; no pgm-libs page.
- **pgm-dist-internal** (`native/crates/pgm-dist-internal/src/lib.rs`): signed releases (`releases`), download zips
  (`zip`), the build name (`version`). [[pgm-libs - docs - pgm-dist-internal]]
- **pgm-hcom-internal** (`native/crates/pgm-hcom-internal/src/lib.rs`): the chat with end-to-end encryption, servers,
  permissions, files; its `ChatHost` trait is implemented in `traits.rs`. [[pgm-libs - docs - pgm-hcom-internal]]
- **pgm-ai-internal** (`native/crates/pgm-ai-internal/src/lib.rs`): AI hosts, the dev hub's borrowing (`ai_peer`),
  usage, the `/v1` API, OpenRouter, Work runs, agents, Unity; its `AiHub` trait is implemented in `traits.rs`.
  [[pgm-libs - docs - pgm-ai-internal]]
- **pgm-sandbox-internal** (`native/crates/pgm-sandbox-internal/src/lib.rs`): throw-away containers (`Manager`, `Cli`
  for Podman or Docker), used by `re.rs` and `connectors.rs`. [[pgm-libs - docs - pgm-sandbox-internal]]
- **pgm-sync-internal** (`native/crates/pgm-sync-internal/src/lib.rs`): the two-copy sync engine, journal and wire
  protocol; the hub's data plugs in as `Kind` adapters in `sync.rs`. [[pgm-libs - docs - pgm-sync-internal]]
- **pgm-workflow-engine-internal** (`native/crates/pgm-workflow-engine-internal/src/lib.rs`): the Hyper Workflows
  engine and its `service`; `hyperwork.rs` gives it `Directory` and `WorkflowHost`.
  [[pgm-libs - docs - pgm-workflow-engine-internal]]

Other crates in `native/crates/` (`pgm-context-internal`, `pgm-plan-internal`, `pgm-orchestrator-internal`,
`pgm-workflow-internal`, `pgm-workflow-command-internal`) are not direct dependencies of the hub; `NAMES.md` says how
they reach it through the others (for example AI uses Context, WorkflowEngine uses Workflow and Orchestrator).

## Related

- How to run, update and recover the hub: [[VibeRoller - docs - runbooks]], [[VibeRoller - docs - deploy]].
- Every file named above, with its owner module: [[VibeRoller - docs - data-files]].
