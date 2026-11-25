# VibeRoller team laws (tracked)

Every Work run gets this file, followed by the host's own `CLAUDE.md` (the numbered hub laws 1–15, which predate this
file and stay in force). These laws are in the repo, so every machine and every worktree has the same ones.

Since 5.78.0 (T-396) the laws live in VibeRoller itself, on the **Rules** page: a hub imports this file once (one rule
per law), and from then on the team changes them there, with history, and every AI the team uses (Claude, jcode,
OpenRouter) gets them from there, with the project's rules and each person's own. This file stays as the record and as
what the JavaScript fallback hub gives its runs; the Rules page's **Export team laws** writes the current laws for it.

## Worktree law: never build on a stale worktree

Sponge, 2026-10-19: *"if our worktrees are stale, a law that needs to be followed is that we need to check if things are
stale, old, etc, and have the ability (because worktrees are based on a repo) to update the repo, and make a new
worktree, in such a way that if we have modifications from our old worktree, we can easily bring over those
modifications to the new worktree, then abandon and delete just the old worktree."*

- **Check before changing anything:** `node bridge/worktree.js check <username>` (add `--project <name>` for other
  projects). It fetches Forgejo first. Exit code 3 means STALE: behind Forgejo's integration branch, or on the wrong
  branch (a worktree belongs on `work/<username>`).
- **When it is stale:** `node bridge/worktree.js update <username>`. It fast-forwards a clean worktree, merges Forgejo's
  integration branch into your own commits, or renews the worktree.
- **Renew** (`node bridge/worktree.js renew <username>`) makes a NEW worktree from Forgejo's integration branch and
  carries everything of the old one over: your own commits, uncommitted changes and untracked files. Only when all of it
  came over is the old worktree deleted. If something did not come over, the old one stays as `_old-<username>-<time>`
  next to the new one, with the reason. Either way its state is kept under `refs/viberoller/renewed/`, so nothing is
  ever lost.
- The hub checks every worktree in the background (when a run starts, when you switch projects, and every 5 minutes for
  anyone active that day). It fast-forwards a clean one by itself and tells the next run what it found.
- Never delete or reset someone else's worktree. Never `git reset --hard` or force-push to get out of a stale state:
  use update / renew.
