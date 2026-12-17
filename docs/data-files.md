---
type: doc
kind: architecture
title: "VibeRoller - Data files"
project: VibeRoller
status: draft
source: [LAWS.md, .gitignore, native/crates/vr-data/src/main.rs, native/crates/pgm-dist-internal/src/datamove.rs, deploy/pack-data.sh, deploy/restore-data.sh, bridge/common.js, bridge/server.js, native/crates/pgm-identity-internal/src/lib.rs, native/crates/vr-hub/src/modules/mod.rs, native/crates/vr-hub/src/modules/sync.rs]
commit: a5dc002
owner: sponge
tags: [type/doc, project/viberoller, kind/architecture]
---
# VibeRoller - Data files

The hubs keep their data as plain files next to the code: JSON documents, JSON-lines journals, and folders of
markdown or per-item files. This page lists the shared data files, what each holds, who reads and writes it, and
whether the Rust hub and the frozen JavaScript fallback hub share it. It then states the add-only rule that keeps those
files readable by both.

Field names are described here, never values. Several of these files hold password hashes, tokens or keys; do not copy
their contents into notes, chats or docs.

Related pages: [[VibeRoller - docs - architecture]], [[VibeRoller - docs - hub-modules]],
[[VibeRoller - docs - js-fallback-hub]], [[VibeRoller - docs - ai-host-protocol]], [[VibeRoller - docs - deploy]],
[[VibeRoller - docs - runbooks]], [[VibeRoller - LAWS]].

## Where the data lives

Two roots, the same in both hubs:

- `<root>` is the `bridge/` folder. The JavaScript hub calls it `ROOT` (`bridge/common.js`); the Rust hub passes it as
  `root` to its modules.
- `<mills>` is the folder above it (the checkout root). The JavaScript hub calls it `MILLS_DIR` (`bridge/common.js`);
  the Rust hub sets `let mills = root.join("..")` in `native/crates/vr-hub/src/modules/mod.rs`.

Accounts are folders (`native/crates/pgm-identity-internal/src/lib.rs`, module comment): the default account is
`<root>` itself, and every other account is `<root>/profiles/<name>/` with a `config.json` or an `auth.json`. So a
per-account file such as `work.json` sits in `bridge/` for the default account and in `bridge/profiles/<name>/` for
everyone else.

## Hub-wide files in `bridge/`

