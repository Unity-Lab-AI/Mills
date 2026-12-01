---
type: doc
kind: architecture
title: "VibeRoller - AI host protocol"
project: VibeRoller
status: draft
source: [native/crates/pgm-ai-internal/src/ai_hosts.rs, native/crates/pgm-net-internal/src/hostlink.rs, native/crates/pgm-ai-internal/src/host/runner.rs, native/crates/pgm-ai-internal/src/host/relay.rs, native/crates/pgm-ai-internal/src/host/claude_models.rs, native/crates/pgm-dist-internal/src/update.rs, bridge/ai-node.js, bridge/ai-nodes.js, bridge/host-relay.js]
commit: a5dc002
owner: sponge
tags: [type/doc, project/viberoller, kind/architecture]
---
# VibeRoller - AI host protocol

An AI host is a program on someone's machine that lends its AI to a hub: a Claude or ChatGPT login, local
OpenAI-compatible endpoints, Unity's engines, and (for its owner only) computer access. It connects out to the hub over
HTTPS and long-polls for jobs, so no port opens on the machine (`native/crates/pgm-net-internal/src/hostlink.rs`, module
comment). This page describes that link as the code implements it.

Related pages: [[VibeRoller - docs - architecture]], [[VibeRoller - docs - hub-modules]],
[[VibeRoller - docs - js-fallback-hub]], [[VibeRoller - docs - data-files]], [[VibeRoller - docs - deploy]],
[[pgm-libs - docs - pgm-ai-internal]], [[pgm-libs - docs - pgm-net-internal]], [[pgm-libs - docs - pgm-dist-internal]].

## The pieces

| Side | Native (Rust) | JavaScript |
|---|---|---|
| Hub | `native/crates/pgm-ai-internal/src/ai_hosts.rs` (`AiHosts::route`), wired in `native/crates/vr-hub/src/modules/mod.rs` | `bridge/ai-nodes.js` (`route`), frozen fallback |
| Host | `native/crates/vr-host` (binary) with its logic in `native/crates/pgm-ai-internal/src/host/` (`runner.rs`, `relay.rs`, `claude_models.rs`, `pin.rs`, `mcp.rs`) | `bridge/ai-node.js` with `bridge/host-relay.js` |
| Wire format | `native/crates/pgm-net-internal/src/hostlink.rs` (`HubLink`, `Hello`, `HelloAnswer`, `Job`, `HostKey`) | the same shapes, inline in `bridge/ai-node.js` |
| Control app | `vr-host` with no arguments (`native/crates/vr-host/src/main.rs`) | `bridge/vr-host.js` |

The module comment of `ai_hosts.rs` says it keeps "the same registry, the same protocol, the same sessions file" as
`bridge/ai-nodes.js`, "so a host cannot tell which hub it talks to". The native host says the same of itself in
`runner.rs`: it behaves like `bridge/ai-node.js` and differs only by its version and its extra cap `update-bin`.

When the Rust hub runs the AI hosts, the JavaScript hub does not use `bridge/ai-nodes.js`. It loads
`bridge/ai-nodes-front.js` instead, which asks the Rust hub for its state over `/__front/ai/state`
(`bridge/server.js`, the `aiNodes` line; `FRONT_MODS.has('aihosts')`). The Rust side builds that answer in
`AiHosts::snapshot`.

## Identity and authentication

- A host record has an id (a UUID), a secret and a nickname such as `silly-panda` (`AiHosts::create`,
  `AiHosts::new_nickname`). Records live in `bridge/ai-hosts.json`. The legacy config map `aiNodes` (name to secret)
  still counts as hosts, marked `legacy` (`AiHosts::new`).
- Every request carries `X-VR-Host` and `X-VR-Host-Token`, and the older names `X-VR-Node` and `X-VR-Node-Token`, plus
  `X-VR-Host-Version` (`HubLink::auth` in `hostlink.rs`).
- The hub checks the token against the record with a constant-time compare of sha256 digests (`AiHosts::who`,
  `same_secret`). An unknown host gets 401 "Unknown AI host." on every `/node/*` route.
- A person may make at most ten hosts (`AiHosts::create`). The downloadable host config is produced by
  `AiHosts::config_for`; it holds the host's token, and its own text tells the owner to keep the file private.

## The routes

The Rust hub sends every path starting with `/node/` to `AiHosts::route` (`vr-hub/src/modules/mod.rs`), except
`/node/job/...`, which is handled before it. `/node/*` paths are excluded from the browser CORS check
(`native/crates/vr-hub/src/front.rs`, `handle`).