- **Each Work session has its own worktree** (Sponge, 2026-10-25; 5.15.0). Your first session uses yours
  (`<username>` on `work/<username>`). Every other session gets `<username>.<id>` on `work/<username>.<id>`, made by
  the hub at its first run from your own `work/<username>`, so two sessions never edit the same files at once. It builds
  on your `work/<username>`: `node bridge/worktree.js check <username> --session <id>` says STALE (exit 3) when that has
  moved on, and `update <username> --session <id>` brings it in. Its work comes home with `home <username> --session
  <id>` (the session menu's "Merge into my work"), then you merge to develop from your own worktree as usual. Deleting a session commits what was left uncommitted and keeps an unmerged branch under
  `refs/viberoller/sessions/`, so nothing is lost.

## Forgejo is the source of truth

- Forgejo (`origin`) holds what everyone builds on. Work happens on several machines, so local branches go stale;
  `worktree.js` fetches before it reads or writes an integration branch.
- `merge` and `live` push to Forgejo FIRST and change nothing locally when that push fails. Nothing goes live that
  Forgejo does not have. A server-only `main` once restarted the hub every minute and every AI host lost its line.
- Pushing as yourself needs your Forgejo account connected (Settings → My Forgejo). Your Work runs then push as you.
- Your Work runs also have `fj` (the Forgejo CLI) signed in as you, next to git: your token in a keys file of your own,
  no `fj auth` needed (a run of yours never acts as anyone else). `node bridge/worktree.js repos [words]` lists the
  repos you can see (private ones too), `repo-create <owner/name>` makes one, `publish <owner/name> --project <name>`
  puts a project on Forgejo (a GitHub origin is kept as `upstream`, origin becomes Forgejo, every branch and tag goes
  up, a `develop` is made), `tag <name> [message]` tags the integration branch on Forgejo. On the server fj is the
  pre-built forgejo-cli binary under tools/bin (deploy/setup-server.sh).

## Versioning law (replaces how hub law 14 picks the bump; the rest of law 14 stands)

Sponge, 2026-10-20: *"we don't want to scale the first number nearly as quickly as the second number, and the second
number should scale less than the third number, however, this is all dependent on WHAT we are doing."*

- **MAJOR (X.0.0):** an entire refactor or rework, or a very large change where 50 % or more of the codebase is changed
  or added to.
- **MINOR (x.X.0):** moderate to large new features, or changes that MIGHT cause breaking or minor issues (not certain
  to, but could).
- **PATCH (x.x.X):** fixes, minor features, small changes: anything not moderate to large.
- A higher number going up resets the lower ones to 0: 1.5.3 → 1.6.0, 1.5.3 → 2.0.0. There is no maximum
  (50.999.3953 is fine). The first number moves far less often than the second, the second less than the third.
- **Bump before merging a feature into develop.** Every merge moves the version above what develop has now;
  `worktree.js merge` refuses otherwise and names the right next numbers. If two people worked from the same version
  (both on 1.5.3), the second merge bumps again past the first: 1.5.5 instead of a second 1.5.4, or 1.7.0 instead of a
  second 1.6.0.

## Compatibility law

- **Windows and Linux, always.** Everything that runs on a machine (hub, AI host, launchers, desktop app, scripts) works
  on both; a launcher or script has its `.cmd` / `.bat` and its `.sh`.
- **Forwards and backwards.** A newer hub works with older AI hosts, older pages and older apps; a newer host works with
  an older hub. A feature that needs the newer side may be missing or look wrong on the older one, but everything else
  keeps working. Only something deliberately changed may stop working the old way (and that is a MINOR or MAJOR bump
  with its reason in the CHANGELOG). New protocol fields are optional, unknown fields are ignored, and a capability is
  announced (a host's `caps`) before it is relied on.
- **Everything updates itself.** The web page reloads itself onto a new hub version as soon as nothing is in progress.
  The desktop app is the same page in its own window. AI hosts update from the hub (automatic, between answers, and by
  hand with `node bridge/ai-node.js --update`); a manual update is always possible too (Download panel, or `git pull`).

## Going live never cuts anyone off

- A go-live or update must not break the AI host, ever: Gee's host is usually what everyone's Work runs on, and it
  tends to break right when he is leaving. Before going live, ask: does a host that has not updated still connect, keep
  its session and answer? (R154 checks a hub restart keeps every host's session.)
- Hosts and hub watch each other: the host's poll is a heartbeat both ways (the hub's answer carries its own beat). Both
  log when the other went away and for how long, and reconnect within seconds as if nothing happened; `hub_status`
  shows each AI host up or down and since when.
- A host only restarts or updates when nothing is in flight and nothing came for 3 minutes. A host in steady use never
  gets those 3 minutes, so after an automatic update has waited 30 minutes it takes the next moment with nothing in
  flight (5.7.2): the restart takes seconds, the hub keeps the session (R154) and holds a job that arrives meanwhile for
  up to 40 s until the host picks it up.
- Swapping what runs the hub (run.js → vr-run, the JavaScript hub behind → the Rust hub alone, 5.6.0) is one hub
  restart and nothing else for a host: the host link (`/node/*`) has been the Rust hub's since 4.0, every host keeps
  its session across a restart (R154), and a host that has not updated keeps working (R152). Do it at a quiet moment
  (`/api/status` from the server says `busy: false`, hub_status shows no shared Work session), announce it first, and
  watch `/api/status` come back; vr-run's own fallback (the previous good build; for the first swap also the
  JavaScript hub) covers a bad build without anyone's hand.

## The JavaScript hub stays as the last fallback

Sponge, 2026-10-24: *"we leave JavaScript as a fallback … so that while a lot of newer stuff might not work if it falls
back to JavaScript, we still have something that works enough to fix it and keep working. Moving forward we need at
least 1 if not 2 Rust fallbacks when we get to stable versions, so that we only use the non-updated JavaScript version
if all else fails."*

- **The order of service** (vr-run with `rustHub.alone`; `/api/status` shows it as `serving`): the newest Rust build
  (`rust`), the previous good build (`rust-fallback-1`), the one before (`rust-fallback-2`), and only when all of those
  fail the JavaScript hub alone (`javascript-fallback`), said loudly in the log, the chat and /api/status. The Rust hub
  serves alone; keep-builds.sh keeps the current build + 2 good ones, always.
- **JavaScript is frozen, not removed.** bridge/server.js (and what it needs) is the last resort. A new feature is built
  in Rust and does not have to exist in JavaScript. But the JavaScript hub must keep booting and serving the basics on
  every tree we ship: sign-in, chat, the board, Work with Claude, the AI host link, so a broken release can be fixed
  from it. The suite keeps the check (R192, `node bridge/test/js-fallback.js`); it must stay green.
- **Shared data stays readable by it.** Every change that touches a data file both hubs read (accounts, sessions, chat,
  board, notes, work.json, ai-hosts.json …) keeps the JavaScript hub able to read it: add fields, never rename or
  re-shape what is there; a Rust-only file is fine, a changed shared file is not.
- **Before every go-live the run checks the fallback chain** (two good Rust builds kept, the JavaScript hub boots), and
  it never removes the JavaScript hub without Sponge's explicit word.
- Going back from `alone` to the JavaScript hub behind the Rust one is one config flip and a graceful restart
  (deploy/full-rust-swap.md).

## Finish the whole job, test it in throw-away hubs, go live once

Sponge, 2026-10-24: *"we dont restart vibe roller, and use throw-away tests, until ALL sub agents are done, and all work
is done … it's better for us to accumulate changes until everything is done and complete, in all parts … we should go
live with more changes at once, that have been tested in throwaway, compared to going live a bunch of times during the
middle of development."*

- **Accumulate, then go live once.** Work in progress is committed on `work/<username>` (and the work branches of the
  other projects) and stays there. Nothing is merged into develop or taken live while any part of the job is still
  being built: not "most of it is done", all of it. Then one merge, one go-live, with every part in it.
- **Test in throw-away hubs only.** The regression suite (`node bridge/test/regress.js --no-prod`, normal and
  `--rust-hub`) runs its own scratch hub on its own ports with its own data, and is the place to try a change. The
  live hub is never restarted to try something, and nothing is shipped to see whether it works.
- **A run never ends while its agents work.** A Work run is one Claude process per message; it ends when the reply is
  sent, and every background agent it started dies with it, mid-edit (2026-10-24: this, not the hub, cut the agents
  off again and again all day — the live hub ran without a restart from 04:46). So a run that has started agents keeps
  working until each of them has reported, has been reviewed, tested and committed, before it sends its last message.
  It tells the person it is still going (a short progress line is fine) instead of ending the turn. When an agent is
  cut off anyway, the next run resumes it from its transcript first, before anything new.
- **One go-live at a time, at a quiet moment.** When the whole job is done and both suite modes are 0 failed on the
  final tree: announce it, merge, go live, and stay in the run until the deploy log says the new version is verified
  (the graceful restart waits for the shipping run to end, so the check is the next run's first step if it has not
  happened yet). Then the AI hosts update by themselves.

## Testing law: tests check what the code does

Sponge, 2026-10-25, adopting five testing rules: *"Can we implement some things like this as laws?"* They hold for
every project: the hub's suite (`bridge/test/regress.js`), the cargo tests, and the tests of Jcode PGM and the PGM
products.

0. **Test what the code does, not how it does it.** A check drives the real thing (the scratch hub over HTTP, the real
   binary, a real git remote) and looks at what comes out. If a refactor that changes no behaviour breaks a check, the
   check was wrong: rewrite it to watch the behaviour. Don't re-match the new source. A static check (a regex over a
   source file) is only for things with nothing to observe at run time: a law's text, the `.gitignore` whitelist, "the
   hub's page is never given command X". Don't add a new one where a behaviour check is possible.