| File | What it holds | Rust | JavaScript | Both hubs |
|---|---|---|---|---|
| `config.json` | The hub's settings (tracked in git). | `pgm-core-internal/src/config.rs` | `bridge/common.js`, `bridge/server.js` | yes |
| `config.local.json` | This machine's own settings, laid over `config.json` one level deep. Not in git. | `pgm-core-internal/src/config.rs` | `bridge/common.js` | yes |
| `hub-state.json` | The older sign-in sessions, kept by sha256 of the token (`bridge/server.js`, `HUB_STATE_FILE`). | read once to take them over (`pgm-identity-internal/src/lib.rs`) | `bridge/server.js` | yes |
| `front-sessions.json` | Rust sign-in sessions, 12 hours, sha256 of the token only. | `pgm-identity-internal/src/lib.rs` (`sessions_file`) | no | Rust only |
| `device-locks.json` | Which devices each account is locked to. | `pgm-identity-internal/src/lib.rs` (`locks_file`) | no | Rust only |
| `device-tokens.json` | Device-code sign-in tokens, sha256 only. Its comment says "the JavaScript hub never reads it". | `pgm-identity-internal/src/devices.rs` | no | Rust only |
| `site-roles.json`, `site-settings.json` | Custom site roles and site-wide settings (T-379). | `pgm-identity-internal/src/siteroles.rs` | no | Rust only |
| `api-keys.json` | Per person: key hash, prefix, created, expiry, call counts, provider, model. | `pgm-ai-internal/src/openai.rs` | no | Rust only |
| `providers.json` | AI providers people hooked up. Holds secrets (`bridge/providers.js` header). An OpenRouter key may carry `users` (5.91.0, T-460): the people it is shared with, their entries and caps (`openrouter_share.rs`); the JavaScript hub ignores the field. | `pgm-ai-internal/src/openai.rs`, `work.rs`, `openrouter_share.rs` | `bridge/providers.js` | yes |
| `project-access.json` | Who owns each project and who it is shared with (5.91.0, T-460): `{ projects: { <name>: { owner, members, changedAt } } }`. An account outside the team sees only its own and shared projects. | `pgm-ai-internal/src/project_access.rs` | no | Rust only |
| `usage.json` | Usage windows and per-person answer totals. | `pgm-ai-internal/src/usage.rs` | `bridge/usage.js` | yes; the Rust copy does not write it while the JavaScript hub runs Work (`persist` comment) |
| `cache-ledger.jsonl`, `client-ledger.jsonl`, `shape-ledger.jsonl`, `window-ledger.jsonl` | One line per answered request or turn, for the cache and usage views (T-400, T-446). Since 5.98.0 the cache files are jcode / OpenRouter only: a Claude Code run (`work-claude`, `host-claude`, `claude-cli`) writes no cache line, and the old Claude lines are shown only with `?claude=1` (config `cache.recordClaude` records them again). `window-ledger.jsonl` still takes every source's readings (T-448, 5.99.0: they weigh a window only in the analysis view). | `pgm-ai-internal/src/usage.rs` | no | Rust only ("the Rust hub's alone") |
| `openrouter-team.json`, `openrouter-team-ledger.jsonl` | OpenRouter key settings and a per-answer spend ledger (T-381, T-383). | `pgm-ai-internal/src/openrouter_team.rs` | no | Rust only |
| `ai-hosts.json` | The AI host registry: per host id, owner, nickname, secret, created, `share`, `scopes`. | `pgm-ai-internal/src/ai_hosts.rs` | `bridge/ai-nodes.js`, `bridge/ai-nodes-front.js` | yes |
| `ai-host-sessions.json` | Each host's last hello, session key and relay probe results, so a restart keeps sessions. | `ai_hosts.rs` (`save_sessions`) | `bridge/ai-nodes.js` | yes |
| `hub-signing.key` | The hub's signing key for PC requests to hosts, made once, owner-only (`ai_hosts.rs` comment). | `ai_hosts.rs`, `pgm-net-internal/src/machine/sign.rs` | no | Rust only |
| `release-key.json` | The key that signs native releases. | `pgm-dist-internal/src/releases.rs` | `bridge/native-releases.js` | yes |
| `forgejo.json` | The board to Forgejo mirror: `url`, `repo`, `board`, `pollMinutes`, an optional hub token, `since`. | `pgm-collab-internal/src/forgejo.rs`; also read by `vr-hub` `docs.rs` for the vault token | `bridge/forgejo.js` | yes |
| `forgejo-users.json` | Each person's own Forgejo token (My Forgejo). | `pgm-collab-internal/src/forgejo.rs` reads it | `bridge/forgejo.js` | yes |
| `server-owners.json` | Host-set owners and co-owners of the chat servers. | `pgm-hcom-internal/src/chat.rs` | `bridge/server.js` (`seedFile`) | yes |
| `tunnel.json` | The current public tunnel URL (`bridge/common.js`: "written by run.js"). | read by `pgm-ai-internal/src/openai.rs` | `bridge/common.js` | yes |
| `pgm-server.secret` | The secret shared with the Jcode PGM Server (T-376). | `vr-hub/src/modules/pgm.rs` | no | Rust only |
| `gateway/` | PGM Gateway products, their secrets and links (5.1.0). | `vr-hub/src/modules/gateway.rs` | no | Rust only |
| `transfers/` | The big-file transfer area for linked machines. | `pgm-ai-internal/src/machine_transfer.rs` | no | Rust only |
| `sync/` | The live and dev data bridge's own files (see below). | `pgm-sync-internal` | no ("the JavaScript hub never reads them") | Rust only |
| `vault/` | The hub's own clone of the PsyGraphMedia-Vault for the docs wiki, made on first use unless config `vaultDir` is set. | `vr-hub/src/modules/docs.rs` (`Docs::new`) | no | Rust only |
| `logs/` | Structured logs, `hub-YYYY-MM-DD.jsonl`, kept 14 days (`.gitignore`). | `pgm-core-internal/src/obs.rs`, set up in `vr-hub/src/front.rs` | no | Rust only |
| `security/audit.jsonl` | The security log (T-271). | `pgm-core-internal/src/audit.rs`, `vr-hub/src/modules/audit.rs` | no | Rust only |

The "Both hubs" column means the JavaScript hub opens the same file; "Rust only" files are those no `bridge/*.js` file
names. The table was built by searching for the file names in `bridge/*.js` and `native/crates/*/src`.

## Per-account files

In `<root>` for the default account, in `<root>/profiles/<name>/` for the others.

