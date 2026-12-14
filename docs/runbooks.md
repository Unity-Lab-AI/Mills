---
type: doc
kind: operations
title: "VibeRoller - Runbooks"
project: VibeRoller
status: draft
source: [deploy/autodeploy.sh, deploy/trial.sh, deploy/nightly-tests.sh, bridge/test/gate.js, bridge/worktree.js, native/crates/pgm-collab-internal/src/worktree.rs, bridge/ai-node.js, bridge/ai-node.example.json, native/crates/pgm-ai-internal/src/ai_hosts.rs, native/crates/pgm-ai-internal/src/host/folder.rs, native/crates/vr-host/src/main.rs, native/crates/vr-host/src/control.rs, native/crates/vr-run/src/main.rs, LAWS.md, CHANGELOG.md]
commit: a5dc002
owner: sponge
tags: [type/doc, project/viberoller, kind/operations]
---
# VibeRoller - Runbooks

Four runbooks for the situations that come up most on the lab server. Each one has symptoms, how to check, how to fix
and how to confirm. The background for all of them is in [[VibeRoller - docs - deploy]]. Server paths assume the
default layout from [[VibeRoller - deploy - README]]: live base `/srv/apps/VibeRoller`, dev base
`/srv/apps/VibeRoller/dev`. Every systemd command below is a **user** unit of the hub's account (`systemctl --user`,
`journalctl --user`).

Related: [[VibeRoller - docs - architecture]], [[VibeRoller - docs - ai-host-protocol]],
[[VibeRoller - docs - js-fallback-hub]], [[VibeRoller - docs - data-files]], [[VibeRoller - LAWS]].

General rules that apply to every runbook (`LAWS.md`):

- Never restart the live hub to try something. Try changes in the regression suite's scratch hubs.
- Announce a hub restart or a go-live in the team chat before doing it.
- Never `git reset --hard` or force-push a worktree to get out of trouble, and never delete or reset someone else's
  worktree.

---

## (a) A deploy that rolls back

### Symptoms

- The team chat gets a message like "Version abc1234 did not come up within 2 minutes of its restart, so the hub went
  back to ..." (written by `deploy/autodeploy.sh` into `bridge/.rolled-back`, posted by the hub).
- Settings shows the old version after a push to `main` (or `develop` for the dev hub).
- `worktree.js live` refuses because the dev hub "runs" a different commit than its last good one.

### How to check

1. Read the deploy log. Live: `/srv/apps/VibeRoller/autodeploy.log`. Dev: `/srv/apps/VibeRoller/dev/autodeploy.log`.
   Look for the `ROLLED BACK:` line. It says whether the hub answered at all, and on which commit.
2. Look at the deploy state in `<base>/deploy-state/`:
   - `bad`: the commit that was rolled back (it is skipped until the branch moves on);
   - `last-good`, `last-good-2`: the verified commits, newest first;
   - `pending`: present only while a deploy is being verified.
3. Read the timer's runs: `journalctl --user -u viberoller-autodeploy -n 20` (dev:
   `viberoller-dev-autodeploy`). `systemctl --user list-timers viberoller-autodeploy` shows it is still scheduled.
4. Read why the hub did not come up: `journalctl --user -u viberoller-hub -n 200` (dev: `viberoller-dev-hub`).
5. Ask the running hub: `curl -s http://127.0.0.1:7777/api/status` (dev: port 7778). It shows `version`, `commit`,
   `instance`, `serving` and, while a restart waits, `restartPending`.
6. If the new code includes a native change, read `<base>/native-build.log`. A failed trial (`deploy/trial.sh`) does not
   roll back the checkout; it keeps the old build and says so in the log and the team chat.
7. Check for a build fallback too: `bridge/.fell-back` in the hub's folder records `{from, to, why, at}` when `vr-run`
   started an older build (`native/crates/vr-run/src/main.rs`).

Other lines in `autodeploy.log` that stop a deploy without a rollback:

| Log line | Meaning |
|---|---|
| `node --check failed for <file>` | a JavaScript syntax error; the checkout stays on the old commit, the new one is marked bad |
| `live checkout has uncommitted changes` | someone edited the live checkout by hand; nothing is deployed |
| `... is not a fast-forward; not deploying` | the branch was rewritten |
| `fetch of <branch> failed` | Forgejo was not reachable |
| `still waiting for the hub to restart ...` | not a failure: the restart waits for runs in progress |

### Steps to fix (fix forward)

1. Do not undo the rollback by hand. The live checkout is back on the last good commit, and the bad commit stays out
   until the branch moves on (`deploy-state/bad`).