1. **Name checks like sentences.** A check's label says what should happen, in the words of the person it happens to:
   "a merge never pushes to upstream", not "R193 pushAll". The R-number is its id, not its name. The detail says what
   was actually seen, so a red line explains itself without opening the code.
2. **Fix or delete a flaky check the same day.** A check that fails now and then teaches everyone to ignore red,
   including the red that matters. Never run the suite again until it happens to pass and ship that. Never paper over
   it with a retry or a longer sleep you can't explain. Find the race and fix it (in the check or in the code; a flaky
   check often points at a real race). If it can't be fixed today, take it out and put a board task on it. "0 failed"
   only means something when every failure is real.
3. **Coverage is a floor, not the goal.** "0 failed" and the number of checks say the known cases still work, not that
   the change is right. Every change adds or extends a check for what it does, and especially for how it fails: the
   bad input, the older AI host, the push that is refused, the deploy that rolls back. A passing suite with no check
   for the new behaviour is not done.
4. **A bug gets a failing check before its fix.** First write the check that reproduces the bug and watch it fail on
   the current code. Then fix it and watch it pass. That proves the fix works and keeps the bug from sneaking back. The
   CHANGELOG names the check (R193 for the push to upstream, R194 for the fallback builds). A feature not built yet gets
   a `spec()` the same way (it says SPEC until the feature makes it pass).