| File | What it holds | Rust | JavaScript |
|---|---|---|---|
| `config.json` | The account's settings: shown name `user`, `admin`, `siteRole`, `team` (false = outside the team, 5.91.0, T-460: the Rust hub keeps the team's things from it, the JavaScript hub does not sign it in; missing = in the team) (the default account's role and admin flag come from `config.local.json`, `siteroles.rs`). | `pgm-identity-internal` | `bridge/common.js` |
| `auth.json` | The password as scrypt parameters, salt and hash (`pgm-identity-internal/src/lib.rs`, `bridge/common.js` `hashPassword`). | `pgm-identity-internal` | `bridge/common.js`, `bridge/set-password.js` |
| `state.json` | The account's state: device lock, sessions and model choice in the JavaScript hub (`bridge/common.js` comment), `presence` and `profile` (`pgm-hcom-internal/src/chat.rs`). | several modules | `bridge/common.js` |
| `work.json` | Work state: provider, model, Claude session, context, project, last run. Taken over from `state.json` the first time (`pgm-ai-internal/src/work.rs`). | `work.rs` | not named in `bridge/*.js` |
| `work-current.json` | The primary Work session's conversation and queue. | `work.rs`, `sessions.rs` | `bridge/work-state.js` |
| `work-sessions.json`, `work-sessions/<id>.json` and `.jsonl` | The list of Work sessions and each extra session's state and journal (T-284). | `sessions.rs` | no |
| `work-journal.jsonl` | The primary session's journal (`sessions.rs`, `journal_file`). | `sessions.rs`, `usage.rs` | no |
| `work-folders.json` | The person's Work folders. | `sessions.rs` | no |
| `unity.json` | Unity's per-account state: brain, Claude session, PC and code switches. | `pgm-ai-internal/src/unity.rs` | no |
| `assistant.json` | Unity's tasks, events, reminders, memory, knowledge, history ("the same file"). | `unity.rs` | `bridge/assistant.js` |
| `uploads-index.json`, `uploads/` | The person's Work uploads. | `pgm-hcom-internal/src/files.rs` | `bridge/files.js` |
| `plan-drafts.json` | The planner's drafts (T-279). | `work.rs` | no |
| `openrouter.json`, `apikey-usage.json` | OpenRouter record and API key usage per person. | `openrouter.rs`, `openai.rs` | no |
| `activity/` | Active minutes per source, 90 days (`activity/minutes.jsonl`, T-450), and per-day time accounting (`activity/<YYYY-MM-DD>.json`, T-263: "the JavaScript hub never reads them"). | `pgm-ai-internal/src/activity.rs`, `pgm-hcom-internal/src/activity.rs` | no |
| `index/` | Word indexes for `code_find`, one per worktree (`index/code-<hash>.json`); caches. | `pgm-ai-internal/src/work.rs` | no |
| `agents/` | Agent-to-agent messages (`.gitignore` comment). | `pgm-ai-internal/src/agents.rs` | no |

## Folders in `<mills>`

| Folder | What it holds | Rust | JavaScript |
|---|---|---|---|
| `Board/board.json` | The team board: tasks, claims, revisions, tombstones, activity. "The same file and shape the JavaScript module used" (`pgm-collab-internal/src/board.rs`). | `board.rs` | `bridge/board.js` |
| `Notes/` | Team notes as real `.md` files, plus `Notes/.index.json` (path to who saved it and when). | `pgm-collab-internal/src/notes.rs` | `bridge/notes.js` |
| `Chat/` | End-to-end encrypted chat: `messages.jsonl` (ciphertext), `keys.json`, `seen.json`, `guilds.json`, `agent-key.json` (Unity's key, the only one the server holds), `agent-seen.json`, `notify-watches.json`, `files/`; also `agent-state.json` and `agent-audit.ndjson`. | `pgm-hcom-internal/src/chat.rs`, `guilds.rs`, `files.rs`; `pgm-ai-internal/src/agents.rs`, `unity_routes.rs` | `bridge/server.js`, `bridge/guilds.js` |
| `Rules/rules.json` | Rules and knowledge with history and proposals (T-396). | `pgm-collab-internal/src/rules.rs` | no; the JavaScript hub gives its runs `LAWS.md` instead (`LAWS.md`, intro) |
| `Archive/` | Saved Work conversations, one JSON file each; the default account's directly, others in `Archive/<name>/`. | `work.rs` (`archive_dir`), `sync.rs` | `bridge/archive.js` |
| `Avatars/` | Profile pictures, `<user>.webp`, `.png` or `.jpg`. | `vr-hub/src/modules/profile.rs`, `chat.rs` | `bridge/server.js` (`createAvatars`) |
| `Images/` | Pictures made by Unity's image engine. | `pgm-ai-internal/src/unity.rs` | not checked |
| `Api/sandbox` | The empty folder API calls run in. | `openai.rs`; the host's `host/folder.rs` | not checked |
| `Docs/scaffolded.json` | Which projects' wikis were already scaffolded, once per project. | `vr-hub/src/modules/docs.rs` | no |
| `Mcp/connectors.json` | MCP connectors (T-412), secrets kept as hashes; config can move the folder. | `vr-hub/src/modules/connectors.rs` | no |

Not the hub's data at all: a PGM Storyboard (T-461) is `.storyboard/<name>.board.json` **in the Work session's worktree**
(`<worktreeRoot>/<project>/<user>[.<id>]/`, or the scratch folder of a session with no project), next to the files its
cards talk about, written by `pgm-storyboard-internal` alone (one line per item and link, so it diffs; the Rust hub's
`/api/storyboard/*` and the `storyboard_*` Work tools mount the library there). It travels with the worktree, not with
the hub's files above, and the JavaScript hub never reads it.

## AI host files (on the host machine)

These live in the host's own folder, not on the hub (`native/crates/pgm-ai-internal/src/host/folder.rs`):
`ai-node.json` (the host settings, including its token), `ai-node.status.json` (its live status for the control app),
`ai-node.lock` and `ai-node.instance` (single instance), `ai-node.log`, `hub-signing-key.txt` (the pinned hub key,
`host/pin.rs`), and update files such as `.update-trial.json`. The JavaScript host uses the same names
(`bridge/ai-node.js`, `bridge/vr-host.js`), which is why `.gitignore` lists them under `bridge/` too. See
[[VibeRoller - docs - ai-host-protocol]].

## Live and dev: the data bridge

Live and dev each keep their own full copy of the data. The data bridge keeps them the same, both ways
(`native/crates/vr-hub/src/modules/sync.rs`, module comment). It syncs record kinds, not files: board tasks, activity
and boards; notes; chat messages, keys and receipts; account fields (auth, config, prefs, profile, presence); device
locks; avatars; Work archives; site roles and settings.

Not synced, per that comment: chat attachments, `Chat/guilds.json`, and the live Work session records (`work.json`,
`work-sessions/`). Sign-in sessions and device tokens "never travel".

Its own files are in `bridge/sync/` (`pgm-sync-internal/src/engine.rs`): `state.json`, `journal.jsonl` (add-only, one
record per line with a `seq`; compacted to the newest record per kind and id when it grows, `journal.rs`),
`index.json`, `held.jsonl` (records of kinds this build does not know, kept until a newer build applies them), and
`lost.jsonl` (`sync.rs`).

## The add-only rule

### The law

[[VibeRoller - LAWS]], section "The JavaScript hub stays as the last fallback" (rule R-333924 on the Rules page; the
sections in `LAWS.md` are named, not numbered):

> **Shared data stays readable by it.** Every change that touches a data file both hubs read (accounts, sessions, chat,
> board, notes, work.json, ai-hosts.json …) keeps the JavaScript hub able to read it: add fields, never rename or
> re-shape what is there; a Rust-only file is fine, a changed shared file is not.

The same section explains why: the JavaScript hub is the last step of the fallback order and "must keep booting and
serving the basics on every tree we ship: sign-in, chat, the board, Work with Claude, the AI host link". The
"Compatibility law" (R-cc9b5f) adds that "new protocol fields are optional, unknown fields are ignored", which is the
same idea for older builds and hosts.

### How the code follows it

- `pgm-collab-internal/src/board.rs`: "Add-only fields (`archivedAt`, `doneAt`): the JavaScript hub reads the same file
  and shows such a task as done."
- `pgm-ai-internal/src/sessions.rs`: the primary Work session stays in `work.json` and `work-current.json` "so the
  frozen JavaScript hub and older pages, which know nothing of sessions, see exactly what they saw before"; extra
  sessions go into new files.
- `pgm-identity-internal/src/devices.rs`: device tokens are "a new file: the JavaScript hub never reads it".
- `pgm-identity-internal/src/siteroles.rs`: the admin flag follows the role so "the frozen JavaScript hub and every
  `admin` check keep working".
- `pgm-ai-internal/src/ai_hosts.rs` and `pgm-net-internal/src/hostlink.rs`: the 5.87.0 field `modelNames` is marked
  "add-only".
- The CHANGELOG marks many such changes "add-only", for example 5.87.0 (`modelNames`) and the board's `archivedAt` and
  `doneAt` in `board.json`.

In practice: a new field must be optional and readers must tolerate its absence; a new kind of data goes into a new
file; a field is never renamed or removed in a shared file.

## Data, not code: `.gitignore`

`.gitignore` is a whitelist. It ignores everything at the top level, then allows `README.md`, `versions.json`,
`CHANGELOG.md`, `LAWS.md`, `deploy/`, `.forgejo/`, `web/`, `bridge/` and `native/`. Inside `bridge/` it then ignores the
data files one by one, with comments. Among them: `state.json`, `auth.json`, `hub-state.json`, `usage.json`,
`profiles/`, `sync/`, `vault/`, `logs/`, `security/`, `index/`, `providers.json`, the ledgers, `agents/`,
`site-roles.json`, `transfers/`, `work-journal.jsonl`, `forgejo.json`, `forgejo-users.json`, `config.local.json`,
`uploads/`, `ai-hosts.json`, `ai-host-sessions.json`, `hub-signing.key`, `release-key.json`, `pgm-server.secret`,
`front-sessions.json`, `device-locks.json`, `device-tokens.json`, `api-keys.json`, `work.json`, `work-current.json`,
`work-sessions/`, `activity/`, `gateway/`, `server-owners.json`, `plan-drafts.json`, `assistant.json`, `unity.json`.
The top-level data folders (`Chat/`, `Archive/`, `Notes/`, `Rules/`, `Images/`, `Avatars/`, `Api/`) are ignored by
name too.

Several comments give the reason: an untracked data file in the checkout stops the auto-deploys with "uncommitted
changes" (for example the comments above `bridge/sync/` and `bridge/.mcp-runtime-hub*.json`).

`bridge/config.json` is the one settings file that is tracked; machine-specific settings go into
`bridge/config.local.json` (`pgm-core-internal/src/config.rs`).

## Backup and restore

`vr-data pack` (`native/crates/vr-data`, Windows and Linux; the shared code is `pgm-dist-internal`'s `datamove`) packs the data, with the hub stopped (it checks `/api/status` and refuses while the hub answers),
into `~/viberoller-data-<date>.tar.gz`, skipping `*.tmp` and `*.log`. Its list: `auth.json`, `state.json`, `work.json`,
`work-current.json`, `api-keys.json`, `hub-state.json`, `front-sessions.json`, `device-locks.json`, `release-key.json`,
`usage.json`, `assistant.json`, `providers.json`, `forgejo.json`, `forgejo-users.json`, `server-owners.json`,
`ai-hosts.json`, `hub-signing.key`, `pgm-server.secret`, `gateway/`, `profiles/`, `profiles-deleted/`, `security/` (all
under `bridge/`), and `Chat`, `Archive`, `Board`, `Notes`, `Rules`, `Avatars`, `Images`, `Api`. It says that
`bridge/config.json`, `bridge/tunnel.json` and the code are left out on purpose. `vr-data paths` prints the list;
suite check R795 keeps it equal to the list in the legacy shim `deploy/pack-data.sh`.

`vr-data restore <archive>` unpacks such an archive into the live checkout. It runs as the hub's account, not root;
refuses an archive that holds anything outside its list of data paths (or a `..` path, or a link); refuses when the server already has account data; stops
the hub, unpacks, makes the files group-shared, counts the accounts with a password file, checks for
`Chat/agent-key.json`, starts the hub and checks `/api/status`. Without a systemd user service for the hub (`--no-unit`,
or Windows) it refuses while the hub answers and leaves the start to `vr-run start`. `deploy/pack-data.cmd` / `.sh`
and `deploy/restore-data.sh` are legacy shims: they run `vr-data` when the checkout has it built, else their frozen
script. Suite checks R790 to R795 drive both programs.

`bridge/handoff.js` keeps a similar list (`DATA`) for moving the hub between machines.

Files that none of these lists name, such as `ai-host-sessions.json`, `device-tokens.json`, `site-roles.json`,
`Docs/`, `Mcp/` and the per-hub `sync/` and `vault/` folders, are not carried by them.
A host whose session is not restored says hello again (see [[VibeRoller - docs - ai-host-protocol]]).

## Points to check

- `Rules` was missing from `restore-data.sh`'s allow-list until 5.88.0 (R742, part of R795 since 5.90); `vr-data` uses one list for both sides.
- `bridge/handoff.js` `DATA` does not list `Rules` or `hub-signing.key` either.
- Which JavaScript files touch `Images/` and `Api/` was not checked.
- Linked-machine files (`scope.json`, `machine-audit.jsonl`) are not covered here.