2. Reproduce the failure off the live hub. In your own worktree, run the checks the bad commit reaches:
   `node bridge/test/regress.js --no-prod --affected <bad commit>` (and with `--rust-hub`), or the whole suite in both
   modes (`node bridge/test/gate.js --full`, which also runs `cargo test` for every crate). One check alone:
   `--only R123`. You can also try a staged build exactly as the auto-deploy does:
   `sh deploy/trial.sh <path to vr-hub> <checkout>`. How the suite is built: `bridge/test/README.md`.
3. Per the testing law in `LAWS.md`, add a check that fails on the bug first, then fix it.
4. Bump the version and add the CHANGELOG section (versioning law), commit, pass the merge gate
   (`node bridge/test/gate.js`: the affected checks in both modes and `cargo test` for the changed crates), and merge
   into `develop` (`node bridge/worktree.js merge <username>`).
5. Wait for the dev hub to verify the new commit (`node bridge/worktree.js dev`), then go live again (runbook d).

If the hub does not answer at all after the rollback, look at the hub unit first:
`systemctl --user status viberoller-hub`. The unit restarts on failure by itself (`Restart=on-failure`).

### How to confirm

- `autodeploy.log` shows `deployed <old> → <new> ...` and then `verified <new> (...): the hub is up on it`.
- `deploy-state/last-good` holds the new commit and `deploy-state/pending` is gone.
- `/api/status` names the new commit and version.

---

## (b) An AI host that won't connect

An AI host is a program on someone's machine (the native `vr-host`, or the JavaScript `bridge/ai-node.js`) that
connects out to the hub over HTTPS and long-polls for jobs. The protocol is in
[[VibeRoller - docs - ai-host-protocol]].

### Symptoms

- Work says the host is offline and offers other AIs; `hub_status` shows the host down.
- Unity says her AI host is offline (`OFFLINE_TEXT` in `native/crates/pgm-ai-internal/src/ai_hosts.rs`).
- A new Claude model does not appear in the Work dropdown.
- After a reboot the host never shows up.

### How to check: the host side

The host's folder holds these files (`native/crates/pgm-ai-internal/src/host/folder.rs`):

| File | What it is |
|---|---|
| `ai-node.json` | the settings; holds the token, must be private |
| `ai-node.status.json` | the running host's live status |
| `ai-node.log` | what the host did |
| `ai-node.lock` | the running host's pid |
| `ai-node.instance` | an OS file lock held by the running host (5.87.0) |
| `ai-host.off` | present = paused (the "knife") |

1. Run `vr-host doctor` (native host). It checks, without talking to the hub: the settings are complete, the file is
   private, which copy is running, start at boot, `vr-host` on the PATH, whether the running host is connected (and its
   last error), each provider's login, a local Ollama, and the update setting with the hub's version
   (`doctor` in `native/crates/vr-host/src/control.rs`).
2. Run `vr-host status` and `vr-host log 80` to see the state and the last log lines. The log is `<folder>/ai-node.log`:
   `vr-host run` is a supervisor, and with no terminal on its stdout it sends the host child's lines there, not to its own
   stdout (a test capturing stdout sees nothing; R473 was reading the wrong file until 5.99.0).