| Method and path | What it does | Code |
|---|---|---|
| `POST /node/hello` | The host says what it offers and sends a nonce. The hub derives the session key and answers with its own nonce. | `AiHosts::route`, `HubLink::hello` |
| `GET /node/poll` | Long poll (25 s, `POLL_MS`): up to 8 jobs, the ids to cancel, and a heartbeat `beat`. | `AiHosts::route`, `HubLink::poll` |
| `POST /node/reply` | A job's whole answer: status, headers, base64 body. Not for Work jobs. | `HubLink::reply` |
| `POST /node/stream` | One piece of a streamed answer (`chunk`, `done`, `error`). A 404 tells the host to stop. | `HubLink::stream` |
| `POST /node/events` | A sealed batch of Work run events (`job`, `enc`). The answer may say `cancel: true`. | `HubLink::events` |
| `POST /node/status` | How the host is doing (cap `control`); kept for the owner's page. | `clean_status`, `HubLink::status` |
| `GET /node/update` | The signed manifest of the JavaScript host's files. | `AiHosts::host_files_manifest` |
| `GET /node/update/file/<name>` | One of those files; only names in `HOST_FILES`. | `AiHosts::route` |
| `GET /node/update/bin` | The signed manifest of the native `vr-host` release for `?app=vr-host&target=...`. | `pgm_dist_internal::releases::Releases::signed` |
| `GET /node/update/bin/file` | One file of that release (`&name=`). | `Releases::file` |
| `POST /node/job/<id>/internal/<tool>` | A Work run on the host calls the team tools (`pc-tool`, `board`, `team`) with the job's token. | `vr-hub/src/modules/mod.rs`, `AiHosts::job_for` |

On the dev hub, `/node/update*` answers 404 unless the instance allows `hostUpdates`: host updates come from the live
hub only (`vr-hub/src/modules/mod.rs`, comment "T-327"). After a successful hello the Rust hub pushes the new AI state
to everyone at once (`push_ai_state`).

## Hello

### What the host sends

The `Hello` struct in `hostlink.rs`, filled by `hello_body` in `runner.rs`:

- `nonce`: 16 random bytes as hex. The hub accepts 32 to 64 lowercase hex characters.
- `user`: the owner name from the host's settings.
- `providers`: a list of `OfferedProvider` with `id`, `kind`, `label`, `models`, `allowedUsers`, optional `max5h` and
  `max7d` (usage caps in percent), and optional `modelNames` (added in 5.87.0).
- `engines`: the names of Unity's engines it lends.
- `pc`: true when a `pc.folder` is set.
- `version`, `os` (`win32`, `darwin` or `linux`).
- `caps`: what it can do (see below).
- `sessionLimits`: optional Work session limits (T-286).

### What the hub keeps of it

`AiHosts::route` cleans every field before it keeps the hello:

- `caps`: at most 20 entries, each at most 20 characters of lowercase letters and dashes.
- `engines`: only `ollama`, `image`, `voice` and `speech` (`ENGINES`).
- `providers` (`AiHosts::clean_providers`): at most 20. The id must be lowercase letters, digits or dashes, up to 32
  characters. The kind must be one of `claude-cli`, `claude-relay`, `codex-relay`, `anthropic` or `openai`; `jcode` is
  kept only when the host announced `work-jcode`. At most 30 models, with `modelNames` kept only for models in that
  list. `max5h` and `max7d` default to 90.
- `user`: the account the hub registered the host to wins over the name the host sends.
- `pc`: kept only when the record has a registered owner. The comment says computer access goes only to the owner the
  hub registered, "never for a name a host says it belongs to".
- `version` and `os` are cut to 20 characters. `sessionLimits` goes through `clean_limits` (numbers 1 to 100).

When the hello has no `relay` cap, the hub probes each Claude provider once with a relay job to
`/v1/__viberoller_probe` (`AiHosts::probe_relays`). A 404 that says "does not lend" marks an older host whose Claude runs
Work on the host itself (kind `claude-cli-work` in `remote_kind`).

### What the hub answers

`id`, `nickname`, `user`, `serverNonce`, `kid` (key id), `pollMs`, `offlineMs`, `hubKey` and `hubKid` (the hub's
signing key, T-308), `machine: { v }` (`pgm_net_internal::compat::MACHINE_V`), `group` (config `hostGroup`) and
`update: { version, commit }` (`AiHosts::route`). The host side reads it as `HelloAnswer`, where every field has a
default.