## Library law: reused code lives in a library

Sponge, 2026-10-22: *"new libraries (and existing libraries) need to be developed or extended when there is code that
is going to be re-used amongst projects, to help reduce and re-use when possible."*

- Code that two projects need (the hub, the AI host, a PGM product, Jcode PGM, a plugin) is written once, in a
  library, and used from there. Before writing it, look for an existing crate or module that already does it or
  nearly does; extend that one rather than start a copy.
- The libraries are **pgm-libs** (`pgm-core`, `pgm-identity`, `pgm-hcom`, `pgm-ai`, `pgm-collab`, `pgm-dist`,
  `pgm-net`, `pgm-product`; mirrored from `native/crates/*-internal`) and what grows next to them (the Jcode PGM
  plugin SDK and host, the harness interface). A new library is right when the code has no home in those; a new
  crate inside a product is not (it cannot be reused from outside).
- Copying a function between projects is the signal: stop, move it into the library, bump the library, use it from
  both. The JavaScript hub's twin copies were the cost of not doing this (the "4.1.0 is ready" popup was a two-copy
  bug).
- A library change follows the product release checklist: bump its version, regenerate the lock, build `--locked`,
  tag on Forgejo, then bump the users.

## Dev hub law: develop runs on dev, live only gets what ran there

Sponge, 2026-10-27: *"develop would get its own like dev.portal.unityailab.com that is usable with our existing
credentials, but allows us to test more changes more rapidly, while keeping the working version as-is so we dont have
to deploy live to actually test anything."* Spec: team note plans/dev-hub.md.

- **Two hubs, one team:** live (`portal.unityailab.com`, port 7777) runs Forgejo's `main`; dev
  (`dev.portal.unityailab.com`, port 7778, `/srv/apps/VibeRoller/dev`, config `"instance": "dev"`) runs `develop`.
  Both are fully usable with the same accounts.
- **Merging into develop deploys to dev** by itself (its own auto-deploy, health check and rollback). Dev is where
  changes are tried, often. Dev may break; live may not.