3. Check `ai-node.json`. Its fields (described in `bridge/ai-node.example.json`): `hub` (the hub's https address),
   `id` and `token` (the host's key, from Settings, My AI hosts), `user` (whose host it is), `nickname`, `providers`
   (each with `id`, `kind`, `models`, sharing and limits), `engines` (Unity's local engine addresses), `autoUpdate`,
   `update` (quiet and check minutes), `reconnect`, `security` (`engineGuard`, `allowInsecureHub`), `autoDetect`,
   `unity`, `allowWork`, `pc.folder`, and `work` (`hubRepo`, `projectsRoot`, `claudeCommand`, `maxConcurrentSubagents`:
   how many `Agent` subagents one Work run's Claude Code may have running at once, 5 unless it says otherwise, `0` for
   Claude Code's own 20).
4. Known refusals in `bridge/ai-node.js`: the host exits when `hub`, `id` or `token` is missing, and when `hub` is not
   https (other than 127.0.0.1 / localhost) unless `security.allowInsecureHub` is set.
5. Is it paused? An `ai-host.off` file means the host stopped polling on purpose.

### How to check: the hub side

1. The hub logs each hello as `[ai-host] <nickname> (<user>) connected: ...` (`ai_hosts.rs`). On the server:
   `journalctl --user -u viberoller-hub | grep '\[ai-host\]'`.
2. The `/node/*` routes (`route` in `native/crates/pgm-ai-internal/src/ai_hosts.rs`) answer:
   - `401 Unknown AI host.`: the id and token do not match the registry (`bridge/ai-hosts.json`, plus legacy config
     `aiNodes`). The host's key is wrong, or the host was removed.
   - `428` on `/node/poll` with `rehello: true`: the hub has no session for this host; the host should say hello
     again by itself. Sessions survive hub restarts through `bridge/ai-host-sessions.json`.
   - `400` on `/node/hello`: a bad nonce (a broken or very old host).
3. AI hosts belong to the live hub. The dev hub has an empty `aiNodes` (`deploy/setup-dev.sh`) and borrows live's
   hosts over the bridge, so a host pointed at the dev address will not work as a normal host.

### Version and update mismatches

- Hosts update themselves from the hub: JavaScript files through `/node/update` (an HMAC-signed manifest of the host
  files) and native builds through `/node/update/bin` (`ai_hosts.rs`). The dev hub hands out no updates (`hostUpdates`
  is a live-only job).
- An update waits for a quiet moment (`update.quietMinutes`, default 3). Hosts older than 5.87.0 may never find one
  while in steady use (`CHANGELOG.md`, 5.87.0). Update such a host once by hand: `vr-host update` at a quiet moment,
  or install the new AI host from Download. The JavaScript host takes `node bridge/ai-node.js --update`.
- The hub publishes native builds for `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-gnu` only. A copy built
  somewhere else for another target (a local Windows build with the MSVC toolchain is `x86_64-pc-windows-msvc`) asks for
  its own target and gets 404: it can never update itself. Since 5.94.1 it says so: `vr-host status` and the control
  app show `CANNOT UPDATE ITSELF` with the target, the host's status file has `updateBlocked`, its log has the line,
  and the desktop app's "Check now" names the target. Before 5.94.1 such a host said nothing and "Asked it to look for
  an update now" stayed on screen. Fix: install the hub's own build once (Download, above Settings; for the host,
  `vr-host install` from the download). It updates by itself from then on.
- New models: since 5.87.0 a native host asks Anthropic which models its login can use, at start, every 6 hours and
  at each hello. An older host offers the list in its settings, and the hub refuses models not on it.
- A hub change must keep older hosts working (compatibility law in `LAWS.md`). If an older host broke after a deploy,
  treat it as a bug in the hub, not in the host.

### The OS lock (5.87.0)

Before 5.87.0 the "already running" check trusted the pid in `ai-node.lock`. After a power-off, Windows often gave
that pid to another program, so the host waited forever and never connected. Now the host holds an OS file lock on
`ai-node.instance`, which the OS frees when the process ends, however it ends. An older host without that lock only
counts while its pid is still a host program (`vr-host*` or `node`; `pidImage` in `bridge/ai-node.js`). The sign-in
launcher `vr-hostw` also restores `vr-host.exe` from `.new` or `.old` when an interrupted update left it missing.

### Steps to fix

1. If `doctor` names a FIX (lockdown, path, boot, install), apply it: `vr-host lockdown`, `vr-host path`,
   `vr-host boot <mode>`, `vr-host install`.
2. If paused, `vr-host resume`.
3. If the settings are incomplete or the hub returns 401, download the host's package again from Settings, My AI
   hosts (it contains a filled-in `ai-node.json`), or set the values with `vr-host set <setting> <value>`. Never paste
   a token into chat or a file in a repo.
4. If the host is on a version older than 5.87.0 and hangs after reboots, update it once by hand (see above).
5. If it still does not connect, `vr-host restart` and watch `vr-host log`.

### How to confirm

- `vr-host doctor` shows the hub check as "Connected to <hub> (heartbeat ...)".
- The hub log shows a fresh `[ai-host] ... connected` line.
- `hub_status` shows the host up, and Work lists its models.

---

## (c) A stale worktree

### How worktrees are made

- VibeRoller worktrees live in config `worktreeRoot` (`/srv/apps/sharedwork/VibeRoller` on the server); other
  projects live in `projectsRoot/<project>/`, with `_repo/` as the main checkout (`bridge/worktree.js` header).
- A person's worktree is `<root>/<username>` on branch `work/<username>`, made from the integration branch on first
  use (`ensure` in `native/crates/pgm-collab-internal/src/worktree.rs`). The integration branch is `develop` when it
  exists.
- A Work session's worktree is `<root>/<username>.<id>` on `work/<username>.<id>`, made from the person's own
  `work/<username>` (`ensure_session`).

### What "stale" means in the code

- A person's worktree is stale when it is behind Forgejo's integration branch, or not on `work/<username>`
  (`freshness` in `bridge/worktree.js`: `stale: behind > 0 || !rightBranch`).
- A session worktree is stale when it is behind `work/<username>`, or not on its own branch (`sessionFreshness`).
- The hub checks worktrees in the background and fast-forwards a clean one by itself (`LAWS.md`, worktree law).

### Symptoms

- `node bridge/worktree.js check <username>` prints `STALE` and exits with code 3.
- A merge into `develop` conflicts or refuses.
- The worktree is missing changes others already merged.

### How to check

1. `node bridge/worktree.js check <username>` (add `--project <name>` for other projects, `--session <id>` for a session
   worktree). It fetches Forgejo first and prints: behind count, your own unmerged commits, uncommitted changes, wrong
   branch, and what `update` would do.
2. `node bridge/worktree.js status` lists every worktree with its branch and whether it has uncommitted changes.

### Steps to fix

1. Only work on your own worktree. Never delete or reset someone else's.
2. Run `node bridge/worktree.js update <username>`. It does the safest thing that works:
   - a clean worktree with no own commits is fast-forwarded;
   - a clean worktree with own commits gets the integration branch merged in;
   - otherwise (wrong branch, or uncommitted changes) it renews the worktree.
3. If the merge does not apply cleanly, `update` changes nothing and says so. Run
   `node bridge/worktree.js sync <username>`, resolve the conflicts in the worktree, and commit.
4. `node bridge/worktree.js renew <username>` can also be run directly. It makes a new worktree from Forgejo's
   integration branch, cherry-picks your own commits, applies your uncommitted changes (3-way), and copies untracked
   files. Before anything moves, it saves the old state under `refs/viberoller/renewed/<username>-<time>` (and `-wip`
   for uncommitted changes; the last 10 per person are kept). The old worktree is moved to
   `<root>/_old-<username>-<time>` and deleted only when everything came over. If something did not, it stays there
   and a leftover patch is kept as `<root>/_renew-<username>-<time>.patch`.
5. For a session worktree: `node bridge/worktree.js update <username> --session <id>`, then bring the work home with
   `node bridge/worktree.js home <username> --session <id>`.

### How to confirm

- `node bridge/worktree.js check <username>` prints `FRESH` and exits 0.
- Your own commits are still on `work/<username>` (`git log` in the worktree).
- If an `_old-<username>-<time>` folder was left, read the reason `renew` printed, bring over what is missing, and
  only then remove it.

---

## (d) Going live

The path is `work/<username>` to `develop` (dev hub) to `main` (live hub). See [[VibeRoller - docs - deploy]] for
what each auto-deploy does.

### Before you start

The laws in `LAWS.md` ("Finish the whole job ...", "Dev hub law", "Nothing breaks, and nothing is lost") require:

1. The whole job is done and committed. Nothing goes live while any part of it is still being built.
2. The whole regression suite reports 0 failed in both modes on the final tree, and the cargo tests pass:
   `node bridge/test/gate.js --full` (both modes at once, then `cargo test` for every crate). This is the full suite,
   not `--affected`: the merge gate before each merge into develop runs only what a change reaches, the go-live runs
   everything. `bridge/worktree.js live` does not run it for you.
3. Last night's run on develop was green: the team chat's "Nightly tests on develop …" line, or
   `/srv/apps/VibeRoller/nightly-tests/last.json` on the server. If it was red, fix that first.
4. The JavaScript fallback still boots: R192 (in the smoke tier and in the full run; by hand
   `node bridge/test/js-fallback.js`). Two good Rust builds are kept (`native/dist/<target>/good`).
5. Ask whether an AI host that has not updated still connects, keeps its session and answers (R154).
6. The version is bumped and the CHANGELOG has its section.

### Steps

1. Make sure your worktree is fresh (runbook c).
2. Merge into develop: `node bridge/worktree.js commit <username> "<message>"`, then
   `node bridge/worktree.js merge <username>`.
3. Wait for the dev hub to deploy and verify it. Check with `node bridge/worktree.js dev`: it shows the commit dev runs,
   its last good commit, develop's head on Forgejo, and whether `live` would go ahead. The dev log is
   `/srv/apps/VibeRoller/dev/autodeploy.log`.
4. Try the change on the dev hub.
5. Pick a quiet moment: `curl -s http://127.0.0.1:7777/api/status` says `busy: false`, and `hub_status` shows no shared
   Work session.
6. Announce the go-live in the team chat before shipping.
7. Run `node bridge/worktree.js live`. It refuses unless the dev hub verified that exact `develop` commit. Use
   `--skip-dev "<reason>"` only when the dev hub itself is down; the reason goes into the merge commit.
8. Stay until the live deploy is verified. The graceful restart waits for runs in progress, including the one that
   shipped, so if it has not happened yet, checking it is the next run's first step.

### How to confirm

- `/srv/apps/VibeRoller/autodeploy.log` shows `deployed ...` and then `verified <commit> (VibeRoller <version>): the
  hub is up on it; it is now the last good version`.
- `/api/status` on port 7777 names the new commit and version; Settings shows the new version.
- If a native change shipped, `/srv/apps/VibeRoller/native-build.log` ends with the trial OK, and `autodeploy.log`
  says `native build done and tried; graceful restart requested`.
- AI hosts reconnect by themselves and update at their next quiet moment.
- If the log shows `ROLLED BACK`, go to runbook (a).
