# The regression suite

`bridge/test/regress.js` starts a throw-away hub (its own ports, its own data, fake AI backends) and runs the checks
against it. Production is only read. Two modes: the JavaScript hub alone (`--no-prod`) and the Rust hub in front
(`--no-prod --rust-hub`). Every check has an id (R1 … R804) and a label that says what should happen.

## Blocks

`run()` is a row of named blocks: `await block('chat-e2e', async () => { ... })`. `bridge/test/blocks.js` lists every
block in order:

| field | meaning |
|---|---|
| `id` | the block's name, as in `regress.js` |
| `ids` | every R-id the block reports. An id lives in exactly one block. |
| `needs` | the blocks whose shared state it reads; they run first when it is selected alone (`core` always runs) |
| `modes` | `['js', 'rust']` both modes; `['rust']` the Rust hub's only; `['js']` touches no hub route (static, cargo, a binary, git): it runs once, in JavaScript mode, and the `--rust-hub` run leaves it out |
| `tiers` | `['smoke']`: in the smoke tier |
| `archive` | why it is archived: skipped unless `--archive` or `--only` names it |

Variables that blocks share are `let`s at the top of `run()`, each line named after the block that sets it. A block
that throws fails on its own (`FAIL BLOCK <id> crashed`); a later block that needs it fails with "needs <id>, which
crashed"; everything else still runs.

**R800** runs at the end of every run: it fails when an id is reported twice, or by a block that `blocks.js` does not
list it under, or when the blocks did not run in the table's order. So a new check needs its id in its block's `ids`,
and an id is never reused (take the next free number: `node bridge/test/regress.js --list` shows them all).

## Running it

| command | what runs | about (both modes at once on the server) |
|---|---|---|
| `node bridge/test/regress.js --no-prod` | everything but the archive (`--full` says the same) | see "Times" below |
| `node bridge/test/regress.js --no-prod --tier smoke` | the smoke blocks: sign-in, a Work run, the chat and a restart, worktrees, the long poll, the board, the API, notes, AI hosts, the page update, the JavaScript fallback chain (R192) | about a minute |
| `node bridge/test/regress.js --no-prod --affected [<range>]` | the blocks whose mapped files the range changed, plus smoke | depends on the change |
| `node bridge/test/regress.js --no-prod --only R123,R456` | the blocks that report those ids (or blocks named by id), plus what they need; archived ones too | seconds |
| `node bridge/test/regress.js --no-prod --archive` | everything, the archive too | |
| `node bridge/test/regress.js --list` | prints the blocks, their modes, tiers and ids | |

Add `--rust-hub` for the Rust mode (it builds the native programs once into a kept target). `--stop-after R123`,
`--keep`, `--spec-strict`, `--md` and `--install-vendor` work as before; the old `--only-r280` means `--only R280`.