- **Nothing goes live that has not run on dev:** `worktree.js live` refuses unless the dev hub has verified the exact
  commit being promoted. `--skip-dev "<reason>"` exists for when dev itself is down, and the reason is recorded.
- The suite (both modes, 0 failed) is still required before a merge into develop. "Accumulate, then go live once"
  applies to **live**: many merges may reach dev between two go-lives.
- **Each hub keeps a full copy of the data, and only the bridge moves data between them** (both ways, newest change
  wins per record, the losing value is kept). Dev never writes live's files, and live never writes dev's. Nothing made
  on dev may be lost when it ships.
- **One-hub jobs run on live only:** the Forgejo mirror, workflow triggers, the chat agents, product registrations and
  AI-host updates are off on dev unless a test turns one on (plans/dev-hub.md § 2b), so nothing happens twice.
- **AI hosts connect to live; dev borrows them over the bridge** (plans/dev-hub.md § 9): a person on dev gets the AI
  live gives them (same scopes, caps and owners, counted once on live), and a run's tools stay on dev.

## Build law: fast builds, bounded growth, clean on a major version

Sponge, 2026-10-27: *"a law would need to be put in place to clean build only … which means we arent bloating any build
cache."* Sponge, 2026-11-25, replacing it: *"only run fresh builds like ever major version change like 1.x.x going to
2.x.x … minimize the build-to-build growth … keeping the builds realativly optimized … 30-40 minutes upwards of an hour
is just... somewhat insane."*

- **On the team's server every Rust build goes through `/srv/apps/sharedwork/_agents/build-env.sh`**: one shared
  compile cache (sccache, capped at 20 GB, least recently used dropped first) and a **kept target folder** per project
  and profile under `_agents/targets/` (never inside a checkout). `native/build.sh`, `native/build-products.sh` and the
  suite's native build do this by themselves; a Jcode PGM release is `_agents/build-jcode-release.sh`, the Desktop
  packages `_agents/build-desktop.sh`.
- **After every build `_agents/build-sweep.sh` bounds it**: artifacts unused for 7 days go, a folder over 15 GB loses
  its oldest artifacts, a kept folder nobody built in for 14 days goes entirely.
- **Clean only when it matters**: a new Rust toolchain or a new MAJOR version of the project (1.x → 2.x) empties the
  kept folder, and the next build starts fresh. `VR_CLEAN_BUILD=1` forces a temporary folder deleted afterwards (the
  old way), and that is also what every machine without `build-env.sh` gets.
- **Build once**: what a release already built is bundled as it is (the Desktop packages take the Jcode PGM release's
  `jcodepgm` when it is the submodule's commit) instead of being compiled again.
- **Output stays optimized**: release profiles keep their LTO and `codegen-units = 1`; speed comes from the cache and
  the kept folders, never from a bigger or slower binary.
- What stays besides: the finished builds the fallback chain keeps (current + 2 good, `native/dist/`), the published
  release files and the crate download cache (`~/.cargo/registry`).

## Nothing breaks, and nothing is lost

- The server's auto-deploy (`deploy/autodeploy.sh`) snapshots the hub's data before every deploy and checks that the new
  version comes up. If it does not, it goes back to the last good version by itself and says so. Deploys never touch
  data (accounts, chat, board, notes, pictures are gitignored).
- Hub changes stay compatible with older AI hosts: a host that has not updated keeps working. A host never has to update
  for the hub to keep working; updates reach hosts by themselves through the hub (a host can switch that off).
- Before going live: the regression suite reports 0 failed, and afterwards the deploy log is watched until the new
  version is confirmed up.
- One request's failure is that request's alone (5.4.0): the Rust hub answers it 500 and logs it; it never aborts,
  every lock recovers from a poisoning, and a background loop that fails is started again. The full-Rust hub (no
  JavaScript hub behind it) is specified in the team note plans/full-rust-hub.md: each step has spec checks in the
  suite (`spec()`, R174–R179) that say what the hub SHOULD do before it is built.