### Caps

From `hostlink.rs`:

- `relay`: forwards login relays. `update`: updates its JavaScript files. `update-bin`: updates its own binary.
- `control` (`CAP_CONTROL`): takes control jobs (pause, resume, restart, update, logs, limits) and posts
  `/node/status`. The hub refuses control for a host without it with "This host is older than 5.13"
  (`check_control` in `ai_hosts.rs`).
- `signed-pc` (`CAP_SIGNED_PC`): verifies the hub's signed PC requests.
- `work-jcode` (`CAP_WORK_JCODE`): runs Work through Jcode PGM; added by `caps_for` only when such a provider exists
  and Work is allowed.
- `machine` (`pgm_net_internal::compat::CAP_MACHINE`) is defined but, per its comment, not part of `CAPS` yet.

The JavaScript host announces `['relay', 'update']` (`CAPS` in `bridge/ai-node.js`).

## The session key

Both sides derive the same key with HKDF-SHA256 from the host's secret, salted with the host nonce followed by the
server nonce, info `viberoller-ai-host-v1` (`HostKey::derive`). The key id is `vr-` plus the first 24 hex characters of
the key's sha256 (`HostKey::id`). The host compares the hub's `kid` with its own and refuses to go on when they differ
(`HubLink::hello`).

The key seals values with AES-256-GCM into `{ iv, ct }` (`HostKey::seal`, `HostKey::open`). It is used for:

- the Work job payload (`run_work_via`: the job carries only `id`, `kind: "work"` and `enc`);
- the Work event batches the host posts to `/node/events`.

Engine, provider and relay jobs travel as plain JSON inside TLS. The comment in `bridge/ai-nodes.js` gives the reason
for sealing Work traffic: "a reverse proxy in between never sees prompts or answers".

The hub keeps each host's hello and key in `bridge/ai-host-sessions.json` (`save_sessions`, `restore_sessions`), so a hub
restart does not force every host to say hello again.

## Jobs

A job is queued per host (at most 200, `MAX_QUEUE`) and wakes the host's waiting poll (`AiHosts::enqueue`). Kinds:

| Kind | `engine` field | Who sends it | Host side |
|---|---|---|---|
| `engine` | `ollama`, `image`, `voice`, `speech` | `engine_fetch`, `engine_fetch_on` | `relay_job`: the engine's local URL |
| `provider` | `provider:<id>` | `provider_fetch_for` | `relay_job`: the provider's OpenAI-compatible base URL |
| `provider` | `relay:<id>` | `login_fetch_for` | `relay::forward` (see below) |
| `pc` | `pc` | `pc_tool` | `machine_job`, tools `list`, `read`, `write`, `delete`, `mkdir` (`PC_TOOLS`) |
| `work` | (sealed) | `run_work_via` | `work::work_job`, only when the host allows Work |
| `control` | `control` | `AiHosts::control` | `control::control_job` |

`dispatch` in `runner.rs` refuses everything except control jobs with 503 while the owner paused the host from the hub.

Only listed answer headers pass back to callers: `content-type`, `request-id`, `retry-after`, `anthropic-ratelimit-*`,
`x-codex-*` and `openai-*` (`pick_headers`). A host's status code outside 100 to 599 becomes 502 (`host_status`). The
hub reads the `anthropic-ratelimit-unified-5h-*` and `-7d-*` headers into the provider's usage windows
(`note_headers`), and refuses a login relay with 429 once a fresh reading is over the host's cap (`cap_of`).

A Work run gets a fresh token and `mcpBase` = `<hubUrl>/node/job/<id>` in its sealed payload. The host's MCP servers
(`vr-host mcp pc|board|team`, `host/mcp.rs`) call `<bridge>/internal/<route>` with that token. The hub accepts a
`/node/job/<id>/internal/<tool>` call only when the token matches that job (`job_for`) and the account comes from the
hub's own records (`work.job_caller`).

## The relay and its allow-list

A login relay lets the hub's own Claude Code or Codex run on the server while only their model calls go to the host,
which adds its login (`host/relay.rs`, module comment). The token "never leaves this machine".

- Fixed targets (`relay_of`): `claude-relay` goes to `https://api.anthropic.com`, `codex-relay` to
  `https://chatgpt.com/backend-api/codex`. A provider's `baseUrl` overrides it; the comment says this is for tests.