`--affected` takes a range `git diff` understands (`A..B`, or one commit for that commit's own change). Without one it
takes everything since the merge base with `origin/develop`, plus what is not committed yet. It reads
`bridge/test/impact-map.json` (below) and `bridge/test/select.js` prints what it would run and why without running
anything: `node bridge/test/select.js --affected [<range>] [--rust-hub]`. A change to a central file runs everything:
the Rust hub's router and start-up files (`vr-hub/src/modules/mod.rs`, `main.rs`, `front.rs`), `native/Cargo.toml`,
`Cargo.lock`, the JavaScript hub's core (`bridge/server.js`, `common.js`, `run.js`, `config.json`) and the suite itself
(`regress.js`, `blocks.js`, `select.js`, the fakes).

## The gates

| when | what | how |
|---|---|---|
| before a merge into develop | the merge gate: `--affected` in both modes, and `cargo test` for the crates the change touched and every crate that depends on them (`cargo metadata`) | `node bridge/test/gate.js [<range>]` |
| before going live | the whole suite in both modes and `cargo test` for every crate, 0 failed | `node bridge/test/gate.js --full` |
| every night at 03:17 | the same as before going live, on a scratch checkout of develop, plus the smoke tier against the release build (no test hooks); the summary goes to the team chat | `deploy/nightly-tests.sh` (docs/deploy.md) |

`bridge/worktree.js merge` and `live` do not run the suite themselves: the run prompt, the testing law and the
go-live runbook (docs/runbooks.md) require the gates. A red nightly is fixed before the next go-live (testing law 2: a red check is fixed the same day).

## The archive

An archived check stays in the code with its id, and is skipped with a SKIP that says why:
- a whole block: `archive: '<why> (since <version>, <who> <date>)'` in its `blocks.js` entry;
- one check inside a block: its code is wrapped in `if (archived('R139', '<why>')) { ... }`.

`--archive` runs every archived check; `--only R139` runs one. To bring one back for good, remove the `archive:` field
(or unwrap the `archived(...)` call), run it with `--only` in both modes until it passes, and commit. Delete a check
(and never reuse its id) only when the code it guarded is gone; archive it when it might come back (an older host or
page, a server move).

## The impact map

`bridge/test/impact-map.json` has, for every block and mode: the repository files it reads or that serve the hub routes
it calls (`files`), the Rust source files that handle those routes (`rs`), the crates of the programs it builds or
starts (`crates`), and whether it calls the hub at all (`hub`). `select.js` adds the Rust module graph of the tree as
it is (a changed module reaches the handlers that use it, across crates) and `cargo metadata` (a changed crate reaches
the crates that depend on it). A block not in the map yet is always selected.

Refresh it after adding or moving checks, or when the nightly says it changed:

    node bridge/test/impact-refresh.js --run              runs the suite in both modes with VR_TEST_TRACE, then maps
    node bridge/test/impact-refresh.js js.json rust.json   maps two traces (VR_TEST_TRACE=<file> on any run)

and commit `impact-map.json`. The nightly run writes a refreshed map from its own traces into its log folder and says in
the chat when it differs from develop's. A partial run (`--only`, `--affected`) refreshes only the blocks it ran.

## Rules for checks (testing law)

- One place per test: unit tests run in their crate's `cargo test`, never again through this suite. A mirrored
  library's tests run where its source of truth is.
- A mode runs what differs: a block that touches no hub route has `modes: ['js']`.
- Behaviour first: drive the hub over HTTP, the real binary, git, or run the page's own script in a node `vm` (R353,
  R447, R544, R568, R659). A regex over source text only for what has nothing to observe at run time.
- Unique ids, labels as sentences, a flaky check fixed the same day.

## Times

Measured on the team's server on 2026-12-02 (5.89.1 plus this cleanup), with both modes running at the same time:

| run | JavaScript mode | Rust mode | before the cleanup (the audit, 2026-12-01) |
|---|---|---|---|
| everything (`--full`) | 6.0 min: 244 passed, 71 skipped | 13.2 to 14.6 min: 521 passed, 5 skipped | 12.5 min / 19.9 min |
| `--tier smoke` | 49 s: 42 checks | 34 s: 41 checks | (no tier) |
| `--affected`, a docs-only commit | 49 s: smoke and `semver` | 34 s: the same | everything |
| `--affected`, one file in pgm-ai-internal | 87 s: 20 blocks | 11.4 min: 146 of 197 blocks | everything |

The cargo side of the merge gate comes on top: for the pgm-ai-internal commit, `cargo test` for pgm-ai-internal and the
four crates that depend on it (vr-core, vr-desktop, vr-host, vr-hub). A change in pgm-ai-internal still reaches most
of the Rust hub through its module graph (every module's type lives in `hub.rs`), as the audit found; a per-check
coverage map would narrow that.

## A suite run that is killed leaves orphans, and R178 notices

`node bridge/test/regress.js` starts a scratch hub, and its slower blocks start more programs (a trial hub on a side
port, native binaries, a podman container). Killing the run (SIGKILL, a wrapper timeout, closing the terminal) does not
stop those children: `ps -ef | grep mills-test-` finds them and they hold ports and `/tmp/vr-trial-*` copies. R178
counts those copies before and after its own `deploy/trial.sh`, so an orphan that creates one while R178 runs makes it
report "copies left 1" and fail with exit 0 on everything else: kill the orphans (`pkill -f mills-test-`) and it passes.

Never kill a run to save time. Let it end, or use `--only` for the block you need.