- Allowed paths (`path_ok`): `/v1/messages` and `/v1/messages/count_tokens` for Claude, `/responses` and `/models` for
  Codex, each with an optional query of letters, digits and `_=&.-`. Anything else gets 403 "That address is not
  relayed." The JavaScript host uses the same rules as regular expressions (`RELAYS` in `bridge/host-relay.js`).
- Request headers that pass (`pass_req`): `content-type`, `accept`, `anthropic-version`, `anthropic-beta`,
  `openai-beta`, `session_id`, `originator`, `x-app` and `x-stainless-*`. The caller's own auth headers are dropped
  here, and the hub already strips `authorization`, `x-api-key`, `cookie` and a few others in `login_fetch_for`.
- Response headers that pass (`pass_res`): the same set as the hub's `pick_headers`.
- Before an expired login is used, the host lets the provider's own CLI refresh it in an empty sandbox folder
  (`refresh_login`), with the cheapest model it knows (`claude_models::refresh_model`). A 401 also triggers a refresh
  and one retry (`forward`).

Why so narrow: a host "shares its AI, never its computer" (`bridge/host-relay.js`, header comment). The probe in
`probe_relays` relies on this list: it asks for a path no host forwards, so a current host refuses it and nothing
leaves the machine.

Engine calls have their own guard: with `security.engineGuard` on, only GET and POST pass, and Ollama's managing paths
(`/api/delete`, `pull`, `push`, `create`, `copy`, `blobs`) are refused ("only use them") (`relay_job` in `runner.rs`).
`path_ok` there refuses paths with whitespace, `//` or `..`.

## Claude models by login (5.87.0)

`host/claude_models.rs` asks Anthropic's `GET /v1/models` with each Claude provider's own login, at each hello, and
again every 6 hours (`REFRESH_MS`), retrying a failure after 10 minutes (`RETRY_MS`).

- `parse` keeps models whose `lifecycle` is `active` or missing, in the answer's order (newest first).
- `merged` puts the learned models first, then any model the settings name that the list lacks, at most 30, and returns
  their display names. The host sends these as `models` and `modelNames`.
- When the list cannot be read, the settings' list stays.
- A change triggers a new hello at the first moment nothing is in flight (`pending_hello` and `idle_actions` in
  `runner.rs`).

On the hub, `AiHosts::discovered_claude` collects the models that came with a display name, and
`AiHosts::claude_models` merges them after the configured `models` list (`merge_claude_models`). This matches the
CHANGELOG 5.87.0 entry: the host asks "at start, every 6 hours, and at each hello", offers "the active models (never
deprecated or retired), newest first", and sends the names as `modelNames`, "add-only".

## Who may use a provider

The hub exposes a host provider as `h:<hostId>/<providerId>` (`prov_view_locked`). The owner may always use it. Others
need to be in the provider's sharing list; the hub's own `share` entry overrides the host's `allowedUsers`, and
`@group` means config `hostGroup` (`may_use_locked`, `allowed`). Per-person scopes limit models and uses (`work`, `api`,
`unity`); they are stored only on the hub, never sent to the host (`Scope`, `set_scope`, `scope_check`).

Unity's engines go only to hosts of the hub's own config or of a hub admin, because "Unity's engines see everyone's
prompts, voice and pictures" (`engine_hosts`).

## Signed PC requests

The hub signs each PC request for the machine's registered owner with its key in `bridge/hub-signing.key`
(`AiHosts::pc_tool`, `pgm_net_internal::machine::sign`). The host pins the first `hubKey` it hears in
`hub-signing-key.txt` in its folder (`host/pin.rs`, `PIN_FILE`) and then requires valid signatures. A different key later
is not taken. Per the comments in `pin.rs` and `pc_tool`, this is optional both ways: an older hub sends no key and an
older host ignores the header.

## Updates

### How a host learns of a new version

- The hello answer carries `update: { version, commit }`. When the commit is not empty, the host checks for an update
  5 seconds later (`hello` in `runner.rs`).
- Every poll answer carries `beat: { t, version, commit }` (`AiHosts::beat`). When the commit changes, the host checks
  15 seconds later (`main_loop`).
- A timer checks every `update.checkMinutes` (`background`, `update_check_ms`).
- The owner can ask from the hub (control action `update`) or locally with `vr-host update`, which drops an
  `update-now` file the host picks up (`single_instance`, `idle_actions`).

### How the native host installs it

`check_update` and `do_update` in `runner.rs`, with `pgm-dist-internal`:

1. Normally it waits for `update.quietMinutes` with nothing in flight. After 30 minutes of waiting, any moment with
   nothing in flight is enough (`UPDATE_MAX_WAIT_MS`, 5.87.0).
2. `GET /node/update/bin`. A non-2xx answer means an older hub; nothing happens.
3. `pgm_dist_internal::update::verify`: the manifest text must carry an Ed25519 `sig` by the release key built into the
   program (`RELEASE_PUBKEY`) and, for hosts, an `hmac` with the host's own secret, "so a host takes code only from the
   hub that knows its token" (`update.rs`, module comment).
4. Download the file, compare its sha256, run it once with `--selftest`, then `swap_in` (the running file becomes
   `<name>.old`).
5. Write a trial file and exit with code 3 so the supervisor restarts it. A new version that has not reached the hub in
   3 starts is rolled back (`trial_start`, `roll_back`). Reaching the hub confirms it (`update_confirmed`).

The JavaScript host does the same with `/node/update` and `/node/update/file/<name>`: the manifest is signed with
HMAC-SHA256 of the host's secret (`AiHosts::route`; `checkUpdate` in `bridge/ai-node.js`). Node.js itself is not
updated by the hub; see [[VibeRoller - deploy - node-upgrade]] (section "AI hosts (PCs)").

### Re-announce

A host says hello again, renewing the session key, when:

- the hub answers a poll with 428 (`x-vr-host-version` present) or 401 with `rehello: true` because it has no hello for
  it (`AiHosts::route`, `Poll::Rehello`);
- what it offers changes (providers, models, engines; `offered` and `ensure_brain` in `runner.rs`), at the first moment
  nothing is in flight;
- it restarted.

## Compatibility rules

The [[VibeRoller - LAWS]] "Compatibility law" (rule R-cc9b5f on the Rules page) says: "New protocol fields are
optional, unknown fields are ignored, and a capability is announced (a host's `caps`) before it is relied on." The code
follows it in these places:

- New hello fields are optional on both sides: `sessionLimits` and `modelNames` use `skip_serializing_if` in
  `hostlink.rs`, and every `HelloAnswer` field has `#[serde(default)]`.
- The hub keeps only fields it knows (`clean_status`, `clean_providers`).
- Caps gate new behaviour: `control`, `work-jcode`, `signed-pc`, `relay` (see Caps).
- An older hub that sends no `machine` object keeps a newer app an AI host (`compat::role_with`). The comment names the
  frozen JavaScript hub as such a hub.
- An older hub that has no `/node/update/bin` or `/node/status` just answers 404, and the host carries on
  (`do_update`; `HubLink::status` comment).

There is no hard version check that refuses a host. The hub records `version` and shows it; the only version-based
refusal found is the control message for hosts without the `control` cap.

## When a host disappears

From `ai_hosts.rs`:

- A host is online while a poll is waiting or it was seen within `aiNodeOfflineMs` (default 60 s), and not paused from
  the hub (`online_here`).
- A 5-second loop logs each host going OFFLINE or back (`watch`).
- Calls to an offline host fail at once with 503 "is offline right now" (`provider_fetch_for`, `login_fetch_for`,
  `run_work_via`). Without an engine host, Unity answers with `OFFLINE_TEXT`.
- A queued job nobody picks up within 40 s fails (`PICKUP_MS`). A relayed call with no answer in 5 minutes fails
  (`JOB_MS`). A Work run with no event for 10 minutes is given up (`IDLE_MS`). A caller who hangs up cancels its job (the
  `Gone` guard in `relay`).
- The host's session stays in `ai-host-sessions.json`, so when it comes back it keeps polling without a new hello.

On the host side, `main_loop` retries with a growing delay up to `reconnect.maxDelaySeconds`, and after a 401 it waits
60 seconds.

## The dev hub borrowing hosts (T-335)

The dev hub can borrow the live hub's connected hosts over the data bridge (`AiHosts::borrow_from`, `ai_peer.rs`).
Borrowed calls go to live with the account they are for, and live checks the scope again (`peer_fetch`, `scope_check`).
A job another hub borrowed is never answered by this hub's tools (`job_for`, the `via` field).

## Not verified

- The exact behaviour of the JavaScript host's Work runs (`workJob` in `bridge/ai-node.js`) beyond the protocol calls
  listed here was not read in full.
- Linked machine jobs (`machine_jobs.rs`, the `machine` cap) are out of scope here.
