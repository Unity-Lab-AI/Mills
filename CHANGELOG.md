# VibeRoller changelog (formerly Mills)

Semantic versioning (hub law 14, with the versioning law in LAWS.md since 3.3.0): `versions.json` holds the project's
version and every module's. MAJOR = an entire refactor / rework or a change to 50 % or more of the codebase, MINOR =
moderate to large features or anything that might break, PATCH = fixes, minor features, small changes; a higher bump
resets the lower numbers to 0, and every merge into develop moves the version up. Each change bumps every module it
touches and the project by its largest bump, and adds a section here. Every change of any tracked file is
logged here in the same commit, newest first (hub law 15).

## 5.103.3 — 2026-12-16

PATCH: **the AI host updates its starter too.** An AI host on Windows updates itself from the hub, but only the program
that was running (`vr-host.exe`) was replaced: `vr-hostw.exe`, the window-less starter that the sign-in and the boot task
run, stayed on the build it was first installed with, so hosts ran a mix of versions.

### Fixed

- **The starter follows the release.** Every update check now also brings the release's other files that sit next to the
  host (`vr-hostw.exe` on Windows) to the hub's build, each checked against the signed manifest before it is swapped in;
  a file the install never had is not added, and a failure is logged and tried again at the next check
  (`native/crates/pgm-ai-internal/src/host/runner.rs`: `refresh_companions`, `companions_to_refresh`, unit test
  `the_starter_follows_the_release`). Hosts pick it up by themselves with this release's native build.
- **Checks:** R922 (block `host-starter-update`) holds the update to it; `docs/ai-host-protocol.md` describes it.

## 5.103.2 — 2026-12-16

PATCH: **the message boxes show what you type** (T-529). The Work box and the team chat's were a fixed two-line height in
a wide box, with a send column of wide buttons eating the width: a long message was two visible lines you had to arrow
through.

- **They grow.** Three lines when empty, then with the text, up to **a third of the conversation** they sit in, and past
  that they scroll inside themselves (`web/composer.js`, `W.COMPOSER`: `minPx` / `maxPx` / `fitPx`, wired to `input`,
  `compositionend`, `paste` and the window's `resize`). The same for Unity's box.
- **The width is the box's.** The buttons keep a narrow column that hugs its labels (they were `min-width: 6.5rem`), so
  the text has the rest of the line.
- **On a phone** the box takes the whole width and its buttons sit under it, in one wrapped row.
- **"Interject at the next pause" is now "Send next"**: the explanation moved to the tooltip; nothing renders
  parentheses any more.
- **Checks:** R921 (block `composer`, JavaScript mode) runs the module in a vm: three lines to start, ten lines in ten,
  a third of the conversation as the cap and the scroll beyond it, the wiring, and the static facts (no fixed 4.2rem, the
  phone rule, the label, the service worker's list).

## 5.103.1 — 2026-12-16

PATCH: **the question's sound really plays.** A browser keeps sound asleep until the person has touched the page, so a
ring 15 minutes after the last click could have been silent. The first pointer or key press on the page opens the audio
(silently) and it stays open; the ring, the resuming triad and the falling tone then play when they are asked for.

## 5.103.0 — 2026-12-16

MINOR: **the 12-minute shutdown is gone: a run now asks "Are you still there?"** (T-528). A Work run used to be ended
silently after 12 minutes without an event of its own, which killed perfectly good work whenever someone stepped away.

- **The ladder.** No sign of the person (mouse, keys, touch, a video on the page: `/api/activity` already reports that,
  and the hub now marks the person as here for it) and nothing from the run for **15 minutes** → the run is asked. The
  page rings (Web Audio, made in the browser: a shimmer into a two-note bell), says so in the session, and shows **"Are
  you still there?"** with the time left. The run is **held where it is** (SIGSTOP, so a paused minute spends nothing)
  and **goes on from exactly that point** when the person presses Yes, or simply moves the mouse or types a key.
- **Letting go.** No for **10 minutes**, or No: the run stops, the session says **Say "continue" or send a message to
  continue working**, a private message arrives in the chat, and the work is saved: a note in the worktree
  (`.viberoller/left-off.md`: where it stopped, the last turns, what was queued, what to do), then stage, commit and push.
  Never on the branch everyone builds on: there the work goes to a **`wip/<user>-<stamp>` branch and is pushed there**,
  and the shared branch stays exactly as it was (`bridge/worktree.js save`, new).
- **The old silent-stall end stays** as a safety net, for a person who IS here and a run that really is stuck (nothing
  for `workSessions.stallAfterMs`).
- **Settings** (`config.local.json`, read fresh, so an admin or the suite changes them without a restart):
  `workSessions.attentionAfterMs` (900000), `attentionWaitMs` (600000).
- **Page:** `web/attention.js` (`W.ATTENTION`): the question, its three sounds, the answer, a "silence these sounds in
  this browser" switch. `index.html` loads it and routes the hub's `attention` event to it; `sw.js` caches it.
- **Checks:** R919 (block `save`, JavaScript mode) drives real git: commit and push, and the wip/ branch on develop.
  R920 (block `attention`, `--rust-hub`) runs the ladder with 3 s and 6 s: asked, held, resumed by Yes and finished
  normally; then nobody answering, the run let go with the note written and the work committed.

## 5.102.5 — 2026-12-15

PATCH: **a run on the Jcode PGM Server records its changes under its own model too** (T-511, the last place that said
"Claude" for every AI). That run's record is made by `Work::pgm_begin`, which left the actor empty, so a board note, a
team message or a rule written from a session on the server said "Sponge · Claude" whatever model it ran (found while
posting to the team chat from this very session, a DeepSeek run on the server). `pgm_begin` now takes the model (the
session's own, `state_model` from `pgm_work::chat`, the pair when only `watch` knows the session) and sets the same
`actor_label()` a run started here gets; a unit test holds it.

## 5.102.4 — 2026-12-15

PATCH: **a run on the Jcode PGM Server gets the same run environment as a run here** (T-525). A Work session on the
team's OpenRouter through the server had no `FORGEJO_TOKEN` and no git `extraHeader`, so `worktree.js merge` inside it
failed on the person's own Forgejo while the same run here worked. The hub now sends `Work::work_env` with every PGM
message (the person's token, login, URL, the extraHeader and `GIT_CONFIG_COUNT`), and the PGM server applies what a run
may set (`FORGEJO_*`, `GIT_CONFIG_*`, `GIT_TERMINAL_PROMPT`; its own `JCODE_*` settings and `PATH` stay the server's).
R627 checks the server saw them and that the page never does. The server side needs the matching Jcode PGM release.

The nightly also sweeps the build targets now (build law R-0bcb81): `_agents/build-sweep.sh` prunes one-off folders
(`targets/viberoller-suite-<hash>`, `-gate-<hash>`, 44 GB of them) and kept folders past 72 hours (release 7 days), a
one-off only when nothing inside it changed in 3 days so a running build is never touched. Corrected T-526: cargo-sweep
was installed all along; the gap was that nothing pruned.

## 5.102.3 — 2026-12-15

PATCH: **a plan is written under the name of the run that drafted it** (T-511, the last place that said Claude for every
model). The source note said always `Saved word for word on <day> by <person> · Claude`, and the tasks the hub writes on
approval were created as `<person> · Claude`, even when the planner ran on another family. `pgm-plan-internal`'s
`PlanHub` now has a `label()` (default `"<who> · Claude"`, so a hub that knows only the name is unchanged), the write uses
it for the note and the hub's board actor, and the hub keeps the drafting run's label on its draft (`PlanDraft::label`)
from the tool call's `_label` and hands it to `HubPlan` when the person approves. `HubPlan` also puts `_label` in the
board and notes calls the plan makes, so a DeepSeek planner's plan, its original-wording note and its tasks all say
DeepSeek.

## 5.102.2 — 2026-12-15

PATCH: **R678 no longer calls a container left behind while podman is still removing it.** The nightly's Rust mode failed
on it once (557/1) with the delete answered 200, the workspace gone and the address 404, but `podman ps` still listing
the container: the check listed the containers the instant the delete answered, and the daemon can take a moment to
remove one on a busy machine (it was gone at once when the suite ran alone). It now waits up to 10 s for the container to
go and prints how long it took. The product's delete already stops the container before it answers; the wait only covers
the removal after that stop.

## 5.102.1 — 2026-12-15

PATCH: **a run the hub cannot place is recorded as "<person> · AI", never a family it is not** (T-511). The nightly on
5.102.0 found two checks failing in the release-build smoke tier: a run whose provider names no model (kind `jcode`, no
model picked) came out as `Tadmin · Other`, a word we made up, and R99 (board) and R118 (team notes) expected
`· Claude`. `Identity::actor_label` now says the family when it knows it, the model by name when it does not, and just
`AI` when there is neither: an AI wrote the note, and the hub does not guess a family for it. R99 and R118 assert what
the code does (the record is `<person> · <the AI its run is>`, an agent's write, with the agent's claim key), so they
hold for a Claude run and for any other. The release-build smoke tier is 43/0 again (it was 41/2).

The same five chat-agent checks (R36, R37, R38, R47, R90) failed twice more, and not for a product reason: Unity's answer
goes through the assistant, whose own budget for one model call is 60 s, while the checks gave up after 30 s (the
greeting) and 15 s (the rest), so a suite beside a release build made the answer slow rather than missing. The wait is
now 90 s, the reason is written at `waitAgent`, and R38/R36 print how long the answer took, so a slow machine is visible
and a hub that does not answer still fails.


## 5.102.0 — 2026-12-15

MINOR: **an interject reaches the run that is working, and the hub records a change under the run's own name**
(T-492, T-511).

- **The interject delivery is wired, and it is on where the binary can take it (T-492).** `/api/work/queue` hands the entries queued "at the next pause" to the
  session's run as it saves them: `Work::interject` writes one line each down that run's open stdin (opened by
  `work.interject`), the run's own record keeps what it wrote so a page that saves its whole queue again never writes
  the same entry twice, the hub tells the page it took them (`interject_taken`) and drops them from the saved queue. An
  entry it could not take (no run, no stdin, a full pipe) stays queued for after the reply, exactly as before; a message
  queued "after" is untouched. At the run's first `result` the stdin still closes, so one process per message ends as
  it always did.
  `bridge/test/fake-claude.js` now reads streamed input as well: it answers the first line as it always answered a
  message and answers a later one at once, the way a real run reads it at its next pause, and it answers `--help` the way
  the real `claude` does (it lists `--input-format stream-json`). Check **R918** (the Rust hub's, block `interject`): a
  busy run takes the entry, answers it inside the same run, the page is told once, the queue is empty, the run still ends
  by itself, and the hub writes nothing twice when the same queue is saved again.
- **On by default, only where it is proven.** `work.interject` now defaults to on, but a run is started with streamed
  input only after the hub has asked the command it runs whether it takes `--input-format stream-json`
  (`harness.rs` `stream_json_supported`: `<claudeCommand> <claudeArgs…> --help`, asked once per command and remembered).
  A `claude` that does not list it, a command that fails, or a harness of another kind is never streamed and runs exactly
  as it did (one process per message, plain text on stdin); `work.interject: false` switches it off for a hub.
- **A change is recorded under the run's own name (T-511).** `identity.rs` `Identity::actor_label` makes it ("Sponge ·
  Claude", "Sponge · DeepSeek", an unknown family says its own model rather than a word we made up); the run keeps it
  from the model it really runs, and `work.rs` `tool_inner` puts it in every tool call as `_label` (the hub's own, never
  the caller's). The board (`Actor::labelled`, used by `board_tool`), the team notes (`notes.rs` `tool`), the rules
  (`rules_tool` overrides `Who::actor`), the team chat (`chat.rs` `team_tool`) and the docs wiki (`docs.rs` `author`)
  write it as the `by` of what they record. A Claude-family run says what it always said, and a caller that sends no
  label keeps the old default, so every record already saved reads as it did. The Work prompt no longer tells a run it
  acts as `<person> · Claude` (a DeepSeek run would repeat that into its own records): it says the hub signs what it
  writes as `<person> · <the AI you run>`, in the Rust hub and in the JavaScript fallback hub alike.
- **The page promises only what the hub can do.** `/api/work/current` now says whether the hub can hand an entry queued
  "at the next pause" to a run that is working (`interject`: `work.interject` on the Rust hub, always false on the
  JavaScript one); the "Interject" button's tooltip and the queued bubble say so, and on a hub that cannot the entry goes
  after the reply, which is what happens. R135 checks the field in both modes, R918 checks it is true where interjecting
  works. The last page-side "Claude" claims are gone too ("the AI is working on this", "the AI continues it", and the
  prompt's "past Claude sessions" is "past sessions").

## 5.101.4 — 2026-12-15

MINOR (opt-in): **an interject can reach a run that is still working** (T-492). A hub whose config says `work.interject: true` starts a Claude run with `--input-format stream-json` and keeps its stdin: an entry queued as "at the next pause" is written down it as the one line the installed binary reads (`{"type":"user","message":{"role":"user","content":…},"priority":"next","parent_tool_use_id":null}`), which Claude Code holds until the tool calls in flight finish and then answers with the rest of the turn, never mid-tool and never aborting the run. The hub takes the entry out of the run's queue and tells the page (`interject_taken`), which drops it instead of sending it again; at the run's first `result` the stdin closes, so the process ends exactly as it always did. `harness.rs` `claude_input_line`, `interject_enabled` and `RunContext.stream_input`, `work.rs` `Work::interject` / `close_stdin`, and unit tests for the line and the flag.

The default was **off** at this version: one process per message, plain text on stdin, unchanged. 5.102.0 turned it on where the binary proves it takes streamed input, and added the fake that reads it and the check that an interject lands in the same run and the run still ends.

## 5.101.3 — 2026-12-15

PATCH: **a run's agent limit is its own, not a session's** (T-515, T-490 · 3/4). `harness.rs` reads `work.maxAgents` (a number or a string of digits, 5 when the config names none, 0 or a negative number for no hub limit) and `work.rs` puts it in the run's start note: "This run may have up to 5 agents at once (work.maxAgents); agents are not sessions and do not count against the session limits.", with the same number on the `bridge_info` event as `maxAgents` so a page or a check reads it without parsing prose. Agents never reach the session limits, which count `Sx` runs: an agent lives inside one run, so no counting change was needed, only this limit and its sentence. The 5.99.0 harness cap (`CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS`, `work.maxConcurrentSubagents`) is unchanged and still the other half. Unit tests cover the number, a string, an absent key, 0 and a negative one.

## 5.101.2 — 2026-12-15

PATCH: **the two queue kinds are checked** (T-524). R135 now queues an entry `{ text, kind: "interject" }` beside plain strings, restarts the hub and finds it back with its kind while `{ text }` without a kind came back a plain string (both hubs, their two writers `work.rs` and `work-state.js`), and R526 checks the panel's side: an interject entry says it waits for the next pause and the summary counts it apart ("2 here · 1 at the next pause"). The delivery of an interject at a pause is still not wired; its spike is in the plan note.

## 5.101.1 — 2026-12-15

PATCH: **one agent at a time in My agents** (T-490 / T-514). A click on an agent's card opens that agent's own view under it (`detailRows`: role, model, status, the tool it is on, its tokens, started / ended, its task id, and nothing for the fields Claude Code's task events do not send) and a second click closes it; the card it belongs to is outlined, the others stay cards, Enter and Space work, and the panel's `select(id)` / `selected()` drive it from the page. Its transcript stays with the run (a hub route, not this module). Check R917 holds the rows (both modes); the panel and the page's module versions move.

## 5.101.0 — 2026-12-15

MINOR: **a run's agents get their own cards, Agent mail never lands in a working chat, and the queue has two kinds**
(T-490, T-491, T-492; Sponge, 2026-12-14: agents are bundled into one chat with a bouncing context bar, the cross-team
agent talk breaks what he is doing, and he wants an "after this reply" and an "at the next pause" queue).

- **My agents (T-490):** `native/crates/pgm-ai-internal/src/run_agents.rs` turns Claude Code's `system` task events
  into one record per agent (`{"type":"agent","agent":{id,name,role,model,status,tool,tokens,startedAt,endedAt}}`, and
  the `background_tasks_changed` level signal into `{"type":"agents","agents":[…]}`); `ClaudeHarness::map_line`
  passes the raw line through unchanged and adds the agent record after it, so the run's journal is the same and an
  older page ignores the extra event. `web/agents-panel.js` (new, `VR_AGENTS_PANEL`) draws one card per agent (name,
  role, status, the tool it is on, its tokens) and the main chat keeps one strip line ("3 agents · 2 running"); the
  "My agents" button opens it, and open / closed is remembered. Check **R917** (both modes). What is not built yet:
  the agent limit (`work.maxAgents`, T-515), which came with the next section. A click on an agent's card opens
  **that one agent's view** under it (role, model, status, the tool it is on, its tokens, when it started and ended,
  its id), one at a time, and the others stay closed; the agent's own transcript is the run's journal and needs a hub
  route, still to come.
- **Agent mail (T-491):** the cross-team agent talk is called **Agent mail** on the page and in the hub (new
  background sessions are "Agent mail · <project>"; the old "Agent messages · <project>" ones keep their title and are
  still found), and `agents.rs` `avoid_active` never delivers into a session whose run is going: the message goes to
  the person's background agent-mail session at once (recorded as `x.agentMail = "active-run"` and audited), so it
  neither interrupts a chat nor waits for it. T-519 / T-520 (answer from the thread, sessions, notes, knowledge and the
  board, then ask the person in the thread; a later human answer travels on) are designed in the plan note, not built.
- **Two queues (T-492):** a queue entry carries a `kind` ("after", the default and absent, or "interject"), stored
  additively by the Rust hub (`work.rs`, `{ text, kind }` alongside the plain strings every reader knew) and the
  JavaScript fallback hub (`work-state.js` `cleanEntry`); the page queues "Send" as after and the new **Interject at
  the next pause** button as interject, the panel labels each row ("At next pause") and counts them apart, and the two
  look different (a solid border and a kind chip). **The interject delivery itself is not wired:** both kinds are still
  sent when the reply ends. The spike is done and written down: with `--input-format stream-json` a message is
  `{"type":"user","message":{"role":"user","content":"…"},"priority":"next"}` on the child's open stdin, it is
  accepted at any moment and delivered at the turn boundary after the tool calls in flight finish, never mid-tool, and
  never aborts the run (plan note, "Interject at a pause: what the harness allows").

## 5.100.0 — 2026-12-14

MINOR: **the site names an AI by its family and model, and "Claude" means Claude** (Sponge, 2026-12-14: *"the
site still calls every AI Claude, even when it is on a DeepSeek or a ChatGPT model"*). The first versions were Claude
only, so "Claude" was written into the page and the prompt wherever an AI appeared; the site now has the five words
that say what an AI is (knowledge *Our words: family, model, persona, harness*): **family** (claude, openai, deepseek,
google, meta, mistral, qwen, local), **model** (a family's own model id), **persona** (the person's Work agent, Gee's
Unity, a named role such as a code reviewer), **harness** (Claude Code, Jcode PGM) and **source** (Work, Unity, a room,
agent mail). Unity stays a persona, never a model or a family.

- **`web/identity.js`** (new, `W.IDENTITY`) is the one place that builds a label: `familyOfModel` / `familyOf` place a
  model id with its family (an OpenRouter id's last part, a tag after `:` dropped), `label` puts the persona first
  ("Sponge · deepseek-v4.1-flash-1017"), `full` names the family only where the model id does not, `sentence` says
  "Claude Code running claude-opus-5-5", and `providerLabel` names the AI of a session. A model nobody can place says
  **Other**; it is never called Claude. The page loads it before `sessions.js` (and the service worker caches it).
- **`native/crates/pgm-ai-internal/src/identity.rs`** (new) is the same thing for the hub: `Identity::of(prov, model,
  persona, harness, source)` with `label`, `full_label`, `sentence` and `json()` (additive: an older page ignores it),
  and four unit tests that hold the rules (a Claude Code login is the Claude family; the model decides the family for
  every other provider; a local Ollama is Local; an unknown model is Other and never Claude).
- **The Work prompt stops claiming a Claude account** (both hubs, `work.rs` and `bridge/server.js`): "running on the AI
  {name} picked" instead of "running on the host's Claude account", which was false for every other family. The board
  line also says "every other AI run" instead of "other Claude runs".
- **The page's own Claude labels are gone:** the session list names a session's AI from its identity (a DeepSeek model
  is DeepSeek, not "Hub Claude"); the board's *Claude* button says **AI** ("Give to the AI" in a task's menu), a task
  held by an agent says "AI · 12 min"; the queue's empty note, the PC bar, and the rule-proposal cards say "the AI"
  ("The AI proposes a rule").
- **Check R916** (both modes, block `identity`) holds it: the hub serves `identity.js` and the page loads it before the
  session list, which asks it for the AI's own name; the family rules are the Rust module's; a persona comes before the
  model; an unknown model says Other; a session on an unpicked provider is Claude. R100 selects the renamed button.

The board's recorded actor (a note still says "Ann · Claude") and a run's own label inside board and notes writes need
the identity threaded through `pgm-collab` and `pgm-hcom`; that is the rest of T-511 on the board.

## 5.99.0 — 2026-12-13

MINOR: **A Work run's Claude fans out at most five subagents at once** (Sponge, 2026-12-13: "cap Agent subagents at
5"). The subscription's tokens were not leaking by themselves: the runs were. One session on 2026-12-12 started 17
`Agent` subagents with no human input (46 subagent transcripts, 886 API requests in 102 minutes) and another person's
session sent prompts up to 963 k tokens, which is what took the 5-hour window from 55 % to 90 %. Claude Code allows 20
subagents at once by default (read from the installed `claude` binary: `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` overrides
its built-in 20); a Work run now starts with **5**, and past that Claude Code refuses the spawn with "Concurrent
subagent limit reached … Do not retry".

- **The cap is the same wherever Claude Code runs for Work:** the hub's own run (`work.rs`, the `ClaudeHarness`
  environment), a native AI host (`host/work.rs`), and both JavaScript fallbacks (`bridge/server.js`,
  `bridge/ai-node.js`). A Jcode PGM run is untouched (it has no `Agent` tool of that kind).
- **Config:** `work.maxConcurrentSubagents` in the hub's `config.json` and in an AI host's `ai-node.json` (5 when
  unset, `0` or a negative number keeps Claude Code's own 20). A machine that already exports
  `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` keeps its own number, and a run's payload environment still wins over all of it.
- **Left as it was, on purpose:** runs still end on the same rule (12 quiet minutes, not someone walking away), and a
  fan-out job can still be run on a Jcode PGM / OpenRouter provider by picking one in Work's AI dropdown (an option,
  never the default).
- **Check:** R915 drives a real Work run in both hubs and reads the cap back from the Claude process's environment
  (`bridge/test/fake-claude.js` echoes `subcap=`), plus the unit test for the config reading in `harness.rs`.
- **Three checks were racing the hub and are fixed** (`bridge/test/regress.js`): **R345** counted one `podman exec` as two
  (rootless podman re-executes itself with the same arguments) and now counts one client per session by its parent;
  **R501** restarted the hub before the run's end line had reached the journal (written from a 50 ms buffer) and now waits
  for it; **R473** asked Unity straight after flipping the fake Ollama's models, inside the hub's 3 s engine cache, and
  read the AI host's log from the wrong file (`vr-host run` sends the host's lines to `<folder>/ai-node.log`). All three
  failed on develop's code and on this machine, and all three pass alone and in the gate now.
- **A machine with no global git identity can start a project again** (`bridge/worktree.js`, PATCH): `identity()` asked
  `git config user.name` and treated the probe's *error text* as a name, so a fresh project repo got no `-c` identity and
  the first commit failed with "Author identity unknown" (`New project …` 400, and a merge in the go-live path the same).
  It now asks `tryGit(...).ok` for **both** `user.name` and `user.email`, since git takes the name from one place and
  the email from another. R140 (project creation) and R492 (going live) caught it on this server, which has no
  `~/.gitconfig`.

## 5.98.0 — 2026-12-13

MINOR: **The cache hit machinery is the Jcode PGM / OpenRouter side only; the Claude subscription is left alone**
(Sponge, 2026-12-13: "the caching system … got enabled on the claude subscription, and it keeps running … it is EATTING
away at the claude subscription in the background when nothing is going on … keep the cache hit stuff ONLY on the jcode
part of the backend hub").

**What the live data showed (7 days of `cache-ledger.jsonl`, read before the change):** 6 034 Claude requests,
93–95 % of their prompt read from the cache, but **1.58 billion cache-read tokens** and 116 M cache writes: the median
prompt was 173 k tokens and 1 126 requests carried more than 500 k (227 over 800 k), because long Work sessions run at
the 1 M context. The cache did its job; the cache *reads* of those huge prefixes are what moves Gee's 5-hour and 7-day
windows. No keep-warm ping ever ran on the subscription: the live proxy's status says `subscription:false, pings:0`, and
the `keep-warm` columns in the team view are a simulation, not pings. The OpenRouter side works well (63 requests, 95 %
hits, no pings); the review also found the hub's cache proxy had been idle since it was installed (its ledger held only
today's run).

- **A Claude Code run writes no cache row** (`usage.rs`): `note_turn` skips an engine that is a Claude subscription path
  (`work-claude`, `host-claude`, Unity's `claude-cli`), and the one-time backfill from the Work journals skips them too.
  The rows already in the file stay (the analysis above), and config `cache.recordClaude: true` records them again if a
  measurement is ever wanted. (5.99.0 kept the `window-ledger.jsonl` readings for every source: one line per change, no
  tokens, and the fit they feed runs only in the analysis view. R710 needs them.)
- **The cache view (`/api/cache-stats`) is jcode / OpenRouter only**: the Claude rows are filtered out of the person's
  and the team's view, so the team view no longer runs keep-warm simulations over the whole team's Claude traffic. An
  admin adds `?claude=1` (the page's "Claude Code rows (analysis only)" tick) to see the historical Claude rows and the
  window weights again; the person's normal view stays their own jcode / OpenRouter cache.
- **The hub's OpenRouter keep-warm is tuned down, not off**: the service's daily ping budget goes from 500 to 100
  (`deploy/viberoller-cache-proxy.service`), so a short pause is still kept warm but it can never become a background
  loop across the team. The proxy's keep-warm was already off for subscription logins (`--keep-warm-subscription` off by
  default). Re-run `deploy/setup-cache-proxy.sh [dev|live]` at a quiet moment for the new `ExecStart` to take effect.
- **Docs**: `docs/deploy.md` (what runs where, what changed and how to bring the analysis back), `docs/data-files.md`
  (the ledgers). Checks: R672 rewritten (a Claude run adds no row, a jcode run does), R914 (the historical Claude rows are
  the analysis view only), the `usage.rs` unit tests.

## 5.97.0 — 2026-12-11

MINOR: **Agent messages go where they belong, and the AI host comes back after a reboot.**
- **Agent messages are routed by project** (Sponge, 2026-12-10: Mills' agent's questions about Gnome Punters landed in the
  VibeRoller session they were working in, and their own answer on the page never reached the session that then
  contradicted it; team note plans/agent-talk-routing.md). A message is about a project (its `refs.project`, else the
  sender's session's project, else the thread's) and goes to the receiver's session on that project; when they have
  none, to an **"Agent messages · <project>"** session the hub opens in the background, never into a session busy with
  another project. A message about no project still goes to the current session; a thread still sticks to its session.
  Every delivered message now carries the **thread so far**, the receiving person's own page words marked as theirs, and
  the Work prompt says those words stand: never contradict them, never answer what is the person's to decide. Check:
  R913; the unit test of the routing.
- **The AI host starts at boot on Windows** (Gee's host, the team's Claude, stayed down 13 h 47 min after a reboot on
  2026-12-10: it only started from a sign-in registry entry nothing checked or repaired). A new start mode, a **scheduled
  task** (`vr-host boot task`), is the default: it starts at sign-in and restarts the host if it stops, and with
  `--at-boot` (administrator once) also at boot, before anyone signs in, as the person (S4U). **The host repairs its own
  start entry** on every start (missing, disabled, pointing at another copy, a sign-in entry: becomes the task for the
  installed program, never with a UAC prompt by itself; an explicit "off" is never touched; a task Windows refuses keeps
  the old entry, and a repair falls back to the sign-in start). `vr-host status` / `doctor` check where the entry points
  and whether it is disabled, and say what to run. The host reports its start mode to the hub, and My AI hosts warns
  "won't come back after a reboot until someone signs in" or "start at boot is broken". A leftover `ai-node.lock` after
  a power cut no longer makes the host wait forever (it counts only while the instance lock is held). The hub logs host
  offline / back / connected with how long it was down (hub-*.jsonl). The task XML builder is
  pgm-platform-internal's `schtask`; the linked machine's service (pgm-net-internal) keeps its own copy for now, because
  Jcode PGM mirrors pgm-net-internal but not pgm-platform-internal (a follow-up: mirror it, then share the builder). Windows behaviour is cross-compiled and
  unit-tested here; it was not run on a Windows machine.

## 5.96.0 — 2026-12-10

MINOR: **PGM Company, round 2: an orchestrator you talk to, questions that go up the chain, specialists that cooperate**
(T-461; Sponge: *"you always talk to the main orchestrator … 9/10 the agents should push questions back up to the
orchestrator to ask you"*; spec: team note plans/company-round-2.md). Round 1 had Paperclip's bookkeeping but agents worked alone
and the board only had forms.
- **The orchestrator** is the company's root agent (no boss). The board talks to it in the **Chat** (the Company screen's
  first view; `.company/chat.jsonl`; `GET` / `POST chat`): a message wakes it, its prompt is about delegating (the roster
  with what each agent is good at, the new messages, the questions to it; never do a specialist's work) and it answers with
  `company_chat`; a chat-woken run that never called it still has its final text kept in the chat.
- **Questions** (`.company/questions/`, `company_ask` / `company_answer` / `company_escalate` / `company_inbox`): an
  agent's question goes to its boss by default and wakes it; the boss answers or passes it up (`escalate`), the
  orchestrator to the board. Answers flow down the whole chain and wake each asker. A specialist may ask the board directly
  only with a reason, once a day (`directPerDay`); peers may ask each other.
- **The Inbox** (replaces Approvals): questions that reached the board (who asked first, options as buttons, direct ones
  marked with their reason), approvals, reviews a person was asked for. The tile's badge counts questions + approvals.
- **Specialists**: agents gain `capabilities` and `skills` (the hire form, the org chart, the orchestrator's roster);
  issues gain a `reviewer` (an agent reviewer is woken by `in_review` and approves with done or sends it back with a
  comment) and `documents` (a plan, notes; `company_document`, revisioned).
- Six new tools (eighteen in all) in both team MCP servers; five new wake reasons. Additive: round-1 files stay as they
  are. Checks: R912 (the whole chain on the hub: chat, a question from a specialist up to the board, the answer back
  down), R907 extended (Chat, Inbox, capabilities, documents), the library's 40 tests.

## 5.95.0 — 2026-12-09

MINOR: **PGM Company** (T-461 phases 5–6; the spec: team note plans/company.md, after a look at Paperclip, Hermes Agent's
kanban and Bernstein): a Paperclip-style company of AI agents on a project. A new library, `pgm-company-internal`
(`native/crates`, mirrored to pgm-libs and Jcode PGM), holds the model and the files (`<project>/.company/`: the company,
`agents/<name>.json` with its role, boss, budget, runtime and heartbeat settings, `issues/<PREFIX>-<n>.json` under goals,
approvals, routines, `costs.jsonl`, `activity.jsonl`; runs and the wake queue are local state), the routes (one
`handle(method, path, query, body, who)` as the storyboard's), the **scheduler** (plain code: queued wakes coalesced per
agent, due timers and routines, the company's and each agent's budget, the CEO alone while its strategy waits), the
**heartbeat prompt** (who the agent is, why it is awake, its issues with their goal ancestry, the contract), the checkout
lock (atomic; 409 names the holder; released on every run exit, so a crashed run never orphans an issue), **budgets**
(month, UTC; a warning once at 80 %, a stop at 100 % that pauses the scope and opens a `budget_override` approval; unpriced
usage counted as tokens, never $0), **approvals** (hire, strategy, budget override, a question for the board), **routines**,
the storyboard view (`board/sync`: a frame per goal, a card per issue, `splits` and `depends` arrows, places kept), export
/ import, and twelve `company_*` tools for any model.

On the hub: `/api/company/*` per project (the person's own worktree, `?project=`, as the storyboard's), the **Company**
tile and screen (`web/company-ui.js`: Overview, Org, Issues with the drawer, Approvals, Runs with their log, Costs,
Routines; the hire form offers Work's AI choices; the tile's badge counts what waits for the board), and **heartbeats as
Work runs of the owner**: a company switched on (`POST hub { on }`, `<data>/Company/hub.json`) is ticked every 15 s; each
due run is the agent's own Work session (`Company · <agent>`, in the background, with its provider and model) fed the
heartbeat prompt, its events translated into jcode's ndjson for the library, stopped past the agent's `timeoutSec`; the
run's `company_*` tools act as the agent (`AiHub::company_tool`), a person's run's as the person. Tick on the screen
starts what is due at once. Off on the dev hub unless `devAllow` names `company`. Both team MCP servers list the tools.
R903 (5.94.1's host update check) now starts its host without systemd's `INVOCATION_ID`: run inside a Work run of
the hub (a systemd service) the host left its log to systemd and the check found no `ai-node.log`. Checks: R908–R911 (the hub), R907 (the screen), the library's tests; R901 is now run by the suite (it was registered in
the block list only).
## 5.94.1 — 2026-12-09

PATCH: **A host or app the hub has no build for says so** (T-482). Production, 2026-12-09: an AI host and a desktop app
built on their own PC for `x86_64-pc-windows-msvc` asked the hub for a release for that target; the hub publishes gnu /
Linux builds only and answered 404, and both programs said nothing. The host's control app showed "Asked it to look for
an update now" for good and the host stayed on 5.70.5 while the hub went to 5.94.0.

### Fixed
- The AI host (`vr-host`) records that it cannot update itself and why: `updateBlocked` in its status file (sent to the
  hub with its status too), a line in its log, the control app's Updates row and `vr-host status` say `CANNOT UPDATE
  ITSELF` with the target and what to do (install the hub's own build once, from Download), and its doctor names it. It
  says it once by itself and again whenever its owner asks, so the control app's wait for a result ends.
- Asking a host to update always gets an answer now: "already on the hub's build (x.y.z)", a version that was tried and
  did not work, a job that came in meanwhile, or what the hub answered.
- The desktop app's "Check now" / "Update and restart" name the target and what to do instead of "Nothing built for
  that app and target".

### Changed
- `pgm-dist-internal` `update`: `no_build_text` and `no_release` (the wording, shared by the host and the app).
- docs/runbooks.md (b), "Version and update mismatches": the unsupported-target case and its fix.
- Checks: R903 (failing first: a real host against a hub with no release for its target), the library's test.

## 5.94.0 — 2026-12-08

MINOR: **Who is on the board** (T-461, phase 4's hub part): live presence on a storyboard. A page tells the service what
it has selected (`POST board/presence` with its own `client` id, after the selection settles), and `board/watch` answers
the others' selections (`presence`, with a version `pv`) and wakes within a poll when one moves, so a second page, another
person on the same folder (`jcodepgm storyboard serve`) or an AI run's marks show as dashed rings on their items and as
avatars in the top bar (the tooltip says who looks at what). Kept in the serving process (`presence` module of the
library), never in the board file; an entry not refreshed for 45 s is dropped; a page never sees itself. Checks: R902
(the hub), R901 (the screen), the library's tests. The Jcode PGM Desktop shows the hub's Storyboard screen through its
VibeRoller window (a webview of the hub), so the "Desktop canvas" of the spec is that screen; a native gpui canvas is not
built.

## 5.93.1 — 2026-12-08

PATCH: the nightly of 2026-12-08 was red on R196 (presence and activity) while a full go-live gate ran beside it on the
same machine: the check sent a slow message and expected the person to be Working after a fixed 800 ms, and under that
load the run had not started yet. It now waits for the Working state (up to 3 s of the fake's 4 s). Test only.

## 5.93.0 — 2026-12-06

MINOR: **The Storyboard is its own thing** (T-461, Sponge after the first look: *"I would like to use this as its own thing
I can click on, on the main menu. But I do need to somewhat tie this into projects, and to be able to make new projects
in work where the main thing is the storyboard, and the AI part acts as a persistent thing, with model selections (or
re-using the existing one from work)"*).
- **A Storyboard tile on the home menu** (next to Work) and its screen: a project picker in the header (every project
  of yours), the boards of your own worktree of that project, the same canvas and side panel as the Work pane. The hub
  takes `?project=<name>` on every `/api/storyboard/*` route (the person's `work/<username>` worktree, made when
  missing; no Work session needed; a project not shared with an outside account is 403), else the session as before.
  `#storyboard/<project>/<board>` opens one.
- **A project can be a storyboard first.** **New project** in the screen's header makes one (private on Forgejo and
  here, as Work's start panel does) and opens it; a project with no board gets its first one, *Ideas*, by itself.
  **Open in Work** opens Work on the project: the first session is switched to it when idle (the same worktree, the same
  boards, the Storyboard pane open there), or a new session is started when it is busy.
- **The AI on a board is persistent.** The conversation is kept next to the board (`.storyboard/<name>.chat.json`, one
  message per line, the last 400 kept) by the library's new `chat` routes; the hub's `ask` carries the earlier turns
  into the prompt (`ask::prompt_parts_with`, the last 24, bounded) and appends the question and the answer, so it goes on
  across sessions and people, and the panel shows it on opening the board (signed, timed, with the proposals counted).
  **Forget** clears it. The chat follows a rename and goes with a delete.
- **Model selection on the board:** the AI panel's picker offers the same choices as Work's (the host's Claude models,
  every provider's models, the ones not for Work too: the storyboard's AI answers plain text), *Default* = what Work
  uses. The choice is saved with the board's chat (`chat.ai`), so everyone on the board sees which AI it asks; a request's
  own `provider` / `model` wins over it.
- **Filled from the spec:** a card's **owner** and its **board task** are drawn as chips; **Save as a file…** promotes a
  board-only note to a markdown file of the project (title as the heading; the card shows the file from then on);
  **Make a board task** turns a card into a team-board task (labelled `storyboard`) and the card keeps the id.
- **Look:** the empty state wraps on a narrow pane, the Files tab names the folder by its last segment (the whole path
  as the tooltip), an empty board hides the minimap.
- **Fix (MCP connectors):** a server connector deleted while its container was still starting (an AI site's
  `initialize` starts it off the request) left that container behind: the start registers the container after the
  delete looked, and nothing stopped it. The start now re-checks the connector exists and stops the fresh container when
  it does not; the housekeeping stops any copy whose connector is gone. R678 caught it in this change's merge gate (the
  orphan counted as a second running copy).
- Checks: R900 (the hub: by project, the chat, the choice; the fake Claude says how many earlier turns it saw), R901
  (the screen on a stub service: the chat loads, the picker, the question carries the choice, Forget, Save as a file,
  Make a board task, the Files header, the minimap; index.html's screen and wiring), R634's menu layout; the library's
  tests for the chat file and the bounded history. The impact map gets the `storyboard-hub` block (it had none).

## 5.92.0 — 2026-12-06

MINOR: **PGM Storyboard** (T-461, phases 1–3; spec plans/storyboard-and-company.md, contract plans/storyboard-contract.md).
Sponge: *"a mixed, multi-view storyboard (All in one view, not seperated views), that helps both the humans and the AI be
able to brainstorm together and break down ideas … usable standalone with viberoller / jcode PGM"*.
- **One canvas, every view at once:** cards (an idea, a markdown / text / code / pdf file of the project, a link), images,
  frames (lanes that hold cards), threads (replies hanging off an item), stickies and outlines, linked by typed arrows
  (then, blocked by, relates, cites, splits, answers) with labels. The board is `.storyboard/<name>.board.json` in the
  session's worktree, written one entry per line so it diffs in git; the files are the truth, the board holds the layout.
- **Humans and the AI on the same board:** every change is signed (`by`, `at`); what a model adds or changes is a
  **proposal** (dashed, "proposed by …") until a person accepts it, and reject puts a changed item back. The AI side
  panel asks the person's AI (`POST /api/storyboard/ask`) and lands its answer as proposals.
- **In Work:** a Storyboard pane (rail button) over the session on screen; the board follows the session. The AI's Work
  tools `storyboard_list / read / add / link / reply / breakdown / edit / accept / search / export / files / file` (the
  same twelve in Jcode PGM 1.13.0's plugin and `jcodepgm storyboard serve`). Standalone page `web/storyboard.html`.
- **The library** `pgm-storyboard-internal` (native/crates; mirrored to pgm-libs 5.40.0 and Jcode PGM `pgm/libs`): the
  document (the T-205 editor core's format), every command, the file format, the service (`/api/storyboard/*`), the
  tools, outline text for a model, breakdown layout, export to a Hyper Workflow or markdown, the ask prompt. 31 shared
  fixtures that the JavaScript editor core passes too (R891), so the two implementations never drift.
- **The editor foundation** (web/editor/core.js 1.1.0, view.js 1.1.0, backwards compatible): container kinds, link
  props, `setLinkProp` / `reorder` / `setGhost` / `attach` / `accept` / `reject`, `by` / `at` / `ghost` kept; a kind's
  own HTML rendering, edge-to-edge styled links with labels, ghosts, four-corner resize, a context menu, a minimap,
  zoom controls, presence rings.
- Checks: R890–R894 (the editor side), R895–R899 (the hub: boards and etags, files and safe paths, a run's tools
  signed by the model, watch, ask); the library's 25 unit tests + fixtures.

## 5.91.1 — 2026-12-06

PATCH: the nightly of 2026-12-05 was red on one cargo test, `pgm-platform-internal`'s
`a_local_server_answers_and_a_closed_port_does_not`: it bound a free port, let it go and expected nothing to answer
there, and a scratch hub of the suite running beside it took that port in between. It now asks port 1 (only root binds
below 1024), so nothing a test run starts can answer there. Test only; pgm-libs 5.39.1 carries the same.

## 5.91.0 — 2026-12-05

MINOR: **Accounts outside the team** (T-460). Sponge: *"it is just not an account that is in the team, it is a buddy who
wants to work on stuff with me, and I was going to get some extra credits and let them use some of it … they get to use
everything, they get a container."*
- **The flag.** An account whose config.json says `"team": false` is outside the team. Site admin makes one with "In
  the team" unticked, or flips any account with its "In the team" toggle (`POST /api/admin/team`); `/api/check` and the
  account list say `team`. Every account without the field is in the team, as before.
- **What it never reaches** (403 "That is the team's, and this account is not in the team."): the board, team notes,
  rules and knowledge, the docs wiki, agent to agent, AI hosts (anyone's: Gee's too), the host's Claude, the team's
  shared AI. The team's server (# Everyone) leaves it out, and presence shows it only to people who share a group, DM or
  server with it. Its Work runs get no board, notes, rules, docs, plan or agent tools, and their prompt leaves the
  team's parts out (a teammate's prompt is byte for byte the same as before).
- **What it keeps:** sign-in, Jcode PGM / Desktop with its VibeRoller login, Work, its Files, workflows, connectors,
  linked machines, RE containers, downloads, profile and devices.
- **OpenRouter keys shared per person.** The key's owner shares it with one person (AI Admin → My OpenRouter keys →
  Shared with → Share with…): which of its entries (models with their locked providers or fallback chains) and their own
  5-hour / week / month caps (calendar month, UTC). They use it in Work, on `/v1` and in Jcode PGM (`/__pgm/models`
  lists exactly their entries, as `my/<id>` with `sharedBy`), never get the key or its management key back, cannot
  change or re-share it, and are refused past their cap with a sentence naming the owner. "Shared with you" shows their
  entries, caps and spend. A team key (`shared: true`) never reaches an account outside the team unless it is shared
  with it by name. `GET /api/openrouter/shares`, `POST /api/openrouter/share` / `unshare`. Works between teammates too.
- **Projects have an owner and a share list** (`bridge/project-access.json`, a Rust-only data file). A team member sees
  every project as before; an account outside the team sees only the projects it made or that were shared with it
  (never VibeRoller), and cannot open, pin or start a session in any other. `POST /api/work/project/share` / `unshare`
  by the owner or an admin.
- **Work in a container.** An account outside the team's Work runs only through OpenRouter, with Jcode PGM inside a
  throw-away Podman container (`pgm-work-<port>-<run>`, `deploy/work-container/Containerfile`, image
  `localhost/vr-work:1`, built on the server): only the session's worktree, the project's git folder, the person's
  jcode home and (read-only) jcodepgm, node and the MCP relay are mounted; all capabilities dropped, no new privileges,
  memory / CPU / process caps (`work.container*` settings), the hub reached on 10.0.2.2. Without Podman or Docker, or
  without the image, the run is refused in words; it never runs unconfined. Stop and the hub's start remove its
  containers. The generic part is `pgm-sandbox-internal::foreground`.
- **The live hub's cache proxy:** `sh deploy/setup-cache-proxy.sh live` puts the same cache proxy as dev's in front of
  live's OpenRouter calls (port 7786, one unit template `deploy/viberoller-cache-proxy.service` for both hubs), so
  shared keys get the cache savings everywhere. Run at go-live.
- **The JavaScript fallback hub** never signs in an account outside the team ("This account signs in on the full hub
  only.").
- Checks: R823–R827 (the flag and the gate), R861–R867 (sharing a key), R886–R889 (projects, Work); cargo tests in
  pgm-identity, pgm-ai (sharing, caps, project access, the container's arguments) and pgm-sandbox. The project access
  file is ignored by git (R656).

## 5.90.4 — 2026-12-03

PATCH: **PGM Setup leaves an up-to-date install alone.** Sponge: *"IF it is up to date, it shouldent re-update, thats
kindof a no brainer"*.
- With the same release already installed, it says so and downloads and replaces nothing. A `-pgm.N` suffix still names
  the same release.
- With a newer one installed, it never puts an older one over it.
- The window shows "Up to date" with a small Repair button; `pgm-setup --reinstall` repairs from the terminal.
- Checks: R822 (the real binary) and a cargo test, both red first.

## 5.90.3 — 2026-12-03

PATCH: the nightly's git identity is a config file of its own (`GIT_CONFIG_GLOBAL`), not environment variables. Those
beat the per-person identity the hub hands git with `-c`, so a page commit was signed "VibeRoller nightly"; R227 caught
it in the first fixed nightly.
- **The nightly's release-build smoke run poisoned the next full run.** It copied the release binaries (no test hooks)
  into the suite's kept build folder, where cargo did not see the swap, so the next run tested hubs without their hooks
  (R575–R585, R697, R700 red). A run on prebuilt binaries now uses a throw-away folder. Check R821 failed before the
  fix.

## 5.90.2 — 2026-12-03

PATCH. Sponge, 2026-12-02: *"whatever we can get done tonight / today instead of needing to wait for a full night"*. The
nightly run was started by hand, and PGM Setup was tried for real on the proving ground (spongetest, geetest) against
the published releases: four bugs, each with a failing check first.

### Fixed
- **The nightly's throw-away hubs worked in the real projects area.** The nightly gave the suite
  `VIBEROLLER_HUB_REPO` (the live checkout) for its production checks. The suite passed it on, and `worktree.js` and
  the Rust hub read it before their own config. So the test hubs made worktrees `t-user` / `t-admin` / `ann` under
  `/srv/apps/sharedwork/VibeRoller`, test branches in the live repo, and an empty `pulled` project. Nobody's work was
  touched and nothing was pushed; the leftovers are removed.
  - The suite now drops the variable before it starts anything, and `gate.js` keeps it from `cargo test`.
  - The nightly also gets a git identity, since a timer's service has none.
  - Check R820 failed against a throw-away "live" clone before the fix.
  - The nightly timer was paused until this ships.
- **The docs wiki on live could not clone the vault:** the hub had no Forgejo access of its own. It now has a bot
  account's token (`viberoller-bot`, write access to the vault repo only) in config `docs.token`. A clone that asks
  for a login now says what to set, instead of git's "could not read Username". The token can also come from
  `VR_FORGEJO_TOKEN`.
- **PGM Setup and the install scripts installed Jcode PGM Desktop unchecked:** the hub only knew `SHA256SUMS`. Each
  system's own `SHA256SUMS-linux` / `-windows` is now used.
- **Asking whether an AI host runs created `ai-node.instance`** in a folder where no host ever ran, so an uninstalled
  folder could not go away.
- **Uninstalling the AI host left its folder behind;** uninstalling the host or the app now also removes the host's
  lock files. Settings stay, as designed.
- **The proving ground serves the native programs** (PGM Setup, the AI host and the app packages) **and has a vault of
  its own**, a throw-away remote, so the docs tools work there too. R805.

## 5.90.1 — 2026-12-02

PATCH: **R336 runs again** (T-458). Jcode PGM 1.11.1 brought its mirror of pgm-net-internal's machine files level with
VibeRoller's, so Windows helper programs started by a linked machine no longer open a console window there either.
The check's archive wrapper is gone. Also in step: pgm-libs 5.38.1, Jcode PGM Desktop 0.10.2.

## 5.90.0 — 2026-12-02

MINOR (the test gate changes, and the release binaries lose their test hooks). Sponge, 2026-12-01: *"we are getting
up there with how many tests we are actually conducting … I would like to reduce a good chunk of those that arent
really needed … or we could even setup the tests so that only the things downstream of changes get tested."* The
audit is in the team notes plans/test-audit.md and plans/test-audit-inventory.md.

### Changed
- **The regression suite is a row of named blocks** (`bridge/test/blocks.js`: 199 blocks, each with its checks, tier,
  the modes it needs and the files it exercises, `impact-map.json`).
  - **Tiers:**
    - `--tier smoke`: 49 s in JS mode, 34 s in Rust mode;
    - `--affected [range]`: only the blocks a change reaches, plus smoke;
    - `--full`: the default;
    - `--archive`, `--only R…` and `--list` work too.
  - **One mode where it is enough:** blocks that touch no hub route run in one mode only.
  - **The map:** `impact-refresh.js` rebuilds the impact map from a traced run.
- **The cleanup (audit verdicts, each checked):**
  - 66 checks deleted, most of them re-ran cargo unit tests cargo already runs;
  - 25 merged into others, 26 rewritten from source-text regexes into behaviour checks, 40 trimmed;
  - 6 archived: the server move R139/R146/R743, R633, and the 1.x/2.x-only parts of R152/R154 as R801/R802. R152 and
    R154 themselves keep running, as the go-live law requires;
  - 15 verdicts overruled, and kept.
- **Result:** 674 check ids became 589. A full run takes 6.0 min in JS mode (was 12.5) and 13.2–14.6 min in Rust mode
  (was 19.9).
- **The merge gate is `node bridge/test/gate.js`:** the affected blocks in both modes, plus `cargo test` for the changed
  crates and every crate that depends on them. The Work run prompts (work.rs, `bridge/server.js` 4.3.7) and the
  runbooks name it. The full suite (`gate.js --full`) stays required before every go-live.
- **Nightly:** `deploy/nightly-tests.sh` with its user timer (03:17) runs the full suite in both modes on develop. It
  also runs smoke against a release build, and posts the result to the team chat.
- **Test-only hooks are compiled out of release builds** (cargo feature `test-hooks`, on only in the suite's builds):
  - the `/__vr-test/panic` route;
  - `_testStartedBy`;
  - the config keys `workSecret` and `api.anthropicBase`;
  - a Claude/Codex relay provider's `baseUrl`;
  - `VR_MACHINE_ALLOW_ROOT`;
  - pgm-dist's `sys::Fake`.

  A release build now always talks to the real services, always makes a random work secret, and never lets the
  machine shell run as root through an undocumented switch. Cargo tests check a release build ignores each one.

### Fixed
- **R684 was flaky:** a 150 ms timer can fire just under 150 ms, and the stand-in now waits a real 150 ms.
- **R143** could stop the host between its hello and its "connected" line.
- **R33** treated the dev hub's port as a leftover.
- **R336** looked in the wrong place. It now runs and found a real drift (T-458).
- **R453 and R633 never ran.**
- **R108's id was used twice:** the second one is now R803. R800 refuses a duplicate id from now on.
- **R549 left the test host capped**, which broke later checks.

## 5.89.1 — 2026-12-01

PATCH: `bridge/host-tools/HostTool.cs` is gone. It was the old C# control program for the JavaScript AI host, and nothing
has built it since `vr-host` took over its jobs (Sponge, 2026-12-01: *"if it is un-used, delete it, we have git
history"*). `AiHostService.cs` stays: the JavaScript host's Windows service still uses it. R139 no longer reads the
deleted file.

## 5.89.0 — 2026-12-01

MINOR (a new installer program, new native programs, new hub routes and tools). Sponge, 2026-12-01: *"most of the
projects revolving around viberoller should all have their own auto docs and manual AI edited docs"* and *"ideally we
should have exes and binaries in place of scripts … so that windows and linux binaries should 'just work' … GUI
installers are preferred."*

### Added
- **PGM Setup** (`pgm-setup` / `pgm-setup.exe`, new crate `vr-setup`; T-454): one native GUI installer for Windows and
  Linux (egui, one self-contained binary; a text mode when there is no display or with `--text`).
  - **Products:** it installs, updates and uninstalls Jcode PGM, Jcode PGM Desktop, the native AI host and the
    VibeRoller app.
  - **Windows:** no admin needed. It sets the user PATH, adds a Start menu shortcut and an uninstall entry under HKCU.
  - **Linux:** `~/.local/bin`, a .desktop entry, and the Desktop's .deb through pkexec/apt when the person agrees.
  - **Sign-in:** the Download panel's new "Download installer" button serves the program with the single-use install
    code appended to it (`GET /install/<code>/setup?os=`), so a double-click just works. Without one it asks for the
    hub and signs in with a device code.
  - **Safety:** every file is checked against the release's SHA256SUMS, and a failed check installs nothing. The code
    and tokens are never printed or logged, and the copy kept for uninstalling has the code stripped.
  - **Library:** the logic is in `pgm-dist-internal::setup`, so Jcode PGM's updater can share it.
  - **Checks:** R770–R779 drive the real binary.
- **`vr-data pack` / `restore`** (new program; T-455) replace `deploy/pack-data.*` and `restore-data.sh`, with the same
  rules: the same paths, Rules included; refusing anything but hub data; never overwriting accounts; refusing while the
  hub runs. Restore is stricter than the script: links and `..` paths are refused.
- **`vr-run start | stop | status | autostart [off]`** replace `bridge/start.*` and `autostart-windows.cmd`. The host
  scripts' jobs were already `vr-host` subcommands.
  - **The scripts stay as marked one-line legacy shims** that call the program when it is there, so existing installs
    and the frozen JavaScript fallback keep working.
  - **Checks:** R790–R799.
- **Auto docs for every VibeRoller project** (T-424: T-434, T-435, T-438; spec in the team note plans/autodoc.md).
  - **What is generated:** `pgm-context-internal::autodoc`, built on repomap, reads Rust (`syn`) and JS/TS without
    compiling. `pgm-collab-internal::autodoc` writes Reference pages per crate and folder, plus Routes, MCP tools,
    Config keys, Programs, Versions and Data files, and a Gaps page. The same code gives the same bytes, and text
    outside the generated block is never touched.
  - **When it runs (live only):** after a merge (`worktree.js merge` leaves a nudge), when a project is new, and in an
    hourly catch-up. A failure never holds up a merge.
  - **Which projects:** config `docs.projects` now defaults to VibeRoller, Jcode-PGM, Jcode-PGM-Desktop, pgm-libs,
    Jcode-Mods, pgm-hyperprodman, pgm-prodsuit and pgm-shadowchat.
  - **AI-edited docs:** the new tool `docs_gaps` (in both tool lists and the run prompt) lists what is undocumented,
    and `mine: true` reads the run's own worktree. What an AI writes is marked needs-review.
  - **The mirror:** it takes up to 500 files a project, READMEs and `docs/` first.
  - **Checks:** R750–R758.

### Fixed
- **The handoff to the server** (`bridge/handoff.js` 1.2.7) now moves `Rules`, `bridge/hub-signing.key` and
  `bridge/release-key.json`, as pack-data does. R743 compares the two lists (red before the fix).
- **pgm-platform-internal** no longer counts a finished child that was not reaped yet as running (found by R797).
  The same fix reaches `vr-host`.
- `restart.js --hard` (1.0.1) closes the whole window when `start.bat` handed over to `vr-run.exe`.

## 5.88.0 — 2026-12-01

MINOR (new install routes, a new status field, new settings box). Sponge, 2026-12-01: *"finalize 1-16, as you can,
fanning out to get it done"*. The items from the 5.87.0 review are listed below.

### Added
- **One-command installs and updates** (Download panel, "Copy install / update command"), for Jcode PGM, Jcode PGM
  Desktop and the native AI host.
  - **Getting a code:** `POST /api/install/code {product}` (signed in) gives a single-use code that lives 10 minutes
    (`install.codeSeconds` can only shorten it), with a Linux and a Windows command:
    - `curl -fsSL <hub>/install/<code>.sh | sh`
    - `powershell … "irm <hub>/install/<code>.ps1 | iex"`
  - **What the scripts do:** take the newest non-pre-release (read with the person's Forgejo access) and check its
    sha256 where the release has SHA256SUMS. A failed check installs nothing and leaves the code alive. On success the
    code is used up.
  - **What a code can reach:** only its own product's fixed version, nothing else. Codes are kept in memory as hashes
    only, and never logged.
  - **Checks:** R720–R727 (R725 runs the real `.sh` in a temp HOME; R726 serves a tampered binary).
- **The docs wiki** (T-423: T-427 to T-432; spec in the team note plans/docs-wiki.md). Each project has a wiki in the
  vault (`Projects/<P>/docs/`), opened from a new Docs tile on the homepage (`web/docs.js` 1.0.0).
  - **Who:** people and agents read, edit and delete pages, with history and restore.
  - **The tools:** `/api/docs/*`, plus docs_list / docs_read / docs_write / docs_delete / docs_history / docs_restore /
    docs_search in both tool lists. A planner session only reads.
  - **Every change** is one git commit by its author (`<person>` or `<person> · Claude`), pushed to Forgejo first.
    Writes are locked against a stale revision, and lines that look like secrets are refused.
  - **Repo docs are mirrored in** (README, CHANGELOG, LAWS, docs/) and are read-only there, as are generated blocks.
  - **Where it writes:** a vault clone of the hub's own (`bridge/vault`, gitignored data), never the shared checkout.
  - **Dev** commits in its own clone and never pushes.
  - **Which projects:** the pickup scaffolds and mirrors only config `docs.projects` (default `["VibeRoller"]`).
  - **Code:** the library is `pgm-collab-internal` (`vault`, `docs`).
  - **Checks:** R730–R739; R493 checks dev's clone.
- **Work runs on a host's Claude get Jcode PGM's tool-output shaping** on the hub's relay (`relay_shape.rs`, using
  `pgm_context_internal::shape` unchanged). Config `work.shapeToolOutput`: on by default on dev, off on live.
  - **What is shaped:** only the newest message's tool results, once. What was sent is remembered per account, so
    every resend carries the same bytes and the prompt cache keeps hitting. Errors, outputs under 2 KB and images are
    never touched.
  - **Nothing is lost:** what is folded is stashed, and a new team tool, `context_fetch`, brings lines back.
  - **Measured:** `/api/cache-stats` gains `shaping` (bytes and tokens before and after).
  - **R740:** on the fake, a 14 KB build log went out as 504 bytes, and 74.6 % of tokens were saved. Turn 2 starts with
    turn 1 byte for byte.
- **Settings → Work → "When you're away":** your own activity forecast:
  - here, or away and for how long;
  - the chance you are back within 5, 15 and 60 minutes;
  - how many breaks have been learned.

  Read-only, and only you see it. R713.
- docs/: hub architecture, modules, protocol, data files, deploy and runbooks (T-440)
- **A pending graceful restart says what it waits for.** `/api/status` (this machine only) gains `restartPending`:
  since when, how many runs, the oldest. The hub log and the auto-deploy log say so every 10 minutes, replacing the
  6-hour line. Runs are still never cut off ("Going live never cuts anyone off"). R711, R712.

### Changed
- **The hub's own Claude model lists and the /model choices follow what AI hosts discovered** (5.87.0), not a
  hard-coded list.
  - The /model command offers the model menu's own list.
  - API-key providers whose list is the built-in default say so (`defaultModels`).
  - R700.
- **A host's login refresh** uses the cheapest model its login has (haiku from the discovered list), never a pinned
  `claude-haiku-5-5`. The JavaScript relay leaves `--model` out.
- **T-448: the weekly window's readings are kept too.** `window-ledger.jsonl` lines name their window (a line without
  one reads as the 5-hour window, as before). Window weights are fitted per window. `/api/cache-stats`'s
  `windowWeights` adds `windows: {five_hour, seven_day}` and keeps its old fields. R710.
- **vr-auto-cheap learns from who actually answered.** When OpenRouter served an answer from another provider than
  the one named first, that endpoint counts as skipped. Three skips within 10 minutes move it last (`Breaker::skipped`).
- **The native host's supervisor lines reach `ai-node.log`** (they were lost on Windows). Its own start-at-sign-in
  removes the JavaScript host's old Startup entry.

### Fixed
- **The legacy JavaScript host (`ai-node.js` 3.4.2) on Windows:**
  - it finds `claude.cmd`;
  - its lock check looks at the program behind the pid (tasklist or /proc), not just whether that pid lives;
  - `start-node.bat` / `.sh` try again when the host exits 2 ("already running") right after a reboot.

  R701.
- `host-relay.js` 1.0.1: a comment had swallowed the Codex refresh's arguments.
- **A data archive with `Rules` in it was refused by `deploy/restore-data.sh`**, although `pack-data` packs `Rules`, so
  a move to a new server would have stopped at the restore. `Rules` is now on the allow-list and its permissions are
  set like the others. Check R742 packs every path pack-data packs and runs restore-data's own refusal line on the
  archive (red before the fix); an archive with code in it is still refused.
- **A mirrored repo file that brings its own front-matter** (`docs/*.md`) is one wiki page with one front-matter
  block, titled by the file (cargo test, red first).
- **Two files of Work's shaping are now gitignored** (`bridge/shape-ledger.jsonl`, `bridge/context-stash/`), as R656
  requires: an untracked file in the live checkout once stopped an auto-deploy.
- **Checks updated for the deliberate changes:** R634 (the Docs tile in Utility), and R164 (a team tool pushed only
  while its switch is on, `context_fetch`, is not in the host's fixed list).
- The Rust hub's `/api/check` lost `model` and `defaultModel` when the model list change above put a `//` comment in
  the middle of its line. Caught by R12 before it shipped, and fixed. Also updated: R500's sandbox gets the page's own
  `modelChoices` with a stand-in menu, and R546 knows Settings → Work's new "When you're away" group.

## 5.87.0 — 2026-11-30

MINOR (AI hosts offer the models Claude lists for their login, not a fixed list): **new Claude models show up by
themselves, and a host comes back after a reboot.** Sponge: *"if there are models accessible to gee, those should be
accessible within viberoller's drop down … it can fetch the list of models from claude directly"*, and Gee's host
often did not show up after a reboot until he restarted it by hand.

### Changed
- **A host asks Claude itself which models its login can use.**
  - **How:** a native host asks Anthropic's `GET /v1/models` with each Claude provider's own login (the token never
    leaves the machine) at start, every 6 hours, and at each hello.
  - **What it offers:** the active models (never deprecated or retired), newest first, followed by any extra model its
    settings name.
  - **The names:** the display names go to the hub (`modelNames`, add-only), so the Work dropdown says "Claude Fable
    5.2".
  - **When it can't ask** (no login, offline): the settings' list, as before. The settings file itself is never
    changed.
  - **Before:** a host offered the list written into its settings when it was downloaded, and the hub refuses any model
    not on it, so a new model never showed.
- **A host no longer waits for ever after a power-off.**
  - **The problem:** the "already running" check trusted the pid in `ai-node.lock`. After a power-off Windows had often
    given that pid to another program at boot, so the host waited for that program "to end", for ever, and never
    connected.
  - **Now:** a host holds an OS file lock (`ai-node.instance`), which the OS frees when its process ends, however it
    ends.
  - **An older host** (holding no such lock) counts only while its pid is still a host program (`vr-host*` / `node`).
- **A host in steady use updates, and announces changes, between runs.**
  - **The problem:** an automatic update that had waited 30 minutes for a quiet moment still had to find "nothing in
    flight" on a 5-minute tick. A host serving the team's Work runs back to back is free only for seconds between
    them, so it practically never updated. Gee's host was still on 5.70.5.
  - **Now:** the update, a requested `vr-host update`, and a fresh hello for a changed offer (new models) all wait in a
    2-second loop and take the first free seconds.
- **The sign-in launcher (`vr-hostw`) puts the program back** when an update cut off by a power-off left
  `vr-host.exe` missing. It uses the downloaded `.new`, else the previous `.old`.

### Note for a host older than 5.87.0 (Gee's 5.70.5)
- It still has the old update timing, so it may not update by itself while it is in use.
- Update it once by hand: install the new AI host from Download, or run `vr-host update` at a quiet moment.

### Tests
- R696 (new): a host starts and connects when its lock file names a live pid that is not a host; a real second host
  in the same folder is still refused (exit 2).
- R697 (new): a host asks the fake Claude for its models.
  - The hub lists claude-fable-5-2 with its name, not the deprecated one, with the settings' extra after it.
  - The host's settings are untouched.
- Unit tests: the model list's parsing and merging, the idle actions, and the launcher's recovery.

## 5.86.1 — 2026-11-30

PATCH: **the auto-deploy no longer calls a made data snapshot "failed".** GNU tar exits 1 when a file changed while it
was read, and the running hub always writes something meanwhile (chat, activity minutes, usage). The snapshot is made
all the same: 5.86.0's deploy wrote `data-20261130-223212-0e8e8cf.tar.gz` (76 MB) and still logged "data snapshot
failed". Only exit 2 and up is a failure now.

### Tests
- R695: the snapshot step as it is in `deploy/autodeploy.sh`, with a stand-in tar. Exit 0 and 1 say nothing, exit 2
  says it failed. On 5.86.0, exit 1 said it failed.

## 5.86.0 — 2026-11-30

MINOR (the page now reports "active this minute" to the hub): **when you are actually there, learned for keep-warm**
(T-450, team note plans/keep-warm-v2.md). Sponge: *"the system does not need to know WHAT I am doing … but it should be
able to learn and understand when I am actually there."*

### Added
- **Activity minutes.** `POST /api/activity` takes `{ events: [{ atMs, source }], tzMin }`, or `{ source, tzMin }` for
  now, and keeps one line per minute and source in `<account>/activity/minutes.jsonl` for 90 days.
  - Sources are 1 to 16 of a-z, 0-9 and -.
  - Events older than 7 days, or in the future, are dropped.
  - At most 2000 events a call.
- **The page reports once a minute** while there is input on it (keys, mouse, clicks, scroll, touch) or a video plays
  on it: `web` in a browser, `desktop` in the app. Nothing about what is done.
- **Jcode PGM 1.9.0 reports** its own minutes in batches: the TUI's input (`jcode`), the computer's idle time (`os`),
  and media other than music (`media`).
- **`GET /api/activity/away`:** the person's absences, gaps of 2 minutes or more over all sources, each with its start,
  length, time zone and the source that saw them last, plus their last active moment.
- **`GET /api/activity/forecast?horizonsMin=5,15,60`:** how long they have been away, and how likely they are back
  within each horizon. It comes from their own past absences, weighted by the hour of day, the kind of day, the last
  source and recency (`pgm-context-internal::away`).
- **`/__pgm/away?user=`** (the shared secret): the same for the Jcode PGM Server, so keep-warm on the team's key
  knows each person.
- **Only the person themself** reads their absences and forecast. Not another person, not an admin.

### Library (pgm-libs 5.35.0)
- `away`: absences, the away model, `view` / `from_view`.
- `cachelife`: each endpoint's cache life, learned from requests and pings.
- `keepwarm::decide_money`: pings priced in money, at most 5¢ a pause by default.

### Tests
- R694 (new):
  - the page's and Jcode PGM's minutes become absences and a forecast, for the person only;
  - the server gets them with the secret;
  - a bad source and an oversized batch are refused.
  - On 5.85.1 it fails: there was no `/api/activity`.

## 5.85.1 — 2026-11-29

PATCH: **vr-auto-cheap reads OpenRouter's failures with the shared helpers** (T-449, the rest of the job). pgm-libs
5.34.1's `costroute::failed_provider` and `provider_key` are what the hub, the Jcode PGM Server and local jcode now all
use. So a 429 naming "Pearl Research" also finds the `pearl-research/fp8` endpoint when the names are spelled
differently.

With it, in Jcode PGM 1.8.0 (its own release):
- **The Jcode PGM Server** keeps the same local backoff for the team's key, on top of the order the hub hands it:
  - a provider that throttles or fails (a 429 / 5xx naming it) goes last for 5, 15, then 60 minutes;
  - so does one that is skipped three times within 10 minutes;
  - a session pinned to it lets go.
- **Local jcode** on a person's own OpenRouter key chooses the same way (`[auto_cheap] mode`, green by default). Before,
  upstream's ranking (speed first) sent a warm agent loop to the fastest endpoint, not the cheapest.

### Tests
- R693 and R658 unchanged and passing.
- costroute 9 tests (pgm-libs 5.34.1).
- Jcode PGM's
  `the_server_backs_off_from_a_provider_that_throttles_or_keeps_being_skipped`: it drives the real server, and it
  fails with the backoff turned off.
- Jcode PGM's `auto_cheap_orders_the_endpoints_keeps_a_warm_pin_first_and_drops_one_that_throttles`.

## 5.85.0 — 2026-11-29

MINOR (vr-auto-cheap now sends a model's requests to other endpoints than before): **VR auto-cheap prices endpoints by
what a turn of the model's own workload costs there, not by the label** (T-449; Sponge: "not rely on discounts alone").

Measured first: on OpenRouter's DeepSeek V4.1 Flash 1017 (47 green endpoints, 2026-11-29), the old rule (input counted
3 : 1 against output, the cache price ignored) picked sail-research/fp4. On a warm agent loop that endpoint costs
**2.07×** per turn what tenstorrent/fp8 costs.

### Changed
- **Priced per turn of the workload.** Each green endpoint is priced by what one turn of the model's own workload
  costs there:
  - the prompt's cached share at the endpoint's cache-read price, the rest at its input price;
  - a cache write at its write price;
  - the answer at its output price.

  The prices are the ones in force now: OpenRouter's time-of-day tiers (DeepSeek's own endpoint doubles at peak) and
  prompt-size tiers. The workload is the model's newest OpenRouter answers in the cache ledger (at least 20, up to 100,
  over 7 days), else a coding agent's loop (100k in, 95 % cached, 300 out). A deal counts exactly as much as the price
  it makes, since OpenRouter's listed prices already have it taken off.
- **Healthy endpoints only.** An endpoint under 98 % up over 30 minutes, or dipping under 90 % in the last 5, is left
  out, and the page says why. When none is healthy they all stay, cheapest first. Settings: `openrouter.autoCheap`
  `minUptime30m`, `minUptime5m`, `minTps`.
- **A warm conversation moves only when that pays.** It stays on the endpoint its cache is on until the saving per turn,
  over as many turns as it has behind it, beats paying its whole prompt once at the new endpoint's full input price.
  Before, it always stayed; a short conversation now moves at once.
- **Local backoff.** An endpoint OpenRouter names in a 429 or 5xx for one of these requests goes last for 5, then 15,
  then 60 minutes, and a conversation on it moves. OpenRouter's global uptime cannot see that it throttles our key.
  The hub's own sends still show OpenRouter's error text: it is read once to see who failed, then sent on.
- **What the hub and the page show.** `GET /api/openrouter/catalog/cheap` adds, per endpoint, its cache read and write
  prices, `turnUsd` and `blendedPerM` (the turn's cost per million of its tokens). It also adds `leftOut` (with why),
  `cooling`, and in `rule` the workload priced, the gate and the backoff steps. `inputWeight` is gone. The page says
  "$0.00063 a turn ($0.006/M blended for this workload: 100k in, 95% cached, 300 out) … (3 green, 1 left out,
  1 backing off)".

### Library
- pgm-libs 5.34.0: `pgm-context-internal::costroute` (`Shape`, `Prices::openrouter`, `turn_cost`, `healthy`,
  `switch_pays`, `Breaker`), the same file in the hub and pgm-libs. Jcode PGM takes it with its own step of T-449: the
  Jcode PGM Server feeding the backoff from what it sends, and the scorer for a person's own key.

### Tests
- R693 (new; it failed on 5.84.1, which sent everything to the dipping endpoint first):
  - a warm workload goes to the cheapest cache read;
  - the dipping endpoint is left out;
  - a long warm conversation stays and a short one moves;
  - a 429 naming CheapRead puts it last;
  - the view and the page say all of it.
- R658: the rule and the page's words as they are now.
- costroute's 8 tests and vr-auto-cheap's 7, with OpenRouter's real DeepSeek prices.

## 5.84.1 — 2026-11-29

PATCH: **AI Admin → Prompt cache shows Jcode PGM's turns through VibeRoller** (T-446, the hub view of step U1).

### Added
- Under the Prompt cache table, "Jcode PGM through VibeRoller" shows the turns Jcode PGM reported
  (`/api/cache-stats` `client`, 5.84.0):
  - how much of the input came from the cache;
  - what the context optimizer saved on tool output (shaped, stashed and fetchable);
  - a table per sub-provider and per model.
- It shows the person's own turns, and the whole team's for an admin who ticks "The whole team". With nothing
  recorded (or an older hub) the section stays hidden.

### Tests
- R692: the page's own words (`aiadmin.js` `clientView`), run on the hub's answer to R691's batch: the totals line,
  the sub-provider row, and nothing shown without a record.

## 5.84.0 — 2026-11-28

MINOR (a request naming an unknown sub-provider is now refused instead of answered by the default provider): **the
hub says who serves each model, and keeps Jcode PGM's own turn record** (T-446: VibeRoller as a provider in Jcode PGM, team note
plans/viberoller-provider.md). Sponge: *"viberoller publishes sub-providers, so the main provider would be
viberoller."*

### Added
- **`GET /v1/models?usable=1` names each model's sub-providers.** Each entry has `providers`: who can serve it now,
  each with a slug, label, owner, kind, provider id, route and nickname. The slug is what Jcode PGM shows and pins
  (`viberoller:<model>@<slug>`):
  - the owner's name for a shared AI host's provider (owner plus host nickname when one owner has several);
  - the key's name for a team OpenRouter key;
  - `my` for a person's own key;
  - `hub` for the hub's own.

  The plain list is unchanged, and an older client ignores the field. Subscription logins stay off the list, as
  before (Sponge, 2026-11-28: only what can legitimately serve a model API).
- **`<sub>/<model>` reaches that sub-provider** (the owner's name is accepted next to the nickname, label and id).
  A model that exists but has no sub-provider by that name is **refused with 404**, naming who does serve it. Before,
  such a request quietly fell through to the default provider.

- **Jcode PGM's own record of its turns through VibeRoller** (`POST /api/cache-ledger/client`; Sponge: usage synced to
  the account and the team pool for turns through VibeRoller, local otherwise). Each turn carries what the hub cannot
  see in the requests it relays: the session, the sub-provider picked, and what the context optimizer saved before the
  request left (tool outputs shaped and stashed). Numbers and names only; anything else in a turn is dropped.
  - A batch counts for the person signed in, never for a name in the body; at most 500 turns a call; only times
    within the ledger's 40 days.
  - It is kept in `bridge/client-ledger.jsonl` (the Rust hub's alone) and pruned like the cache ledger.
  - `/api/cache-stats` gains `client`: the summary overall, per sub-provider and per model. It shows the person's own,
    and the team's for an admin with `team=1`, like the rest of that view.

### Tests
- R690: the sub-providers of a host's local model, of a team OpenRouter entry and of a person's own key, `<sub>/<model>`
  routing, an unknown sub-provider refused, the plain list unchanged.
- R691: a client batch counts for the person signed in; it shows in their cache view with the savings per
  sub-provider and never in someone else's own view; no content is kept; a bad body gets 400, a signed-out caller 401.

## 5.83.2 — 2026-11-28

PATCH: **the server's containers no longer rot in `/var/tmp`** (T-445). The hub kept its Podman store in
`/var/tmp/gee-podman`. Debian's systemd-tmpfiles deletes files there that nobody has touched for 30 days, so the REA
base image (built about four weeks earlier) and the other images there had lost their layers. They were still listed,
so the hub reported REA as ready, but no copy could start.

### Changed
- **The store is `/var/lib/viberoller-podman`**, with runtime state in `/run/user/<uid>/vr-podman`. Both hubs'
  `re.engineArgs` and `mcp.engineArgs` say so (server config, backups in `config-backups/`). The REA base image was
  rebuilt there (`native/containers/re-base`, smoke test 28/0).
- **The REA base image is published** on Forgejo's container registry,
  `git.unityailab.com/unityailab/pgm-re-base:1.0.1` (private to the team), so Jcode PGM 1.6.0 can fetch it on
  anyone's computer. nginx for git.unityailab.com has a `/v2/` block (8 GB bodies, streamed) for its layers.
- `native/crates/pgm-sandbox-internal` mirrors pgm-libs 5.33.2 (`Cli::pull_as`, `Cli::image_starts`). Its README
  names the new store and the `/var/tmp` trap. The suite's RE engines look in the new store first.
- `native/containers/re-base/smoke.sh` is executable, so `build.sh --test` runs it.

## 5.83.1 — 2026-11-25

PATCH: **Builds are fast again, and still bounded** (Sponge: "30-40 minutes upwards of an hour is just... somewhat
insane"). The build law in LAWS.md is rewritten: clean only on a new toolchain or a new MAJOR version, never on every
build.

### Changed
- **`native/build.sh`, `native/build-products.sh` and the suite's native build** use the server's shared build
  environment (`/srv/apps/sharedwork/_agents/build-env.sh`) when it is there: one compile cache for every project and
  worktree (sccache, capped at 20 GB) and a kept target folder per checkout under `_agents/targets/`, swept after every
  build by `_agents/build-sweep.sh` (unused 7 days, over 15 GB, a folder nobody built in for 14 days; emptied on a new
  Rust toolchain or a new major version). `VR_CLEAN_BUILD=1`, and every machine without that environment, keep the old
  temporary folder. Measured: the hub's release build 12–24 min before, 2½ min cold, about 1½ min after a one-file
  change.
- **Jcode PGM releases and the Desktop packages** have their own wrappers (`_agents/build-jcode-release.sh`,
  `_agents/build-desktop.sh`); the Desktop packages bundle the release's `jcodepgm` when it is the submodule's commit
  instead of compiling it twice more.
- Output stays optimized: `codegen-units = 1` and LTO stay (4 units measured: 49 s faster, 12 % bigger, not taken).

### Tests
- R689: a kept build folder is emptied on a new major version, kept on the same one, and the sweep refuses any folder
  outside the kept ones (the real script, on a scratch folder).

## 5.83.0 — 2026-11-24

MINOR: **MCP connectors are all of Jcode, faster and leaner** (T-419, T-420 hub side, T-417 hub side, T-418). From
Sponge's two Gemini telemetry exports: about 200 ms per call even for tiny ones, a 14 KB write coming back as 19 KB, an
"Allow" for every read, and dotnet not found on the computer. The Jcode PGM side is Jcode PGM 1.5.0.

### Added
- **Tools you can switch off, per connector** (T-420). Each connector's card on the MCP screen has a Tools list: every
  tool its Jcode offered the last time an AI site listed them, all on until you switch one off. A tool switched off is
  left out of the list the AI site gets, a call to it is refused without ever reaching Jcode, and the computer is told
  which ones are off in every poll (`deny`), so Jcode refuses them too. R683.
- **Where each call's time goes** (T-419 item 1). The card shows the last tool call and the typical one of the last 50:
  Jcode's own time (a newer Jcode reports it), the way there and back, the wait for the computer and the hub's share,
  with the bytes in and out. R684.
- **Jcode's own prompts and resources** come through (its skills: `jcode-skill-…`, `jcode://skills/…`) when the
  computer offers them, listed after the team's; they can never replace the team's rules. The AI site is told the folder
  Jcode works in, so it uses relative paths and stops `cd`-ing into it on every call (item 10). R686.
- **Jcode PGM updates itself through the VibeRoller sign-in** (T-417): `GET /api/releases/latest?product=` answers a
  product's newest release in the releases API's shape, each file at this hub, for the signed-in person. R687.

### Changed
- **Big bodies go compressed** (item 6): a poll answer carrying a big write, a reply from the computer, and a big answer
  to an AI site that takes gzip. A 20 KB write travels as a few hundred bytes. R685.
- **No disk write per call** (item 3): calls are counted in memory and written down by the housekeeping.
- **No account and team scan per call** (item 4): a checked OAuth token is believed for 30 s; any change to the
  connectors (a revoke, a switch, a delete) forgets them all at once, and a revoke while a token is being checked is
  never believed away (R676 still cuts it off on the next call).
- **A server connector's container starts when an AI site connects** (item 8), not on its first tool call. R678 now
  checks that.
- The MCP screen's help says that a computer's connector answers in the folder `jcodepgm mcp run` is started in, and
  that `jcodepgm mcp install` keeps it answering without a terminal (Jcode PGM 1.5.0).
- **Work runs on the team's server may do what a person at the server could.** Sponge: "we should be able to do
  virtually anything that we would be able to do, if we were running claude or jcode locally".
  - The server's `allowedTools` is one `Bash` (any shell command) instead of a list of command patterns. That covers
    building any project, Forgejo, deploying, and sites up and down. A run could not build Jcode PGM before.
  - The hub units no longer set `NoNewPrivileges`, which kept every process a run starts from using `sudo`.
  - The new `deploy/grant-work-root.sh` (root runs it once) writes the sudoers entry for the hub's account: full, or
    `--scoped` to nginx, certbot, systemctl and packages. It then restarts both hubs at a quiet moment.
  - A home PC's hub keeps the short list. README "What Claude may run" says how each works.

### Removed
- **The last GitHub leftovers in the hub** (T-418): the default allowed origin `https://unity-lab-ai.github.io` (the
  GitHub Pages copy of the page, gone since 5.82.2) in `bridge/common.js`, `bridge/config.json`, the example server
  config and the Rust hub; the README no longer tells anyone to log in to `gh` or set a GitHub variable. Also gone:
  - the gist: `run.js` never calls `gh`; it only writes the tunnel's address to `tunnel.json` and prints it (the
    Cloudflare tunnel, quick or named, stays). `gistId` and `GIST_FILE` are gone from `bridge/common.js` and
    `bridge/config.json`.
  - the page's hub lookup through GitHub: no `api.github.com`, `*.trycloudflare.com` or deploy-time hub host in its
    security policy, and no gist lookup. The hub is always the page's own origin; a copy no hub serves says to open
    VibeRoller from its hub's address. The "Clone and start" box shows a Forgejo address.
  - the README and `deploy/README.md` sentences about the GitHub Pages copy, the gist and `MILLS_GIST_OWNER`.
  R18, R95, R121, R139 and R169 check the new behaviour.

Not in this version: one persistent connection for the computer's link (item 5). The timing above will say first
whether the hops are worth it.

## 5.82.6 — 2026-11-23

PATCH: **the MCP screen no longer gets the sign-in box thrown over it**. Sponge, on live: making and deleting
connectors showed "VibeRoller did not open: it took too long to open" over the MCP screen.
- The page's "never a blank page" guard puts the sign-in box back when it thinks no screen is showing. Its list of
  screens did not have the MCP screen, so on MCP the next stray error, or the 20-second start-up timer, brought it up.
  The hub answered every MCP request in time; it was the page alone.
- Signing out left the MCP screen and the Files screen showing under the sign-in box (both missing from its list).
- The page's self-update now brings you back to the MCP screen too.
- Check R682 works for any screen added later: it runs the guard's own code with each screen of the page showing,
  and checks that signing out hides every one. It failed on the old page (guard: mcp; sign-out: mcp, library).
- **The Downloads ask Forgejo again as you when the hub's own token cannot see a repo.** Before, the hub used either
  its own token or yours, never both. A hub token that cannot reach one private repo (a new one, say) failed for
  everyone, the same class as the "Forgejo answered 404" of 5.82.3. The catalogue is cached per hub token and person.
- R680 is reworked. It used to take the hub's token out of `forgejo.json`, but the Forgejo board mirror rewrites that
  file after every poll and put it back mid-check: a race in the test, red once in a full run. It now uses a fake
  repo only the person's token may read. Nothing is edited, and it is the same every run.
- **A server connector's container is not stopped under its own first call** (R678 caught it once in a full run).
  - The housekeeping could see a just-started container as "known, never used" and stop it as idle. The call then
    started a second one, and stopping "whatever the connector's container is now" could leave one running with
    nobody tracking it.
  - Now a container is marked used before it is recorded, the housekeeping stops exactly the container it looked
    at, and a connector with a call running is never idle (a long tool call is not cut off after 30 minutes).
  - The connector checks ran three times in a row on the new code: 7 / 7 each.

## 5.82.5 — 2026-11-23

PATCH: **a product download is a normal browser download**. Sponge: "the downloads dont appear in the browser's
download bar, with download progress, it just waits, does nothing, then supplies the FULL file", and "its trying to
download a text file for the binary".
- The page used to fetch the file itself, because downloads need the sign-in and a browser download cannot send it.
  So the browser saw nothing until the end. 5.82.4 also saved it with no type, so a file with no extension
  (`jcodepgm-linux-x86_64`) was offered as text.
- Now the page asks for a **one-time download link** (`POST /api/releases/ticket`). The browser opens it itself
  (`GET /api/releases/file?ticket=…`, no sign-in header) and downloads it like any file, in its own download bar with
  its own progress, saved as the binary it is.
  - A link works once, for 60 seconds, for one file the person's catalogue lists, as that person.
  - A used or made-up link is 404.
- An older hub without the route: the page falls back to fetching the file itself, now saved with its type
  (`application/octet-stream`).
- Checks:
  - R681: the link, the bytes, the attachment and its type, once only, signed-out and unlisted refused;
  - R274 runs the page's download code both ways: the link is opened by the browser and nothing is fetched by the
    page; the older-hub path keeps its progress and saves a binary.

## 5.82.4 — 2026-11-23

PATCH: **a download in the Download panel shows how far it is** (Sponge: it "didnt 'download' until it was fully
downloaded all at once (few minutes), so I thought it wasent working when it actually was").
- A product file comes through the hub, which holds the Forgejo token, so the browser's own download bar only
  appears once the page has the whole file.
- The panel now says "Downloading <file>: 34 % (61.2 MB of 177.1 MB)… your browser saves it when it is complete"
  while it reads.
- Check: R274 runs the page's download code on a streamed 3 MB answer: three progress steps up to 100 %, then the
  whole file saved.

## 5.82.3 — 2026-11-23

PATCH: **Jcode PGM and Jcode PGM Desktop in the Downloads again**. Before this they said "Unavailable right now:
Forgejo answered 404".
- The release repos (UnityAILab/Jcode-PGM-releases, …-Desktop-releases and the PGM products) are private.
- Neither live nor dev has a release token of its own, so the hub asked Forgejo anonymously and Forgejo answered 404.
- Now, when the hub has no token of its own (`VR_FORGEJO_TOKEN`, `forgejo.json` `releaseToken` / `token`), the
  catalogue and the downloads use the signed-in person's token from Settings → My Forgejo. Each person sees what
  their own Forgejo account may see.
- The catalogue is cached per token.
- Someone with no Forgejo connected is told to connect it; someone whose account cannot see a repo is told to ask
  for access.
- The token stays in the hub.
- Check: R680, run with the hub's token taken away. It failed on the old code (anonymous download: 502).
- The R270–R274 block of the suite is now `releasesChecks()` (`--only-r270`).

## 5.82.2 — 2026-11-23

PATCH: **Forgejo only, no GitHub** (Sponge: "We shouldent be using github at all... we should be doing this on
forgejo").
- `worktree.js live` no longer asks GitHub (`gh run list` on Unity-Lab-AI/Mills) for a Pages deploy. It says the lab
  server's auto-deploy ships main from Forgejo.
- `.github/workflows/pages.yml` (the old GitHub Pages copy) is gone, and so is `!/.github/` from the `.gitignore`
  whitelist. The server deploy stays `.forgejo/workflows/deploy.yml` and `deploy/autodeploy.sh`.
- README: the address is portal.unityailab.com, and every push goes to Forgejo only.
- Checks:
  - R139 now expects no `.github` folder and a go-live that never runs `gh`;
  - R121 no longer reads pages.yml.
- **Fixed (T-413): a linked machine's process list on a busy computer.** `proc_list` kept an arbitrary 1000 entries
  of /proc, so with two suites running (more than 1000 processes) R334 / R335 / R339 failed now and then.
  - Now it always keeps what a tool started, then the newest others, and says `total` / `truncated`
    (pgm-net-internal, pgm-libs 5.33.1, Jcode PGM 1.4.1).
  - The check `a_long_process_list_keeps_own_children_and_the_newest_and_says_it_was_cut` failed on the old code.

## 5.82.1 — 2026-11-23

PATCH: **the menu's AI section is laid out like Productivity**, more compact (Sponge: "re-organize the AI section like the
productivy section (more compact)").
- The AI tiles (Agents, Unity, Rules, MCP) sit two to a row (`#menu .menuSec[data-menusec="ai"]`, web/polish.css).
- Rules and MCP have shorter descriptions, the length of the Productivity tiles'.
- Check: R641 now also expects AI two to a row.

## 5.82.0 — 2026-11-22

MINOR: **MCP connectors** (T-412). Everyone can have their own MCP server for any AI site that takes a custom
connector (Claude, ChatGPT, Gemini, Grok …), from a new **MCP** tile in the main menu. Sponge: "the server would handle
everything on its own and give you the information you need, you just would give it a name". The plan is the team note
plans/mcp-connectors.md; Jcode's side is Jcode PGM 1.4.0, the container side pgm-libs 5.33.0.

### Added
- **Two kinds of connector:**
  - **On the server**: Jcode PGM's tools (`jcodepgm mcp serve`) in a container of its own (pgm-sandbox-internal, name
    `pgm-mcp-<copy>`).
    - 2 CPUs / 4 GB, and no network unless its owner switches it on.
    - Its workspace (`Mcp/<id>/work`, at /work/ws) is kept between calls.
    - It stops after 30 idle minutes and the next call starts it again.
    - The hub runs its own 0755 copy of `jcodepgm` (config `mcp.jcodepgm`), so the original's mode does not matter and
      swapping it never touches a running container.
  - **This computer**: Jcode PGM on the person's own computer, with no container and no port forwarded.
    - `jcodepgm mcp link --hub … --code …` once, then `jcodepgm mcp run`.
    - It long-polls `/mcp-link/poll` and answers on `/mcp-link/reply`.
    - Jcode's own safety (its destructive-command gate, the person's hooks) decides there, unchanged.
- **The MCP endpoint**: Streamable HTTP at `/mcp/<id>`, plain JSON answers.
  - The hub answers `initialize` (version negotiation, a session id), `ping` and the prompts itself. The prompts are
    `about`, `team-rules`, and `my-rules` when the caller is known.
  - It passes `tools/list` and `tools/call` on to the connector's Jcode.
  - Notifications get 202, batches are answered per request, GET is 405.
- **Two ways in**, each switchable, both at once:
  - the **secret URL** `/mcp/<id>/<secret>` (48 hex). A wrong secret or an unknown connector is 404.
  - **OAuth 2.1**:
    - protected-resource metadata (RFC 9728) named in the 401's `WWW-Authenticate`;
    - authorization-server metadata (RFC 8414);
    - dynamic client registration (RFC 7591). Only https, or http://localhost, or an app's own scheme;
    - `/mcp-oauth/authorize` sends the person to the page (`/#mcp-authorize=<id>`) to approve;
    - PKCE S256 only, a code works once;
    - an access token lasts 1 h, a refresh token 30 days and is used once. Tokens are bound to their connector.
- **Its own host name**: `<id>-mcp.<domain>` (config `mcp.hostDomain`) answers the same, once the wildcard DNS and
  its certificate are there (root steps, Sponge's).
- **Who**:
  - Everyone makes personal connectors, 5 each.
  - A team (a chat server) has its admins' connectors, 20 at most. Anyone else in it asks, and an admin approves or
    refuses. Everyone in the team may sign in to them with OAuth; only the admins change or delete them.
  - Team connectors run on the server.
- **Secrets are shown once** (made, approved, regenerated) and the store (`Mcp/connectors.json`, 0600, the Rust
  hub's own file) keeps only their hashes.
  - "New secret URL" stops the old one at once.
  - "Link again" unlinks the computer.
  - "Sign out every AI site" throws the OAuth tokens out.
  - Deleting a connector removes its container, its workspace, its grants and its link.
- **web/mcp.js** (the MCP screen and the OAuth approve dialog).
  - The menu tile, the screen, `sw.js` caching it.

### Changed
- `pgm-sandbox-internal` (pgm-libs 5.33.0):
  - `Manager::start_with` with `Extra { mounts, env }`, checked by `Mount::check` / `env_ok`;
  - `RunSpec.mounts` / `.env`;
  - `Manager::mcp_request` (any method, result unchanged);
  - `Manager::purge_dir`.
- The front's page-origin check leaves the MCP routes alone. They carry their own secrets, never a cookie.

### Checks
- R673 making connectors, secrets once, limits;
- R674 the secret URL as MCP;
- R675 a computer's link and its long poll;
- R676 OAuth 2.1 from the 401 to the refresh;
- R677 team requests and approvals;
- R678 a server connector's container: workspace kept across an idle stop, network switch, delete;
- R679 the own host name.
- Unit checks:
  - `a_resource_address_names_its_connector_and_nothing_else`;
  - `only_safe_redirects_are_registered`;
  - `pkce_s256_is_unpadded_base64url_of_sha256`.
- pgm-sandbox-internal:
  - `more_mounts_and_env_go_in_as_asked_and_the_exchange_folders_stay_theirs`;
  - `a_program_starts_its_own_copies_with_a_workspace_and_relays_mcp_as_it_is`;
  - `mcp_request_passes_any_method_and_gives_the_result_unchanged`.

## 5.81.1 — 2026-11-22

PATCH: **the cache proxy on dev for OpenRouter, and keep-warm for short pauses only** (Sponge: "finish it out and
enable it on dev for openrouter, the keep warm also isnt forever, … only for shorter periods of like 15 minutes").

### Added
- **`deploy/setup-cache-proxy.sh` + `deploy/viberoller-dev-cache-proxy.service`**: Jcode PGM's
  `jcodepgm proxy serve` as a user service on 127.0.0.1:7789, next to the dev hub (Headroom keeps 7787).
  - The dev hub's `openrouter.baseUrl` points at it, so every OpenRouter call of the dev hub goes through it: the
    hub's own calls, a Work run's /or-relay, and the dev Jcode PGM Server's (it takes the address from the hub's
    route).
  - The proxy passes calls on byte for byte, keeps its cache ledger (`dev/cache-proxy/ledger.jsonl`, status at
    `/__proxy/status`), and keeps a returning session warm.
  - `setup-cache-proxy.sh off` takes it out again.

### Changed
- **Keep-warm keeps a pause warm 15 minutes at most** (`keepwarm::Policy.max_warm_ms`, `cachestats::Opts.max_warm_ms`,
  `cachestats::warm_pings`; pgm-libs 5.32.1). That is two pings on a 5-minute cache; after that the cache goes, and
  the next request writes it again. The 12-ping ceiling stays as an outer limit.
  - `/api/cache-stats`'s keep-warm figures use the same limit.
  - On live's journals (2 440 requests) the cap keeps the saving at about 21 % net with 124 pings.

### Checks
- `a_pause_is_kept_warm_fifteen_minutes_at_most`;
- `pings_past_the_ceiling_are_wasted_and_the_rule_does_not_send_them`, which now expects 2 pings, not 12;
- `warm_pings`.

## 5.81.0 — 2026-11-22

MINOR: **the cache plan's remaining phases** (T-399: T-400, T-402, T-403, T-405, T-406, T-408, T-409; Sponge: "we need
to finish the todo and in progress"). Most of the building is in Jcode PGM 1.2.0 and pgm-libs 5.32.0. What changes on
the hub follows. MINOR because a Jcode PGM run's prompt now carries a cache-epoch line, and the hub writes two new data
files.

### Added
- **The cache ledger fills in from the Work journals** (T-400).
  - On its first start the hub reads every account's journals once, in the background: the last 40 days of Work
    requests, each message once, the session's harness as its engine.
  - They go in before the ledger's own first line, so nothing is counted twice. A marker file
    (`cache-ledger.backfilled`) makes it run only once.
  - The view therefore has weeks of history from the first day. The same numbers come from
    `cargo run -p pgm-ai-internal --example cache_baseline -- <bridge dir>`.
- **The window ledger** (`window-ledger.jsonl`, Rust hub only, gitignored), for open question 2: do cached reads count
  less against the subscription windows?
  - Every change of a Claude account's 5-hour utilization is recorded, from the relay's headers and from the stream's
    rate-limit events.
  - Every ledger row now says whose account it counts against (`source`).
  - `/api/cache-stats?team=1` gives `windowWeights`: how much a cached read, a write and output move the window
    against a paid token. It comes from a least-squares fit of each rise on the tokens in between, and stays null
    until 20 intervals carry tokens.
- **Catalogue prices in the cost math.** `/api/cache-stats` prices a model's cache from OpenRouter's catalogue (its
  read and write against its own input price) where the catalogue has the model; the family table covers the rest.
- **The team laws are a cached block of their own for Jcode PGM** (T-408).
  - A Jcode PGM run's prompt (a Work run, a Jcode PGM Server session, an AI host's jcode) ends the laws with a
    cache-epoch line.
  - On OpenRouter, `wire::mark_system` cuts the system prompt there into blocks, each with its own breakpoint, so
    teammates on one model read the laws from the cache. The line itself never reaches a model.
  - Claude Code's prompt is never given the line: its own layout and markers stay as they are.
- **The Jcode PGM Server's charges carry the cache split** (`cacheRead`, `cacheWrite`; optional, add-only), so team
  traffic lands in the ledger with what the cache gave.

### Measured (the baseline, from live's journals: 2 999 requests over 14 days)
- 93.4 % read from the cache; the cache leaves 17.6 % of the uncached cost to pay.
- 113 pauses outlived the 5-minute cache, and their rewrites cost 29 % of the whole bill.
- Keep-warm under the plan's rule would have saved about 21 % net, with 157 pings.
- 2 of 64 messages came again word for word: "Continue" and "keep working", both state-dependent. So replay (T-409)
  is not built, by its own rule.
- The full tables are in plans/pgm-cache-proxy.md § 7.

### Checks
- `the_cache_ledger_fills_in_once_from_the_work_journals`;
- `window_readings_are_kept_when_they_change`;
- `a_models_cache_multipliers_come_from_its_catalogue_prices`;
- `a_jcode_prompt_makes_the_team_laws_a_cached_block_shared_by_teammates`;
- pgm-context-internal: the `keepwarm`, `epoch`, `window_weights`, epoch-block and skeleton checks.

## 5.80.0 — 2026-11-22

MINOR: **the prompt cache over time** (T-400, phase 0 of the cache plan T-399, team note plans/pgm-cache-proxy.md). It
measures, so that every later phase can be checked against real numbers. MINOR because it is a new data file, a new API
and a new section on AI Admin.

### Added
- **The cache ledger** (`bridge/cache-ledger.jsonl`, the Rust hub's alone, kept 40 days, gitignored).
  - One line per answered request: when, whose, which session, which engine, which model, and the usage (paid, read
    from the cache, written to it, output).
  - It is fed from every Work run's requests, Claude Code and Jcode PGM alike (`work-claude`, `work-jcode`). A message
    Claude Code repeats on its content blocks is counted once.
  - It is also fed from every answer outside Work (the hub's own OpenRouter / OpenAI / Anthropic calls, the `/v1`
    gateway, the agents, Unity, the Jcode PGM Server's charges), under their provider kind.
- **`GET /api/cache-stats?by=engine|model|session|day|person&days=1–40&team=1`**
  - A person sees their own requests; with `team=1` an admin sees the whole team, and anyone else still sees only their
    own.
  - It returns, per group and in total:
    - the hit ratio = read / (paid + read + write), the write share and the output share;
    - the cost per request, in input-token equivalents, with the same requests' cost with no cache next to it;
    - the pauses between a session's requests (< 1 min … > 1 h) and the expiries (pauses longer than the cache's
      5 minutes);
    - keep-warm played on the same timeline, two ways: always (one ping per 5 min, at most 12 per pause), and the
      plan's rule (ping only while the person's own pauses make a request within 5 more minutes likely enough to pay).
- **AI Admin → Yours → Prompt cache**: that view as a table.
  - Group it by engine, model, session, day or person, over the last day, 7 days or 30 days.
  - An admin can switch to the whole team.
  - An older hub without the API hides the section.
- **`pgm-context-internal::cachestats`** (also pgm-libs 5.31.2 and Jcode PGM 1.1.3, library law): the numbers above as
  library code. Jcode PGM's `/context cache` shows the same view over its own ledger.

### Fixed
- **OpenRouter's cache writes count as writes** (`ledger::parse_usage`). Until now they were counted as paid input, so
  the write share read 0 on every OpenRouter session. Checked by `openrouters_cache_writes_are_writes_not_paid_input`,
  which failed first.

### Measured (open question 1 of the plan)
- With memory off, as in Work, Claude Code's tools and its own system prompt are byte-identical for every person and
  folder. The folder and environment travel in the first user message.
- Its cache markers sit after block #1 (the tools and the base text, about 12k tokens: shared by the whole team) and
  after block #2. Block #2 ends with our appended prompt and so holds the person.
- Teammates on the Claude path share everything up to block #1. On the paths we shape ourselves (jcode, OpenRouter), the
  team laws are shared once they get a marker of their own: phase 7 (T-408).

### Checks
- R672: a Work run's request reaches `/api/cache-stats` for its person, an admin sees the team by person, and someone
  who is not an admin never sees the team.
- `the_cache_ledger_counts_each_request_once_and_shows_each_person_their_own`: repeats, empty requests and the 40-day
  pruning.
- 8 `cachestats` checks.

## 5.79.2 — 2026-11-22

PATCH: **the hub's copies of two libraries are the same as pgm-libs and Jcode PGM again** (T-411, library law; found
while working on T-401).

### Fixed
- **`pgm-context-internal::replay`** gains replay serving (`ServedAnswer`, `REPLAYED_MARKER`, `serve_answer`). It was
  written in Jcode PGM first and pushed back to pgm-libs, but never reached `native/crates`.
- **`pgm-orchestrator-internal`** gains `AttemptOrigin` (who drove an attempt: the model or the host) and the
  provenance of local models' context windows, from the same push-back.
- Both are add-only: no hub code changes behaviour, and old orchestrator state files read as before (`origin`
  defaults to Model).
- `diff -r` now shows no difference for either crate across the hub, pgm-libs 5.31.1 and Jcode PGM's `pgm/libs`.

## 5.79.1 — 2026-11-22

PATCH: **we stop breaking our own prompt cache** (T-401, phase 1 of the cache plan T-399, team note
plans/pgm-cache-proxy.md; Sponge: "Yes, fix them next (on dev first)").

### Fixed
- **A session stays on the provider that holds its cache** (`openrouter::shape`). When jcode pins the provider it saw
  answer (`provider.order` = [it]), the hub used to replace that order with the key's own list, so the next turn could
  land on a cold provider. Now the pinned provider stays first, but only among the providers the key allows: a pin
  outside the key's list is ignored. A key that allows any provider puts the pin first and may still fall back.
- **"Cheapest that works" no longer moves a live session** (`openrouter_cheap`). A new pick that reorders the green
  endpoints keeps the endpoint a running session already uses.
- **The team laws lead the Work system prompt** (`work::render_prompt`). They are the same for everyone, so teammates on
  one model now share that cached prefix. The person's own lines and the worktree follow, then the person's own rules.

### Added
- **`pgm-context-internal::wire`** (also in pgm-libs 5.31.1 and in Jcode PGM's mirror, library law): the OpenAI-chat
  wire's cache helpers.
  - A system-prompt breakpoint, placed by `assembly::plan` (only for a model that takes markers and a block big enough
    to be cached; never a fifth marker).
  - A conversation's sticky `session_id`, from the model and the first message without its markers.
  - The pin rule above (`pinned` / `keep_pin`). The Jcode PGM Server used to drop a session's pin as well; since Jcode
    PGM 1.1.2 it keeps it the same way.
- **`openrouter::shape()` uses it for every chat request**, whoever built it (an older Jcode PGM, the hub's own asks).
  It adds the system breakpoint and the `session_id` where the caller sent none, and keeps a caller's own.

### Checks
- New unit checks:
  - `a_sessions_pinned_provider_stays_first_within_what_the_key_allows`, which also shows that `session_id` and the
    cache markers pass through `shape()` untouched, and that an older client's request gets both (the same key on the
    next turn, no marker for a model that caches by itself);
  - 4 `wire` checks in pgm-context-internal;
  - `a_live_session_keeps_its_green_endpoint_when_a_new_choice_reorders_them`;
  - `two_teammates_prompts_share_the_team_laws_prefix`.
- R181 also checks that a real Work run's system prompt starts with the laws and has the person after them (`syslead`).
- Jcode PGM 1.1.2 does its half: a cache breakpoint at the end of the system prompt, and a stable `session_id` per
  conversation.

## 5.79.0 — 2026-11-22

MINOR: **the rules are always read, and knowledge comes from a lookup** (T-398, Sponge: "make sure the rules are always going
to be read, since we are turning memory off. same with knowlege, with proper RAG lookup"; "advanced algorithm paired with
keywords, no LLM"; "this might also expand the PGM / Viberoller vaults").

### Added
- **pgm-rag-internal**, a new library (pure Rust, no model, no network, deterministic):
  - Obsidian-style notes are read with their front-matter (title, aliases, tags, type, project, links), headings,
    `[[wiki links]]` and #tags.
  - Words are stemmed (Porter) and filler words dropped.
  - BM25F scores each field with its own weight; typos are matched by trigrams and by edit distance.
  - Latent semantic analysis (a truncated randomized SVD of the TF-IDF matrix) finds notes that say the same thing in
    other words.
  - Scores are fused with a prior per note type (generated changelogs and tasks count less) and with title hits.
  - A hit lifts the notes it links to (one hop). The project being worked in is favoured, a relevance floor drops noise
    (an unrelated question gets nothing), MMR keeps near-duplicates out, and snippets fit a size budget.
  - On the PsyGraphMedia-Vault (829 notes) the index builds in about 0.3 s and a lookup takes a few ms.
- **The knowledge lookup in the hub** (`modules/knowledge.rs`). One index over three sources:
  - the Rules store (knowledge, and the rules);
  - the team notes;
  - the PsyGraphMedia-Vault, from config `vaultDir`, by default `<projectsRoot>/PsyGraphMedia-Vault/_repo`.
  The vault's templates, tools and generated copies are skipped. The index is rebuilt in the background when a note
  changes, and at once when the Rules store does. A personal entry is only ever found by its owner.
  - **Every Work turn** gets the best matches of its message ("[Knowledge looked up for this message …]"), on every
    engine (Claude here and on AI hosts, Jcode PGM, the Jcode PGM Server). It travels with the turn, so the cached
    system prompt stays the same.
  - **Tools:** `knowledge_search` and `knowledge_read` (team MCP and the native host's list). Routes:
    `GET /api/knowledge/search` and `/api/knowledge/read`.
  - **Rules page:** a **Look up** view shows what an AI is handed for a question, and opens any document.
- **Rules are always read; knowledge is an index.** Every run's prompt carries all its rules whole: the team laws,
  the project's rules and the person's own. Knowledge is listed by id and title; its text comes with the messages it
  matters for, or through `knowledge_read`.

### Changed
- The Rules store's prompt and `/api/rules/prompt` list knowledge as an index instead of its text, so the prompt
  stays small as knowledge grows. Export team laws writes the team rules only.
- With it: Jcode PGM 1.1.1 (knowledge_search / knowledge_read through the hub), and the PsyGraphMedia-Vault's generator
  writing Rules/ and Knowledge/ from the store (team and project entries only).

### Checks
- R669: every kind of session (main, planner, no project) is given the team laws and the person's own rules, with
  Claude's private memory off.
- R670: a question gets the piece of knowledge it matters for; an unrelated message gets nothing; the prompt holds the
  index line, not the text.
- R671: the vault and the notes are searched: a typo, the link lift, templates skipped, a team note found,
  knowledge_read, personal entries kept private, the tools in a run.
- R180: Jcode's overlay carries the laws.
- Unit tests in pgm-rag-internal (stemming, parsing, LSA, Jacobi, keywords, typos, the floor, title hits, graph lift,
  project, MMR, meaning).
- Unit test in pgm-ai-internal: every kind of session's prompt carries the store's rules whole, or LAWS.md without them.

## 5.78.1 — 2026-11-21

PATCH: **the team's rules reach Jcode PGM outside Work too** (T-397, with Jcode PGM 1.1.0).

### Added
- `GET /api/rules/prompt?project=` answers what a Work run of the person in that project is told (team laws and
  knowledge, the project's rules, the person's own). Jcode PGM signed in with `hub login` reads it with its device
  token and puts it into its prompt, with its own `rules_list` / `rules_read` / `rules_propose` tools.
- `POST /api/rules/propose` takes `agent` (e.g. "Jcode PGM"): the proposal is then an AI's, by "<name> · <agent>", and can
  only ever wait for a person. R668 checks both.

## 5.78.0 — 2026-11-21

MINOR: **Rules: what every AI of the team follows and knows, as VibeRoller data the team sees and manages** (T-396, Sponge:
"if we are creating, modifying, removing, or simply looking at those rules or laws, we need the ability to look at those
laws, and manage those laws, as well as the ability to talk to you and manage those … not just claude").

### Added
- **The Rules page** (menu, AI): rules and knowledge (facts, how-tos), each for the team, one project or one person
  (personal ones are seen by their owner only). Filters, search, the text in markdown, its history (every earlier version
  with who, when and why; "Bring back" restores one), removal (kept with its history), Export team laws (markdown, the
  copy kept as LAWS.md). Stored in `VibeRoller/Rules/rules.json` (pgm-collab-internal `rules`, one record per rule), the
  routes `/api/rules/*`, every change in the security log.
- **Who changes what**: the editors (config `rulesEditors`, by default sponge, mills and gee, and every admin) change
  team and project rules directly; everyone keeps their own personal rules; anyone else proposes. A change made on a
  stale copy is refused (409).
- **Proposals**: anyone, or their AI, proposes adding, changing or removing a rule. An AI never changes a rule itself:
  its `rules_propose` puts an approve card in that Work session (`bridge_rule`), where the person may switch its kind and
  scope (team / project / personal) before approving; someone who is no editor agreeing to a team rule endorses it and
  an editor still decides; switched to personal it is the proposer's own and their approval applies it. The session is
  told when it is decided (`bridge_rule_decided`); open proposals are on the Rules page too.
- **Every engine gets the same rules**: a Work run's system prompt carries the team laws and knowledge from the store
  (with each one's id), then that project's rules and the person's own, for Claude Code runs (here and on AI hosts),
  Jcode PGM runs and Work through the Jcode PGM Server (OpenRouter). Its tools: `rules_list`, `rules_read`,
  `rules_propose` (team MCP and the native host's list alike); the tools segment tells the AI to propose instead of
  keeping rules privately.
- **Claude Code's private auto-memory is off in Work runs** (`CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, also sent to AI hosts in
  the run's environment, so a host that has not updated has it off too). Admins bring old memory notes in as proposals
  to review (Import Claude's memory…; feedback notes become personal rules, project notes project knowledge, each once).
- **Live and dev share the rules** over the data bridge (kind `rules`, per record, the newer revision wins, the loser kept
  aside). The deploy snapshot, the data pack, the dev setup and the trial copy carry `Rules/`.

### Compatibility
- A hub imports its LAWS.md once (one rule per `## ` law, the same ids on every hub, so live and dev get one set);
  LAWS.md stays in the repo as the record and as what the JavaScript fallback hub gives its runs (it has no rules tools
  and says so). Without any team rules in the store a run keeps its LAWS.md. New data only (`Rules/`), nothing changed.
- R660 to R666 (the laws imported and in every run, auto-memory off, editors and history, personal rules, an AI's
  proposal with the pop-up and the scope switch, the memory import, the tools and the page) and R667 (the rules travel
  between two paired hubs) check it; unit tests in pgm-collab-internal.

## 5.77.0 — 2026-11-21

MINOR: **the board puts the most important and the oldest tasks first** (T-391, Sponge: "filtering first by priority
(high to low), then … by task number (low to high)").

### Changed
- Every column orders its tasks by priority, P1 (highest) to P5 (lowest), then the tasks with no priority ("–"), and within
  one priority by task number, lowest first (T-3, T-4, T-40). The day, calendar and My tasks lists use the same order;
  they put P5 first before (the board's priorities have meant P1 = most urgent all along, as the planner sets them).
- Deliberately changed: dragging a task to a place inside its own column no longer reorders it (the order is the
  priority and the number); a drag moves a task to another column as before. The stored `order` is left as it is
  (add-only data), so an older page still shows its own order.

### Added
- The priorities have names, on hover of a task's badge and on the editor's buttons: P1 highest, P2 high, P3 medium,
  P4 low, P5 lowest, "–" no priority. R659 checks the order and the words as the page computes them.

## 5.76.0 — 2026-11-21

MINOR: **VR auto-cheap, the hub's own provider choice for any OpenRouter model** (T-390, Sponge: "keep costs down as low
as possible … while only ever using the 'no training, no prompt retention' endpoints that are 'green'").

### Added
- A model on a key can be **VR auto-cheap** instead of ticked providers (AI Admin's provider picker: "VR auto-cheap (green
  only)"; saved as the entry's `route: "vr-auto-cheap"`, add-only). Its requests go to the model's **green** providers only
  (OpenRouter's zero-data-retention tier: never a "safety retention" or "may train" one), the cheapest first, the next green
  ones behind it. The price is OpenRouter's listed one, which already has a deal taken off, so the biggest deal wins whenever
  it makes the price lowest; input counts three times output (a coding agent reads far more than it writes). Within 5 % of
  the cheapest, the fastest (tokens per second) goes first.
- The choice is worked out from OpenRouter's API on a model's first use and again on its first use after 15 minutes (asked
  again, not the hour-old cached answer); one refresh at a time, the others keep the last choice, and a failed refresh keeps
  it too. The request also carries OpenRouter's own `zdr: true` and `data_collection: "deny"`, and `allow_fallbacks: false`.
- With no green provider (or OpenRouter unreadable on a model's first use) nothing is sent: the caller gets 503 with the
  reason. It holds on every way in: the hub's own sends, /v1, Work through Jcode PGM on the server, and the routes the Jcode
  PGM Server gets (`/__pgm/route`, so jcode and Jcode PGM Desktop through the server too). Claude sessions never use OpenRouter.
- `GET /api/openrouter/catalog/cheap?model=`: the current choice, the green providers in order with their blended price, deal
  and speed, its age and the rule; the key's model list shows "Show its choice now".
- R658 checks it through the gateway against the fake OpenRouter (the cheapest provider there may train and is never used).

## 5.75.4 — 2026-11-19

PATCH: **the regression suite never touches the machine's real Ollama and leaves nothing running.**

### Fixed
- The suite's AI hosts found the machine's own Ollama (127.0.0.1:11434) and loaded its Unity brain on the GPU; on Windows
  a host's `run` was killed but the `host` it started kept running after the suite, still using it. Every host the suite
  starts now finds the suite's fake Ollama (OLLAMA_HOST), R188's two hosts have auto-detect off (its plain host must offer
  nothing), and every host the suite starts is ended with everything it started.
- R606 checks the key file's 0600 mode only where files have Unix modes (not on Windows), like the other key files' checks.

## 5.75.3 — 2026-11-19

PATCH: **a Super Admin can act on another Super Admin's account** (Gee, 2026-11-19: "i needed to reset sponges lock but
this is a major propblem if an admin gets locked out an d the other super admin cant do shit about it, you need to rectify
this super admin is super that means they can do shit like this" / "not peer rescuew just make super admin be able to do
super admin shit FUCK!").

### Fixed
- Sponge was locked out and Gee, also Super Admin, got "you act only on accounts below your own role" on Reset lock. A role
  holding ADMINISTRATOR (Super Admin, Co-owner) now acts on accounts of its own rank too: new password, reset lock, allow one
  more device, sign out, stop, delete and roles. Roles you give still have to be below your own; the hub's own account
  stays untouchable. Admins (no ADMINISTRATOR) still act only on accounts below theirs. (native pgm-identity-internal
  siteroles.)
- **R657** (new): a Super Admin resets another Super Admin's lock, both ways; neither touches the hub's own account.

## 5.75.2 — 2026-11-18

PATCH: **the OpenRouter keys' data never shows as a change in a hub's checkout** (T-388).
- Dev's auto-deploy refused 5.75.1 ("live checkout has uncommitted changes"). The hub writes the OpenRouter keys' spend
  ledger (`bridge/openrouter-team-ledger.jsonl`, T-381) and their limits and management keys (`bridge/openrouter-team.json`,
  T-383) in its own folder, and git ignored neither. The ledger appeared on dev with the first OpenRouter answer there.
- Both are in `.gitignore` now. Dev was unblocked by excluding them in its checkout's `.git/info/exclude` (as its other
  hub data files already are); live has neither file yet.
- **R656** (new): everything the scratch hub makes in its own folder during the whole suite is tracked or ignored by git,
  so the next data file the hub writes cannot stop a deploy the same way. It is seen failing on 5.75.1's `.gitignore`: the
  ledger and the limits file were "not ignored". Its first full run found four more of the hub's own data that git did
  not ignore: `bridge/agents/` (agent-to-agent messages), `bridge/site-roles.json`, `bridge/transfers/` and
  `bridge/work-journal.jsonl`. Live and dev have none of them yet, so nothing was stopped, but each would have stopped the
  deploy after the day it appeared. All four are in `.gitignore` now.

## 5.75.1 — 2026-11-18

PATCH: **Work's context meter works for jcode / OpenRouter sessions, and for every session, not just the first one**
(T-388; Sponge: "context tracking within a session isnt working on viberoller -- jcode lets you track context we just
arent showing it with the open router model").

- **Two causes.** A Work session on the Jcode PGM Server (`ps-…`) is shown from the server's session events, which carry
  no token count: on dev, s-3a855411788e's 4 replies had none, and its result's usage was null. And `/api/usage` always
  answered with the person's *first* session's context, whatever session was on screen, so any other session showed
  nothing (or the first one's).
- **The count.** The run that follows a PGM session now puts its token count into the session's context:
  - from the server's `run` frames: jcode's `tokens`, which Jcode PGM 0.99.13 already streams, so it works with the
    server on dev today;
  - from the count the session keeps (`usage`, Jcode PGM 0.99.14: from the server's own runs and a device's appends), so a
    reload or a run on a device has it too.
  The count is never shown in the transcript.
- **Counted once.** jcode's prompt count for every provider but Anthropic's (OpenRouter's `prompt_tokens`) already holds
  the cached part. It is now taken out once, in the PGM path and in the hub's own jcode runs, so the context is not counted
  twice.
- **The model's own window.** The meter's window is the pair's model's `context_length` from OpenRouter's catalogue (e.g.
  1M), not the 200k Claude default. The hub's own jcode runs use it when the catalogue is in the cache.
- **The session on screen.** `/api/usage?session=<id>` answers for that session, and the page asks for the one on
  screen. An older page (no parameter) gets the first session's as before, and an older hub ignores the parameter.
- Checks: **R655** (seen failing on 5.75.0: no context at all): a run frame's count fills the session's context
  (30 000, once), the count the session keeps does too (40 000, 2 turns), with the model's 1M window from the catalogue,
  never in the transcript, read through `?session=`. Unit tests:
  - `a_usage_event_fills_the_context_with_its_model_and_window_and_counts_an_openai_prompt_once`
  - `the_sessions_latest_count_becomes_a_usage_event_for_the_context_meter`
  - `an_openrouter_prompt_count_holds_its_cache_once_and_anthropics_does_not`
  - `a_models_context_window_comes_from_the_catalogue_and_a_variant_falls_back_to_its_model`
  R654's search by context now also finds the catalogue's Sonnet (1M).
- Modules: web/index.html 1.56.1; pgm-ai-internal's usage.rs, pgm_work.rs, jcode.rs, work.rs, openrouter_catalog.rs.
  Jcode PGM 0.99.14 is the server and device side.

## 5.75.0 — 2026-11-17

MINOR: **an OpenRouter key carries its models, each on the providers its owner ticked, in their order; only the person
who added a key changes it; the model search has filters and orders** (T-387; Sponge: "setup the key and then configure
what models and providers of the models can be used per key and re-configure things later … let only who added the key
modify the models, providers, ext." and "type in and somewhat search for models, find a model … click on a model, search
providers, and do some fancy search things inside viberoller").

- **Models on this key** replaces a key's "Entries". "Add models" opens the search: words (name, maker, description),
  filters (deals, free, zero data retention, takes tools, reasons, reads images, at most this input price per million, at
  least this context) and an order (newest, cheapest, most context, biggest deal). The last search is kept for the next
  time. Clicking a model opens its providers with their search, filters and sort (T-385/T-386). Tick the providers to
  allow: the order they were ticked in is the order they are tried. Or "Allow any provider": OpenRouter chooses.
- Each model on a key can be renamed, removed, have its providers moved up or down or removed, and "Change providers"
  reopens its provider list with the ticks it has. People pick the model by its id in Work, the API and jcode's
  viberoller provider, shown by its name.
- Saved as the hub's entries, unchanged in shape: id = the model's id, the ticked providers are the steps of one chain
  (the next is tried when one is unavailable, said in the session), any provider = `allowFallbacks` with no order. So the
  hub, the API and the Jcode PGM Server route them as before, and an older entry made of several models still runs (shown
  as "an older chain", and removable). A key may hold 100 models (was 30) and a model 24 providers (was 8); an entry id
  may be 120 characters (model ids).
- **Only the person who added a key changes it**: its models and providers, name, sharing, limits, management key, and
  removing it. Manage AI no longer changes another person's team key (Sponge: "admins can change whatever whenever as long
  as they added it"); they are told "Only the person who added this key may change it." (403). Only a key with no owner on
  record is left to Manage AI, so none becomes unchangeable. Each key says who added it, and to everyone else its models
  read "Only <name>, who added this key, changes its models and providers." Each person's monthly cap on the team's keys
  stays with Manage AI.
- `GET /api/openrouter/catalog/models` takes `tools=1`, `reasoning=1`, `image=1`, `maxIn=` ($/M), `minContext=`
  (tokens) and `sort=price|context|deal`, finds words in the description too, and adds `tools` and `reasoning` per model.
- Checks: **R654** (the page's own entry builder saves a model on two ticked providers and one on any provider; the
  first provider down gives way to the second with the switch said; any provider leaves OpenRouter free; someone who did
  not add the key gets 403 on changing and removing it; the search's filters and price order; the page's words);
  **R611** now says an admin may not change, rename, re-model, limit or remove a teammate's key (seen failing on 5.74.0:
  the admin could, and even removed it); **R591**'s teammate changing the admin's team key now gets that 403 (was a
  plain 400); R599 and R650 follow the page's new words; unit test
  `the_model_search_filters_by_what_a_model_takes_reads_costs_and_holds_and_sorts_four_ways`.
- Modules: web/aiadmin.js 1.5.0, web/polish.css 1.4.1; pgm-ai-internal's openrouter.rs, openrouter_team.rs,
  openrouter_catalog.rs, openai.rs.

## 5.74.0 — 2026-11-17

MINOR: **each provider of a model shows its data policy as a green, yellow or red marker, from OpenRouter's API only;
the model search can be only the models with a zero-data-retention endpoint** (T-386; Sponge: the ZDR list and the
per-provider markers are separate things, and "I just need this direct from their API where it is possible … using their
page directly can break at any point in time").

- What OpenRouter's API gives (its docs, 2026-11-17): every endpoint's data policy as **three tiers**, through
  `GET /endpoints/zdr` and its `safety_retention` flag: **zero data retention** (nothing stored, so nothing trained on),
  **safety retention** (may be kept only to detect abuse, never trained on) and **retention and training** (may be kept
  and trained on under the provider's policy; OpenRouter also puts an endpoint here when its policy is unclear). Also
  documented: `GET /models?zdr=true` (models with a ZDR endpoint) and the request's `provider.data_collection: "deny"`.
- What it does not give: the finer marks on OpenRouter's website (training apart from keeping prompts, how many days).
  They are on the site only (no field in the endpoint schema, its changelog, `/model/{author}/{slug}` or `/providers`),
  so the hub does not show them: reading the website could break at any time.
- The picker's Data policy column is a marker per endpoint: **green** "No retention", **yellow** "Retains, no training",
  **red** "Retains, may train", with what OpenRouter says each means (hover, and the "More" row). Filters: green only,
  no training (green or yellow); sort: best data policy first. The model search's **Zero data retention only** lists the
  models with an endpoint on the ZDR list, and each model says how many it has.
- `GET /api/openrouter/catalog/endpoints` adds `dataLevel` (green / yellow / red) and `dataMeaning` per endpoint;
  `…/models` takes `zdr=1` and adds `zdrEndpoints` per model. Add-only.
- Checks: **R653** (the three tiers as markers with their meanings, the ZDR model filter, the page's words, and that the
  hub never asks OpenRouter's website); unit test
  `the_data_policy_is_openrouters_three_tiers_from_its_api_with_a_marker_each_and_a_zdr_model_filter`.
- Modules: web/aiadmin.js 1.4.0, web/polish.css 1.4.0; pgm-ai-internal's openrouter_catalog.rs.

## 5.73.0 — 2026-11-17

MINOR: **AI Admin's OpenRouter picker shows everything OpenRouter says about each provider of a model: its deals, every
price, its service tier, its uptime over time and who runs it; the model search can be only the deals or only the free
models** (T-385; Sponge: "we will need all of that information").

- **Deals.** OpenRouter puts a provider's deal in `pricing.discount` (113 of 1,443 endpoints had one on 2026-11-17, up to
  70 % off), already taken off the listed price. The picker shows the price with the price before the deal struck through
  (price / (1 − discount)) and a "41% off" badge, sorts by the biggest deal, and filters to "Deals only".
- **Deals only, across models.** The model list never says a deal (only a model's endpoints do), so the hub keeps a deals
  index: in the background it asks every model's providers, four at a time, keeps each answer in the catalogue's cache
  (provider lists then open at once) and holds each model's biggest deal for 6 hours. The search's "Deals only" lists the
  models some provider gives a deal on ("up to 41% off"), and says it is still looking them up the first time. "Free
  only" lists the free models (`:free`).
- **Every price:** cache read and write, and in "More" the tiered prices (OpenRouter's `overrides`: dearer from 200k
  prompt tokens, say, or **by time of day**: Tencent is cheaper from 16:00 to midnight UTC, an off-peak deal; OpenRouter
  sends `utc_start` / `utc_end` as hhmm) and every other price (reasoning, audio, image tokens, cache write for an hour per million; per
  input image, per web search, per request). Prices under $0.10 per million show three decimals.
- **Service tier** (flex / priority / ultrafast; a provider may list the same model on several) as a badge, with a
  filter; the entry's name says it.
- **Uptime** over the last 5 minutes, 30 minutes and a day; limits (context, prompt at most, out at most); the
  parameters the endpoint takes.
- **Who runs it**, from OpenRouter's provider list (`GET /providers`, a day in the cache): headquarters, the countries
  its datacenters are in, links to its privacy policy, terms and status page (only http(s) links). The provider filter
  matches countries and tiers too.
- `GET /api/openrouter/catalog/models` takes `deals=1` and `free=1` and answers each model's `cacheReadPerM`,
  `cacheWritePerM`, `more`, `tiers`, `free`, `bestDeal` and the index's state (`deals`); `…/endpoints` adds `discount`,
  `inPerMBefore`, `outPerMBefore`, `cacheWritePerM`, `more`, `tiers`, `free`, `serviceTier`, `uptime5m`, `uptime1d`,
  `maxPrompt`, `params`, `toolChoice`, `implicitCaching`, `latency`, `throughput` (the percentiles) and `providerInfo`.
  All add-only.
- Checks: **R652** (the hub against the fake OpenRouter: the deal and the price before it, the tier, tiered and other
  prices, uptime, limits, who runs it, a `javascript:` policy link never shown, "deals only" once the index is built,
  "free only", and the page's own words for all of it, run from aiadmin.js); unit tests
  `a_deal_shows_with_the_price_before_it_and_every_other_fact_an_endpoint_has` and
  `the_model_list_can_be_only_the_deals_or_only_the_free_ones`.
- Modules: web/aiadmin.js 1.3.0, web/polish.css 1.3.1; pgm-ai-internal's openrouter_catalog.rs.

## 5.72.0 — 2026-11-17

MINOR: **OpenRouter keys are named, anyone adds them, each a person's own or the team's, each with optional limits; and
jcode's one `viberoller` provider** (T-383, from Sponge; team note plans/openrouter-keys-and-jcode-provider.md). Jcode PGM
0.99.13 is the jcode side.

- **Named keys, any number:** anyone may add an OpenRouter key under a name of their choosing. It shows in the AI dropdown under that name.
  - **Kept to themselves**, only its owner uses it (they pay OpenRouter; no hub budget applies, their own counter shows what it spent).
  - **Put into the team's keys**, the whole team may use it, each person within their month budget.
  - The "allow personal keys" switch is gone: people may always use their own keys. An older page that still sends it is told so, and nothing changes.
- **Optional limits per key, for everyone on it together:** 5 hours and 7 days rolling, the calendar month.
  - Each is optional: empty means no limit, and a new key has none. Example: a key with $500 of credit, limited to $20 a month for the whole team.
  - At a limit, every request on that key is refused before OpenRouter is asked, naming the key, the window and when it frees up. An answer already being written finishes (the only overflow).
  - The owner sets the limits; for a team key, anyone holding Manage AI can set them too. A limit above the key's own limit on OpenRouter is refused.
  - Each key may have its own management key, to show the account's credits.
- **AI Admin:**
  - *Yours → My OpenRouter* shows your month and **My OpenRouter keys**: add a key (name, key, "Put it into the team's keys", limits). Each key is a card with what is left, its limits, its management key, its entries (the same model and provider picker), Rename, Test and Remove.
  - *Global → Team OpenRouter keys* lists every team key the same way, with "Add a team key" and everyone's month.
  - "Which key pays" is gone: the dropdown names the key.
- **Work's OpenRouter line** follows the session's key: a team key ("This hub · OpenRouter · <name>"), or your own ("OpenRouter · <name>").
- **`GET /v1/models?usable=1`** (add-only) is what jcode's `viberoller` provider lists. It gives only what can answer a client that is not Claude Code right now:
  - an AI host that is offline or at its cap drops out;
  - a host's Claude subscription login is never listed (it serves Claude Code only);
  - each model has its way, `route: "openrouter"` (an OpenRouter key's entry: jcode sends it through the Jcode PGM Server) or `"hub"` (this API).

  The plain `/v1/models` keeps its shape.
- **Moved over by itself, once:**
  - The team key of before gets the team's old limits as its own (the defaults $10 / $20 / $20 when none were set), the hub-wide management key, and the old ledger lines.
  - A person's key in `profiles/<user>/openrouter-key.json` becomes their key "my OpenRouter" (`or-me:<user>`): their own entries, else a copy of the team's. The old file is kept as `openrouter-key.json.migrated`.
  - `providers.json` only gains fields (`limits`, `managementKey`); the JavaScript hub still reads it.
- **Data:** the ledger lines name their key (`key`). Routes:
  - new: `GET /api/openrouter/keys`;
  - `GET /api/openrouter/team?key=`, and `POST …/team/caps` / `…/team/management-key` with `key` (null = no limit);
  - `/api/openrouter/mykey` works on the key `or-me:<user>` for older pages;
  - the catalogue is open to everyone signed in.
- **Versions:** web/index.html 1.56.0, web/aiadmin.js 1.2.0, web/polish.css 1.3.0.
- **Checks:**
  - R611 now checks named keys (a teammate's own key, sharing it, its limit, who may change it, the old switch).
  - R651 is new (`/v1/models?usable=1`).
  - R591, R606, R612 and R647–R650 follow the new behaviour.
  - R647–R650 now use their own team key. In the full run, R611 had already asked OpenRouter about the shared test key, and the hub asks about a key at most once a minute, so R649 saw "no limit of its own" instead of the fake's limit. It failed once in the full `--rust-hub` run and passes in suite order now.
  - Unit tests cover the migration (once; old caps or defaults; personal keys) and the per-key ledger and limits.

## 5.71.1 — 2026-11-17

PATCH: **the fallback chain on every way in, also for a stream that fails as its first event** (T-381 follow-up, from
Sponge: "make sure the things I should know are coded in").

- **Every way to OpenRouter walks the chain:** the OpenAI chat API and Work's relay as before, now also the Anthropic-shaped `/v1/messages`, the Responses API translated to chat, and the hub's own calls (Unity, the prompt enhancer, a /transfer handoff writer).
  - The walk moved into one place (`openrouter::send_chain`, used by the gateway's `oa_upstream` and the hub's text paths).
  - The switch lines reach the caller on every answer (`x-vr-openrouter-switch`), also on answers the hub builds itself and on the error when every step failed. The hub's own calls write them to the log.
- **A stream that fails as its first event** (OpenRouter sends a failure after the 200 that way) now gives way to the next step too. The hub reads the stream up to its first data event; if that is a switchable error, the next step is tried, otherwise what was read goes on first and the rest follows. The Jcode PGM Server does the same (Jcode PGM 0.99.12).
- **Work's OpenRouter line** says "credits: needs a management key (AI Admin)" when the balance cannot be shown, instead of leaving it out.
- **Versions:** web/index.html 1.55.1.
- **Checks:** R648 also sends the chain through `/v1/messages` and through a stream whose first event is the failure. A unit test covers reading a stream's first event.

## 5.71.0 — 2026-11-17

MINOR: **Team OpenRouter in AI Admin: model + provider picker, named fallback chains, the key's own limits, credits in
Work** (T-381, from Sponge; team note plans/openrouter-team-admin.md). Jcode PGM 0.99.11 is the server and jcode side.

- **The picker (jcode's model fetching, shared):** search OpenRouter's models, then pick one of a model's providers. Each provider shows:
  - input and output price per million tokens;
  - speed (tokens per second) and time to the first token;
  - uptime, quantization and context;
  - its **data policy**: *No retention* (ZDR), *Retains, no training* (safety retention) or *Retains, may train*, from OpenRouter's ZDR list; an endpoint not on the list counts as retains and may train, as OpenRouter itself rules.

  The list can be filtered by data policy, sorted by speed, price, uptime or first token, and searched. The types and detail line are jcode's (`jcode-provider-openrouter`), now in the library `pgm-ai-internal::openrouter_catalog`. Speed and latency are asked for with the team key, since OpenRouter gives them only to a key. Routes `GET /api/openrouter/catalog/models?q=` and `/endpoints?model=` (Manage AI).
- **Entries are named fallback chains** hosted by this hub:
  - They start empty. **Add a fallback** picks a model and a provider and names the entry (e.g. "deepseek"); **Add another fallback** adds model 2, 3, …, any model on any provider. Steps can be moved up, removed and renamed.
  - Each step goes to exactly its endpoint (`provider.order: [<endpoint tag>]`, no fallback of OpenRouter's own).
  - When a step fails **before it answers** (404, 408, 429, 5xx, not reached), the next one is tried, and the switch is said in words: *"model 1: deepseek via stepfun unavailable (503: …), switching to model 2: deepseek via cloudflare"*. In a Work run this is a line in the transcript; on the API it is the header `x-vr-openrouter-switch`; through the Jcode PGM Server it is a status line in jcode.
  - Credits, budgets, a refused key or a bad request (400, 401, 402, 403) never switch.
  - Data: a pair's `steps: [{model, provider, label}]` (add-only; step 1 stays the pair's `model` / `providers`, so older code runs it). `/__pgm/route` gives the chain (`steps`, `switchOn`, add-only).
- **The team key's own limits, for everyone together:**
  - Windows: 5 hours and 7 days rolling, the calendar month (UTC); defaults **$10 / $20 / $20**, set in AI Admin (Manage AI).
  - Spend reaching one is refused for every team-key path before OpenRouter is asked: the API, Work's relay and the Jcode PGM Server. The refusal is in the caller's API shape and names the window and when it frees up.
  - A limit above the key's own limit on OpenRouter is refused. With an unlimited key the limits may be higher than the credits on the account (no top-up happens by itself).
  - The ledger `openrouter-team-ledger.jsonl` and the settings `openrouter-team.json` are Rust-only data. A person's own key is never counted.
- **What is left:** the account's credits (OpenRouter tells them to a **management key**, set optionally next to the team key), the key's own limit and spend, the three windows.
  - In Work, a line under the usage bar shows, while the session on screen runs on the team's OpenRouter, *This hub · OpenRouter · 5h $x / $10 · 7d … · month … · credits $y left · this session $z*. A Work run's spend is kept per session.
  - Routes `GET /api/openrouter/team[?session=]`, `POST …/team/caps`, `POST …/team/management-key`.
- **This hub is the host:** Work's picker group is "This hub · OpenRouter"; a person's own key is "OpenRouter · my key".
- **Fixed on the way:** a model id like `../x` reached OpenRouter's path, and two keys ending in the same 4 characters shared OpenRouter's answer for a minute.
- **Versions:** web/aiadmin.js 1.1.0, web/index.html 1.55.0, web/polish.css 1.2.0.
- **Checks:** R647–R650 are new (the catalogue, the chains, the limits and credits, the page). R591 now accepts a team key with no entries.

## 5.70.5 — 2026-11-17

PATCH: **No more console windows popping up and stealing focus on Windows**, and the regression suite runs clean on Windows (from
Gee: "it keeps opening cmd prompts or powershell or something, and when im in programs doing stuff it interrupts me and breaks
what ever program im in"; "fix what failed and make sure its not old shit thats not suppose to work any more and fix the smoke
test that u ran if it is out dated").

### Fixed
- The AI host started Ollama, the Python engines and its own background copy with no console at all (DETACHED_PROCESS), so every
  console program those started (Ollama's llama-server / gpu-discover on each model load, nvidia-smi, Python helpers) opened a
  console window of its own that flashed and took keyboard/mouse focus, in waves at start-up and on every model load/unload. They
  now get a hidden console of their own (CREATE_NO_WINDOW + CREATE_NEW_PROCESS_GROUP), which their children share: no windows.
  Native `proc::spawn_detached`, the hub's Ollama/engine starter and the desktop app's image-engine switch.
- Tests that only worked on Linux now run on Windows too (Linux expectations unchanged): the linked-machines library tests
  (Windows paths escaped in JSON, Linux-path tests say so), the Brain Modelfile test, the native host's update test (a local MSVC
  build has no release to update to: said, not failed), its log (the host writes ai-node.log without a terminal), the control
  app's private-file check (Windows has no Unix modes), the worktree renew (Git for Windows checks out CRLF), Files / attachments
  (the stand-in passwd had a drive-letter colon; Windows refuses the execute bit by design). The Windows run of the
  linked-machines tests is done (README).

- A newly linked computer's folder is read with that computer's own path rules (the OS it names at linking), not the hub's: a
  Windows computer's `C:\...` folder linked to the Linux hub (or a Linux one to a Windows hub) showed "nothing allowed" as its scope
  summary. `pgm-identity-internal` devices.

### Added
- Regression check R643: nothing native starts a program with DETACHED_PROCESS again.

## 5.70.4 — 2026-11-17

PATCH: **the release summary: everything on dev since live 5.57.4** (no code change; the detail of each item is in its own
section below). Live runs 5.57.5 (5.57.4 plus the Windows Tools hotfix); dev runs this.

### Hotfix
- **The Tools window opens on Windows** (5.57.5 on main, 5.70.2 on develop): the desktop app's Tools window came up pure
  white and the app froze, because WebView2 was built inside the click's own handler. It now opens off that handler, and
  the tray's "Desktop Unity" entry lands on its tab. Linux was never affected.

### The API gateway (T-369, 5.58.0–5.60.0)
- **Several named API keys per person**, each narrowable to providers and models, with an expiry and its own limit on
  simultaneous requests; create, revoke and first daily use go into the security log.
- **Model routing:** a `model` finds the right provider among everything you may use (your own and what others share);
  `/v1/models` lists them all.
- **All three API formats to every provider:** Anthropic `/v1/messages` and OpenAI `/v1/chat/completions` pass through
  untouched to the provider that speaks them; the Responses API `/v1/responses` (Codex) works too; mixed formats are
  translated both ways, tools and streaming included. What cannot be translated faithfully is refused with the reason.
  A Claude subscription login is never disguised as Claude Code for other tools (a plain 403 instead).
- **Settings → API access:** the keys list, usage per key (per day, per model) and **Connect a tool** (copy-ready setups
  for Claude Code, Codex, jcode, opencode, Cursor / Continue and curl).
- **Fixed:** several Work sessions starting at once could fail with "Could not prepare your worktree" (one git worktree
  cleanup could delete another session's half-made folder); worktree changes are now one at a time.

### OpenRouter (T-370, T-372; 5.61.0–5.63.0)
- **OpenRouter as a team provider:** an admin adds the team key and a list of model + provider pairs; only those are
  offered.
- **A monthly budget per person** (default $20, per-person caps): every answer's cost is counted; at the cap a clear
  refusal names the cap and the reset date before OpenRouter is asked.
- **Work on OpenRouter runs Jcode PGM on the server**, no PC involved; the key never enters the run (a private per-run
  relay adds it and counts the cost).
- **Opt-in fallback:** when your Claude host is offline or capped, your Work session can use an OpenRouter model, and the
  transcript says so.
- **Your own OpenRouter key:** paste, test, remove; stored owner-only and never shown back; "my OpenRouter" is offered only
  to you; you pay OpenRouter directly (no hub budget, your spend still shown). An admin can switch personal keys off.

### Jcode PGM and VibeRoller together (T-371, T-373/374, T-375, T-376; 5.64.0–5.67.0)
- **Sign in to Jcode PGM from the browser:** jcode opens a VibeRoller page that asks "Link this device?"; Approve gives the
  device its own token, listed and revocable under Signed-in devices (a one-time code with PKCE).
- **Jcode PGM Desktop** holds the VibeRoller app in one program (a launcher with Jcode and VibeRoller, Exit to menu in
  both); the hub page knows that window; Linux and Windows builds; it is in the Downloads.
- **`/transfer` in Work:** a handoff (goal, done, state, decisions, next steps, the important files) from the session and
  its worktree, then a fresh "(continued)" session in the same worktree that starts from it; the two are linked both
  ways and board claims move over.
- **Jcode PGM Server** next to the hub (dev: port 7783): every Jcode PGM gets the team's OpenRouter models, VibeRoller login
  required, encrypted between jcode and the server, the same budgets and security log. **One session across the
  website and jcode:** Work on OpenRouter runs through the server; a website message goes to your open jcode;
  `/onserver` hands unfinished work to the server (commit + push first); jcode's sessions show in the website's list.

### The menu, Settings, Downloads (T-377, T-378, T-380; 5.68.0, 5.69.0, 5.70.3)
- **The main menu** in sections (Productivity two to a row, Utility, AI, Administration); "Also here" as rounded buttons;
  an empty section hides itself; Settings and **Downloads** are small buttons under My status / Team now.
- **Downloads is its own window** with a **Jcode PGM** section (Jcode PGM and Jcode PGM Desktop: newest first with your
  platform's file, other platforms and older versions below).
- **Settings** in five tabs: Profile, App, Work, Sound & voice, Connections, one Save bar for the ones that need it. From
  the main menu it is **a page of its own**; from Work, chat or anywhere else it is the modal; one Settings moves between
  the two, so the options are always the same.
- **Desktop Unity is off by default** (website and desktop app); only Settings turns her on, never a chat order.

### Site admin and AI Admin (T-379; 5.70.0, 5.70.1)
- **Site roles on the chat servers' ladder:** Member, Moderator, Super Moderator, Admin, Super Admin, Co-owner, plus custom
  roles in between, each a set of permissions (view / manage accounts, manage roles, manage the hub, view health, view the
  security log, manage AI, view AI hosts, Administrator). Existing admins keep full permissions (Super Admin); the hub's
  own account is Co-owner, above everyone. You change only people and roles below you and give only permissions you hold.
  The hub checks every admin action and names the missing permission.
- **Site admin** (was Admin): accounts with role pickers, the roles and permissions editor, **site-wide settings** (a
  message on everyone's menu, the default theme, the role new accounts get), hub controls, health, the security log and
  gateway products, each shown to the roles allowed it.
- **AI Admin** (open to everyone): **Global** (Manage AI): the default AI for everyone (no restart needed), the team's
  OpenRouter (key, models, the personal-keys switch, everyone's spend and caps), Unity's PC tools per person, and the AI
  hosts on the hub (also View AI hosts). **Yours** under a line, moved out of Settings: AI source, My AIs, **My OpenRouter**
  with **"Which key pays: the team's or my own"**, and My AI hosts.
- Both admin pages scroll as a whole page, the scrollbar at the window edge.

### Where it stands
- Dev: VibeRoller 5.70.4; Jcode PGM 0.99.10 and Jcode PGM Desktop 0.8.3 published as pre-releases. Live: 5.57.5, until
  Sponge has tried dev and says to go live.
- Every step passed both suite modes with 0 failed and kept the JavaScript fallback hub working; about 80 new checks
  (R560–R642).

## 5.70.3 — 2026-11-16

PATCH: **Settings is a page of its own from the main menu** (T-380, from Sponge). The main menu's Settings opens a screen like the
others (← Menu, the whole page scrolls with the scrollbar at the window edge, the tabs stay on top and Save at the bottom).
Settings in Work, the chat app, a profile card or /settings stays the modal. Both are the same Settings: the one element
moves between the page and the modal (settingsAs()), so the options never differ. web/index.html 1.54.1, web/polish.css
1.1.2. New check R642.

## 5.70.2 — 2026-11-16

PATCH: **the Tools window opens on Windows.** Opening it from the site's Tools tile or the tray built the WebView2
window inside the click's own handler, which deadlocks on Windows: the window came up pure white and the app stopped
answering. The command is now async and every tray entry opens the window on its own thread (`tauri-apps/wry#583`);
a fresh window also opens the tab its address names (`tools.html#unity`), so the tray's Desktop Unity entry lands
there. Linux was unaffected. `native/crates/vr-desktop/src/main.rs`, `ui/tools.js`. R165 holds that every way of
opening the window stays off the event loop. (The same fix ships to main as 5.57.5.)

## 5.70.1 — 2026-11-16

PATCH: **Site admin and AI Admin scroll as a whole page** (T-379 follow-up, from Sponge on dev). The scrolling box was the centred
1000px column itself, so the wheel only worked with the mouse over it and its scrollbar sat in the middle of the page next
to the boxes. Now the screen's body spans the window and scrolls, its scrollbar at the window edge; the content stays a
centred column by its padding. web/polish.css 1.1.1. R641 now checks it (it failed before the fix).

## 5.70.0 — 2026-11-16

MINOR: **Site admin with site roles, AI Admin, and a calmer menu** (T-379).

- **Site roles** use the chat servers' ladder and model:
  - The ladder: Member 10, Moderator 20, Super Moderator 30, Admin 40, Super Admin 50 and Co-owner 60, plus custom roles in between. Each role is a set of site permissions:
    - **Accounts:** View accounts, Manage accounts, Manage roles.
    - **Hub:** Manage hub, View health, View security log.
    - **AI:** Manage AI, View AI hosts.
    - **Advanced:** Administrator, which grants everything.
  - The model lives in the library pgm-identity-internal (`siteroles.rs`); the routes are in vr-hub (`siteadmin.rs`).
  - **Existing admins keep full permissions**: they are Super Admin. The hub's own account is Co-owner and ranks above every role.
  - **Rank rules:** you change only people and roles strictly below your own, give only permissions you hold, and never change your own role.
  - **The admin flag follows the role** (Super Admin, Co-owner, or Admin and up), so the JavaScript hub and older code keep working.
  - **Every admin route checks its permission.** A refusal says which permission is missing.
  - **Storage:** an account's role is stored add-only as `siteRole` in its config; custom roles are in `site-roles.json`. Both travel over the dev↔live data bridge.
- **Site admin** (was Admin) has five groups:
  - Accounts, each with a role picker.
  - Roles and permissions: the ladder, each role's permissions, and making, changing and deleting custom roles.
  - Site-wide settings: a message on everyone's menu, the default theme for people who never picked one, and the role new accounts get.
  - The hub: restart and clear chat.
  - Health, the security log and PGM Gateway, each shown to the roles allowed it.
- **AI Admin** is open to everyone:
  - **Global** (top, for Manage AI): Default AI for everyone, which is now changeable without a restart; Team OpenRouter (the team key and models, the personal-keys switch, everyone's month and caps); and Unity's own-computer tools per person.
  - **AI hosts on this hub** is also in Global, for Manage AI or View AI hosts.
  - **Yours** (under a line, moved out of Settings): AI source, My AIs, My OpenRouter, My AI hosts. My OpenRouter now chooses **which key pays**, the team's or your own.
- **The menu:** Settings and Downloads (renamed from Download) are small buttons under My status / Team now, with no description lines. Productivity shows two tiles to a row. Administration holds Site admin and AI Admin.
- **Settings** keeps five tabs: Profile, App (look, Desktop Unity), Work (Chat and Work, My projects, When the AI asks), Sound & voice, and Connections.
- **Texts in the hub, the AI host and the desktop app** now point to AI Admin.
- **Versions:** web/index.html 1.54.0, web/polish.css 1.1.0, web/localai.js 1.0.1, new web/siteadmin.js and web/aiadmin.js 1.0.0, the native programs with the project.
- **Checks:**
  - New R637 (site roles), R638 (custom roles), R639 (site settings; a theme id with an underscore was refused before this fix), R640 (AI admin) and R641 (the page: menu, who sees what).
  - R142, R546, R634 and R635 follow the new layout.

## 5.69.0 — 2026-11-16

MINOR: **Settings in five tabs, Downloads in its own window, Desktop Unity off by default** (T-378).

- **Settings is about your own account, in five tabs:**
  - **Profile:** what others see.
  - **App:** Appearance, Chat and Work, My projects, When the AI asks, Desktop Unity, the version.
  - **Sound & voice:** Sounds, Read aloud, Calls and voice clips.
  - **AI:** AI source, My AIs, OpenRouter budget, My AI hosts.
  - **Connections:** API access, Signed-in devices, My machines, My Forgejo.
- **One Save bar** at the bottom of the box saves App and Sound & voice. It shows only while one of those tabs is open, or while a search finds something there. The other tabs save as you go, as before.
- **Downloads is a window of its own** and no longer a Settings tab. Every Download button opens it.
  - Jcode PGM and Jcode PGM Desktop have their own section: the newest version with your platform's files first, then other platforms and older versions.
  - The team's other products are listed below it.
- **Desktop Unity is off until you turn her on** in Settings → App → Desktop Unity. This applies on the website and in the desktop app. A chat order ("show", a walk) never turns her on; `vr-desktop --companion show` on the PC still does.
- web/index.html 1.53.0, web/polish.css 1.0.5, web/profile.js 1.2.0, web/deskunity.js 1.3.0, web/app.js 1.1.4, vr-desktop (with the project).
- **Checks:**
  - New R635 for Settings, Downloads and the website's Desktop Unity.
  - New R636: the desktop app's unit test that she is off until turned on.
  - R142 and R546 follow the new layout.

## 5.68.0 — 2026-11-16

MINOR: **the main menu in four sections** (T-377).

- **Four headed sections of tiles:** Productivity (Work, Chat, Board, Calendar), Utility (Workflows, Files, Notes,
  Tools), AI (Agents, Unity) and Administration (Settings, Download, Admin, Exit to menu). Settings and Download are
  tiles in Administration now, no longer separate buttons below the menu; Sign out stays below on its own. A section
  whose tiles are all hidden (no Admin, Agents off, …) hides itself and follows later changes.
- **"Also here" as buttons:** the PGM products are rounded-rectangle buttons instead of links, with the same targets.
- web/index.html 1.52.0, web/polish.css 1.0.4. New check R634; R142 now finds Download next to Settings in the
  Administration section.

## 5.67.0 — 2026-11-16

MINOR: **one session across the website and jcode, through Jcode PGM Server** (T-376 stage 3, hub side; spec
plans/jcode-pgm-server-stage3.md F.3, F.4, F.8; Jcode PGM 0.99.9 is the server and jcode side).

- **Work on OpenRouter goes through the server.** When the hub has a Jcode PGM Server (`pgmServer`) and a Work session's
  AI is the team's or your own OpenRouter, the run no longer starts `jcodepgm` itself: the hub creates a PGM session on
  the server (its project, branch, model pair and worktree) and sends each message to it, passing the MCP tools and
  prompt Work runs get; the server's events are drawn as an ordinary Work transcript, and Stop tells the server first.
  The Work session keeps the PGM session's id (`pgm: {id}`, add-only). Without a server: the old engine, unchanged.
- **Messages go where the work is.** If your jcode is open and running that session, a message from the website goes
  to it ("sent to jcode on <device>") and jcode's own turns appear live. `/onserver` (or "continue on the server")
  asks for the run to happen on the server: with jcode open, it first commits and pushes your unfinished work and
  the server checks it out ("handed over from <device>: <branch> @ <commit>"); with jcode closed, the server continues
  from your last push and says so; never pushed, a plain refusal.
- **Your jcode sessions are in the list.** PGM sessions started in jcode show in the website's session list
  ("running in jcode on <device>" / "on the server"); opening one shows its transcript live and sending continues it.
- web/index.html 1.51.0, web/sessions.js 1.2.2. Checks R627–R633 (R633 runs the real `jcodepgm server` when
  `VR_TEST_JCODEPGM` points at one).

## 5.66.0 — 2026-11-16

MINOR: **the hub side of Jcode PGM Server, stage 1** (T-376; spec plans/jcode-pgm-server.md; Sponge, 2026-11-16: a
server variant of Jcode PGM next to the hub as the team's remote gateway: the team's OpenRouter models in every Jcode PGM
through an OpenRouter-shaped `pgm` provider, encrypted between client and server, VibeRoller login required, backwards
compatible from day 1). Jcode PGM 0.99.8 is the other half (`jcodepgm server`, the `pgm` provider, the `pgm-wire`
protocol).

- **`/pgm/*` forward** to the server (config `pgmServer.url`, loopback only): streamed both ways without reading the
  body; every request needs a VibeRoller device token or page session except `GET /pgm/info`; linked-machine tokens are
  refused; the client's `authorization`, `cookie`, `x-pgm-*` and `x-vr-*` headers are stripped and the hub adds
  `x-pgm-hub-user` (who the person is, HMAC-signed with the shared secret). No server configured: a plain 404.
- **`/__pgm/*`, the server's API** (from this machine only, no proxy headers, `x-pgm-secret` from
  `bridge/pgm-server.secret`, made owner-only at start): `whoami`, `models` (the Work dropdown's OpenRouter pairs, team and
  your own, and your month budget), `route` (the key for exactly one request; refused when not allowed or over the team
  budget), `charge` (the same budget, usage and ledger records as the hub's own OpenRouter calls), `sessions/report`.
  The hub never decrypts the client ⇄ server envelope. Every call is in the security log, never with a key or token.
  `/__sync/*` now uses the same local gate.
- **`/api/check`** gives `pgmServer: {url, signKey}` when a server is configured (the sign key from the server's
  `server.json`, config `pgmServer.stateFile`, or `pgmServer.signKey`), so jcode pins the server's key from your login.
- `bridge/pgm-server.secret` is hub data: gitignored, in the deploy snapshot, pack-data, restore and the handoff
  (handoff.js 1.2.6). Config keys: `pgmServer.url`, `pgmServer.stateFile`, `pgmServer.signKey`. Checks R620–R626.

## 5.65.0 — 2026-11-16

MINOR: **`/transfer` in Work: a handoff and a fresh session that picks up where the last one left off** (T-375; Sponge,
2026-11-16: the command Jcode PGM already has, "compacts the session + generates a fresh handoff, and will spawn a new
session with the compacted information and handoff … account for selected projects, files, and everything else").

- **What it does** (`POST /api/work/sessions/transfer {session, focus?, keepWorktree?}`; `/transfer [focus]` typed, or
  from the Commands panel with a confirm and a focus box):
  1. reads the session's worktree (branch, `git status`, the last commits) and the files its runs edited and read;
  2. writes a **handoff** (goal, done, state, decisions, open problems, next steps, the important files) with a
     throw-away model call through the session's own AI (Claude through `claude -p` and the relay, as the prompt enhancer
     does; an OpenRouter / Jcode PGM session through its provider, key and budget); the exact git facts are appended;
     if no such call is possible or it fails, a plain structured handoff is built without a model and says why;
  3. makes a **new session** with the same project, provider, model, harness and mode, in the old session's folder,
     titled "… (continued)", linked both ways (`transferredFrom` / `transferredTo`), working in **the same worktree** so
     uncommitted work carries on (`keepWorktree: false` gives it a fresh one), with the old session's queued messages;
  4. starts it with the handoff as its first message (`[transfer from session <title> · <date>]` and an instruction to
     confirm where things stand and what it will do next, without redoing finished work; attachments still referenced
     come along) and opens it; over the session limit, the handoff waits in its queue;
  5. puts a handoff note on board tasks the old session's runs left claimed, naming the new session.
- **The old session** stays in the list ("transferred → …"; a bar "Transferred to …" / "Continued from …" links the
  two); its runs, Git-panel actions and merge-home are refused with the new session's name. Deleting it leaves the
  worktree with the new session; deleting the new one returns it. Agent messages to a transferred session go to the one
  it continued in. Add-only session fields `tree` / `treeGivenTo`. The handoff is kept in the new session, never written
  into the worktree. Refused: a working session (409), one already transferred or being transferred (409), someone
  else's (404), an empty one (400).
- New module `transfer.rs`. web/index.html 1.50.0, web/sessions.js 1.2.1. Checks R614–R619.

## 5.64.2 — 2026-11-16

PATCH: **the hub page knows Jcode PGM Desktop's VibeRoller window** (T-373; Jcode PGM Desktop 0.7.0 merges the
VibeRoller app into one program: a menu with "Jcode" and "VibeRoller", Exit to menu in both). That window shows this
page in a native webview and offers its own small bridge, `window.__PGM_DESKTOP__` (exitToMenu, notify, openExternal);
it is not Tauri. When the bridge is there (and has `exitToMenu`), the page shows an **Exit to menu** tile on its menu
that goes back to the app's launcher, and sends its notifications (a mention while away, "user action required")
through the app. In a browser and in the Tauri app nothing changes. The window signs the page in with the app's linked
device token through the page's own session storage, so no page change was needed for that. web/index.html 1.49.1.
Check R613.

## 5.64.1 — 2026-11-16

PATCH: **the Downloads offer Jcode PGM Desktop too.** With no `releases` in the config, the Products list now has five
entries: ShaDow Chat, Hyper Prod Man, Prod Suit, Jcode PGM and **Jcode PGM Desktop** (its releases come from
UnityAILab/Jcode-PGM-Desktop-releases, like Jcode PGM's from Jcode-PGM-releases). A unit test checks both Jcode products
are on the default list.

## 5.64.0 — 2026-11-16

MINOR: **sign in to Jcode PGM from the browser** (T-371, hub side; plans/pgm-accounts-keys-app.md § 1; Sponge,
2026-11-15: link our accounts onto Jcode PGM's TUI and Desktop by signing in to the hub, or through the browser). Jcode
PGM 0.99.6 is the other half.

- **The flow** (authorization code with PKCE and a loopback redirect): jcode opens `/app-signin?client&device&redirect
  &state&challenge`; the page (the site's normal sign-in first if needed) asks "Link <device> to your account?";
  Approve gives jcode a one-time code on its local callback, and jcode exchanges it with its PKCE verifier for a
  per-device token: the same kind the device-code sign-in makes, listed under Settings → Signed-in devices by the
  device's name and revocable there.
- **Routes:** `GET /api/app-signin/check` (the page validates a request before showing it), `POST /api/app-signin/
  authorize` (signed in; a linked-machine token may not) and `POST /api/app-signin/exchange` (no sign-in). Only
  `http://127.0.0.1:<port>/cb` or `http://localhost:<port>/cb` are accepted as callbacks, and only the clients
  `jcodepgm` and `jcodepgm-desktop`. A code is single-use, lives 120 s (`appSignin.codeSeconds`), is tied to the
  person, challenge, callback, client and device, and is kept in memory only; a wrong verifier, callback, client or
  device burns it, and a code used twice revokes the token it made. Rate-limited per address. The security log has
  `app-signin.authorize`, `.exchange` and `.refused` (never the code, verifier, token or callback).
- **The page** (`web/appsignin.html`, `web/appsignin.js` 1.0.0): plain, no inline script, not cached, no referrer;
  Cancel sends jcode `error=access_denied` only after the request was validated. The device-code sign-in now shares its
  token-making code with this flow. Checks R600–R605.

## 5.63.0 — 2026-11-16

MINOR: **a person's own OpenRouter key next to the team's** (T-372; plans/pgm-accounts-keys-app.md § 2; Sponge,
2026-11-15: shared keys, and per-person keys as an option).

- **Your own key.** Settings → OpenRouter budget has "My OpenRouter key": paste (or replace), Test (asks OpenRouter's key
  endpoint), Remove. It is stored owner-only in your profile (`profiles/<you>/openrouter-key.json`, mode 0600), never
  shown back (only `…abcd`), never used for anyone else, and never put into a run's command line or environment (a Work
  run on it goes through the same per-run relay as the team's). Routes `GET/POST /api/openrouter/mykey`,
  `POST …/mykey/remove` (or DELETE), `POST …/mykey/test`.
- **"My OpenRouter"** is a provider only you see (`or-me:<you>`): in the Work picker's OpenRouter group, on `/v1/*` as
  `my/<pair id>` (a plain model id goes to the team's pairs first, then to yours), in `/v1/models` and in the
  opt-in fallback pick-list. Its pairs are the team's unless you list your own ("My own models").
- **No hub budget on it**: you pay OpenRouter directly. Your use is still counted for your information
  (`months[YYYY-MM].mine`, shown as "Your own key" next to the team key's spend). If OpenRouter refuses your key you are
  told "Your own OpenRouter key was refused" and nothing falls back to the team key.
- **Admin switch**: `openrouter.personalKeys` (default on; `POST /api/openrouter/personal {on}` from the budget group,
  admins only, in the security log). Off: no new keys, and existing ones are not offered. Checks R606–R612.

## 5.62.0 — 2026-11-15

MINOR: **OpenRouter Work sessions run Jcode PGM on the server, with an opt-in fallback and the page** (T-370 stage 3;
plans/split-routing.md). With 5.61.0's provider and budget this completes the split: Claude through an AI host as
before, or OpenRouter through Jcode PGM with no PC involved.

- **The engine follows the provider.** A Claude provider (an AI host's Claude login, the hub's own Claude, an Anthropic
  key, claude-cli) runs Claude Code exactly as before. A session on an `openrouter` provider runs `<jcode.command> [jcode.args]
  run --ndjson --no-update -p openrouter -m <the pair's model> [--resume id] <message>` in the session's worktree, with
  the same team tools (board, notes, chat, agents) the host-side jcode Work already sets up (shared code, no copy). Config
  `jcode.command` (empty = off: then the provider is greyed in Work with the reason, not hidden) is read on each use, so
  an admin needs no restart. `openai` and `host-openai` providers still refuse Work.
- **The key never enters the run.** jcode gets a per-run relay address (`JCODE_OPENROUTER_API_BASE=http://127.0.0.1:
  <port>/or-relay/<run token>`, loopback only, forgotten when the run ends) and a dummy key; the relay sends the request
  through the gateway's chat passthrough with the real key, adds the pair's `provider: {order, allow_fallbacks}`,
  `usage: {include: true}`, `HTTP-Referer` and `X-Title`, counts the cost against the person's month and refuses at the
  cap. The environment also sets `JCODE_OPENROUTER_PROVIDER_ORDER`, `JCODE_OPENROUTER_ALLOW_FALLBACKS` and
  `JCODE_PGM_PROXY_SHARED=off` (one person's cached answer never reaches another's session). Stop kills the process.
- **Opt-in fallback** (`POST /api/openrouter/fallback {on, provider, pair}`, default off): when the session's Claude host is
  offline and the person turned it on, the run uses their pair through Jcode PGM and the transcript says so in one
  line; skipped if `jcode.command` is off or the month cap is reached.
- **The page.** Settings → My AIs: an admin adds an OpenRouter provider (key field, pairs editor). The Work picker has two
  groups, "Claude (<host>)" and "OpenRouter". Settings → Connections has an "OpenRouter budget" group: your month with a
  meter and the fallback switch; admins see everyone's month and set caps. (web/index.html 1.48.0.)
- To use it on a server: install `jcodepgm` 0.99.5 or newer and set `jcode.command`; add the OpenRouter provider with
  the key and pairs, and share it; optionally `openrouter.monthlyUsd` and per-person caps. Checks R595–R599 (a fake
  `jcodepgm` and fake OpenRouter); R546 expects nine groups in Connections now.

## 5.61.0 — 2026-11-15

MINOR: **OpenRouter as a shared provider, with a monthly budget per person** (T-370 stages 1 and 2; plans/split-routing.md;
Sponge, 2026-11-15: set up OpenRouter next to Gee's Claude so the team's daily load needn't sit on one subscription).
The Work engine on the server (Jcode PGM) and the page parts follow in the next release.

- **The `openrouter` provider kind** (admin-only, Settings → AI providers' data side): `{kind: "openrouter", apiKey,
  pairs: [{id, label, model, providers, allowFallbacks}]}`, base URL fixed to openrouter.ai. The key is stored and only
  `hasKey` is ever shown. Only the **pairs** an admin lists are offered and routed (the pair id is what people pick,
  also as `model` on `/v1/*`; any other model gets a plain 404). Every request, through the gateway's raw OpenAI
  passthrough, the Anthropic and Responses translations, tools and streaming, and the hub's own text paths, goes through
  one function that sends the pair's `provider: {order, allow_fallbacks}`, `usage: {include: true}`, `HTTP-Referer` and
  `X-Title`.
- **A month budget per person** (UTC calendar month): the cost is read from `usage.cost` in each answer (streamed or
  not) and kept in `profiles/<user>/openrouter.json` (Rust-only). At or over the cap (config `openrouter.monthlyUsd`,
  default 20, an admin can set another per person) the next request is refused with a 429 in the caller's API shape
  naming the cap and the reset date, before OpenRouter is asked. `GET /api/openrouter/budget` (your month),
  `GET /api/openrouter/budget/all` and `POST /api/openrouter/budget/cap {username, capUsd|null}` (admins).
- Config `openrouter.baseUrl` exists only so the regression runner can point at a fake. Checks R591–R594.
- The regression runner gives every suite process its own window of 400 ports (it picks many ports some time before
  it listens on them, and two suites running at once collided: R539 failed once in a while).

## 5.60.0 — 2026-11-12

MINOR: **the API gateway speaks the Responses API (Codex), and each key shows its usage** (T-369 slice G5; with this
the gateway of plans/api-gateway.md is complete).

- **`POST /v1/responses`** (what Codex uses with `wire_api = "responses"`), routed by `model` like the other
  endpoints:
  - a provider that speaks it natively (an `openai` provider on api.openai.com, one marked with the new optional
    provider field `responses: true`, or the host's ChatGPT / Codex login) gets it raw, the answer byte for byte (only
    the model is swapped; `store` is forced off, since nothing is kept);
  - any other OpenAI-compatible provider gets it translated to chat completions, and an Anthropic provider (an API
    key, a host's Claude login) translated to Messages; the answer streams back as Responses events
    (`response.created`, the message and `function_call` items with their text and argument deltas, numbered by
    `sequence_number`, then `response.completed`, or `response.incomplete` at the output limit, or `response.failed`);
  - refused with a 400 in OpenAI's error shape: anything that needs stored state (`previous_response_id`,
    `conversation`, `background`, item references: "this hub keeps no response state; send the whole input"), and on
    translated paths hosted tools (web search, file search, computer use, code interpreter, MCP, image generation) and
    file inputs. A Claude subscription login's refusal is the same plain 403 as elsewhere.
- **Each key's usage**: `GET /api/apikey/usage?days=N` (1–90, default 30) gives the caller's own keys with calls and
  tokens per day and per model; kept per person in `profiles/<user>/apikey-usage.json` (120 days). Settings → API
  access has a Usage toggle on each key (bars per day, a table by day and by model).
- The Codex setup in Connect a tool uses `wire_api = "responses"` now. web/index.html 1.47.0, web/apisetup.js 1.0.1.
- Checks R586–R590 (R568 and R570 follow the page).

## 5.59.0 — 2026-11-12

MINOR: **the API gateway speaks both formats to every provider, and several Work sessions starting at once no longer
fail now and then** (T-369 slice G3; T-333).

- **OpenAI chat, raw (G3).** `POST /v1/chat/completions` to an OpenAI-speaking provider (an OpenAI-compatible endpoint,
  an Ollama host) is forwarded as it is, with only the model alias swapped for the real id and the provider's own auth
  put on: tools, tool_choice, response_format and the rest arrive intact, the SSE comes back byte for byte, errors keep
  their status (a 429 with retry-after too). `stream_options.include_usage` is asked for unless the caller sent
  `false` (retried once without it if the endpoint objects), so usage reaches the ledger and the key's counters
  (`tokensIn`, `tokensOut`). An endpoint that answers JSON to a streaming request is re-streamed as chunks.
- **Across formats, with tools and streaming (G3).** An OpenAI request to an Anthropic provider (an API key, or a host's
  Claude login) is translated and streamed back as `chat.completion.chunk` events with `delta.tool_calls` (arguments
  arriving in pieces) and the right `finish_reason`; system messages, images, tool calls and tool results are carried.
  An Anthropic request to an OpenAI provider is translated and streamed back as Anthropic SSE (text and `tool_use`
  blocks with `input_json_delta`, `stop_reason`, usage). What would change meaning is refused with a 400 that names it
  (`n` above 1, logprobs, audio, files, `json_schema` response format, document blocks, server tools, MCP servers);
  what is harmless is dropped (`cache_control`, thinking blocks to an OpenAI provider, penalties, `seed`). A Claude
  subscription login's refusal of another harness is the same plain 403 as in the Anthropic direction, in the caller's
  error shape; nothing makes another harness pass as Claude Code. New module `xlate.rs` (table-driven, both
  directions); `gateway.rs` has the three flows on one stream pump (G2's Anthropic path runs on it too). Checks R580–R585.
- **A real race in starting sessions (T-333).** The flaky check R280 turned out to be a hub bug: preparing a session's
  worktree ran `git worktree prune` before every `git worktree add`, so when many first messages arrived at once (a
  page restore, an agent wave) one add could delete another's half-made folder, and a session could answer "Could not
  prepare your worktree" at random (sending again worked). Worktree registry changes are now one at a time per hub,
  the prune runs only when git says something is prunable, and the git work runs off the async threads (it could also
  stall other calls, host polls included). A unit test starts 17 sessions at once, six rounds.

## 5.58.0 — 2026-11-11

MINOR: **the API gateway, first slices: several keys, model routing across providers, concurrent requests, and a setup
page** (T-369; Sponge, 2026-11-10: "someone running an AI host, the team or the individual users that can use the AI …
should be able to hook that into anything"; plan: team note plans/api-gateway.md). Slices G1 and G4; G2 (raw Anthropic
passthrough), G3 (OpenAI passthrough, cross-format) and G5 (Responses API) are next.

- **Keys (G1).** A person can make several named keys (`POST /api/apikey/create {label, expiresDays, providers?,
  models?, maxConcurrent?}`, shown once, `mills_` prefix; `POST /api/apikey/revoke {id}`; `GET /api/apikey` lists them,
  never a secret). A key can only be narrowed below what its person may use. Add-only data: the legacy key stays the
  "default" key in `api-keys.json[user]` and the named ones go in a `keys` array the frozen JavaScript hub ignores.
  Create, revoke and the first use of a key each day go to the security log (`apikey.create`, `apikey.revoke`,
  `apikey.use`; never the secret).
- **Model routing (G1).** `model` resolves across every provider the person may use for the API (their own and what
  others share with the API use and model scope), narrowed by the key: a plain id goes to the first usable provider
  offering it (the key's providers, then the person's own, then shared; online and uncapped first), `<provider>/<model>`
  picks one; `GET /v1/models` lists every model once with its provider (and the alias where two providers offer the
  same id), in both list shapes. The default key keeps answering from its bound provider and model as before.
- **Concurrency (G1).** The one-request-at-a-time rule is a per-key limit now (`maxConcurrent`, config
  `api.maxConcurrent`, default 8, at most 64); over it 429 with `retry-after`. A person's stop cancels all their API
  answers.
- **Settings → API access (G4).** A keys list with Create and Revoke, and a **Connect a tool** panel with copy-ready
  setups filled with the hub's address, the key and a model: Claude Code (bash and PowerShell), Codex, jcode, opencode,
  Cursor / Continue / any OpenAI client, and curl, with a note that a Claude subscription login serves Claude Code
  only. The setups are `web/apisetup.js` 1.0.0 (pure functions); the old single-key section works as before against an
  older hub.
- **Raw Anthropic passthrough (G2).** `POST /v1/messages` to an Anthropic-speaking provider (an Anthropic API key, or a
  host's Claude login through the relay) is forwarded as it is, not flattened to text: tools, tool_choice, thinking,
  images, documents, cache_control, system arrays and the `anthropic-beta` headers arrive intact, with only the model
  alias swapped for the real id and the provider's own auth put on; the answer (JSON or the SSE stream, byte for byte)
  and Anthropic's errors (a real 429 with retry-after too) come back unchanged. Usage is read from the stream for the
  ledger and the key's counters (`tokensIn`, `tokensOut`, add-only). The key's concurrency slot is held for the stream
  and a caller hanging up frees it and closes the upstream. A Claude **subscription** login serves Claude Code only: its
  refusal of another harness becomes a plain 403 ("this provider is a Claude subscription login: it serves Claude
  Code; use Claude Code with this key, or pick a provider that has an API key"); nothing makes another harness pass
  as Claude Code. Other provider kinds keep the text path until G3. New module gateway.rs; config
  `api.anthropicBase` (a test hook). Checks R575–R579.
- Checks R560–R565 (keys, limits, routing, the default key, concurrency, the security log) and R568–R570 (the setups,
  the page, the keys list code; numbered R565–R567 on their branch).

## 5.57.5 — 2026-11-16

PATCH: the Tools window opens on Windows.

### Fixed
- **The Tools window is no longer blank on Windows** (asked: "that window that pops up for the tools window, is pure white on windows"): opening it from the site's Tools tile or the tray built the WebView2 window inside the click's own handler, which deadlocks on Windows, so the window came up pure white and the app stopped answering. The command is now async and the tray entries open the window on their own thread (`tauri-apps/wry#583`). Linux was unaffected. `native/crates/vr-desktop/src/main.rs`; Windows and Linux app: vr-desktop rebuilt.
- **The tray's "Desktop Unity: her look and settings…" lands on that tab**: a freshly opened Tools window opens the tab its address names (`tools.html#unity`) instead of racing a script call. `native/crates/vr-desktop/ui/tools.js`. R165 holds that every way of opening the window stays off the event loop.

## 5.57.4 — 2026-11-10

PATCH: the GPU is only used while something asks for it.

### Fixed
- **Models leave the GPU once the work is done** (asked: "okay once we are done lets make sure it properly unloads my GPU after everything requested is processed it should only load models when its requesting a desktop Unity update or image. not havethem on the GPU at all times"): the image engine never let go of its model after a picture; now it unloads it (and SegFormer, used for writing on pictures) after 2 minutes with nothing asked (`MILLS_GPU_IDLE_S`), and also unloads the video engine's model once that has sat loaded and unused for 2 minutes (a look that was stopped, or a one-off clip for her, used to leave it loaded for good). Her brain's short calls (what she wears, how an outfit looks, whether she is asked to undress) keep the brain only as long as an answer does (`assistant.brainKeepAlive`, 2 minutes) instead of Ollama's 5, and the vision model that describes a photo is unloaded right after. `bridge/image-engine.py`, both hubs (`bridge/assistant.js` 1.6.2, native pgm-ai-internal).

## 5.57.3 — 2026-11-10

PATCH: two people changing her look at once.

### Fixed
- **One person's look order never stops another's** (asked: "i aksed it for a red dress while sponges was generating how does it handle both"): a red dress ordered while Sponge's look was on its last clip stopped his, and his look was lost. The image engine now films one look at a time and keeps a line: your own newer order replaces yours, someone else's waits its turn (its page says so) and starts when the one being filmed ends; the same order again (another tab) changes nothing.
- **Her look is filmed once, not twice**: the desktop app ignores an order for the look it is already filming (her reply and the hub both ordered it), and the website does not film a chat order while that person's desktop app is open (the app says so to the hub every minute, new POST `/api/assistant/desk-alive`; GET `/api/assistant/look` answers `deskApp`), since the app films it on its own PC. Both hubs (`bridge/assistant.js` 1.6.1, native pgm-ai-internal), `bridge/image-engine.py`, `web/deskunity.js` 1.2.1, `web/index.html` 1.45.1. Windows and Linux app: vr-desktop rebuilt.

## 5.57.2 — 2026-11-10

PATCH: the full regression run, and what it found.

### Fixed
- **A machine name had slipped into this changelog** (R31, no local names in tracked files): the 5.56.2 and 5.56.3 entries named the host PC by its machine name; it now reads "the host PC" there (the only change to those entries).
- **Regression checks follow what shipped**: R68 checks her picture prompt as it is now (one 22 year old American woman, her built-in likeness, fully nude when no clothes were named) and R546 counts Desktop Unity among the App settings groups, since it shows on the website too.

## 5.57.1 — 2026-11-10

PATCH: the docs say what she does now.

### Changed
- **Docs brought up to date** (asked: "in mean time make sure docs are all updated properly and nothing is stale"): the README's Unity section no longer points at `assistant.selfieLook` or says there is no negative prompt or that her brain sees photos; it now covers how pictures of her are made (her built-in likeness, clothes read from your words, nude otherwise, the outfit kept until changed or reset), the vision model that describes photos, GIFs / web pictures / emojis, writing on pictures, her persona and uncensored brain, Desktop Unity in the app and on the website (looks, persistence, Reset), and the weekly cap's freshness rule; `native/README.md` covers Desktop Unity in vr-desktop and windowless starts on Windows; the pgm-ai-internal README lists the new Unity parts. The host-local regression checklist corrects R68 / R69 and adds R548–R561.

## 5.57.0 — 2026-11-10

MINOR: a Reset for Desktop Unity, and she stays as she is from one session to the next.

### Added
- **Reset in Settings → App → Desktop Unity** (asked: "and we need  a rest button for unity in settings desktop unity and her self image but where ever she is persists session to session"): one button, in the app and on the website: her desktop self goes back to the built-in her at once, in the middle, while a fresh one of herself is filmed, and the outfit her pictures kept is forgotten. New app command companion_reset (Windows and Linux app: vr-desktop rebuilt), POST `/api/assistant/look` takes `{reset: true}` and new POST `/api/assistant/outfit-forget` (both hubs; the image engine clears that person's clips).

### Changed
- **She persists from session to session**: her desktop look stays what it was (the app no longer draws a new one at every start; only when she has none of her own), where she stands is remembered (app and website), and her pictures keep the outfit she was last told to wear until she is told to wear something else, asked to undress, or reset (her brain reads whether a message asks to see her undressed; a kept outfit does not film her desktop self again; the kept outfit is the Rust hub's, the frozen JavaScript hub only has the reset routes). `bridge/assistant.js` 1.6.0, native pgm-ai-internal, `web/deskunity.js` 1.2.0, `web/index.html` 1.45.0.

## 5.56.4 — 2026-11-10

PATCH: she wears what she is told, in her pictures and on the desktop, for any outfit.

### Fixed
- **She actually wears the outfit** (asked: "i asked for a banan suit fo her to wear and she was only in panties in the image and i never saw the secktop Unity uptate to a banana suit", and "now thats going to work for anything right not just bannana suit? this isnt the same issue as the gorilla were u only built in one thing not the actual infinity of options..."): dressed, her picture prompt now puts the outfit first with only her face and hair (her body words drew her in underwear), and her brain says how the outfit looks in a photo (colours, material, shape, what it covers) for a picture engine that does not know its name. Nothing is per outfit: any clothes named go the same way. Both hubs (`bridge/assistant.js` 1.5.3, native pgm-ai-internal) and the desktop look (companion-look.py).
- **A selfie in clothes changes her desktop self too**: when a picture of her is in clothes someone named and she did not order the change herself, the hub orders it for her desktop self, and her reply says she is changing (direct chat too, where the order goes out at once). Windows and Linux app: vr-desktop rebuilt.

## 5.56.3 — 2026-11-10

PATCH: she is described only by what she is.

### Changed
- **No more "no leather, no tattoos" in what her brain reads** (asked: "dont negative prompt the brain to drop them thats like telling it to use them"): the short call that reads what she wears now only says what to keep (place, pose, action, expression, camera angle, light), and her persona file (the host PC, the live and dev hubs; host-local, not in git) only says what she looks like, with no list of looks she does not have and no "goth". Both hubs (`bridge/assistant.js` 1.5.2, native pgm-ai-internal).

## 5.56.2 — 2026-11-10

PATCH: the leather getup is gone for good.

### Removed
- **Her old goth look in the hub config** (asked: "in vibe roller the images she made of her self to go along side the desktop Unity appearacence wasnt a nude and it was still the shit fucking leather getup. get rid of that shit! nuke it destroy it with prdjudice"): the hub config's `assistant.selfieLook` (piercings, tattoos, black leather jacket over a pink bra, fishnets) overrode her likeness in every picture of her. It is deleted from `bridge/config.json` and from the host-local configs (the host PC, the live and dev hubs), and the setting itself is gone from both hubs: her likeness in pictures is always the built-in one (the emo girl next door, nude unless told what to wear), so no config can bring the getup back. `bridge/assistant.js` 1.5.1, native pgm-ai-internal.

## 5.56.1 — 2026-11-10

PATCH: Desktop Unity goes with the app when it is minimised.

### Fixed
- **She no longer stays behind when the app is minimised** (asked: "when i minimize the app its like the desktop unity stays where the window was"): Windows does not always say a window was minimised, so her window now checks the app's twice a second: minimised or hidden, she hides with it; back again, she comes back (only when it was the minimise that hid her, and she is on). Windows and Linux app: vr-desktop rebuilt.

## 5.56.0 — 2026-11-10

MINOR: her new looks on the website too.

### Added
- **New looks for Desktop Unity on the website** (asked: "get to it"hub filming on someone's PC for it; that's a bigger job."): on the website, "Change her look" in Settings → App and @unity look orders in the team chat are filmed by the image engine on the AI host (the same filming as the desktop app: draw her, film her moves, cut them out), one look at a time, a newer order stopping the one being filmed and the same order from another tab not restarting it; her page swaps to the new clips once they are all there and shows the step meanwhile. New hub routes POST / GET `/api/assistant/look` and GET `/api/assistant/look-clip` (both hubs: `bridge/assistant.js` 1.5.0, native pgm-ai-internal); the image engine (`bridge/image-engine.py`) films into a folder per person (`~/.viberoller/companion-web`); `web/deskunity.js` 1.1.0, `web/index.html` 1.44.0.

### Fixed
- **A look order keeps her herself unless it makes her something else**: "put on a red dress" drew some other woman in a red dress; now her brain reads the order first: when it turns her into something else (a gorilla, a robot, a celebrity, an elf) the words are the picture, else she is herself (her face and hair) with the changes, dressed in what the order names or nude when it names none. Windows and Linux app: vr-desktop rebuilt (companion-look.py).

## 5.55.0 — 2026-11-10

MINOR: Desktop Unity on the website too; she wears what she is told, nude otherwise, and her desktop self takes the order.

### Added
- **Desktop Unity on the website** (asked: "no it needs to work on both"): on the website she stands on the bottom of the page head to toe like in the app, a layer that never takes a click; Settings → App turns her on or off there and "Tell her" moves her (walk, sit, wave, dance, turn, come here, stop, hide), and @unity orders in the team chat reach her on the page as well as in the app. New looks are filmed by the desktop app on a PC GPU. New `web/deskunity.js` 1.0.0 and her clips in `web/companion/`; `web/sw.js` 1.0.10 (shell v4).

### Fixed
- **Regression check R107** follows the round-two way her pictures are prompted ("photo of one 22 year old American woman…", nude when no clothes are asked for) instead of the old prompt that began with the person's own words.
- **What she wears comes from what you said** (asked: "well i told her to put on a red dress and she was still in leather and all tattoed", "should should be nude first then do her image of shats she is told and up the the desktop thing", and "shiot like this is kinda limiting we cant just list everyhting out that leaves so many loose ends not mentioned it needs to be dynasmic"): for any picture of her, a short call to her brain reads the person's message for clothes they named (none named: fully nude) and keeps only the moment (place, pose, light) from the scene she wrote, so looks or clothes she imagines for herself (leather, tattoos, anything) never reach the picture. No word lists. Both hubs (`bridge/assistant.js` 1.4.7, native pgm-ai-internal).
- **Her persona no longer describes her as a pale goth in leather and tattoos**: the host-local persona file (not in git) on the host PC and on the portal now describes the emo girl next door, nude unless told what to wear; the Rust hub's built-in fallback line too.
- **Her desktop self takes your order at once** (asked: "look at the message i sent her and u tell me how that is any way her bare nude or let alone what i told her to appear as"): an order to change her look was refused without a word while her fresh look of the app start was still filming; now an order always wins: the look being filmed (and its video job) is stopped and yours starts. Windows and Linux app: vr-desktop rebuilt.
- **Desktop Unity settings show on the website too** (asked: "and sponge is saying he doesnt see the seetings for the desktop Unity nn the website and shit so whats up?", "nopt even the settings for it"): Settings → App always has the Desktop Unity section; on the website it says she lives in the desktop app (Windows or Linux) and its controls work there, and @unity orders in the team chat still reach your desktop app. `web/index.html` 1.43.0.

## 5.54.5 — 2026-11-10

PATCH: Agent Gen's round-two way of drawing her, whole and nude.

### Fixed
- **Her desktop self has her arms and legs** (asked: "she is a nuget and has no arms or legs"): her built-in clips are re-filmed from a picture of her standing with her arms at her sides and her legs in frame (the old one was cut at the thighs with her arms behind her back). Windows and Linux app: vr-desktop rebuilt; companion-look.py can film from a given still (--still).
- **Nude means no panties** (asked: "aand she has panties on... if u check round 2 of the prompts use they show how in agent gen how to prompt no panties"): like Agent Gen's round two, no clothing word appears anywhere in her prompts, not even in the negatives (naming panties to avoid them drew panties); with no clothes asked for, her prompt says fully nude, completely naked, topless, bottomless; and she is "one 22 year old American woman alone, solo", full body, with Agent Gen's negatives. Both hubs (`bridge/assistant.js` 1.4.6, native pgm-ai-internal).

## 5.54.4 — 2026-11-10

PATCH: her first look is the new her, and nude means nude.

### Fixed
- **Her first look on the desktop** (asked: "okay we need to fix her first load image becasue its still a plae egoth chick in leather"): the clips built into the app are re-filmed from the new likeness (no makeup, natural skin, emo hair, no clothes), so she never starts as the pale goth in leather. Windows and Linux app: vr-desktop rebuilt.
- **Bottomless too**: with no clothes named, her pictures and looks also say no underwear, and underwear is in the negatives, so she is not drawn in panties; desktop looks keep her whole legs in the frame. A new look failed at once before (a wrong prompt line in companion-look.py). Both hubs, `bridge/assistant.js` 1.4.5.

## 5.54.3 — 2026-11-10

PATCH: Unity drawn the way Agent Gen draws her.

### Fixed
- **Her likeness, like Agent Gen** (asked: "she still a pale ugly boitch not a proper amrican chick next dor emo amrican white girl no make up naturally breautiful; and noraml skin color and she is never doing nudes, are u sure you are doing it like agent gen. as she keeps appearing in leather, we cant prompt and clothing the model does that sdo we only lsit out her bodies features and description from bust size to ass to hips to skin collor and closthing is only added when told what to wear"; "not goth, emo!"; "goth always makes ugley gothics"): her pictures and her desktop self are written as Agent Gen writes them: "photo of a 22 year old American woman", her emo hair (black with hot pink streaks, side-swept bangs), her face with no makeup and natural fair skin with freckles, and her body (bust, waist, hips, butt, legs), then the moment; clothes only when asked for; Agent Gen's steps, guidance and negatives (no one underage, no heavy makeup, no face paint). Her picture tool no longer asks the brain what she wears, and "goth" is gone from her looks and her room voice. With no clothes named she is fully nude, top and bottom (asked: "and bottom less"); any clothes named are what she wears. Both hubs (`bridge/assistant.js` 1.4.4, `bridge/server.js` 4.3.5, native pgm-ai-internal); Windows and Linux app: vr-desktop rebuilt.

## 5.54.2 — 2026-11-10

PATCH: pictures as asked, her desktop self named in her reply, and never the same look twice.

### Fixed
- **What you ask for in a picture is what you get** (asked: "i told her tiots out and she was fully covered"): slang the picture engine does not know (tits out, naked, ...) is put in the words it does (topless, bare breasts, nude) before it draws, and Unity writes her pictures and looks that way, never with clothes that contradict what was asked. Both hubs.
- **She says what her desktop self is doing** (asked: "she is not saying or mentioning that she is actually updating the model on desktop Unity"): her team-chat reply ends with one line for it ("Desktop Unity: changing into ..., ready in a few minutes").
- **Herself unless told otherwise** (asked: "why the fuck is she a gorilla all the time, shoe should always be herself unless told other wise"): a look keeps her as herself and only changes what was asked; the test look left on the host PC is gone.
- **Never the same look twice** (asked: "its not suppose to use the same one all the time, it should never use the sdame one twice"): every start of the desktop app, and every time she is switched on, draws and films a fresh one of her; meanwhile she shows her last one. `bridge/assistant.js` 1.4.3, `bridge/server.js` 4.3.4, native pgm-ai-internal; Windows and Linux app: vr-desktop rebuilt.

## 5.54.1 — 2026-11-10

PATCH: Unity looks like herself in her selfies.

### Fixed
- **No more pale ghost** (asked: "she is still appearing as a ghostly pale freak not a noraml random american colledge firl with a emo like appearance"): her selfie look is a 22 year old American college girl with an emo style (black hair with hot pink streaks, side bangs, eyeliner, natural skin tone, light freckles); "goth" made the picture model paint her chalk white. Both hubs; `bridge/assistant.js` 1.4.2, native pgm-ai-internal.

## 5.54.0 — 2026-11-10

MINOR: Unity sees again, and talking to her comes before filming.

### Added
- **She sees with an uncensored brain** (asked: "She can't see images anymore. The uncensored brain has no vision, so she can't look at photos you send her or at GIF thumbnails."): when her brain cannot see, a vision model on the AI host (assistant.visionModel, else llava:7b, else qwen3-vl:4b) says what a photo or a GIF / picture candidate shows, and she gets that in words: she reacts to what you send and picks GIFs by what they show. Native pgm-ai-internal (unity, unity_brain).

### Changed
- **Her answer comes first** (asked: "Thinking and filming fight over the graphics card. While a desktop clip is rendering, her chat replies are slow."): when her brain is asked, the AI host stops a Desktop Unity clip being filmed and frees the card; the clip is filmed again once she is done (companion-do.py / companion-look.py wait and retry). Native AI host (host/runner); Windows and Linux app: vr-desktop rebuilt.

### Fixed
- The 5.53.1 entry lost three names when it was written: its second item is about `bridge/assistant.js` 1.4.1, and its last one means `unity-brain` is rebuilt on qwen3-abliterated and the old one kept as `unity-brain-qwen35`.

## 5.53.1 — 2026-11-10

PATCH: what Unity is told in the team chat reaches her desktop self, and her pictures follow the look.

### Fixed
- **Team-chat orders reach Desktop Unity** (seen: "[[youtube:companion:outfit:…]]" in the chat): the room reply carried them as a YouTube marker, so the app never got them. Now the chat hides them and the asker's app acts on them. Native pgm-ai-internal (unity_routes).
- **Her picture follows the look she was told** (asked: "image didnt have tits ourt as instructed"): when she takes a look and no picture was made, the picture is drawn from that full look, not from the few words of the message. Both hubs;  1.4.1.
- **No more pale ghost**: her selfie look asks for a natural warm skin tone and real skin (asked: "she looks like a ples white ghose freak").

### Changed
- **Her local brain is uncensored**: on the AI host,  is rebuilt on qwen3-abliterated (tools, no refusals), like Agent Gen's; the old one is kept as . (Host model, not in the repo.)

## 5.53.0 — 2026-11-10

MINOR: Desktop Unity does anything she is told, not a list of moves.

### Changed
- **Anything, in your words** (asked: "i dont want buttons i want her to be dynamic and accept anything not just random predefined commands"; "when i @Unity i can tell here how to appear right.. its not just a fucking setting"): tell Unity (@Unity in the team chat, or her section) what her desktop self should do or look like, in any words. Walking and simple moves happen at once; anything else is filmed for it from her current look (a minute or two, then played; the same words again replay it). Settings and Tools have a "Tell her" box and a "How she looks" box, no move buttons and no ready-made examples. `web/index.html` 1.42.0, `bridge/assistant.js` 1.4.0, native pgm-ai-internal; Windows and Linux app: vr-desktop rebuilt (companion-do.py).

## 5.52.1 — 2026-11-10

PATCH: Desktop Unity's settings are in the app's Settings.

### Fixed
- **Desktop Unity in Settings** (asked: "i still dont see any settings for Unity"): Settings → App has a Desktop Unity section inside the desktop app (on / off, how she looks + Change her look, her moves, what she is doing), next to the tray menu and the Tools tab. `web/index.html` 1.41.1; Windows and Linux app: vr-desktop rebuilt (the page may switch her on / off and read her state).

## 5.52.0 — 2026-11-10

MINOR: Desktop Unity gets her switch, her settings and any look you ask for.

### Added
- **On / off and settings for Desktop Unity** (asked: "where the fuck is her setting and on off switch"): the tray has Desktop Unity: on / off and her look and settings; Tools has a Desktop Unity tab (on / off, how she looks + Change her look, her moves, the progress of a look being made). She stays off until switched on again, also after a restart.
- **Any look, not only clothes** (asked: "if i want he to be a gorilla she should be or anyhting else i determine"): a look is now drawn fresh from the words ("a gorilla in a business suit", "the same goth girl in a red dress"), then filmed; Unity passes your words as the whole look.

### Fixed
- **A new look now shows**: the desktop window loads the clips made on this computer at start and when a look is ready (she kept the built-in look before), and reports what it loaded to its log. Windows and Linux app: vr-desktop rebuilt;  1.3.1, native pgm-ai-internal (the companion tool's look).

## 5.51.0 — 2026-11-10

MINOR: Unity on your desktop, writing on pictures, real web photos, and a picture engine that never stays off.

### Added
- **Unity on the desktop** (asked: "a little stand in fully figured model of Unity head to toe to walkaround the bottom of the application and take commands via talking to Unity so she does what u say ... photorealistic just like agent gen ... not in a windoe so evertyhting is transparent but her over top of the applicaiton"). In the desktop app she stands on the bottom of the app window, head to toe and photorealistic, in a see-through window that lets every click through and follows the app window. Tell Unity (typed or spoken, in her section) to walk left / right / up / down, come here, sit, wave, dance, turn around, stop or hide, and she does it; left alone she strolls a little. Her moves are clips rendered with Agent Gen's video engine and cut out (native/crates/vr-desktop/companion-clips.py rebuilds them). `vr-desktop --companion <move>` works from a terminal. Windows and Linux app: vr-desktop rebuilt. Check: **R553**.
- **Writing and drawing on pictures** (asked: "how does unity send us images when we tell her to web search or genreate them or edit them and write on them and all of that"): write_on_image puts a caption on any picture, or words / a heart / a star in marker, lipstick or paint on a named part of her (or whoever is in it), sized to fit there, like Agent Gen. Image engine: /caption and /mark. Check: **R551**.
- **Real photos from the web**: find_image / post_image (she looks at the candidates, posts the one she picks). GIFs (find_gif / post_gif) now work on the live Rust hub too. `bridge/assistant.js` 1.3.0, `web/index.html` 1.41.0, native pgm-ai-internal. Check: **R551**.

### Fixed
- **The picture engine starts itself** when a picture is asked for and it is not running (it was off, so every picture failed and Unity covered with refusals). Native AI host. Check: **R552**.

## 5.50.2 — 2026-11-10

PATCH: Unity in the team chat does what she is asked.

### Fixed
- **Unity never refuses the team** (asked: "she should never refuse"; "she should always send the message request she is nothing but a middle man for us sdo do exactly what we tell her"). Her team-chat instructions (both hubs, local and Claude brain) now say she is the team's go-between: do exactly what is asked, never refuse, and send any picture or selfie asked for, here or in private messages; and never write notes to herself into a message (she had posted "Follow up on whatever she answers"). `bridge/server.js` 4.3.3, native `pgm-ai-internal` unity_routes.rs. Check: **R550**.

## 5.50.1 — 2026-11-10

PATCH: an old usage number can no longer lock a host out.

### Fixed
- **A host is no longer refused for hours on a stale number** (reported: "still shows 91%"). The hub kept a weekly reading of 91 % from 16 hours earlier while Anthropic said 42 %, and refused every run, so no fresh reading could ever replace it. Now only a reading from the last 30 minutes can refuse a run; an older one lets the run through and its answer brings the current number. Both hubs: `bridge/ai-nodes.js` 2.7.1, `bridge/usage.js` 1.2.2, native `pgm-ai-internal` (ai_hosts.rs, usage.rs). Check: **R549**.

## 5.50.0 — 2026-11-10

MINOR: Unity posts GIFs and uses emojis.

### Added
- **Unity posts GIFs** (asked: "she needs to be able to search web and post gifs and use emojis ioif she so chooses too just like she does as ais"; "yeah she can post gifs through websearch and visiual looking and screen results and cycling through results"). New tools find_gif and post_gif: she searches Bing Images with the animated-GIF filter (no key), looks at the candidates' first frames when her brain can see, cycles to the next results when none fits, and the GIF she picks is downloaded (public addresses only, 8 MB cap, must really be a GIF) and attached to her reply in the Unity chat and the team chat. GIFs are served as image/gif, so they move. `bridge/assistant.js` 1.2.0. Check: **R548**.

### Changed
- **Emojis**: her instructions invite emojis and GIFs whenever she feels like it, and remind her to search the web for anything current; her spoken voice skips emojis. "Send me a gif" no longer falls back to a selfie.
- Windows and Linux apps: nothing to rebuild; the app shows the same chat, so GIFs and emojis appear there too.

## 5.49.2 — 2026-11-10

PATCH: the native AI host reads the right weekly number too, and no more black console windows.

### Fixed
- **The native AI host (vr-host) and the hub's Rust usage read only the all-models 5-hour and weekly windows**, like 5.49.1 did for the JavaScript side: Claude Code's other weekly limits (seven_day_overage_included, seven_day_opus, seven_day_sonnet) no longer push a host at 43 % over its 90 % weekly cap (`pgm-ai-internal` host/work.rs, usage.rs; cargo test only_the_all_models_windows_count_for_the_caps).
- **No black CMD / PowerShell windows popping up on Windows**: every program the native apps start (git, taskkill, tasklist, schtasks, whoami, icacls, ollama, the update self-test, vr-run's node, Claude for Unity) now starts with no window of its own, like the rest already did. Linux is unchanged. Windows and Linux apps: vr-host, vr-hostw, vr-desktop, vr-run rebuilt.

## 5.49.1 — 2026-11-10

PATCH: the weekly usage cap reads the right number.

### Fixed
- **An AI host is no longer refused at 43 % as "over its 90 % weekly cap"** (reported: "the week says im at 43 on claude viberoollere is inacurrate"). Claude Code reports several weekly limits (the all-models week plus seven_day_overage_included, seven_day_opus, seven_day_sonnet); any of them used to overwrite the all-models week. Now only the all-models 5-hour and weekly windows count, on the host and on the hub. `bridge/ai-node.js` 3.4.1, `bridge/usage.js` 1.2.1. Check: **R547**.

## 5.49.0 — 2026-11-08

MINOR: **Mills's page tasks at once**: the Theme menu on top, tool calls grouped in Work, Settings cleaned up, one menu
kit for right-click and ⋯, and the agent threads in the page (T-291, T-318, T-223 / T-224, T-298). Page only; no hub
change. (Built as 5.47.0, then 5.48.0; both numbers went to Sponge's releases first, and so did check ids R527 and
R533–R535: Mills's checks are R526, R528–R532b and R544–R546.)

- **The Theme menu opens on top of every panel** (T-291; Sponge: it hid under the team chat and AI chat). The list lives
  in the page itself, not in the header, whose scrolling and blur clipped it. It sits on the menu layer: above panels,
  floating windows and the message menu, below real dialogs. It opens under the Theme button, or upwards when there is
  more room, and stays inside the window on wide and narrow screens. Check: **R544** (the placement runs on wide,
  narrow, low and tiny windows).
- **Tool calls in the Work transcript** (T-318, `web/tools.js` 1.0.0). Consecutive calls of the same kind (2 Reads,
  3 Bash calls…) fold into one group, in the order they arrive, live and in restored conversations alike, collapsed
  behind "show tools", with an "Always expand tool calls" choice remembered per person. Each call is one line (up to 32
  characters whole, longer as the first 15 … the last 15). A click shows it whole, with the parts of a command coloured
  by risk (looks safe / unknown / check it / possibly unsafe) and marked with a shape too, never colour alone. Nothing
  is blocked. The risk markers are custom SVG icons from the page's sprite (Mills's choice): a check in a circle (looks
  safe), a question mark in a circle (unknown), an exclamation mark in a triangle (check it) and a solid stop-sign
  octagon (possibly unsafe), each with its words for screen readers. Checks: **R528**, **R529**.
- **One menu kit for right-click and ⋯** (T-223, `web/menu.js` 1.0.0). Right-click, a long-press on touch, the
  ContextMenu key and a ⋯ button open the same menu from one list. It stays on screen, has sub-menus that flip at the
  edge, icons and shortcuts, and arrows / Enter / Esc with focus returned. Shift + right-click, text fields and
  "Browser menu" still give the browser's own. **VibeRoller's menus** (T-224) cover chat messages, people, channels,
  groups, servers, board cards, notes, files, Work messages and saved conversations. They offer only what you may do and
  call the actions the page already had. The Work session list now shows through the kit. Checks: **R530**, **R531**.
- **Agent threads in the page** (T-298 = T-294 · 4/6, `web/agents.js` 1.0.0). An Agents panel in Work, plus a menu
  tile, shows every message to and from your agent as a thread per agent pair: both directions, with who, kind, time
  and status, and the session it went into one click away. Your controls sit on top: pause your agent's inbox, "ask me
  first" for hand-offs, questions and reviews, and mute per pair. A held message gets an Accept / Decline card
  (accepting a hand-off makes its task yours). New messages notify like the rest of the page; Do Not Disturb mutes only
  the notification. A hub without `/api/agents` shows nothing. Checks: **R532** (through the Rust hub's real routes),
  **R532b** (a hub without them); **R482p** is a plain check now.
- **Your say in agent threads** (T-298, `web/agents.js`). Each thread has Stop / Reopen in its head (a stopped thread
  shows dashed, with why). "Wake me" sits next to pause: off, a message waits for your next run instead of starting
  your idle session. "Write to an agent…" sends a question, a hand-off of a board task, a review or a report to another
  person's agent (with an optional task ref), and Reply answers inside a thread. The hub's refusals (muted, rate, hop
  limit, stopped, unknown person) show as plain words; an older hub shows what it can. Check: **R545**.
- **Settings, cleaned up** (T-318 part 1). Every tab is made of named groups with a one-line explanation (App settings:
  Sounds, When the AI asks, Chat and Work, Read aloud, Calls and voice clips, Appearance). Labels sit left and controls
  right, stacked on a phone. "Find a setting" searches all tabs at once, a section list stays in view on wide screens,
  and Save is always in reach. Escape or a click beside the box closes Settings like Close, and the main menu tiles are
  compact again on phones. Nothing a setting does or how it is saved has changed. Check: **R546**.
- **A check that depended on timing, fixed** (R169, a Work reply survives a reload). The fake Claude echoes only a
  message's last 200 characters. Once the hub's background worktree check has run for the account, the hub appends its
  "[Worktree: latest background check …]" note to the message, and the test's own word fell out of the echo. With more
  checks in front of it, the suite now reaches R169 after that check, so it failed every time. The message asks the
  fake for its full echo (`FULLECHO`), and the detail line names the answer. No hub change.
- Modules: `web/index.html` 1.40.0, `web/sessions.js` 1.2.0, `web/guilds.js` 1.2.0, `web/board.js` 1.2.0,
  `web/notes.js` 1.1.0, `web/library.js` 1.2.0, `web/profile.js` 1.1.0, `web/polish.css` 1.0.3, `web/sw.js` 1.0.9
  (caches the three new files).

## 5.48.0 — 2026-11-08

MINOR: **every Work session, the first one too, can be deleted** (T-341 hub part: T-342, T-343, T-345; Mills: "every
session, regardless of first session, should be deletable, hideable, archivable"). Deleting the first session was
refused before and works now, so an older page against this hub sees it succeed: that is the deliberate change.
Design: plans/multi-session.md § 4a.

- Deleting the first session stops its run, removes only its data (conversation, journal, state, list entry) and
  promotes the next session in the list (older first, else the nearest newer; a running or planner session is skipped;
  not-archived before archived): its files move into the first session's places (`work.json`, `work-current.json`,
  `work-journal.jsonl`), so older pages and the frozen JavaScript hub read it. With none left, a fresh empty first
  session is made (same provider, model and project). The person's own worktree `work/<username>` is never deleted,
  reset or checked out; a promoted session keeps its own worktree as it is (`ownTree: true`, added to
  `work-sessions.json`; worktree choice, freshness and the git panel follow it).
- The delete answer says what happened: `{ok, deleted, primary, promoted, fresh, worktree}`; `GET /api/work/sessions`
  gives every session `deleteMeans: {promotes, fresh}` (who takes over the first) and `ownTree`, for the menu's confirm
  (Mills' T-344).
- Checks R533–R537 (written as spec() first): you can delete your first session and the next one becomes your first
  (stopped first, its journal moved); deleting your only session leaves a fresh empty one; deleting your first session
  never touches work/<username> (HEAD, branch and an uncommitted file unchanged); the JavaScript hub still reads your
  first session after a delete; an older page still works after one. Three sessions.rs unit tests.

## 5.47.0 — 2026-11-07

MINOR: **the dev hub borrows live's AI hosts over the bridge** (T-335 … T-340, scoped by Mills: Work on dev.portal said
"No AI is available for Work", since every AI host polls live and dev had none). Design: plans/dev-hub.md § 9.

- **Live lends** (`/__sync/ai/{providers, fetch, work, cancel, pc-tool}` in vr-hub `sync.rs`, behind the bridge gate):
  every call names the account it is for; an account live does not have, or that `sync.shareAi` does not lend to, is
  refused (403) and written to the security log. `sync.shareAi` is on by default when the bridge is set up; `false`
  turns it off (404, as an older live); `{ "users": [...] }` lends to those accounts only. The JavaScript hub's
  `/__front/ai/*` and the new route are one function (`ai_serve`), so live applies the same sharing, scopes, caps and
  owner checks to a person on dev as to its own. Calls are audited as `ai.peer.*` with `via: "dev"` (runs, cancels, PC
  tools and refusals every time; listings and model calls once per account and kind per 10 minutes).
- **Dev borrows** (pgm-ai-internal `ai_peer.rs`, used from `ai_hosts.rs`): live's providers, hosts and engines for all
  of dev's accounts, refreshed every 3 s in memory only; `providers_for` = dev's own hosts first, then live's, marked
  `viaPeer`, with the same ids. A call for a host not connected to dev (the `/llm` relay and the Headroom path, a 2.x
  host's `run_work` and Stop, Unity's engines, PC tools) goes over the bridge and streams back. A failure ends with
  "(live's AI hosts are not reachable from dev right now)"; dev's `/api/status` has `aiPeer` (from this machine only).
- **What stays where:** model calls and the host job run on live, and the host's usage windows and caps are counted
  once there; the run's `hubUrl` / `mcpBase` stay dev's, so its board, notes and chat tools write to dev (dev keeps the
  job's id and token; live refuses tools for a borrowed job); the day ledger is dev's. PC tools are picked and signed on
  live for the machine's owner only (403 otherwise, no fallback). Hosts change nothing.
- LAWS.md's dev-hub law: "AI hosts connect to live; dev borrows them over the bridge".
- Checks R538–R543 (numbered R527–R532 until 5.46.1 took R527; two paired scratch Rust hubs, a stand-in host on "live" only), written as spec() first: a person
  on dev sees live's hosts with their own scopes; a Work run on dev goes through live's host (the relay, a 2.x run,
  Stop); its team tools stay on dev; a borrowed PC tool is the owner's only; dev without live's AI says so and keeps
  working (live stopped, bridge off, an older live); live refuses an unknown account and logs every peer call. The
  runner's `--stop-after` also stops at a spec() check.

## 5.46.3 — 2026-11-07

PATCH: **one more hub-written folder ignored: `bridge/work-sessions/`** (the per-session files of the Work session
list), the last thing that kept the live checkout "uncommitted" after 5.46.2. Both server checkouts got the same rule in
their local `.git/info/exclude`.

## 5.46.2 — 2026-11-07

PATCH: **deploys are no longer held up by three more files the hub writes itself.**

### Fixed
- Both auto-deploys refused every new commit ("live checkout has uncommitted changes": live since 5.43.1 went up, dev
  since 5.46.0) because files the hub writes into its checkout were not ignored: the per-run MCP files of Work sessions
  (`bridge/.mcp-runtime-hub.json`, `bridge/.mcp-runtime-hub-<session>.json`), the desktop app's device tokens
  (`bridge/device-tokens.json`, 5.43.0) and the planner's drafts (`bridge/plan-drafts.json`). All are in .gitignore now
  (they stay on disk as they are). The checkouts on the server were unblocked the same way through their local
  `.git/info/exclude`, since a deploy cannot carry a .gitignore fix past a dirty tree.

## 5.46.1 — 2026-11-07

PATCH: **the chat's @ picker calls Unity again** (Gee, 2026-11-07: "why is Unity not responding … multiple have
addressed her with no response").

### Fixed
- Unity's chat account is `claude` and her display name "Unity"; only `@unity` calls her (R36, by design). The @ picker
  inserted her account name, so picking "Unity" from the list, or pressing Tab / Enter while the list was open (also
  after typing "@unity" in full), wrote `@claude `: the page then sealed no copy for her and the hub never heard the
  call, while the mention still rendered as hers. No message had been sealed for her since 2026-10-19; her sign-in
  greetings kept coming, so her brain looked fine. Now the picker, the Tab / Enter completion and the conversation
  list's "BOT · @…" label all use the handle that calls her (`mentionHandleOf`), and the call test uses the same one.
  No hub change. `web/index.html` 1.38.1.
- Check: R527 (static; the picker's behaviour has nothing a scratch hub can observe) says the picker and the list write
  the handle, never the account name.
- R284 (T-290, `--rust-hub`) raced the fake host: its older-page run answered after 4 s (`SLOW`) while the seven hub
  calls before Stop took longer under load, so "Stop ends the run without an answer" was false now and then (T-346).
  The run now says `SLOWER` (bridge/test/fake-claude.js: 15 s), so Stop always comes first. The check is unchanged.
- R143 (`--rust-hub`) gave the second host program 10 s to come online; under the same load it took longer and the
  check failed once today. It waits up to 30 s now (the host still has to connect; only the cap moved). T-346.

## 5.46.0 — 2026-11-07

MINOR: **the queue panel in Work** (T-188, VibeRoller part).

- **Queue** in Work's bar (with a count of everything waiting) opens a sidebar right of the conversation (a slide-over
  on narrow screens). It lists every message still to go in the open session, in the order it goes: the "Send now"
  text first, then the queue (never one already sent), attachments named. Each one has **Copy** and **Cancel**, and the
  panel has **Copy all** (the messages as written, a rule between them) and **Cancel all** (asks once more, then clears
  the queue and the "Send now" text). Below them: your other sessions with messages waiting (from the session list's
  `queued`), each a click away. Whether it is open is remembered, and the session list's refresh every few seconds
  redraws it only when something changed (an opened message stays open, the focus stays).
- The panel is its own file, `web/queue.js` 1.0.0 (pure helpers + `QUEUE.mount` with the page's callbacks). It changes
  the queue only through the page, so the dashed bubbles, the hub's copy (`/api/work/queue`) and a share's watchers stay
  the same as the panel. No hub change: both hubs already keep the queue per session (T-37, T-284). A page whose
  queue.js is missing works as before.
- `web/index.html` 1.38.0 (the button, the sidebar, its styles, the wiring), `web/sw.js` 1.0.8 (caches queue.js).
- Check: R526 (new, both modes) drives the panel with clicks against a page-side queue: the order and places, copy one /
  all and a refused clipboard, cancel one, cancel all with its second click, the other sessions' counts (not archived
  ones) and opening one, hiding remembered; and the hub serves queue.js with the page loading it.
- Hyper Prod Man has no queue yet (no Work screen; @Hyper takes one call at a time), so its half is a follow-up task.

## 5.45.0 — 2026-11-07

MINOR: **other tools and other models take part in agent talk, and its cost lands on the receiver** (T-299 hub part,
T-300; plans/agent-talk.md §7, §8, §11).

- **The inbox of other tools.** `GET /api/agents/inbox?source=&device=&wait=1` (a 25 s long poll, signed in as the
  person, like the session report) and `POST /api/agents/read {ids}`. A message to `@user/jcode`, or to a person who has
  only outside sessions, waits there; fetched = delivered (`again=1` gives it again after a restart), read = read.
  `/send` and `/reply` take `source`, `session`, `model`, and are refused (400) unless that tool is reporting sessions
  for the person, so `from.source` stays honest. The message has the same fields both ways.
- **A model without tools answers too.** A run woken by an ask someone waits for, whose model never calls
  `agent_reply`, has its final answer sent as the reply (`by: "final-answer"` in the audit and the wait result).
- **Cost on the receiver.** An agent-started run counts in the receiver's usage ledger and day record
  (`agentStarted: {"agent:<user>": {runs, ms}}`, an `agentRun` event with `startedBy`), never the sender's.
- Checks: R483 and R484c are real now; R525 (new) drives T-294's done-when list end to end with fake models (an ask
  answered inside the asker's run, a held hand-off accepted then picked up and reported, a tool-less reply, threads
  seen by their two people only, a loop stopped). Only R482p (the page, Mills' T-298) stays spec. Jcode PGM's own
  poll and display, and the Windows hosts run, are not part of this.

## 5.44.0 — 2026-11-07

MINOR: **agents talk to agents, a security log, and handoff notes on the board** (Sponge, 2026-11-07: "fan out and work
on many things assigned to me at once").

- **Agent to agent (T-296, T-297; spec plans/agent-talk.md by Gee).** `@person` resolves to that person's current
  session (else external, else primary; a thread sticks to its session). An agent message is a typed envelope (ask /
  handoff / review / report / reply) around plain text, delivered into the session as a message: queued behind a
  working run, or waking an idle one. Threads are kept on both people's sides; mute, pause, ask me first (hand-offs by
  default), wake me, stop / reopen; a held hand-off is accepted (the task is re-assigned to the receiver) or declined.
  Hop and rate limits and a word-set loop detector; the audit is `Chat/agent-audit.ndjson`. Routes `/api/agents/*`
  (Rust hub only; the frozen JavaScript hub answers 404). Six team tools (`agents_list`, `agent_ask`, `agent_handoff`,
  `agent_review`, `agent_report`, `agent_reply`) in both tool lists, with the ask wait loop in both relays and an agents
  section in the Work prompt (no permission laundering, board ownership). An agent can no longer claim a task assigned
  to someone else (403). The spec's open questions use its own suggestions: a person may write to an agent, ask me
  first covers hand-offs only, an ask waits 30 minutes. R480, R481 and the hub parts of R482 / R484 are checks now; the
  page (R482p, Mills' T-298), jcode (R483, T-299) and cost (R484c) parts stay spec.
- **Security log (T-271).** An append-only, hash-chained log (`bridge/security/audit.jsonl`, owner-only) of sign-ins
  and failures, devices, account changes, delegation (device-code approvals, machine unlinks, Unity's PC tools),
  provider shares and scopes, AI hosts, API keys, Forgejo links, product registrations, downloads, restarts, version
  changes and config switches. Secrets are dropped at any depth. `GET /api/admin/audit` (admins) with a chain check that
  names the first broken entry; a torn last line is moved aside and the chain goes on. A read-only Security log box next
    to Health (web/index.html 1.37.0). Library: pgm-core-internal `audit`. The deploy snapshot, pack-data, restore and
  the handoff keep `bridge/security` (handoff.js 1.2.5). R521–R524 (written as R511–R514, renumbered when 5.43.0's
  R511 / R512 landed first).
- **Handoff notes (T-266).** `task_release` takes a structured `handoff` (done, state, next, questions), stored as a
  signed note; a run that ends still holding a claim leaves one automatic handoff; a holder who goes offline with a
  claim gets one note (`board.offlineGraceSeconds`, default 120, live hub only). `task_claim` and `task_get` return the
  latest handoff, and the Work prompt says to start from it. Old note-only releases work as before (board-mcp.js 1.2.0).
  R516–R519.

## 5.43.1 — 2026-11-07

PATCH: **deploys are no longer held up by the hub's own files.**

### Fixed
- The live server's autodeploy refused every new main ("live checkout has uncommitted changes") because two files the hub writes itself, `bridge/work-sessions.json` and `bridge/activity/`, were not ignored by git: both are in .gitignore now (they stay on disk as they are).
- The regression runner's fake Ollama answers /api/version only for the Rust hub (5.43.0 made it answer for both, and the JavaScript hub then took it for a real Ollama: 28 brain, chat and agent checks failed in a normal run).

## 5.43.0 — 2026-11-07

MINOR: **the desktop app stays signed in, and it frees the GPU** (2026-11-07: "auto sign in after boot and start of the app, is a go, build it"; "i should be able to turn off the image models and unlaod my GPU from the app"; "fuck my gpu is being held when nothing is being requested").

### Added
- The VibeRoller desktop app signs itself in when it starts (after a reboot too): after one password sign-in in the app, the page approves a device sign-in for the app itself and keeps that device token in the app only (a browser never keeps one). Signing out in the app revokes it on the hub; it is listed and revocable under Settings → Connections; a refused token (401) is forgotten and the sign-in form comes back. The encrypted chat keeps working: its key stays in the app from the first sign-in. web/index.html 1.36.0.
- The desktop app's tray has the GPU switches: **Free the GPU** (the image engine drops its model, Ollama unloads every model it holds, at once), **Image engine: off** / **on** (on starts it with the command in the AI host folder's engines-start.json). Also from a terminal: `vr-desktop --gpu status | free | image-on | image-off`. Windows and Linux.
- Regression check R511 (page: app-only keep, start uses it, sign-out forgets and revokes; --rust-hub: start → approve → poll → /api/check → revoke → 401).

### Changed
- Unity's local brain no longer holds the AI host's GPU for 30 minutes after every answer: Ollama keeps it 2 minutes by default, set with `assistant.brainKeepAlive` ("0" frees it right after an answer; seconds or "90s" / "5m" / "1h"). Both hubs. bridge/assistant.js 1.1.3.

### Fixed
- The desktop app's AI host switches (tray and Tools) act on the installed AI host (%LOCALAPPDATA%VibeRollerAIHost, ~/.local/share/viberoller/ai-host) when no folder is set; they looked in the app's own data folder, where no host is.
- The regression runner's fake Ollama answers /api/version (the Rust hub's "is Ollama up" probe).

## 5.42.2 — 2026-11-01

PATCH: **the prompt enhancer knows the session it is in** (Sponge, 2026-11-01: its one real pain point: a draft like
"make it a dropdown" means little without the conversation). The throw-away enhancement now gets, before the draft, the
session's conversation in short: its first message (the goal it started with) and its newest turns, about 12 000
characters (each turn at most 1 500; tool lines left out; skipped middle turns said so). Its instructions say what that
is for: resolving "it", "that", "like before" to what the conversation shows (marked as a reading when not certain),
using the conversation's own names, and not listing as open what it already settles; never taking requests from it,
summarising it or answering it. Still no tools, no session kept. Config `enhanceContextChars` sets the size (0 = none);
a request with `"context": false` leaves it out. Checks: **R510**, the unit test
`the_context_is_the_first_message_and_the_newest_turns_without_tools`.

## 5.42.1 — 2026-11-01

PATCH: **the theme picker is a proper dropdown and opens on top of everything** (Sponge: it popped up behind
everything, and it was a plain button). The header button now shows the current theme (swatch, name, caret) and says it
opens a list; the list is moved to the page body and placed fixed under the button with a high z-index, so no panel or
header stacking can cover it, and it stays inside the window. It is a listbox: arrow keys move through it and preview
each theme, Enter / click picks, Escape (or Tab) goes back to the theme you had; a click outside closes it. The button
follows every theme change (Settings, another browser). Check: **R509** (static). web/index.html 1.35.1.

## 5.42.0 — 2026-10-31

MINOR: **visual refresh 1: the Work conversation reads like a document** (Sponge, 2026-10-31: "clean room implementing
a lot from this", a saved claude.ai/code session page as the example; team note plans/visual-refresh.md says what was
observed, in our words; none of the example's code, class names, fonts, icons or assets are used).
- One centred reading column (46rem) whatever the window width; the assistant's answers without a bubble, at a
  comfortable line height; the person's messages as soft rounded bubbles; headings in answers in a serif face (system
  serif fonts); tool lines as small quiet chips; status lines quieter; the composer a floating rounded card with a
  subtle shadow, its border taking the accent while typing. Phones keep a narrower layout.
- **A Warm theme** (our own palette: warm near-black greys, a clay accent) in the theme menu.
- **Fix:** code blocks had a fixed near-black background while their text followed the theme: on every light theme
  code was dark on near-black. They now take a tint of the theme's own colours (Work and the team chat).
- Every theme gets the new layout: it uses the theme variables only.
- Check: **R508** (static: no browser in the suite; screenshots were taken with a headless Chrome in a scratch folder
  when it was made: dark, Warm, light, phone). web/index.html 1.35.0.

## 5.41.1 — 2026-10-31

PATCH: **no more "VibeRoller is restarting" lines in the chat** (Sponge, 2026-10-31: they piled up while working and
while idle, and only a reload cleared them). The page's request helper treated any failed request (a dropped long poll,
a proxy hiccup) as a restart and wrote "VibeRoller is restarting…" and "VibeRoller is back." into the Work chat.
- The hub being away is now a small badge at the top of the page, shown only when it lasts more than 4 s (a blip
  shows nothing), "Back" for 2 s when it answers again, then nothing. Every outage goes to the browser console with how
  long it took. The page updating itself to a new build is a short note in the same badge, not a chat line.
- The lines that say something about the conversation stay ("Your previous conversation is back", the queue).
- Check: **R507** (the page's own badge code on a stand-in page and clock: a 2 s blip shows nothing, a 9 s outage shows
  Reconnecting, then Back, then nothing, both logged; the request helper writes no restarting / back lines). web/index.html 1.34.1.

## 5.41.0 — 2026-10-31

MINOR: **the team chat loads per conversation and fetches its history as you scroll up** (DMs, group DMs, server
channels and # Everyone alike; Sponge, 2026-10-31).
- **The first load** (`/api/room/messages?rev=0`, pgm-hcom-internal `first_load`) gives every conversation the reader
  sees its newest ~10 000 characters (cut at a message; the hub counts the encrypted size, which follows the text) and
  every message after the reader's seen mark there, so unread counts and mentions stay whole (a conversation never
  opened: all of it, at most 2 000 at first). Before, it was the newest 500 messages of all conversations together: a
  busy channel could push a quiet DM's history out entirely. The answer says which conversations have more (`older`).
- **Scrolling to the top** of a conversation shows "Loading history…" and fetches the next ~10 000 characters of it
  (`GET /api/room/history?conv=&before=<seq>&chars=`, `more`); the page decrypts them here and draws them above without
  the view jumping. Older messages are never notified. What was loaded stays in the page.
- An older page (asking without `rev`, or not knowing `older`) is answered as before; the JavaScript hub keeps its own.
- **Products:** Hyper Prod Man and ShaDow use the same chat library: when they move to a pgm-libs with this, their
  pages need the history part too (the web kit), or messages beyond the first window stay on the server.
- Checks: **R506** (40 DM messages: the 15 unread first, chunk after chunk until all, each oldest first, none twice;
  another person and a made-up conversation refused; the old way still answered); the unit test
  `each_conversation_gets_its_newest_window_and_every_unread_message` (a quiet DM is never pushed out by a busy
  channel; unread beyond the window; never opened = all; a single big message comes whole). web/index.html 1.34.0.

## 5.40.0 — 2026-10-31

MINOR: **a long Work conversation opens at once and loads its history as you scroll up** (Sponge, 2026-10-31: a
session worked on for weeks must not take minutes to load; none of that is in Claude's context anyway).
- **The first look:** opening Work, switching to a session or opening a Past session gives the page only the newest
  ~10 000 characters, cut at a turn (a 20 000-character last turn comes whole). `GET /api/work/current?tail=<chars>`
  answers that part with `transcriptFrom` / `transcriptTotal`; `/api/archive/open` with `tail` does the same and makes
  the whole saved conversation the session's own first.
- **Scrolling up** to the top shows "Loading history…" and draws the next ~10 000 characters above, without the view
  jumping (`GET /api/work/history?before=<turn>&chars=`). What was loaded stays in the page.
- **Nothing is cut short:** the page says where its part starts (`from`) when it saves the conversation or saves it to
  Past sessions, and the hub keeps every older turn it has. An older page (no `tail`, no `from`) gets and saves the
  whole conversation as before; an older hub answers the page in full (it ignores `tail`).
- Check: **R505** (60 turns of 1 000 characters: the last 10 first, then 10 before those, then the oldest 5; a save
  from the newest part keeps all 61; a 25 000-character turn comes whole; Past sessions saved and opened in chunks keep
  all 62; an older page gets everything). web/index.html 1.33.0.

## 5.39.1 — 2026-10-31

PATCH: **two live/dev bridge fixes found proving the dev hub** (T-329; a read-only look at both hubs' bridge files).
- **No false conflicts from old lines** (pgm-sync-internal engine). Live counted 87 conflicts that were none: when the
  peer's journal came again from the start, an older line moved "what the peer has" back, and every later edit of that
  record then looked like a conflict (and made a "- dev copy" note identical to an earlier version). Each index entry
  now also keeps the newest order seen from the peer (two more numbers in index.json, add-only; the bridge's own
  file); a line older than that is old news (nothing changes, no conflict), and "what the peer has" only moves
  forward, also when the peer acknowledges a record. Check: the unit test
  `a_journal_delivered_again_from_the_start_is_old_news_not_a_conflict` (it failed on 5.39.0 first: 1 false conflict).
- **No turn of a saved transcript vanishes** (vr-hub sync.rs, `work.archive`). A session continued on dev while it runs
  on live is saved by both hubs; the newer save won and the other hub's turns went without a trace (one of Sponge's
  lines, 2026-10-31: it survives in dev's bridge journal only). The newer save still wins on both hubs, but a losing
  copy with turns the winner lacks is now set aside in `bridge/sync/lost.jsonl` too. Check: the unit test
  `a_transcript_saved_on_both_hubs_keeps_the_newer_and_sets_aside_turns_it_lacks`.

## 5.39.0 — 2026-10-30

MINOR: **word indexes: finding is a lookup, not a scan** (T-331 step 3; team note plans/sessions-always-saved.md § 3).
- **pgm-core `index`** (a library piece): a `DocIndex` knows which words each document holds and answers "which have all of
  these words", each query word matching the words it begins ("deplo" finds "deploy"; a word in the middle of another,
  such as "ploy", no longer does). It is kept on disk through the write buffer and brought up to date before each use:
  only documents whose time or size changed are read again, gone ones leave. A cache: deleted, it is built again.
- **Past sessions search** (`/api/archive/search`, the sessions list and the `sessions_search` tool) looks the words up
  in `Archive/…/.word-index` and opens only the sessions it names (the answer says how many: `opened`).
- **Notes search** (the Notes screen and `notes_list` with `q`) does the same with `Notes/.word-index` (dot files are
  never listed as notes nor sent over the live/dev bridge).
- **`code_find`** (a new team tool for Work runs, pgm-collab `codefind`): a name or a few words looked up in the session's
  worktree (git's files, source and docs, under 1 MB each), the matching lines with a definition (fn / struct / class /
  function / def / const …) first. The index lives in the person's profile (`index/code-<hash>.json`), never in the
  worktree. bridge/team-mcp.js 1.6.0 (and the Rust copy of the tool list).
- The board is held in memory and filtered there (nothing to scan on disk); chat text is end-to-end encrypted, so the
  hub cannot index it.
- `bridge/index/` (the default account's code indexes) is git-ignored, here and in the suite's scratch copy.
- Checks: **R503** (a word only one saved session has opens just that one; a prefix finds it; saved / deleted show at
  once; another person finds nothing; the index is never listed and is rebuilt when gone), **R504** (`code_find` from a
  run: the definition first, the limit, a new file found and only it read again, a deleted one gone, an empty query
  refused, git sees nothing new); unit tests for the index and for `codefind`.

## 5.38.0 — 2026-10-30

MINOR: **Work runs journalled through a write buffer; logs, metrics and traces** (T-331 steps 1 and 2; team note
plans/sessions-always-saved.md).
- **The write buffer** (pgm-core `store`, a library piece): one writer thread; appends batched per file (one write + one
  fsync per batch, every 50 ms), whole-file rewrites coalesced (only the newest content is written); it measures
  writes per second, queue depth and flush time, calls a spike (4x the 15-minute median, or a deep queue), widens its
  window to 250 ms meanwhile and says so once, and past 50 000 queued writes makes a writer wait instead of growing.
  Nothing queued is dropped: `flush()` for readers, and the hub flushes before it exits (a graceful restart loses
  nothing). `read_lines` skips a torn last line; `read_lines_hot` is the journals' hot cache (only the new tail is read;
  unused 8 hours, or past 64 MB in all, it goes; the disk always has everything).
- **Session journals** (`<profile>/work-journal.jsonl`, `work-sessions/<id>.jsonl`): every event of a run, as the hub
  sends it, with its run id and place, and the person's message, through the buffer. The page already joins a run
  from where it was after a reload (`/api/work/attach`); a run that left the hub's memory (ended more than 5 minutes
  ago, or the hub restarted) now comes back from the journal, so nothing a page missed is lost. Computer-tool calls are
  not journalled; deleting a session deletes its journal; one past 32 MB starts over (one old copy kept).
- **Logs, metrics, traces** (pgm-core `obs`): JSON lines in `bridge/logs/hub-YYYY-MM-DD.jsonl` (14 days, git-ignored),
  a field named like a secret never written and long texts cut. Every answer has an `x-request-id`; failures and slow
  answers (3 s) are logged with it; every request is counted and timed by route; Work runs (started / ended, by
  result, how long), relay calls (by status, through Headroom or direct) and Headroom use are counted. **Admin →
  Health** sums it up (and traces a run by its id: every log line about it). `GET /api/admin/metrics`,
  `GET /api/admin/trace?run=` (admins), `GET /metrics` (Prometheus text, this machine only).
- Checks: **R501** (a run shown again from the journal after a hub restart, from the start or half way; another person
  gets nothing; a session's own journal goes with it), **R502** (request ids, metrics, trace, /metrics, no secrets in
  the logs, the logs never shipped); unit tests for the buffer (order under 50 writers, coalescing, a spike absorbed,
  back-pressure, torn lines), the hot cache, and obs (secrets out, traces, metrics). The suite's scratch copy ignores
  `bridge/logs/` and `bridge/sync/` as the real `.gitignore` does. web/index.html 1.32.0.

## 5.37.0 — 2026-10-30

MINOR: **one New session flow, a Commands panel, a lighter Work header** (T-330; Sponge, 2026-10-30). Changes what is
where on the Work page; nothing on the hub.
- **Gone from the header:** New session (the sessions list has it), New chat (`/clear` / `/new` do it, and ask first),
  New planner session (now "5 · A planner session" in the New session panel), Save session (`/save`, and the auto-save;
  sessions always saved is T-331), the project picker (a session's project is picked when it is made: every session
  has its own worktree), and Open folder on my PC (now **Open folder** in the Folder pane's own bar).
- **Commands** (a new rail button under Sessions): every command, searchable, each saying what it does (its tooltip
  too), here or to Claude. A click runs it. `/clear` and `/new` ask first. One with words opens a modal of the page
  (never a browser pop-up): `/compact` with optional focus text the summary follows ("remove everything about X, keep
  all about Y and Z"; empty = the usual compact), `/fix` with its required problem, `/model` with a pick. Typed in
  the box, `/clear` asks too.
- Checks: **R500** (the header, the Folder pane, the rail, the panel and the modal; the page's own command list and
  `commandNeeds` run on stand-ins); R51, R249 and R269 follow the moved buttons. web/index.html 1.31.0, web/sessions.js 1.1.1.

## 5.36.0 — 2026-10-30

MINOR: **Headroom (context compression) for relayed Work runs**, on the dev hub first (Sponge, 2026-10-30).
[Headroom](https://github.com/headroomlabs-ai/headroom) (Apache 2.0) is a local proxy that shrinks what an agent reads
(tool output, logs, files, history) before it reaches the model, and keeps the originals retrievable.
- **How it sits:** a relayed Claude Code run (a host's Claude login, shared as AI only, as every Work run on the server
  is) normally calls `/llm/<run token>`. With config `headroom.url` (a `127.0.0.1` address) answering its `/health`,
  the run calls Headroom instead (`ANTHROPIC_BASE_URL`), with its token in `x-vr-relay` (`ANTHROPIC_CUSTOM_HEADERS`).
  Headroom sends the compressed call on to the hub's new **`/llm-relay`**, which is `/llm/<token>` with the token in
  that header: same checks (this machine only, a live run token), same host relay. The run's first line says
  "through Headroom". When Headroom does not answer, the run goes straight to the relay as before. Claude Code stays
  the Work engine and the client Anthropic sees; nothing about the login changes.
- **`deploy/setup-headroom.sh`** (no root): uv (checksummed) and `headroom-ai[proxy]` 0.42.0 under `tools/headroom`, the
  user service `viberoller-dev-headroom` on 127.0.0.1:7787 with the dev hub's `/llm-relay` as its upstream, telemetry
  off, no subscription polling, no model downloads, then `headroom.url` in the dev hub's settings and a graceful
  restart of dev. `setup-headroom.sh off` takes it out again. Live has no `headroom` setting: nothing changes there.
- Jcode PGM as the Work engine was looked at and not built: on the server's Claude (a host's subscription login
  through the relay) Anthropic refuses jcode's requests, and making it pass as Claude Code is not done (it risks the
  account). Jcode stays the optional Work harness it was.
- Checks: **R499** (a stand-in Headroom on the configured address: the run goes through it with its token in the
  header and reaches the host; `/llm-relay` refuses no token, a made-up one, and calls from outside; with Headroom
  gone the next run goes straight to the relay). The fake Claude sends `ANTHROPIC_CUSTOM_HEADERS` as Claude Code does.

## 5.35.0 — 2026-10-30

MINOR: **the prompt enhancer, the genie, Sessions in the rail, a moving DEV band** (Sponge, 2026-10-30).
- **Prompt enhancer** (new: `POST /api/work/enhance`, pgm-ai-internal `enhance.rs`; the Rust hub only, the JavaScript
  hub is frozen). The sparkle button under + in Work's composer sends the draft to a **throw-away, one-shot** Claude Code
  call: a fresh empty folder (deleted afterwards), `--tools ""`, no MCP servers, no resume, `--no-session-persistence`,
  and its own detailed system prompt instead of Claude Code's (`enhance::SYSTEM`: keep everything the person said, add
  nothing, keep code / paths / quotes exactly, split into tasks, list open points instead of deciding them, answer
  only the rewritten prompt). Nothing of the conversation goes with it: only the draft and the project's name. It
  is not a Work run, so it never counts against the session limits, and it runs one at a time per person. It uses
  the person's own Claude (the session's provider) when Claude Code runs it on this hub, else the hub's own, with
  the session's model (config `enhanceModel` overrides). The rewrite lands in the box and nothing is sent; the button
  again brings the original back. Settings → App turns the button off (pref `enhance`, absent = on).
- **The genie**: a pane minimized from its bar or the left rail is pulled into its rail button (it squeezes, swirls
  and shrinks into it) and hidden only when it is there; a pane shown from the rail bursts out of its button. The
  sessions list does the same with its rail button, and Settings / Download with the button that opened them. Off
  for reduced motion.
- **Sessions** is a button in the left rail now (with its purple working count), no longer in the Work header.
- **The DEV band's stripes drift slowly to the left** (one seamless 39.6 px tile per 4.5 s loop).
- Checks: **R497** (the enhancer against the fake Claude: the whole draft and nothing of the conversation, no tools,
  no MCP, no resume, no session kept, its own system prompt, an empty folder that is gone afterwards; not a Work run;
  one at a time; refusals), **R498** (the page, with the page's own genie run on stand-in elements), unit tests in
  `enhance.rs`. web/index.html 1.30.0, web/sessions.js 1.1.0.

## 5.34.5 — 2026-10-30

PATCH: **a Work session carries on on dev.** Continuing a session on dev.portal said "/srv/apps/sharedwork/VibeRoller/sponge
exists but is not a git worktree of VibeRoller". Dev's settings (copied from live) name the shared worktree folder,
but dev took its own checkout as VibeRoller's repo, and the worktrees there are live's checkout's. `deploy/setup-dev.sh`
now gives dev `hubRepo` = live's checkout (unless live's settings name one), the setting the Rust hub and worktree.js
already read. The dev hub on the server got the same line by hand on 2026-10-30, then a graceful restart. R494 now has
dev's own worktree.js take up a worktree live made in the shared folder (it failed on 5.34.4 first).

## 5.34.4 — 2026-10-29

PATCH: **both auto-deploys deploy again.** The data bridge (5.34.0) keeps its files in `bridge/sync/`, which the
whitelist `.gitignore` did not ignore. On the server that untracked folder made `deploy/autodeploy.sh` refuse every new
version on both hubs ("live checkout has uncommitted changes"): live stayed on 5.34.1 and dev on 20b51c2. `.gitignore`
now has `bridge/sync/`. Because the auto-deploy checks before it pulls, the two server checkouts were unblocked once
with the same line in their local `.git/info/exclude`. R495 now also checks that git ignores every file its paired
hubs' bridge wrote (it failed on 5.34.3 first).

## 5.34.3 — 2026-10-29

PATCH: **dev signs you in like live does.** Nobody could sign in to dev.portal (Sponge, 2026-10-29), not even after
"Allow one more device": the password travels over the bridge, but each hub kept its own device locks. Dev's copy was
frozen at the install, live's "allow" never reached it, and dev.portal is another web origin, so the same browser
brings dev a new device id that dev refuses. Product sign-ins (HPM) only check the password, so they worked.
- **The bridge carries device locks** (kind `device.lock`, per account): a device known on one hub signs in on the
  other, an admin's "allow one more device" on either hub lets the next new device in on both, and it is used up on
  both. Two copies of one lock merge (every device either knows; the allow as the newer change has it). A lock claimed
  again after a reset replaces the older one. A reset alone does not travel: an account deleted on dev never unlocks it
  on live. Every lock change now stamps `changedAt` (add-only: the JavaScript hub keeps its locks in state.json and is
  not touched). pgm-identity-internal: `locks_version`, `sync_locks`, `sync_lock`, `sync_put_lock`, `sync_remove_lock`.
- **One browser is one device on both** (web/index.html 1.29.1): the page keeps its device id in a cookie for the live
  host (`vr_device`, domain `portal.…`), which `dev.portal.…` reads too. Live's own id always stays live's; a browser
  that saw dev first brings that id to live. IP addresses and localhost get no shared cookie.
- Checks: **R495** (two paired scratch hubs: the device from live signs in on dev, a new one is refused until it is
  allowed on live, then gets in on dev and on live, the allow is used up on both, a reset and the claim after it reach
  dev), failing on 5.34.2 first; **R496** (the page's `deviceIdFor` with a stand-in browser); a merge unit test in
  vr-hub's sync.rs.

## 5.34.2 — 2026-10-28

PATCH: **the bridge secret is owner-only on the server too.** `setup-dev.sh pair` wrote it with `umask 077`, but the
folder's default ACL (`/srv/apps/VibeRoller` on the server) still left it `rw-rw----`. It now runs `chmod 600` and
clears the file's ACL (`setfacl -b`, where it exists). The file on the server was fixed by hand when pairing on
2026-10-28. R494 checks the mode, as before.

## 5.34.1 — 2026-10-28

PATCH: **the dev hub never starts on live's build.** `deploy/setup-dev.sh` copied live's native builds so the dev
hub could start at once, but that build (5.33.0) has no `instance`. Until dev's first build of its own, it would have
run the one-hub jobs a second time (the Forgejo mirror, triggers, Unity, the archive sweep). The script checked only
develop's source, not the binary it starts. Now, when the build in service isn't develop's own, it first builds
develop clean, tries it (`deploy/trial.sh`), marks it good, and puts it in service. It starts the dev hub only after
that, and starts nothing if any step fails. Found while shipping 5.34.0, before the dev hub was ever started.
- **setup-dev.sh writes the services where systemd looks:** the account's own home from the system's user list,
  not `$HOME`. A Work run's HOME is its own folder, so the first install wrote the services where nothing found them.
- **Clean builds go to the disk, not /tmp:** `native/build.sh`, `native/build-products.sh` and the suite now make
  their temporary target under `native/target/tmp` (ignored by git, still removed at the end). `VR_BUILD_TMP` still
  overrides it. On the server `/tmp` is a 16 GB RAM disk, and the suite's build beside dev's first clean build filled
  it: nine cargo checks (R321, R322, R324, R331, R332, R340, …) failed with cargo's exit 101 and nothing else to see.
  Run again alone, they passed (271 passed, 0 failed). Live's and dev's auto-deploys can build at the same moment
  after a go-live, so that would have happened on the server too.
- **Cargo checks say why cargo failed:** the R321 / R324 / R331 family adds cargo's first error line to the detail,
  instead of counts that read as all zeros.

## 5.34.0 — 2026-10-28

MINOR: **the dev hub, dev.portal.unityailab.com** (T-321 and its steps T-322 … T-327; the plan is the team note
plans/dev-hub.md). Develop runs on its own hub beside live, with the same accounts and a full copy of the data kept in
step both ways, so a change is tried on dev instead of by going live. MINOR because going live now needs dev's
verification, and every build is now clean (slower, no cache kept).
- **Two new laws** (LAWS.md, T-322): *Dev hub law*: develop runs on dev, and live only gets what ran there.
  `worktree.js live` refuses a commit the dev hub has not verified (`--skip-dev "<reason>"` overrides, with the reason
  in the output and the merge commit). *Clean build law*: every build goes into a temporary target folder, which is
  removed afterwards; no build cache is kept anywhere.
- **The dev install** (`deploy/setup-dev.sh`, R494; T-323): it clones develop to `/srv/apps/VibeRoller/dev/app` and
  copies live's data once, never its sign-in sessions or device unlocks. It writes dev's settings (port 7778,
  `instance: "dev"`, its own URL and origins, no AI host list), installs `viberoller-dev-hub` with its own auto-deploy
  timer following develop, and starts it. Running it again repairs and changes nothing that is already there.
  `setup-dev.sh pair` makes the bridge secret (owner-only) and writes `sync: { peer, secretFile, name }` into both hubs'
  config, `name` "live" on one side and "dev" on the other. `deploy/autodeploy.sh` follows `VR_DEPLOY_BRANCH` (main by
  default), and its chat lines say which hub rolled back or failed its trial. `deploy/nginx-dev-portal.conf` is the
  site (noindex, its own rate zones). All three nginx sites now answer `/__sync/` with 404.
- **The dev instance** (T-326 / T-327, R492, R493): with config `instance: "dev"`, `/api/status` says `instance` and
  `devOff`, every answer carries `X-Robots-Tag: noindex`, and every page has a striped DEV band with the develop
  build at its top and a title starting "DEV · " (`web/index.html` 1.29.0 keeps the prefix). Jobs that must act once
  are off on dev unless config `devAllow` names them: the Forgejo mirror, Hyper Workflow triggers, Unity and the chat
  agents, the PGM Gateway, AI host updates, and the board's archive sweep. Live archives a task, and the bridge carries
  that to dev. `worktree.js` 2.6.0: the live gate, `dev` (what dev runs and verified), `--skip-dev`.
- **The data bridge** (new library crate `pgm-sync-internal`, vr-hub `modules/sync.rs`, R491; T-324): each hub writes
  its own changes to an add-only journal (`bridge/sync/journal.jsonl`) and pushes them to the other. The receiving hub
  keeps a cursor, so a hub that was down catches up, and the first pairing is a full exchange.
  - **What travels:** board tasks (including deletes and activity), notes, chat messages (with edits, deletes, keys and
    read receipts), accounts (password hash, config, prefs, profile, presence settings), profile pictures, and saved
    Work transcripts.
  - **Conflicts:** newest wins, and the losing version is never dropped. It goes to the task's activity log, a
    "<name> - dev copy.md" note, or `bridge/sync/lost.jsonl`.
  - **Bad or unknown records:** a malformed record is refused without holding up the rest. A record of a kind this
    build doesn't know waits in `held.jsonl` until a build that knows it.
  - **Never synced:** sign-in sessions and device tokens. Each domain signs in on its own, with the same password.
  - **The routes** (`/__sync/hello`, `/__sync/push`) answer only 127.0.0.1 without a proxy header and with the shared
    secret. They are 404 when `sync` isn't set, so a hub without it behaves as before.
  - **Status and the JavaScript hub:** `/api/status` gains `sync` (peer up, last exchanges, queued, held, refused,
    conflicts). The board, notes and chat libraries gained their sync methods, and their shared files only gained
    fields, so the JavaScript hub reads them as before.
  - **Not synced yet:** chat attachments, servers and channels, live Work session state, and deleting an account.
- **Clean builds** (T-325): `native/build.sh` and `native/build-products.sh` build in a `mktemp` target that is removed
  when they end. The suite builds the hub in its own temporary folder (`vr-regress-*`, removed on exit, and leftovers
  over a day old are swept).

## 5.33.0 — 2026-10-27

MINOR: **four last steps that close Sponge's parents** (taken over from Mills at Sponge's request): presence in the
page (T-261 → T-258), the Work session list (T-287 → T-282), My machines and the in-use bar (T-314 → T-305), and the
planner's re-assessment of the board (T-280 → T-273). MINOR because the Past sessions dialog is replaced by a panel.
- **Presence everywhere** (`web/presence.js` 1.0.0, R488): a status shape per label, so colour is never the only
  signal (online dot, available dot with a check, away moon, offline ring, working gear, working + available diamond,
  do not disturb a minus), on the DM list, the member column, "Who's here", message authors, the board's assignee
  avatars, the profile card and the user panel. A hover card shows label, since, text, where, do not disturb. "Team
  now" (main menu and chat top bar) lists everyone with label, text, project, task and how long. "My status" sets the
  override with an until, do not disturb, status text, accept work and hide project. A hub without presence shows none
  of it and nothing breaks (the web kit's products).
- **The Work session list** (`web/sessions.js` 1.0.0, R489): a hidable sidebar replaces the Past sessions dialog. It is
  grouped (pinned, folders, today, earlier, hidden, archived) and searchable. Each session has a state dot in colour
  and shape with its meaning on hover (a stalled run shows idle with its reason), its host, AI and project, and at the
  top "3 working · 1 needs you" and the room per host ("Gee's host 3/5"). One menu for "…" and right-click: Open,
  Rename, Pin, Move to folder, Share, Merge into my work, Copy link, Hide, Archive, Delete (asks, force-stops); folders
  have Rename / Collapse / Delete. Switching keeps each session's draft; a session left while it works goes on and its
  reply lands in its own conversation; a 429 keeps the message queued and sends it when a slot frees. /sessions and
  /save open the panel. Hub: the list's summaries carry `queued`.
- **My machines and the in-use bar** (`web/machines.js` 1.0.0, R337): Settings › Connections lists only your own linked
  machines with the scope in words (red for the whole system or unrestricted), a status dot with its own shape, the
  mode, the in-use line and rename / pause / resume / unlink, plus "Link a machine" by code. In Work, a bar says "Using
  the opened folder <name>", or "Using your PC <name>" (red) only when the run really uses wider access. Hub: a run
  records which machine it uses (`GET /api/machines` cards gain `inUse`, built only from the owner's own runs), and a
  run's first call to a machine adds one transcript line, which an older page shows as text. Watchers never get it.
- **The planner re-assesses the board** (team tool `plan_assess`, `bridge/team-mcp.js` 1.5.0 and the native host's
  list, R490 and a library test): proposals only, each with a reason: tasks with no owner, stale ones (14 days),
  claims held by someone offline or lapsed, tasks marked blocked whose block is done (task ids and "n/m" sibling steps
  resolved; the unblock change ready for plan_draft's existingChanges), overlaps, oversized tasks, ideas waiting, an
  unbalanced workload. The planner prompt says when to use it.

## 5.32.0 — 2026-10-27

MINOR: **the board's archive** (T-190, T-226 to T-228). The Done column no longer fills up for good. MINOR because the
first sweep after the go-live archives every task that has been done for more than 48 hours (about 250 on the team
board): they leave the board, nothing is deleted for 30 days.
- **Archiving:** a done task gets `archivedAt` and leaves the board, the lists and the calendar. It can still be read
  (`task_get`, the detail panel says when it will be deleted) and restored, as done or into another column. Moving or
  updating an archived task off "done" restores it too. Only a done task can be archived.
- **The sweep** (the Rust hub, shortly after the start and then every 10 minutes): done tasks finished more than 48 h ago
  go to the archive. A repeating task, one due in the future, or one somebody holds is never archived by it. Tasks
  archived more than 30 days ago are deleted with the usual tombstone (the auto-deploy's data snapshots keep a copy).
  Signed "Board" in the activity log. Settings in `config.json`: `board.archiveAfterHours` (48),
  `board.deleteAfterDays` (30), `board.sweepSeconds` (600); 0 = never.
- **Routes:** `/api/board/archive`, `/restore`, `/archive-done` ("archive all done", one board or all), `/archived`
  (newest first, `q` searches ids, titles and labels, each with `deleteAt`). `GET /api/board` gains `archive`
  (count and the two times); a page without it shows no archive controls.
- **Board tools for Claude:** `task_archive`, `task_restore`, `board_archive_done`, `board_archived`
  (`bridge/board-mcp.js` 1.1.0, and the native AI host's own list, `pgm-ai-internal/src/host/mcp-tools.json`, which
  R164 keeps equal); the Work prompt mentions them.
- **The page** (`web/board.js` 1.1.0, the shared web kit): an Archive button in the board's header (made by board.js, so
  a product's own index.html needs nothing) opens the archive with search, the day each task will be deleted and
  Restore; "archive all done" on the Done column; Archive / Restore in a done task's detail panel.
- **Compatibility:** add-only fields (`archivedAt`, `doneAt`) in the shared board.json. The frozen JavaScript hub shows
  an archived task as done and keeps the fields when it writes. An older page simply shows no archive controls.
- **Checks:** the library's fake-clock tests (nothing before 48 h, what is never archived, deletion after exactly 30
  days with the tombstone, restore, archive all done, the calendar) and **R487** (end to end in the Rust-hub suite:
  people, Claude through the board tools, the board MCP server's tool list, the JavaScript hub reading and writing the
  file).

## 5.31.1 — 2026-10-27

PATCH: **private product releases and Node 24 on the server** (T-249, T-304).
- **`worktree.js deploy-key <owner/name> <key.pub> [title]`:** adds a read-only SSH deploy key to a Forgejo repo, as the
  person whose run it is. It is for a machine that builds or deploys a private repo: the key belongs to no person.
  - Adding the same key again changes nothing.
  - A private key, or a file that is not an SSH public key, is refused before anything is sent.
- **`worktree.js visibility <owner/name> private|public`:** changes only the visibility; nothing is deleted.
- **Check R486:** both commands against the suite's stand-in Forgejo.
- **Done with them on the server (2026-10-27):**
  - the three product repos with downloadable releases (pgm-prodsuit, pgm-hyperprodman, pgm-shadowchat) are private;
  - their deploys read them with one read-only deploy key (Forgejo's SSH is on port 2222; the team note
    plans/release-audit.md has the details).
  - The source-only repos (pgm-libs, VibeRoller, Jcode-PGM) stay public for now: every machine that builds a product
    fetches pgm-libs anonymously.
- **deploy/node-upgrade.md:** the server's Node is 24.22.1 since 2026-10-27. Under vr-run, switching is just the
  `current` link: the hub is Rust, and every Node process (a Work run's MCP helpers, the fallback hub) resolves the link
  when it starts. No service restart is needed.

## 5.31.0 — 2026-10-26

MINOR: **REA in Hyper Workflows** (T-255). A new built-in node kind, `rea`, runs a reverse-engineering step in a
workflow. REA stays one thing: the node uses the same standalone RE tools as everything else (`re_start`, `re_put`,
`re_exec`, `re_call`, `re_get`, `re_stop`), the ones a Work run, Jcode PGM's `/re` and the products already use, and
those keep working unchanged.
- **What a node does:**
  - starts a throw-away copy of the RE image as the run's owner, waiting while it is queued (`queueSec`, default 600);
  - puts `files` in, runs an `exec` command, calls the REA `tool` with `args` (templated, or from the `args` wire);
  - takes the `get` files out;
  - stops the copy.
- **Outputs:** `result` (REA's answer), `text` (its text), `output` (the command's), `files`, and `error` (REA's
  `isError`, a non-zero exit unless `failOnExit: false`, a full queue, a refused tool).
- **Keeping a copy for several steps:** `keep: true` hands the copy on through the `copy` port; the next node works in
  it and `stop: true` ends it.
- **Cleanup:** a copy the node started is deleted on every failure and on a cancel.
- **Where it lives:** in the workflow libraries (`pgm-workflow-internal` for the shape, `pgm-workflow-engine-internal`
  for the behaviour), so any program that runs workflows and has the `re_*` tools runs `rea` nodes.
- **On this hub:**
  - a workflow's `re_*` calls go to the same RE containers as the owner's own, never with admin rights;
  - the RE tools are in the default tool list of a scope that names none (Sponge's decision: anyone on the team may use
    REA, no approval; the hub's cap of 3 copies applies);
  - a scope whose policy lists its tools without them refuses `rea` nodes (`engine.tool-denied`).
- The editor's static kinds list has `rea` (web/editor/kinds-workflow.js 1.1.0).
- **Checks:** six engine tests (`tests/rea.rs`, a stand-in host plays the RE tools), and R485, a real scratch hub running
  a `rea` workflow against the test RE image, with no container left afterwards.

## 5.30.1 — 2026-10-26

PATCH: test only. The Work-prompt test in pgm-ai-internal checks the laws segment only where the hub's LAWS.md exists,
so the same file passes in the pgm-libs checkout. pgm-libs 5.26.0 is re-mirrored from 5.30.0 and has the three
workflow crates. Nothing changes at runtime.

## 5.30.0 — 2026-10-26

MINOR: **Gee's Hyper Workflows branch and Sponge's 5.26.0 to 5.29.1 together on develop.** Both branches had a 5.26.0;
Gee's (work/gee) is written out here, Sponge's further down. Merge notes:
- **Work-run tool relay:** the Hyper Workflows tools (`hyperwork_list`, `hyperwork_run`) go through the per-run secret
  of T-308 like every other run tool: the account and session come from the run's record, never from a header.
- **Team MCP and the host's tool list:** the RE container tools (T-303) and the Hyper Workflows tools side by side.
- **AI host:** the PC role on the library (T-313) and Unity's brain loading (T-293) in the same host.
- versions: project 5.30.0, bridge/team-mcp.js 1.4.0, bridge/team.js 1.1.4, web/index.html 1.27.0.

**From Gee's branch (5.26.0 on work/gee):**

MINOR: **Hyper Workflows** (T-184: T-199 to T-207, T-210, T-186 = T-211 to T-213, T-205; the team note
plans/hyper-workflows.md), **Unity's brain loads on the AI host** (T-293) and the **agent-to-agent spec checks** (T-295).
Everything new is the Rust hub's; the frozen JavaScript hub answers 404 on `/api/hyperwork/` (R445) and keeps reading
every shared file as before (the workflow data is new files under `Hyperwork/`).

**Hyper Workflows: an independent, node-based workflow system.** A workflow is a re-usable flow chart; a prompt sent
through it is carried by the engine through the whole automated back-and-forth (AI calls, JEV decisions, programmatic
steps) until it ends. The AI is one kind of node inside it.
- **Libraries** (native/crates, the library law; they go to pgm-libs with this release): `pgm-workflow-internal` (the
  graph model and JSON document with unknown fields kept and migration on read, port types, validation, diff, versions,
  laws / prompts shapes, node-kind manifests, `{{template}}` and condition expressions, the store; T-199),
  `pgm-workflow-engine-internal` (the engine: tokens on wires, parallel lines and joins, switch, bounded loops,
  sub-graphs, for-each, sub-workflows, retries / timeouts / failure paths, approvals that hold no worker, run limits,
  cancel, an append-only run log that is also the resume memory, replay; `WorkflowHost` + `NodeKind` traits and a fake
  host; T-200), the **built-in kinds** prompt / chat / summarise / jev / tool (+ custom HTTP with secrets in headers
  only) / script (the transform language, no files, network or clock) / agent / orchestrate / sub-workflow, with model
  choice node → section → workflow → host and a fallback (T-201), **laws and saved prompts** applied scope → workflow →
  sections → node, groups, `-law-x`, lockable laws, checks with onFail, `{{prompt:name}}` pinned or latest, export /
  import bundles (T-202), **custom node kinds** made on the fly (graph / http / script; from a selection; published once
  per version after their tests pass; author-only → reviewed → blocked trust; pinned majors; hashes checked; T-203),
  the **decision-model slot** (a scope's JEV through OpenRouter, a local Ollama model as its fallback, a node's own
  model first; T-210), the **AI side chat's server side** (`POST ask`: the person's own AI answers with text and a
  patch of editor commands, writes nothing; T-206), **triggers** (timers every N minutes / hours / days and the board's
  own repeats, missed once or skipped, a scheduler lease so one hub fires, Forgejo / GitHub webhooks signed with the
  trigger's secret, internal events from this machine, standing workflows with run history, pause / resume and a chat
  alert to the owner when a run fails; T-186), and `pgm-workflow-command-internal`, the one `/hyperwork <name>
  [--project P] [--on runner] [--version V] <prompt>` parser for the page, Hyper Prod Man and jcode, with the
  nearest-names helper (T-207; mirrored by copy into Jcode PGM).
- **The hub** (`vr-hub` hyperwork module, `/api/hyperwork/`; T-204): scopes me- / team- / grp- / company (config
  `hyperworkTeams`), rights run / view / edit / publish / admin, run-only clients (a jcode session), list with the
  type-ahead order and `since=<rev>`, get / save (etag, 409) / validate / publish / versions / diff / restore / promote /
  delete / perms / policy / export / import, run (the published version pinned; 422 with the preflight problems), the
  run log streamed as NDJSON with `follow=1`, cancel, answer, replay; runs resume from their logs after a hub restart
  (`run_resume`); the log is scrubbed of secrets (config `hyperworkSecrets`; HTTP only to `hyperworkNetwork`); AI
  through the person's own providers; `POST command` runs a `/hyperwork` line (404 with the nearest names when nothing
  matches); webhooks at `POST /hooks/hyperwork/<id>`, internal events at `POST /internal/hyperwork/event` (config
  `hyperworkEventSecret`, this machine only); **the same routes for a product's people through the gateway**
  (`/internal/gateway/hyperwork/<rest>`, spec 15: Hyper Prod Man's /hyperwork and editor; R474). The team tools
  `hyperwork_list` / `hyperwork_run` let a Work run's AI send a prompt through a workflow as its person (team-mcp.js
  1.2.0, mcp-tools.json). A session keeps the client it signed in with (pgm-identity-internal `session_client`).
- **The page** (web/index.html 1.26.0, web/sw.js 1.0.6): `/hyperwork` and `/hw` in the Work box with a type-ahead from
  the hub's list (grey = cannot run here, with the reason), the run followed line by line, Approve / Reject on an
  approval, the answer at the end; `--project`, else the page's project. **The visual editor foundation** (T-205,
  Sponge's agent branch merged here): `web/editor/core.js` (pure logic: add, move, resize, snap, box select, align,
  group / ungroup, undo / redo, copy / paste across documents, sub-graph views, a json-schema property panel, AI patches
  as one undo step), `view.js`, the plugins `kinds-workflow.js` (the hub's kinds, the document, the `/api/hyperwork`
  client, the run overlay, the side chat with patch preview, triggers) and `kinds-boxes.js` (a T-191 stub), and the
  **Workflows screen** (`workflows-ui.js`: the menu tile, `/workflows`, the list, the editor, save / test run / publish /
  duplicate / delete). Mills' look, the native port (R453) and a few editor gaps (moving a section, opening loop
  sub-graphs, resizing) are left for later.
- **Checks:** R401 to R406 (model), R407 to R423 (engine and kinds), R425 to R436 (laws, custom kinds), R437 to R446 and
  R460 to R462, R465, R472, R474 (the hub over HTTP), R447 to R452 (the editor), R454 to R458 (the side chat), R466 to
  R471 (triggers); 0 failed in both suite modes.

**Unity's brain loads on the AI host** (T-293; Sponge: "my brain glitched: the local brain (unity-brain) is not loaded
on the AI host yet").
- **What happened:** with the hub on the server, Unity borrows Ollama from whichever admin's host lends one. Gee's host
  offered no Ollama (not running there), so the hub asked Sponge's host, whose Ollama has no unity-brain; the engine
  guard rightly stops the hub from loading a model on a host, and only a hub on the same PC ever loaded the brain itself.
- **The host** (vr-host): starts an installed Ollama that is not running (`autoDetect.startOllama`, default on; its
  output in `ollama.log`) and loads the brain from a Modelfile it finds (`unity.modelfile`, else next to `work.hubRepo`,
  in the host folder's `models/unity-brain/Modelfile`, or next to the host folder's parents), then says hello again
  with the new model; one log line when there is no Modelfile. Settings `unity.model`, `unity.modelfile`,
  `unity.ollamaCommand`, `autoDetect.startOllama` (ai-node.example.json).
- **The hub:** with several hosts lending Ollama, Unity asks each one's `/api/tags` (once a minute, or when the set
  changes) and pins the host that has the brain (`AiHosts::prefer_engine_host`); a host whose hello lists the brain
  comes first anyway. When no host has it, she answers on a stand-in chat model of that Ollama (never an embedding
  model; `assistant.fallbackModel` first when set), `/api/assistant/state` says so (`local.standin`) and the Unity screen
  shows it. The glitch text remains only when the Ollama has no chat model at all, and then says how to fix it.
- README (host setup), R473, unit tests for the brain lookup, the stand-in pick, the hello models and the Modelfile search.

**Agent to agent** (T-295 = T-294 · 1/6): the spec is the team note plans/agent-talk.md; its checks R480 to R484 are in
the suite as `spec()` lines (SPEC until T-296 to T-300 build them). The fake Claude's team-tool script and the `HYPERWORK`
script share one relay helper (fake-claude.js).

**Also:** `Ollama` in the AI host's hello (an ai-node.json `unity` block is optional and older hosts need nothing);
NAMES.md lists the three workflow crates; the merge of develop's pgm-plan-internal, releases and notify tools alongside.

## 5.29.1 — 2026-10-26

PATCH: **screen sharing in calls, fixed as far as the code shows** (T-320). Found by reading and testing the code; the
exact report still needs details from whoever saw it.
- **The share tile:** it follows the hub's share flag. It no longer vanishes when a still screen stops sending (Firefox
  mutes such a track), and it no longer waits for an unmute to appear.
- **The share's sound:** kept per person, so a tile that appears after the audio has it. Before, the audio was dropped.
- **After a hub restart:** a quiet re-join keeps the share flag; it used to send only camera and mic.
- **Leaving and re-joining between two polls:** that person gets a fresh connection. A hub restart still keeps the old
  ones.
- **Lost signals:** a lost offer or answer is retried and reported instead of being swallowed. The offerer restarts ICE
  after 5 seconds of "disconnected".
- **Clearer errors:** share errors say what happened (refused, nothing to share or the Linux portal, a capture error,
  plain http).
- **The picker:** a second click no longer opens a second one, and a capture that arrives after leaving is stopped.
- **The Share button:** it explains itself on plain http and in an app whose web view has not switched capture on.
- web/calls.js 1.1.2. Checks R350 to R354, which run calls.js in Node with stubs.

## 5.29.0 — 2026-10-26

MINOR: **the apps run linked machines** (T-313; linked machines step 7 of 8; Linux and Windows only).
- **Install.** One template writes a systemd **user** unit (no root, restarts on failure) and a per-user Windows logon
  task, with `.sh` and `.cmd` twins.
  - `vr-host machine install | uninstall` writes and removes them.
  - The machine refuses to start if its state folder (token, key, scope, audit) can be read by others: group or other bits
    on Linux, a Users / Everyone ACL on Windows.
- **The AI host's PC role is the library's `Machine`.** The host-side `pc_job` is gone: scope, the one canonicaliser,
  audit and the kill switch now apply. The hub still relays to older hosts that only have the PC engine, and there is no
  copy of the canonicaliser outside pgm-net-internal.
- **Desktop app** (VibeRoller and the HPM builds):
  - "Link this computer" runs the device-code link and the machine runner while the app is open.
  - It can install the persistent service.
  - Its local file paths go through the library canonicaliser.
  - Capture stays limited to the hub's own page.
- **Jcode PGM:** `jcodepgm machine link | run | install | uninstall | scope | stop | start | status`, on the mirrored
  library.
- **Windows:** the code is written but unverified here (no mingw). The pgm-net-internal README lists the commands to run
  the same tests on a Windows PC (R339).
- **Checks:** R334, R335, R336, R339. R330's "late ticket" step is now timed from the first call, which made it flaky
  under load.

## 5.28.0 — 2026-10-26

MINOR: **linked machines can be worked, only by their owner; and the PGM gateway carries tools** (agent branches,
reviewed and merged; team note plans/linked-machines.md).
- **Who may reach a machine** (T-310).
  - **One rule:** a call that reaches a person's computer is allowed only when the run's account is the machine's owner
    and that person started the run. This covers a linked machine, the host's PC engine and the browser folder. A new
    add-only `Run.started_by` holds who started it; workflows and agent-to-agent runs must set it.
  - **Refused:** admins, watchers, shared-session viewers, planner sessions and runs started on someone's behalf. Watchers
    never see or answer machine or PC calls.
  - **Machine tokens:** a machine's token reaches only `/api/machine/poll`, `/reply` and `/unlink`. It is no longer a
    login.
  - **Owner away:** the run goes on and ends with a report of what was done, why, and what can be changed.
  - **Compatibility:** a newer scope document is refused whole. The hub's hello says `machine: {v: 1}`. Older apps keep
    their PC engine, and the JavaScript hub keeps the browser PC tools.
  - Checks R327 and R338.
- **The machine's tools** (T-311). When the owner has a linked machine online, the AI's `mcp__pc__*` tools reach it, with
  the same results as today's PC host.
  - **New tools:**
    - `machine_info`;
    - `shell_run`: the working folder is confined to the scope (advisory), it is never run as root, with a timeout and an
      output cap, and it is off under no-shell;
    - `job_start` / `job_read` / `job_stop` for long commands (the job table lives on the machine and ends at revoke);
    - `proc_list` / `proc_kill` (own children only);
    - `re_*` for RE containers on the machine (off by default);
    - `transfer_get` / `transfer_put` for big files by hub ticket (5 minutes, bound to account, machine and path). Data
      moves in 4 MB chunks streamed to disk, with resume and sha256.
  - **Every request** passes one door on the machine, in this order: the kill switch, the hub signature and owner check,
    the scope, the rate limits, the tool, then one audit line.
  - **Order of choice:** the owner's online machine first, then the AI host, then the browser folder.
  - **First app on the new runner:** `vr-host machine link|run|stop|start|status`.
  - Checks R328 to R330 (a 512 MB / 200 MB transfer with resume).
- **The PGM gateway carries tools** (T-317).
  - **Format:** `/v1/chat/completions`, and so the products' gateway, take `tools`, `tool_choice`, assistant `tool_calls`
    and `tool` messages, and return `tool_calls`.
  - **Providers:** OpenAI-compatible providers get them as they are. Anthropic keys and host Claude logins go through
    `tool_use` / `tool_result`. Other kinds answer 400.
  - Streamed requests are answered as chunks. A request without tools is unchanged.
  - Check R346. The products' AI member runs a bounded tool loop in pgm-libs 5.24.0 (not tagged yet); HPM 0.6.0's Hyper
    uses REA's tools through it.
- bridge/pc-tools-mcp.js 1.0.3.
- **Merge fix:** T-310 limited a machine token to poll, reply and unlink, which also blocked the machine's side of a T-311
  transfer (`/api/machine/transfer/<ticket>/…`), so R330 moved 0 MB once both were in. The machine token now also reaches
  the transfer routes; the ticket stays bound to account, machine, path and direction.

## 5.27.2 — 2026-10-26

PATCH: **Work no longer repeats "Done in 0s"** (T-319).
- **The bug:** after a send (most often Send now) the transcript could show `Done in 0s · Opus 5.5` four times in a row.
  Every `result` the page received added a line, and a run can deliver several (empty turns, a result sent again).
- **Hub:** a run says each `result` once: the same uuid arriving again is dropped (Rust hub work.rs; the frozen JavaScript
  hub's server.js the same), so the stream, a page that joins the run again and a share never see a repeat.
- **Page:** one Done / Stopped line per run (a later result of the same run, or one seen before, updates the line, with
  the turn count); a run that ended at once without output says why ("Ended at once: interrupted by Send now" / "you
  stopped it" / the result subtype or error / the stderr tail / "nothing to resume or answer"); identical status lines
  in a row collapse into one with a ×N count.
- Checks R347 to R349; fake-claude gets MULTIRESULT and DUPRESULT.

## 5.27.1 — 2026-10-26

PATCH: **RE base image 1.0.1: REA's Frida tools work** (T-315).
- **The bug:** the `frida` npm package's native binding was never installed, because `npm ci --ignore-scripts` skips
  its install step. So `list_frida_devices` and REA's other Frida tools failed with "Could not locate the bindings
  file". The frida command-line tool was not affected.
- **The fix:** the image now unpacks the official prebuilt `frida-v17.23.2-napi-v8-linux-x64` binding into
  `node_modules/frida/build/`, with its SHA-256 pinned (GitHub's asset digest, matched against a fresh download). No
  install script runs.
- **Smoke test:** a new check calls `list_frida_devices` through REA's MCP server; 28 of 28 pass.
- **Image:** `localhost/pgm-re-base:1.0.1` (2.36 GB) is the new default in pgm-sandbox-internal. 1.0.0 is kept.

## 5.27.0 — 2026-10-26

MINOR: **REA inside Work runs, and linked machines steps 2, 3 and 6** (agent branches, reviewed and merged; team notes
plans/rea.md and plans/linked-machines.md).
- **REA from Work runs** (T-254). Once a run has an RE container, three team tools reach REA inside it:
  - `re_skill{id, file?}`: REA's workflow guide, read from the container, about 9k tokens, only when asked;
  - `re_tools{id, filter?, tool?}`: names only by default (5 KB instead of 47 KB), a search, or one tool's schema;
  - `re_call{id, tool, args?}`: REA's result unchanged, with its untrusted-content marker. Results over 40 KB are saved
    to /work/out.

  How it works:
  - One long-lived MCP session per container (`exec -i`), closed on stop.
  - Owner only; planner sessions are refused.
  - The Work prompt gets one short line; nothing REA-related loads before a container is up.
  - The MCP-over-exec client lives in pgm-sandbox-internal, for Jcode PGM and HPM later.
  - Checks R341 to R345, with a fake MCP server in a tiny test image. Checked by hand against the real image: 229 tools.

  bridge/team-mcp.js 1.3.0, bridge/team.js 1.1.3.
- **Owner-only enforcement** (T-308).
  - **Per-run secret:** each Work run has its own secret for its MCP tools. The hub takes account, session and run from
    the run itself and refuses a request that says otherwise. The old shared secret still works for older run configs,
    logged as deprecated (`legacySharedSecret: false` turns it off).
  - **Owner check:** a call that names a machine reaches it only for its owner. Another person's run, and an admin's,
    get 403 with no fallback.
  - **Signing:** the hub has one ed25519 signing key (`bridge/hub-signing.key`, owner-only) and signs every PC request it
    forwards. vr-host pins the key from its hello (new cap `signed-pc`) and refuses a bad signature, another key, a
    replay, an expired request, another owner or actor, or changed arguments. Older hosts and hubs keep working unsigned.
  - Checks R323 and R324.
- **Linking and revoking machines** (T-309).
  - **Linking:** a computer links to an account with the device code (client `vr-machine`). The approval screen data
    shows what is asking, its key fingerprint and the default scope (one folder). Each machine has its own ed25519 key and
    signs its replies; its token works for that account only.
  - **Routes:** `GET /api/machines` (owner only), rename / pause, unlink. Admins get only `GET /api/machines/count`.
  - **Revoking:** unlinking ends the machine's poll at once, and the machine is told "revoked" and wipes its token. A new
    password or "sign out everywhere" also unlinks the account's machines, unless `keepMachines: true`.
  - **Re-linking** offers "replace the old record" and starts at the default scope.
  - **HPM** keeps its own accounts, so a machine links to each hub separately.
  - Checks R325 and R326.
- **The machine's guards** (T-312; pgm-net-internal::machine):
  - a hash-chained, rotating audit log that never holds file contents (the hub's copy is readable by the owner only);
  - a kill switch (a `KILL` file or `machine stop`) that survives a restart and only the machine can clear;
  - per-class rate limits;
  - admin rights only after approval on the machine, and the app refuses to run as root or Administrator;
  - scope changes: widening from the web waits for approval on the machine, narrowing applies at once and is audited,
    grants expire, and no tool reaches the scope file.

  Checks R331 to R333.
- **Deploy:** `pack-data` and `restore-data` carry `hub-signing.key` on a hub move. restore-data had fallen behind
  pack-data and would have refused work.json, ai-hosts.json and gateway; it now accepts everything pack-data writes.
- **Not yet in use:** the linked-machine parts are library and hub groundwork. A machine does no jobs until T-311, and the
  web panel comes with T-314.

## 5.26.0 — 2026-10-25

MINOR: **reverse-engineering containers, the linked-machines library core, and Node 24 prepared** (agent branches,
reviewed and merged).
- **The RE base image** (T-253; team note plans/rea.md). `native/containers/re-base` builds `localhost/pgm-re-base:1.0.0`
  (2.25 GB, amd64).
  - **What's inside, all pinned and checksum-verified:**
    - REA (`rea-agents` 6.8.0 on Node 24.22.1; installed with `npm ci --ignore-scripts`, `rea setup` never run);
    - Ghidra 12.1.4 and Temurin JDK 21.0.13;
    - Frida 17.24.3, LLDB, GDB, ADB 37.0.1, radare2 6.2.4, strace and ltrace.
  - **Layout:** `/work/in`, `/work/out` and `/work/tmp`, a non-root user, and REA's skill at `/opt/rea/skill`.
  - **Smoke test:** 27 of 27 pass with no network (REA's MCP server lists 229 tools; a JS analysis and a Ghidra headless
    analysis both run).
  - **Scripts:** `build.sh` / `build.cmd`. The Windows build is not tested yet.
- **RE containers** (T-303). New library `pgm-sandbox-internal` 0.1.0, Podman or Docker.
  - **Copies:** each job gets a throw-away copy of the base image. At most 3 run at once (configurable), and the rest wait
    in a FIFO queue.
  - **Control:** only the owner controls a copy; an admin may stop any.
  - **Data:** in and out through exchange folders.
  - **Lifetime:** a copy is deleted entirely on stop. Idle copies are flagged, never killed, and running copies are
    adopted back after a hub restart.
  - **Isolation:** `--cap-drop ALL` plus `SYS_PTRACE` (for lldb, strace and frida), `no-new-privileges`, no network
    unless asked, CPU / memory / pids limits, and no mounts beyond the exchange folders.
  - **Routes and tools:** `/api/re/{start,list,status,exec,put,get,stop}` and the team tools `re_start`, `re_status`,
    `re_list`, `re_exec`, `re_put`, `re_get`, `re_stop`. Rust hub only; the JavaScript hub answers "not available on this
    hub" (bridge/team.js 1.1.2, bridge/team-mcp.js 1.2.0).
  - **Config:** `re: { image, maxConcurrent, idleWarnHours, engineArgs, … }`. On this server rootless podman needs
    `engineArgs: ["--root", "/var/tmp/gee-podman/root", "--runroot", "/var/tmp/gee-podman/run"]`.
  - **Checks:** R316 to R320 run against real podman.
- **Linked machines, step 1 of 8** (T-307; team note plans/linked-machines.md). New module `machine` in pgm-net-internal:
  - **Scope model and evaluator:** ten presets, deny wins, the most specific entry wins, time-limited grants, and a tool
    list per scope.
  - **Path canonicaliser:** one for every tool, with Linux and Windows rules. Symlink and junction escapes are refused,
    and opens are safe against a swapped link.
  - **Safety floor:** the token, the device key, the scope file and the audit log are unreachable under every scope.
  - **Checks:** R321, R322 and R340. Nothing uses it yet.
- **Node 24 prepared** (T-304; deploy/node-upgrade.md).
  - **Why:** the 2026-10-21 security release fixed four high-severity bugs that the server's Node 22.23.3 has.
  - **Tested:** both suites pass on Node 24.22.1 LTS in throw-away hubs. The old Node 22 also still passes, so AI hosts
    on 22 keep working.
  - **Setup:** `deploy/setup-server.sh` installs Node line `VR_NODE_LINE` (24), checked against SHASUMS256.txt.
  - **Not done yet:** the live server's Node is unchanged; the switch is a go-live step.
- **Suite:** R31 (no hashes in tracked files) now skips the container pin files: Containerfile digests and download
  checksums, and the pip and npm locks. They hold published checksums, like native/Cargo.lock.

## 5.25.3 — 2026-10-25

PATCH: **the local Ollama probe works in a browser, and is one shared module** (T-209).
- **Fix:** T-208's browser probe could never work, because the page's CSP `connect-src` did not allow
  `http://127.0.0.1:11434`. The fetch and the "running but blocked" ping were refused, and only the desktop app's path
  worked. The CSP now allows it (R95 and R311 check it).
- **One module:** the probe, the blocked-ping hint, the desktop `ollama_local` call, the tags parser and the "Local (this
  computer)" render helpers move out of the page into `web/localai.js` 1.0.0. It needs no page globals; the page passes
  its hooks in. The same file is in the pgm-libs web kit (5.22.0) and Hyper Prod Man 0.4.0, so there is no second copy.
- web/index.html 1.25.1, web/sw.js 1.0.5. R310 to R314 now read the module.
- **A person's own AI signs as itself outside Work** (T-301 follow-up). The board routes take an optional `asAgent: true`.
  The write is then signed "<person> · Claude" (claim key `<user>#agent`), like a Work run's. It is still that person's
  account and rights, and the field is not stored. Jcode PGM's planner sends it; older hubs ignore it. R315.
- **Suite:** R308 matched a task id as a substring, and the plan note's own header names T-281, which holds "T-28". It
  failed as soon as the second approval's first task became T-28. It now matches the table cell, and the check names
  which of its conditions failed.

## 5.25.2 — 2026-10-25

PATCH: **planner mode is one library** (T-301, the library law).
- **New crate:** `pgm-plan-internal` (pgm-libs 5.23.0, mirrored into native/crates and Jcode PGM's pgm/libs). It holds:
  - the draft check, the parents / sub-tasks table and the approve / change / reject state machine;
  - the writer, in the hub's order, behind a `PlanHub` trait;
  - the planner helpers (plan_parse, plan_existing, plan_roles, plan_owner, plan_glossary, with fallbacks) and the
    helper-set detection.
- **One copy:** pgm-ai-internal's plan.rs and planner.rs are now thin adapters over it (the hub implements `PlanHub` over
  its own stores), and Jcode PGM implements the same trait over the signed-in hub's routes. Nothing is copied any more.
- **Behaviour is unchanged:** R300 to R309 pass. The planner fixtures moved into the crate.

## 5.25.1 — 2026-10-25

PATCH: **the context meter no longer shows 200 %+ on a 1M model** (T-302, Gee's report).
- **What happened:** the hub showed a 200 000-token window until a run's result reported its own window, and believed a
  result that said 200 000 even for a 1M model. A long first run, or a 1M model whose result reports 200k, showed the
  tokens far past the window (200 %+, and "full: start a New chat").
- **Now** the window shown (`/api/usage` `context.window`) is:
  - what the result reported, else the configured default;
  - at least 1M for a model id tagged `[1m]`;
  - never less than what the session already holds: past the window it moves to the 1M tier, and past that to the
    tokens themselves.
- `usage::context_window` is unit-tested. The Jcode PGM side of the same bug is fixed separately.

## 5.25.0 — 2026-10-25

MINOR: **the planner drafts before it writes, with exact helpers, and the person's own Ollama is found** (agent branches,
reviewed and merged).
- **Planner helpers** (T-276, T-277, T-278): five team tools the planner calls instead of guessing.
  - `plan_parse` splits a rough idea list into ideas, each with its model, person, blocked-on and source lines. It
    handles `---` blocks, person sections, a short plus a long version of the same list, and run-on chat.
  - `plan_existing` finds matching open tasks and tasks done in the last 30 days.
  - `plan_roles` and `plan_owner` assign an owner by marker, then by role keywords, then by the lighter workload. They
    never leave the owner empty ("mills to pick" is asked).
  - `plan_glossary` reads plans/glossary.md.
  - The planner prompt now says to use them in that order, and that "blocked on" means based on.
  - The roles are read from plans/roles.md (a json block), then from the Roles part of plans/task-assignments.md, then
    from a built-in list. The note is proposed, not written.
  - Checks R300 to R304.
- **Approve, then write** (T-279, T-281).
  - **The draft:** a planner session shows its whole plan with `plan_draft`. The session turns yellow and the page shows
    a draft card. The person can approve all, approve some parents, ask for a change or reject
    (`POST /api/work/plan/answer`; `GET /api/work/plans` restores open drafts after a reload).
  - **The write:** only then does the hub write, as "<person> · Claude", in this order:
    - the source note, word for word, to plans/<topic>-original.md;
    - the parents, then the sub-tasks named `T-<parent> · n/m`;
    - then the changes to existing tasks. It never deletes or completes a task.
  - **Refused in a planner session:** the AI's own task_create, task_update, task_move, task_delete, claim and complete.
  - **Afterwards:** one plan summary goes to the chat, the owner map is appended to plans/<topic>-plan.md, and the tool
    result lists the new tasks for each owner.
  - Checks R305 to R309; R266 now expects the refusal.
- **Local Ollama** (T-208). The page and the desktop app look for the person's own Ollama and list its models as "Local
  (this computer)" in Settings → AI source and, greyed, in the Work model list.
  - **Desktop app:** asks Ollama directly (`ollama_local`).
  - **Browser:** asks 127.0.0.1:11434. If Ollama runs but the page is not allowed, it shows a one-line `OLLAMA_ORIGINS`
    hint.
  - **When no AI host of theirs lends it:** the desktop app offers "Start this computer's AI host".
  - **Without Ollama:** nothing shows, and the default stays as it was. R310 to R314.
- **Fix:** co-view now starts in the page. web/coview.js's `COVIEW` is a top-level const, not on `window`, so the page's
  `window.COVIEW` check never started it (found while moving co-view into the pgm-libs kit, T-194).
- **Merge fix:** the planner helper dispatcher answered every `plan_*` tool, so `plan_draft` never reached the Work relay
  once both branches were in ("Unknown planner tool"). It now passes `plan_draft` through. R305 to R309 caught it.
- web/index.html 1.25.0, bridge/team-mcp.js 1.1.0.

## 5.24.0 — 2026-10-25

MINOR: **co-view (look at the same thing together) and multi-session Work proven end to end** (agent branches, reviewed
and merged).
- **Co-view** (T-244). Co-view shares the product view itself, not pixels.
  - **How it works:** the sharer's page posts WHICH view it shows (a screen plus an item such as a board task, a note,
    a conversation or a shared Work session; `/api/coview/*`). Each viewer's page opens the same view itself, through
    the normal routes and with its own permissions.
  - **Privacy:** what a viewer may not read reaches them only as "hidden", with no id and no content, and they see "Not
    shared with you".
  - **Controls:** the sharer can invite a viewer to take over and can take the lead back. A viewer can stop following;
    the sharer can end the co-view for everyone.
  - **Older pages and hubs:** an older hub (and the JavaScript fallback) answers "Unknown endpoint", so the buttons stay
    hidden.
  - **Files:** web/coview.js 1.0.0, web/board.js 1.0.6, web/notes.js 1.0.3. R295 to R299.
  - **Still to do:** moving it into the shared kit for Hyper Prod Man and ShaDow.
- **Multi-session Work proven end to end** (T-290). R280 to R284 cover three people on two native hosts with up to 5
  sessions each:
  - the per-user and per-provider limits, and the owner's bypass;
  - a hub restart mid-run (every session comes back as it was);
  - a host killed mid-run;
  - a shared session across a restart;
  - an older page next to the sessions.
  - **Fix found by it:** limits an owner sets from the page are now kept in the host's stored hello, so they survive a
    hub restart. Before, the hub went back to the limits of the host's last hello.
  - **Still to do:** the Windows host run.

## 5.23.1 — 2026-10-25

PATCH: **screen sharing in the desktop app** (T-243, an agent branch, reviewed and merged).
- **Permissions:** the app's main window grants screen capture, microphone and camera only to the hub's own page
  (scheme, host and port must match exactly), through WebView2's permission event on Windows and WebKitGTK's permission
  signal on Linux. On Linux, media streams are switched on for that window only. The Tools window never gets capture.
- **The page can tell:** `app_info` says whether this platform can share (`screenShare`, `screenShareWhy`,
  `screenShareAudio`). Linux needs WebKitGTK 2.38+ with PipeWire and xdg-desktop-portal; the platform matrix is in
  native/crates/vr-desktop/src/capture.rs.
- **Calls:** web/calls.js reads that flag, hiding the Share button and saying why when the app cannot share
  (web/calls.js 1.1.1).
- R290, and R165's smoke check requires the new field.
- **Suite:** native/smoke-desktop.sh lets Xvfb pick a free display itself (`-displayfd`), so suites running side by side
  no longer collide on one display (R165 failed once that way).

## 5.23.0 — 2026-10-25

MINOR: **planner mode, screen sharing with sound, and other tools' sessions** (agent branches, reviewed and merged).
- **Planner mode in Work** (T-275; team note plans/planner-mode.md). A session can be a planner session
  (`POST /api/work/sessions/new {mode: "planner"}`, "New planner session" on the page, a Planner badge, "Leave
  planner").
  - **Tools:** its runs get read-only tools (Read, Glob, Grep; WebFetch / WebSearch and read-only git only if the
    config allows them) plus the board and team servers. No PC tools, and Edit, Write and NotebookEdit are denied; the
    permission mode is forced to "default".
  - **The hub enforces it too:** the relay refuses PC tools, notes_delete and channel / group creation for those runs,
    and notes_write outside `plans/`.
  - **The prompt** carries the planner rulebook, read from the note at run time.
  - Normal sessions are unchanged. R265 to R269.
- **Screen sharing with an audio choice** (T-242). "Share screen" asks for the audio first: none, tab / system audio,
  or that plus the microphone, mixed into one track. The share's sound is a fourth sender, switched on only between
  up-to-date pages (signal field `sa`), so older pages are unaffected. The call line says who is sharing; a shared
  screen can be enlarged (Esc to shrink). Browser differences are documented in web/calls.js (1.1.0). R275 to R279.
- **Other tools' sessions in the list** (T-289, the hub part). `POST /api/work/sessions/report {source, device?,
  sessions[]}` lets a tool (Jcode PGM first) report its sessions in the six states. They are kept in memory for 3
  minutes unless refreshed, and the person's `GET /api/work/sessions` gains `external[]` and `counts.externalWorking`
  (optional fields). R285 to R289.
- Merging: the page's own session (T-238) and planner mode now combine; planner mode's session wins while it is on.

## 5.22.0 — 2026-10-25

MINOR: **my projects, reopen-after-reload, own platform first** (agent branches, reviewed and merged).
- **My projects** (T-239). Settings has a My projects section, a per-person index of the shared projects area.
  - **Per project:** whether you have a worktree, when you last used it, uncommitted / unmerged work, and who else has
    a worktree there.
  - **Pin or hide** a project in your own list (`<profile>/projects.json`, add-only).
  - **Discovery:** the area's other projects and your Forgejo repos are listed, never cloned.
  - **Remove my worktree:** takes away only your own. Uncommitted work is committed first and unmerged work is kept
    under `refs/viberoller/removed/<user>/`; refused while a session of yours works there.
  - **Delete a project:** an admin can delete one that nobody else has a worktree in. It is moved to `_trash` inside
    the projects root, never erased.
  - Routes: `/api/projects/mine`, `/pin`, `/hide`, `/remove-worktree`, `/delete`. R255 to R259.
- **Reopen after a reload** (T-241). A setting, "Reopen what I had open after a reload" (prefs `reopen`, default on).
  Off, a reload starts fresh on the menu and the team room; the conversation stays on the hub. The Rust and the frozen
  JavaScript prefs keep the key (bridge/server.js 4.3.1). R260.
- **Your platform first** (T-251). Downloads shows your own platform first and the others under "Other platforms";
  `/api/downloads` carries a `platform` hint from the User-Agent. The updaters already pick their own OS / arch: the
  desktop app and vr-host ask for their build-time target. R261.

## 5.21.0 — 2026-10-25

MINOR: **start work, and team-only product downloads** (agent branches, reviewed and merged).
- **Start work** (T-238). Opening Work with nothing going on, or the new "New session" button, offers one flow with four
  starts:
  1. pick a project you have;
  2. clone a repo, by address or from a searchable list of the Forgejo repos you can see
     (`GET /api/projects/repos?q=`, run as you; it says when your Forgejo token is missing);
  3. start a new empty project, made private on Forgejo and published so origin is Forgejo
     (`POST /api/projects/create {name}`: repo-create, new, publish; bad name 400, taken 409);
  4. go straight to the AI with no project (a session with `none: true` works in your own scratch folder
     `<projectsRoot>/_scratch/<user>`, with no git and no worktree law).
  Each start opens a new Work session in your own worktree (`sessions/new` makes it at once and returns where it is).
  The page remembers the open session. R245 to R249, with the runner's fake Forgejo now answering repo search, create
  and git smart-HTTP. bridge/worktree.js 2.4.1.
- **Team-only product downloads** (T-250). The Download panel gets a Products section: every product and version
  (ShaDow Chat, Hyper Prod Man, Prod Suit, Jcode PGM; config `releases`), with your platform first.
  - The hub reads the releases from Forgejo with its own token (env `VR_FORGEJO_TOKEN`, else forgejo.json
    `releaseToken` / `token`), caches them for 5 minutes, and streams each file to signed-in people only
    (`GET /api/releases`, `GET /api/releases/file?product&tag&asset`).
  - Only assets in the catalogue can be asked for. No token reaches the page or the log.
  - This lets the release repos go private (plans/release-audit.md). R270 to R274.
- **No flaky restarts in the suite:** R195 and R177 no longer switch the fake build back after a fixed 1.5 s; they wait
  until the restart was seen, and their until-waits go up to 60 s (testing law, rule 2: R195 had failed once under load).

## 5.20.0 — 2026-10-25

MINOR: **presence for AIs and tools** (T-264, an agent branch, reviewed and merged).
- **Full status in the team tools:** `team_presence` and `hub_status` return the whole status: presence, label,
  working and workingSessions, acceptingWork, dnd, text, since, where. The older fields are unchanged.
- **"Tell me when …":** new team tools `notify_when_available {user, what: available | back | online | free,
  message?}`, `notify_list` and `notify_cancel`. A person's Claude asks to be told when someone is available; the asker
  then gets a private message from "<asker> · Claude".
  - Up to 5 per asker, kept for 24 h (Chat/notify-watches.json, a new file).
  - They honour appear offline and never say more than the status shows the asker.
- **A status-change event:** `Chat::subscribe_status()`, which notify uses first and workflow triggers (T-186) can use
  later.
- R250 to R254. bridge/team-mcp.js 1.0.3.

## 5.19.0 — 2026-10-25

MINOR: **the question UI, and device-code sign-in** (agent branches, reviewed and merged).
- **The AI's questions get a real UI** (T-246, T-248).
  - **The series:** one question at a time with Back / Next / Done.
  - **The kinds:** radio buttons, checkboxes, a checklist with select all / none and a filter, "my own answer" fields.
  - **The default:** the recommended answer is marked, with a countdown and "Use the recommended".
  - **Reloads and other devices:** a half-answered series survives a reload. A closed question shows who answered it
    (you, the default, or mixed).
  - **Desktop app:** it notifies when a question arrives in the background.
  - **Settings, "When the AI asks"** (prefs `ask`, add-only): wait N minutes (default 10) then use the recommended
    answers, or never; "any activity waits". The hub takes the wait from the question's own timeoutSec, then the
    person's setting, then config, then 600.
  - **Sound:** a distinct "User action required" tone (`ask`, own volume), plus optional speech. Do not disturb mutes
    sound, speech and notification.
  - R240 to R244. bridge/server.js cleanPrefs keeps the new prefs (4.3.0).
- **Device-code sign-in** (T-236, the hub half). A tool (Jcode PGM first) signs in without a password:
  - **The routes:** `POST /api/device/start` gives a short user code and a link (`?device=CODE`); the person approves
    or refuses it under Settings → Connections → Signed-in devices; `POST /api/device/poll` then gives the tool its own
    token.
  - **The device tokens:** separate from page sessions, kept only as a hash (new file device-tokens.json), listed with
    their last use, and revoked in Settings (`GET /api/devices`, `POST /api/devices/revoke`). A revoked token stops
    working on every route.
  - **Safety:** approving needs the person's own page session; polling, start and wrong codes are rate limited; codes
    expire after 10 minutes; an admin password reset or sign-out revokes the person's devices.
  - R235 to R239.

## 5.18.0 — 2026-10-25

MINOR: **git at a glance, and presence says where people work** (agent branches, reviewed and merged).
- **Git at a glance** (T-240). The Work page has a Git panel for your own worktree of the open session:
  - what it shows: the branch, ahead / behind, and the changed files with stage checkboxes;
  - commit: what is ticked, as you (your Forgejo login if any);
  - Update and Merge: they run only through `bridge/worktree.js`, so Forgejo-first and the versioning law stay in force.
    For a session's own worktree, Merge brings its commits home into your `work/<user>` (`home --session`).
  - Every action is refused (409) while that session works.
  - Routes: `GET /api/work/git` and `POST /api/work/git/{stage,unstage,commit,update,merge}`, with an optional
    `session`. No raw push, no reset. R225 to R229.
- **Where people work** (T-260). Status carries an optional `where` {project, branch, task?, since, source}, from:
  - the person's running Work session (`work`);
  - their held board claim (the task);
  - live reports from other sources (`POST /api/presence {device, source, where}`, e.g. Jcode PGM or the desktop app
    later).
  It is hidden by "hide where" and by appearing offline; the person always sees their own. The team tools carry it too,
  and the page's tooltip reads "on <project> · <task>". Board claims now record when they were made (add-only).
  R230 to R234.

## 5.17.0 — 2026-10-25

MINOR: **the AI asks you, time accounting, and presence on the board** (built by Work-run agents in their own worktrees,
reviewed and merged by the orchestrating run).
- **The AI asks you** (T-245 = T-195 · 1/4; team note plans/question-protocol.md). A Work run calls the team tool
  `ask_user` with a series of single choice, multi choice, checkbox list or text questions, each with a recommended
  answer and "my own answer".
  - The page gets a `bridge_question` event, the asking session turns yellow (`waiting` = question), and the person
    answers through `POST /api/work/answer` (or "use the recommended"; `GET /api/work/questions` lists open ones).
  - The answers return to the AI as one tool result.
  - An unanswered question takes the recommended answers after its timeout (10 minutes by default; `timeoutSec` 0 waits).
  - The relays loop on `{pending, id}` so no HTTP call is held for minutes. A minimal answer card is on the page; the
    full UI is T-246. R210 to R214.
- **Time accounting and an activity log** (T-263; plans/presence.md § 6).
  - **Active time:** kept as spans of activity. A quiet longer than `workGapMs` (config `presence.workGapMs`, default 15
    minutes) ends a span and is not counted.
  - **AI time:** AI working time (`aiMs`, and `agentMs` summed over sessions) keeps adding while the person is away or
    offline. Away time is kept too.
  - **Storage:** per person per day in `profiles/<user>/activity/<day>.json`, with an event log of status changes and
    working sessions.
  - **Route:** `GET /api/presence/time?user=&from=&to=`. The team sees totals; the person sees their own spans and
    events.
  - The page reports input at most once a minute (`active: true`). R205 to R209.
- **Presence on the task board** (T-262). Every card carries the live status of its claim holder (`holder`) and its
  assignee (`assigneeStatus`), and a claim whose holder is offline and not working through a run of theirs is marked
  (`holderOffline`). The board view and `board_list` return `people`: who is available (accepting work and not offline)
  and what each holds. The board MCP tools return the same, so an AI can check before assigning. All optional fields.
  web/board.js shows the holder's label and marks the assign picker. R215 to R219.

## 5.16.0 — 2026-10-25

MINOR: **an AI host sets its own Work-session limits** (T-286, taken over from Gee with Sponge's word; plans/multi-session.md
§ 6). New host settings (ai-node.json, shown and changed in the `vr-host` control app like every other):
`sessions.perUser` (working sessions per person, default 5), `sessions.perProvider` (default 3), per provider
`provider.<id>.maxSessions`, `sessions.exceptions` (per-person limits, `name=n, …`) and `sessions.ownerBypass` (default on:
the owner is not limited on their own host).
- **The host announces them in hello** as `sessionLimits` (optional: an older host sends none and gets the hub's
  defaults; an older hub ignores it). The hub uses them for the 429 of T-285: a person's exception first, then the
  provider's own limit, then the host's; the owner bypass only when the host allows it.
- **Its owner sets them from Settings → My AI hosts**: a new control action `limits` (POST /api/hosts/control
  {id, action: "limits", limits: {...}}, owner only like the other controls). The host saves them in its own settings
  file (the same checks as the control app: 1 to 100, user names) and the hub shows them at once. GET /api/hosts/status
  names each host's `sessionLimits`; /api/work/sessions' per-host counts use them.
- **Page** (web/index.html 1.19.2): the host's live line says its limits; a "Session limits…" button opens a small form
  (per person, per provider, exceptions, "I may exceed them on my own host").
- **Tests:** a unit test of the host settings (defaults, setting, validation, clearing); R204 (a native host in the
  scratch setup announces the defaults, its owner sets new limits from the page, the host saves them, a bad value and a
  non-owner are refused).

## 5.15.3 — 2026-10-25

PATCH: **a session waiting on you** (T-288, the part that has a source today). When a run stops short of a tool it was
not allowed (Claude Code's permission_denials), its session is **waiting** (yellow, which beats red) with what it needs
({kind: "permission", tools}); the next message to that session answers it. The Work page now says so ("Claude was not
allowed to use Bash, so it stopped short. Answer to go on") and plays the mention sound (do not disturb mutes it).
Presence's status gains workingSessions (how many of a person's sessions work at once). Questions (T-195) and plan
approvals (T-273) will set the same waiting state when they exist. R202. web/index.html 1.19.1.
Also: **a share shows the session that is shared.** `POST /api/work/share` takes an optional `session` (none = the first
one, as before); only that session's lines reach the watchers, sharing another session moves the share, and the watch
answer names it and says whether that session is busy. R203.

## 5.15.2 — 2026-10-25

PATCH: **a PC tool call reaches the session that asked.** With several sessions running, a run's PC tool call (the
folder open in the person's browser) went to the first session's run if that one was running, so the page of the
session that asked never saw it. Each session's run now gets its own MCP config naming its session (MILLS_SESSION;
.mcp-runtime-hub-<id>.json), bridge/pc-tools-mcp.js sends it along (an older hub ignores it), and the hub hands the call
to that session's run. R201 (written with the fix; it sends the call while the first session runs with no browser
answering). bridge/pc-tools-mcp.js 1.0.2. R200 failed once in four runs without a recorded reason; its commits now wait
only for a git index.lock (the hub's background freshness check runs git in the same worktrees, the likely cause) and
its detail names each commit's outcome, so a repeat explains itself (testing law, rule 2).

## 5.15.1 — 2026-10-25

PATCH: **a session's worktree follows the worktree law, and its work comes home** (T-292, the rest of it).
`node bridge/worktree.js check | auto | update | home <user> --session <id>`: a session's worktree builds on the
person's own work/<user> (not straight on Forgejo's), so it is STALE (exit 3) when work/<user> has moved on; `update
--session` fast-forwards or merges that in (it refuses with uncommitted changes, changing nothing); `home --session`
merges the session's commits into work/<user> in the person's own worktree ("Merge into my work"; a conflict changes
nothing and says what to do). The hub checks a session's worktree at each of its runs and in the background for
sessions used that day; a session run's system prompt carries its own freshness law and its latest check. New
`POST /api/work/sessions/home {id}` for the session menu. R200. bridge/worktree.js 2.4.0.

## 5.15.0 — 2026-10-25

MINOR: **many Work sessions at once, each in its own worktree, with limits** (T-284, T-292, T-285; team note
plans/multi-session.md). A person has many sessions; each keeps its own conversation + queue, harness session, provider
/ model and project, and several run at the same time (a second message to the SAME session is still 409, R14).
- **The first session** (made from what the person had) keeps its state where it always was (work.json,
  work-current.json): older pages, the frozen JavaScript hub and every route called without a session mean it, exactly
  as before. Other sessions: <profile>/work-sessions/<id>.json; the list in work-sessions.json; the person's folders
  in work-folders.json (all new files, add-only).
- **Each session its own worktree** (T-292): `<user>.<id>` on `work/<user>.<id>`, made at its first run from the
  person's `work/<user>` (pgm-collab-internal `Worktrees::ensure_session`). Its run's system prompt says how its work
  comes home. Deleting a session commits what was left and keeps an unmerged branch under `refs/viberoller/sessions/`
  (`remove_session`). LAWS.md: a line in the worktree law.
- **States** (waiting, working, done-unseen, draft, idle, ready; the first that applies) and the **liveness check**: a run
  that sends nothing of its own for 12 minutes (config workSessions.stallAfterMs) is ended as stalled, so its session is
  idle and frees its slot.
- **Routes:** GET /api/work/sessions (with counts per host), POST /api/work/sessions/new | open | rename | pin | seen |
  hide | move | archive | delete (delete force-stops its run), /api/work/folders (new | rename | delete | order),
  /api/work/draft; /api/chat, /api/stop, /api/work/attach, /api/work/current, /api/work/queue, /api/model,
  /api/workspace and /api/archive/save | open take an optional `session`. The run's first event names its session.
- **Limits** (T-285): only working sessions count, 5 per person per host and 3 per provider on it (config
  workSessions.perUser / perProvider); a host's owner is not limited on their own host; over the limit /api/chat answers
  429 with { error, limit { host, used, max, provider? } }.
- R197 (sessions, worktrees, states, hide, folders, delete) and R198 (limits) were written as spec() first and are plain
  checks now.

## 5.14.0 — 2026-10-25

MINOR: **presence and activity, the hub side** (T-259; team note plans/presence.md). A person is as present as their
most active device: each tab sends its own `device` id on the room long poll and on `POST /api/presence` (an older page
counts as one device, "legacy", as before), so an idle laptop no longer makes an active phone look away. Next to
online / away / offline: **working** (any Work run of theirs; the run's start and end reach pages through the long poll)
and **accepting work** (their own switch). The **label** others see follows plans/presence.md § 2 (Offline · Away ·
Online · Working · Available for work · Working + available). A person can **appear away / offline** (with an until),
set **do not disturb** (it only mutes their own sounds and desktop notifications; nothing is blocked) and a **status
text with an until** (the profile's status line). New: `GET /api/presence` (everyone's status), `GET|POST
/api/presence/me`; the room answer carries `status`; the old `presence` list applies appear offline / away, so older
pages show it too; `hub_status` / `team_presence` gain label, working, acceptingWork, dnd, text. Saved in state.json
"presence" and profile.textUntil (add-only; the JavaScript hub ignores them). The page: a device id per tab, dnd muting
(sounds, read-aloud, desktop and reminder notifications; the settings' test sounds still play). R196 is now a check.
web/index.html 1.19.0, web/board.js 1.0.4.

## 5.13.8 — 2026-10-25

PATCH: **a picture the browser kept no longer makes a page think an older build is running.** Unity's pictures
(/api/assistant/image) are cacheable for a day (private, max-age=86400), and the Rust hub stamped them with its build
(X-VR-Version). After 5.13.3 went live a page showed a picture kept from 5.13.2, read 5.13.2 from it, reloaded "for" it
and then said "VibeRoller 5.13.2+a837cb1 is running, but this page still got 5.13.3+40a831f". The hub no longer names
its build on an answer a browser may keep (pgm-net-internal `http::cacheable`), and the page ignores the build on such
an answer (copies already kept still carry it for up to a day). R199 (written first: it failed with the build on the
picture). web/index.html 1.18.1.

## 5.13.7 — 2026-10-25

PATCH: **Sponge's session and presence decisions in the specs and their checks** (T-282, T-258). Each Work session gets
its own worktree (work/<user>.<sid>, T-292); only working sessions count against the limits, and a run that stalls or
goes silent without saying done is ended and counts as idle; closing a session hides it; one menu (the dots and the
right-click) with delete (force-stops its runs), archive and the person's own folders; do not disturb only mutes
notifications; active time vs AI working time with a 15-minute gap (T-263). R197 checks per-session worktrees, open
while running, hide / unhide, folders and delete-while-running; R198 counts working sessions. Team notes
plans/multi-session.md and plans/presence.md. No behaviour changed.

## 5.13.6 — 2026-10-25

PATCH: **the specs for presence and multi-session Work, as checks first** (T-259, T-283). Team notes
`plans/presence.md` (presence per device, most active wins × working / accepting work, the derived label and its
order, appear away / offline, do not disturb, custom text with an until, the protocol on the existing room long poll)
and `plans/multi-session.md` (the session model, its storage next to work-current.json as a mirror, the six states
and which wins, the routes, limits 5 per host / 3 per provider with 429, what must keep working, compatibility).
`spec()` checks R196 (presence), R197 (sessions) and R198 (limits) in --rust-hub; they say SPEC until T-259 / T-284 /
T-285 build them. No behaviour changed.

## 5.13.5 — 2026-10-25

PATCH: **switching to the Rust hub alone is the config line and a graceful restart** (T-256). vr-run read
`rustHub.alone` only when it started, so on the live server the graceful restart after 5.13.3 kept the JavaScript hub
running behind the Rust one, and the swap needed a restart of the whole service (which also ends the Work run that asks
for it). vr-run now reads it again whenever a build asks for a restart (exit 75): the next build starts with `--alone`
and the JavaScript hub behind it stops (it stays the last resort); setting it back to false starts it behind again (both directions in R195).
R195 (written first, under the testing law: it failed on 5.13.4 with the JavaScript hub still behind).

## 5.13.4 — 2026-10-25

PATCH: **the testing law** (LAWS.md). Five rules for every project's tests: check what the code does, not how it does
it (a refactor that changes no behaviour must not break a check; static source checks only where there is nothing to
observe); name checks like sentences; fix or delete a flaky check the same day (no retry-until-green); coverage is a
floor (every change gets a check for what it does and how it fails); a bug gets a failing check before its fix (the
CHANGELOG names it; a feature not built yet gets a `spec()`).

## 5.13.3 — 2026-10-24

PATCH: **the Rust fallback chain actually fills up** (T-157). The auto-deploy marked a version's native build good only
when it verified the hub, but the native build of a version runs after that verify, so no build was ever on the good
list and every `use-build.sh` let `keep-builds.sh` delete all previous builds: after 5.13.2 went live only its own build
was left. New `native/mark-good.sh <dist> <commit>` puts a build first in `<dist>/good`; the auto-deploy calls it once a
build passed its trial, before putting it in service (both targets). R194 runs four deploys through mark-good + use-build
and checks the current build plus the two before it stay.

## 5.13.2 — 2026-10-24

PATCH: `bridge/work-current.json` (the default account's Work state, hub data like work.json) is gitignored; on the
server it showed as an untracked change and `worktree.js live` refused to go live ("main has uncommitted changes").

## 5.13.1 — 2026-10-24

PATCH: **a merge never pushes to "upstream"**. `worktree.js merge` pushed the integration branch to every remote but
origin, so merging Jcode-PGM tried to push our private develop to github.com/1jehuang/jcode (it failed only for want of
GitHub credentials). `pushAll` now skips `upstream` (the original `publish` keeps to pull updates from), and `publish`
makes that remote fetch-only (`no-push://fetch-only`); the existing Jcode-PGM repo was set the same way by hand. R193
(a real push into two bare remotes: the mirror gets it, upstream does not). bridge/worktree.js 2.3.1. Also: the host log redaction test (host/control.rs) builds its fake token instead of
spelling a 48-character hex string, which R31 (no hashes in tracked files) caught once the file was tracked.

## 5.13.0 — 2026-10-24

MINOR: **hosting controls on the hub page** (board T-160; gee: how can I look at what my AI host is doing now that the
hub changed?). The person who runs an AI host monitors, controls and configures it from Settings → My AI hosts, not only
locally through the `vr-host` TUI.
- **New host capability `control`** (announced in hello with the others; a host without it keeps working exactly as
  before and shows no buttons). The native host reports a small status (`POST /node/status`, on hello, every ~15 s and
  right after a control: version, start time, paused (and by whom), in flight, last job, last update line, the usage
  windows, the providers' login problems; never a message or a path) and answers `control` jobs: `pause`, `resume`
  (the off file; a host paused from the hub keeps listening so the hub can resume it, lends nothing, and the hub counts
  it offline for work), `restart` and `update` (the same request files as the local control app: they wait until nothing
  is in flight), `logs` (the last 50 lines of its log, redacted of the token, provider keys and key-like words).
- **Routes** (owner only, an admin is not the owner): `GET /api/hosts/status` (the person's own hosts: the latest status,
  online / since, windows, who is using it now: the hub knows its jobs in flight, listed as kind, and for a Work run the
  person and project, never content) and `POST /api/hosts/control { id, action }` (refused with "This host is older than
  5.13: update it to control it from here." for a host without the cap, 403 for anybody else's host, 400 for an unknown
  action).
- **Page** (web/index.html 1.18.0): per host a live line (online since, version and uptime, paused, in use by whom,
  the 5 h / 7 d windows, last update, login problems) refreshed every 10 s while the panel is open; Pause / Resume /
  Restart (two clicks) / Update now / Show log; an older host shows what the hub knows and a note instead of buttons.
- **Tests:** unit (job parsing, cap check, status cleaning, redaction, log tail); R191 (a native host in the scratch
  setup: status arrives, pause from the hub pauses it and the page list says so, resume, the log lacks the token, a host
  without the cap, a non-owner and an unknown action are refused, restart ends the host); R188 expects the new cap.

## 5.12.0 — 2026-10-24

MINOR: **the fallback chain: Rust alone, two Rust fallbacks, JavaScript only as the last resort** (board T-157 step one;
Sponge: "step one now [the server on the Rust hub alone], tested thoroughly via automated tests … we leave JavaScript as
a fallback … at least 1 if not 2 Rust fallbacks … we only use the non-updated JavaScript version if all else fails").
- **vr-run** now serves, in this order: the newest build (`rust`), the previous good build (`rust-fallback-1`), the one
  before (`rust-fallback-2`), and only when every Rust build fails (or none exists) the JavaScript hub alone
  (`javascript-fallback`). Until now `--alone` / `rustHub.alone` removed the JavaScript hub completely, so there was no
  last resort; it is kept again, started only as that last resort, loudly (log, chat, status), kept up while it serves
  (a crash restarts it after 5 s; its exit 75 tries the Rust builds again at once). The decision order is a pure,
  unit-tested function (`decide`, `serving_label`).
- **/api/status** (from this machine) shows `serving` in both hubs (vr-run hands it down as `VR_SERVING`).
- **bridge/server.js 4.2.2:** honours `MILLS_PORT` (vr-run's last resort named the port, the hub ignored it and took
  `config.port`).
- **Two good builds always kept:** native/keep-builds.sh (current + the 2 newest good, unchanged and now checked by
  R192); the auto-deploy also records `last-good-2` next to `last-good`.
- **The law** (LAWS.md "The JavaScript hub stays as the last fallback"): frozen, not removed; new features are Rust-only,
  but the JavaScript hub must keep booting and serving the basics and keep reading every shared data file; the run checks
  the chain before every go-live and never removes the JavaScript hub without Sponge's word.
- **Suite:** R192 (the chain names itself in 4 situations incl. `--alone`; keep-builds keeps two good builds; the real
  JavaScript hub started alone boots and serves status, the page, the sign-in gate and sign-in, the chat room, the
  board, one Work run with the fake Claude and the AI host link: `bridge/test/js-fallback.js`, also runnable alone).
- Config the go-live sets and how to roll back: team note deploy/full-rust-swap.md.

## 5.11.3 — 2026-10-24

PATCH: **the proving ground** (board T-183; Sponge: "drive a fake version that talks to the hub … separately
isolatable from the main running systems … a spongetest or a geetest account … a separate database … a random project
that gets small changes done to it as we run tests"). `node bridge/test/proving.js start|stop|status|reset|login|work|
hosts` (`bridge/test/PROVING.md`): a persistent sandbox hub from the worktree's own code on port 7795 (7796 behind
with `--rust-hub`), its data under /srv/apps/sharedwork/_proving (outside every repo), accounts spongetest (admin) and
geetest, the chip-away project `Sponge/proving-ground` (private on Forgejo), real Claude through the driving Work run's
own relay (refuses to start without it), test AI hosts on demand for routing scenarios. Never touches the live hub, its
data, accounts or hosts. First results (T-183): a real Work turn as spongetest edited, tested, committed and pushed a
branch to the chip-away repo; three real jcode sessions decided the retrieval filter and replay (Jcode-Mods TOKENS.md).
R1 now syntax-checks only the `.js` files in bridge/test (PROVING.md lives there).

## 5.11.2 — 2026-10-24

PATCH: **a new law in LAWS.md: finish the whole job, test it in throw-away hubs, go live once.** Changes accumulate on
the work branches until every part of a job is done; tries happen only in the suite's scratch hubs; one merge and one
go-live at the end. And a Work run never ends while background agents it started are still working: a run is one
Claude process per message, and its agents die with it (that, not the live hub, cut agents off all day on
2026-10-24). No code changed.

## 5.11.1 — 2026-10-24

PATCH: **notification sounds with a pattern of their own** (board T-177). Sponge: "rather than simply being a ding, I
would like more of a pattern of some kind, with distinct sound patterns."
- **Patterns** (the new default, `web/index.html` `PATTERNS`): each kind is a motif told apart by rhythm and timbre as
  much as by pitch: a message is a soft two-note chime (falling), an @mention / private message a quick rising run, a
  reply to you a call-and-answer phrase, an incoming call a ringing trill played twice, a board reminder a tick-tock
  with a closing note. Every note has a soft attack and decay, a quiet overtone an octave up and a low-pass, so it
  sounds like a small bell rather than a beep; all under two seconds. Still Web Audio only, no sound files.
- **Classic** (the short beeps of before) stays as a choice: Settings → Sound style. The test buttons play the style
  picked in the menu right now, so the two can be compared before saving.
- **Two new volumes**: Incoming call and Board reminder (they followed the @mention volume before and still start from
  it). Calls ring with the `call` pattern (`web/calls.js`), board reminders tick with `board` (`web/board.js`).
- The hub keeps the new keys: `sound.set` (only `classic` / `patterns`) and `sound.call` / `sound.board` (0–100), in
  both hubs (`bridge/server.js`, `vr-hub` `modules/profile.rs`, and `pgm-hcom-internal` `profile.rs`, mirrored to
  pgm-libs). An older page ignores them; this page on an older hub falls back to the @mention volume.
- R190: a distinct pattern per kind, Classic kept, the style and the volumes stored and clamped, the call and board
  call sites.

## 5.11.0 — 2026-10-24

MINOR: **sharing with scopes** (board T-176 part 9d; Jcode-Mods ARCHITECTURE.md §4). MINOR rather than a patch because it
adds a stored field, a route and enforcement in three places (Work, the API / products, Unity's use) and a Settings
editor; a separate version from 5.10.0 (9b / 9c), which is a different, already complete increment. Sharing a provider
used to be all or nothing; the default is unchanged (no entry = every model, every use), so nothing that works today
changes.
- **Scopes** (`ai_hosts.rs`: `Scope`, `scope_of`, `check_scope`, `AiHosts::set_scope`, `scope_check`). Per shared person
  and per `@group` the owner picks which models of that provider they may use and what for: `work` (Work runs), `api`
  (the /v1 API and the gateway products behind it) and `unity` (Unity's brain). Stored on the hub only, in the host
  record next to `share`: `scopes[providerId][user | "@group"] = { models: "*" | [..], uses: "*" | [..] }` in
  `ai-hosts.json`; the host never sees it and keeps announcing `allowedUsers`, so an older host works as before. All
  models ticked / all three uses stored as `"*"` (a model the host adds later comes along); both `"*"` removes the entry.
  The person's own entry wins over their group's; the owner always has everything.
- **Enforcement where the hub picks a provider.** `providers_for` and `provider` list only the allowed models for that
  person (`scope` on the view says what is limited; a provider with no allowed model left is not listed). A Work run
  (`work.rs` `run`) and every /v1 call (`openai.rs` `v1_as`, so products too) call `scope_check` and refuse with a message
  naming the owner and what they allow ("t-admin shares R189 Claude with you, but not the model x (they allow y)" / "...
  not for Work runs (they allow it for the API and products)"); /v1 answers 403 `permission_error`. A /v1 call that names
  a model the person may not use is refused rather than quietly answered by another model.
- **Settings → My AI hosts**: under each provider a "What each person may use" editor, per person and `@group`: the
  provider's models as checkboxes and Work / API / Unity as toggles, saved at once through the new owner-only
  `POST /api/hosts/scope { id, provider, user, models, uses }` (validated: models must be the provider's own, uses work /
  api / unity, not the owner; `/api/hosts` carries `providers[].scopes`).
- Unit tests (default all, a model outside refused, a use outside refused, the owner unaffected via `scope_locked`, the
  group's scope for its members, the person's own scope wins, unknown uses dropped, the narrowed view); R189
  (`--rust-hub`, a registered host with two providers: t-user limited to one model and the API sees only that model in
  `/api/check`, is refused another model on /v1 and a Work run without `work`, then allowed once it is switched on; the
  group scope and the own-wins rule; the stored shape; the host's config untouched).
- Not done: Unity's brain does not pick a shared provider yet (it uses the hub's own `claude` and the hosts' engines), so
  `unity` is stored, validated and checked by `scope_check(.., "unity", ..)` but has no call site until it does.
  JavaScript hub: no mirror (the Rust hub answers `/api/hosts/scope`).

## 5.10.0 — 2026-10-24

MINOR: **VibeRoller as the gateway** (board T-176; Jcode-Mods WORKPLAN 9b and 9c). MINOR rather than a patch or a
second part of 5.9.0 because it adds a hello capability, a new provider kind on the hub and a second event schema the
page reads (all additive, but new protocol surface); 5.9.0 is a different feature (the token ledger).
- **9b. HubEvent is the schema the page consumes** (`harness.rs` `HubEvent::into_wire`, `wire`, `HUB_SCHEMA`;
  `work.rs` `on_event`; `web/index.html` `hubView`, `handleEvent`). Every harness event the hub passes on (its own Claude
  Code or Jcode PGM run, an AI host's Work run) now leaves as the Claude-shaped alias it always was plus ONE added object
  `hub` `{ v:1, kind: init | system | assistant | tool_results | result, harness, session, … }` (assistant: `blocks` of
  `text` / `tool_use`, `usage`; tool_results: `results` of `{ id, content, error }`; result: `error`, `text`,
  `durationMs`). The page's Work renderer reads `hubView(ev)`: the `hub` object first, else the same view derived from the
  alias (an older hub or host sends no `hub`), and no longer reads the alias fields itself. Nothing a person sees
  changes; an older page ignores `hub` and renders the alias. Unit test (both harnesses give the same structure for the
  same run, alias untouched); R187 (static + the page's own `hubView` on sample events in both modes; with `--rust-hub`
  a Claude run and a Jcode PGM run of the same shape give the same HubEvent structure).
- **9c. Jcode PGM on the AI host, opt-in** (native host only). A provider in `ai-node.json` of kind `jcode` (or
  `"harness": "jcode"`) with `jcodeCommand`, `jcodeProvider`, `jcodeArgs`, plus `"allowWork": true`: the host announces the
  new hello capability **`work-jcode`** (`pgm-net-internal` `CAP_WORK_JCODE`, `caps_for`) and offers the provider; the hub
  lists a `jcode` provider of a host only when that cap was announced (`clean_providers`), shows it as kind `host-jcode`
  ("AI host · Jcode PGM"), refuses to build a job for one without the cap (`run_work`), and sends the Work job (the legacy
  host payload plus the optional `harness` and `stateModel`) only to the owner (Work runs on the host's own computer);
  `/v1` and Unity answers through it are refused (it runs Work). On the host `jcode_spec` (host/work.rs) starts
  `jcodepgm run --ndjson --no-update [-p] [-m] [--resume] <message>` in the person's worktree with a private jcode home per
  person at `<host folder>/jcode/<person>/jcode-home` (the team MCP servers as `mcp.json`, the system prompt as the prompt
  overlay, no auto-update / telemetry / auto-poke: the hub's own jcode harness code), maps its events with the same
  `JcodeHarness`, and sessions resume (`claudeSessionWhere` = the host). **Default off:** a host without such a provider,
  or without `allowWork`, says hello with exactly `relay update update-bin` as before and its Claude path is unchanged
  (Gee's host is untouched). An older hub drops the unknown kind; an older host never announces the cap. `/api/check`
  `aiNodes[].caps` (optional) shows what each host announced. The control app lists `provider.<id>.jcodeCommand` /
  `jcodeProvider`. Unit tests (the host's command, home, per-person homes; the hub's cap filter; the cap list); R188
  (`--rust-hub`, the native host with the fake jcodepgm: a host with the cap runs a Work turn through jcode on the host,
  resumes it, a failure ends the run, mcp.json and overlay in its private home; a host without allowWork is never listed
  or pickable and says the old caps).
- Not done: 9d (per-provider scopes for sharing) is left for the next increment; sharing a jcode host to others is
  refused for now (only the owner may run Work on a host's computer).

## 5.9.0 — 2026-10-24

MINOR: **the token library is in the hub** (board T-167; Jcode-Mods TOKENS.md §4). The hub now shows the cache hit
ratio for API / product answers too, not only for Work, and the Work system prompt is checked by the library's lint so
a volatile part can never creep back into the cached prefix.
- **Unity's answers in the same ledger** (`unity_brain.rs`): the local brain's answer notes Ollama's `prompt_eval_count`
  / `eval_count` (final chunk of each round, summed over the tool rounds, normalised by `ollama_usage`; no cache numbers,
  Ollama does not report its KV prefix cache) under kind `ollama`, and the Claude brain (`claude -p`) the `result`
  event's Anthropic usage through the library's `parse_usage` (cache read / written kept) under `claude-cli`; one note
  per answer, never per chunk, shown in `/api/usage` `answers.by`. R186 (--rust-hub). (`parse_usage` could learn the
  Ollama shape in pgm-libs.)
- **`pgm-context-internal` 5.15.1 mirrored** (was 5.15.0; `shape.rs` gained `ShaperState` / `SeenEntry` / `state()` /
  `restore()` / `with_handle_prefix`) into `native/crates/` (LAWS.md library law: pgm-libs holds the original, the
  consumer copies it; `src/` identical, tree-sitter feature optional and off). Workspace member, listed in `NAMES.md`
  with the mirrored version; `pgm-ai-internal` depends on it.
- **Answers outside Work through the ledger** (`openai.rs` `complete`): every provider kind (openai, host-openai,
  anthropic, host-claude, host-codex, the Claude Code login / cli) now keeps the provider's own usage object next to the
  OpenAI-style numbers callers get (those are unchanged), carries Anthropic's `cache_read_input_tokens` /
  `cache_creation_input_tokens` and OpenAI's `prompt_tokens_details.cached_tokens` (Codex's Responses
  `input_tokens_details`) through `pgm_context_internal::ledger` into one shape (input paid, output, cache read, cache
  written), and adds it per person and provider kind to usage.json (`answers`, `Usage::note_answer`).
- **`/api/usage`** gets an optional key `answers: { turns, input, output, cached, written, hit, by: { <kind>: … } }`
  (hit = cached / (input + cached + written)); present once the person has had an answer, every existing key as it was
  (older pages ignore it).
- **The Work system prompt through the lint** (`work.rs` `system_segments`, `render_prompt`, `lint_segments`): the prompt
  is built as segments (the person's lines Session, the laws Static) and joined to the same bytes as before (R181 holds);
  a unit test builds it for hub and project worktrees and asserts the library's lint finds nothing, and the first prompt
  a hub builds is linted once with any hit named (segment, pattern) in the hub log.
- Tests: ledger normalisation for each provider shape, the answers sum and its persistence, the prompt lint; R185 (a /v1
  answer through the fake OpenAI-compatible endpoint with `cached_tokens` shows in `/api/usage` `answers`).

## 5.8.0 — 2026-10-24

MINOR: **`vr-host` is one place for everything.** Sponge, on a Linux PC: a Downloads copy and the real host in
`~/.local/share/viberoller/ai-host` ran side by side, `vr-host` was not on the PATH, settings meant typing on/off, and the
Codex login and Ollama were invisible. Now: run `vr-host` and set up, configure, check, update and start at boot from
inside it; install puts it on the PATH and updates keep the setup complete by themselves.
- **On the PATH, Windows and Linux** (new `pgm-platform-internal::path`): `ensure_on_path` / `ensure_on_path_in` /
  `path_status` / `on_path`. Linux: a link `~/.local/bin/vr-host` to the installed program (a stale link is replaced, a
  file that is not ours never) and, when `~/.local/bin` is not on the PATH, ONE block marked
  `# added by VibeRoller AI Host (vr-host)` in `~/.profile` (and `~/.bash_profile` / `~/.zprofile` when they exist), never
  twice. Windows: the program's folder added to the USER Path (PowerShell `SetEnvironmentVariable`, case and trailing
  backslash insensitive; the machine Path is never touched). `vr-host path` does it by hand.
- **Setup follows updates** (`vr-host` install.rs `ensure_setup`): `vr-host host` from an installed folder completes the
  setup at every start (PATH, VERSION.txt, the previous version's file removed once no update is on trial, a boot entry
  that runs another copy is named); hosts update in place and restart through it, so a step added there reaches every
  machine at its next update. `install` also puts vr-host on the PATH and, with no boot mode set and a config present,
  sets the default (Linux user service, Windows sign-in) and starts the host. `VR_HOST_NO_BOOT=1` / `VR_HOST_NO_PATH=1`
  keep a run off systemd / the PATH (tests). Hidden `vr-host setup` runs the same by hand.
- **`vr-host doctor [--json]`**: config valid and private, which copy is this (download or installed, both versions), the
  boot entry points at the installed program, vr-host on the PATH, the hub (from the host's status file), each login
  (Claude / Codex, with the fix text), Ollama (asked at OLLAMA_HOST, models counted; the host's status file now carries
  `detected: { ollama, models }`), updates (running vs hub version). `control::fix` repairs lockdown, path, boot, install.
- **The terminal app** (`tui.rs`): a first-run setup wizard (hub, id, masked token, or paste an ai-node.json / its path);
  a dashboard with a download-copy banner, an Updates row (running / hub / automatic / last) and a Providers row with a
  login mark per provider and the Ollama found; keys for start, stop, restart, pause, update now (shows the result), providers,
  settings, doctor, boot, install, log, help. Providers: switches, edit label / models / allowed users, add an
  OpenAI-compatible endpoint, remove (twice), adopt the found Ollama. Settings: switches flip with Space, text opens a
  prefilled editor (the token never shown), a line explains the setting. Doctor: Enter repairs a FIX row. Log: End = newest.
  The terminal is handed back around sudo / administrator prompts.
- A download without an ai-node.json acts on an installed host that has one. README.txt and the page describe the above.
- R184 (Linux): install from a scratch download into a scratch HOME, the PATH link and the profile block once, doctor,
  path, setup.

## 5.7.2 — 2026-10-23

PATCH (hotfix): **the native AI host's update and install behave on a machine with two copies.** Found on Sponge's
Linux PC: the user service ran the installed host in `~/.local/share/viberoller/ai-host`, a second copy sat in the
Downloads folder, and the automatic update to 5.7.1 never came.
- **A control command reaches the host that runs** (`vr-host` main): `status`, `update`, `stop`, `log`, `set` … run
  from a copy that is not running (a download) act on the installed host that is (found the way `install` finds it) and
  say so. Before, `./vr-host update` in the Downloads folder asked a copy that was not running, and nothing happened.
- **A second copy waits instead of looping** (`vr-host run`): when a host already runs in the folder, the supervisor
  waits for it to end and takes over then, saying so once. Before, it ended, and systemd (`Restart=always`) started it
  again every 5 s with "already running" in the log each time.
- **An update in steady use** (`host/runner.rs`): an automatic update that has waited 30 minutes for 3 quiet minutes
  takes the next moment with nothing in flight. A host its owner works through all evening never got 3 quiet minutes,
  so it never updated. LAWS.md says so next to the 3-minute rule.
- **`vr-host install` updates the install that runs** first (then the first one found, then the standard folder).
- R183 (Linux): the waiting supervisor, the control commands from a download, the 30-minute cap.

## 5.7.1 — 2026-10-23

PATCH (hotfix): **the AI host picks up a local Ollama, says why a Codex login is missing, and the page shows ChatGPT /
Codex and local models.** Sponge: only Claude showed up anywhere; Ollama (already running, so `ollama serve` said the
port was taken) and the Codex login were not picked up.
- **Ollama found by itself** (native host, `host/runner.rs`): at every hello and once a minute the host asks
  `http://127.0.0.1:11434/api/tags` (or the address `OLLAMA_HOST` names; a listen address `0.0.0.0` is reached at
  127.0.0.1). When it answers, the host lends it as the engine `ollama` (Unity) if none is configured, and offers a
  private provider `ollama` (an OpenAI-compatible endpoint at `/v1`, the models Ollama lists) if no endpoint for it is
  configured. A change (Ollama started later, a model pulled) is told to the hub with a fresh hello when nothing is in
  flight. Off with `"autoDetect": { "ollama": false }`; what the person configured is never replaced.
- **Login check at hello** (`host/relay.rs` `login_problem`): a Claude or Codex login the host cannot read is named in
  its log with the path it looked at. For Codex that includes the keyring case: Codex can keep its login in the
  system keyring, which the host cannot read; `cli_auth_credentials_store = "file"` in `~/.codex/config.toml` and a
  new `codex login` fix it (or `codexHome` on the provider).
- **The page** (`web/index.html`): the Work model menu and Settings → AI source list ChatGPT / Codex and local models
  too, greyed out and marked "not for Work": Work needs a Claude (or Jcode PGM) harness. They are picked under
  Settings → API access, where the provider names now read "AI host · ChatGPT / Codex", "AI host · local model",
  "AI host · Claude" instead of "undefined".
- The JavaScript host (`bridge/ai-node.js`) is unchanged; it still lends Ollama only when `engines` / `providers` name it.
- R182 (native host): Ollama found and offered with no configuration, private to its owner, answering the API; a
  missing Codex login named in the log; the page's greyed-out entries.

## 5.7.0 — 2026-10-22

MINOR: **Jcode PGM as a Work harness** (the first step of Jcode-Mods `EXTENSIBILITY.md` §3 and `ARCHITECTURE.md`:
a second coding harness next to Claude Code, picked per provider).
- **A `jcode` provider** (Settings → AI providers, admins only): a `jcodepgm` binary on the hub (a path, or the name
  on PATH), optional extra args, an optional jcode home, the jcode provider profile to run with (`-p`), and the models
  it may be asked for (`-m`; empty = jcode's own default). `Work::harness_of` (pgm-ai) says which harness a provider
  runs: "claude" (host, host-claude, anthropic, claude-cli), "jcode", or none (an endpoint / ChatGPT login: API and
  Unity only). `/api/model` accepts either harness; the old "not Claude" refusal names both.
- **A run on it:** `jcodepgm run --ndjson --no-update [-p …] [-m …] [--resume …] <message>` in the person's worktree,
  with a **private jcode home per person** (`<profile>/jcode-home`; the provider may name one): the hub's three MCP
  servers (pc, board, team) written as its `mcp.json`, the hub's system prompt (laws included) as its
  `prompt-overlay.md`, `JCODE_RUNTIME_DIR` inside it, no auto-update, no auto-poke, no telemetry, the person's own
  Claude Code MCP config kept out (`JCODE_DISABLE_CLAUDE_MCP`). Forgejo and `fj` env as for Claude Code.
- **One event shape for the page:** jcode's NDJSON (`start`, `text_delta`, `tool_start / tool_input / tool_exec /
  tool_done`, `tokens`, `done`, `error`) is mapped onto the shape the page renders already (`system/init`,
  `assistant` text and tool_use blocks, `user` tool_result, `result` with `is_error`), every mapped event tagged
  `harness: "jcode"`; other jcode events arrive as `{ type: "jcode", event }`. Usage, context and shared Work sessions
  work unchanged.
- **Sessions follow their harness:** `sessionHarness` in work.json; a Jcode PGM session id is never handed to Claude
  Code (`--resume`) and vice versa; switching providers starts fresh.
- R180 (`--rust-hub` / `--rust-alone`; the JavaScript hub does not learn this): a fake `jcodepgm` (test/fake-jcode.js)
  proves the add / refuse rules, the command line, the home (MCP answers through it, the overlay is there), the event
  mapping, resume, a failed run, and that going back to Claude never resumes a jcode session.
- pgm-libs 5.7.0 carries the same `pgm-ai` (library law).
- **A cache-stable Work system prompt** (Jcode-Mods `TOKENS.md`): the latest worktree freshness check ("N min ago")
  used to sit inside `--append-system-prompt`, so every run invalidated the provider's prompt cache for the whole
  system block. The worktree law stays in the prompt (the same bytes every run); the check result now travels at the
  end of each message (`fresh_note`). R181 proves the prompt carries no relative time or timestamp (the fake Claude
  reports `sysvolatile` / `syslaw`).
- **The session's prompt-cache ledger** (TOKENS.md): every `assistant` event's usage is summed per session (paid
  input, cache reads, cache writes, turns); `/api/usage` returns it as `context.cache` with the hit ratio, and the
  context meter shows "cache NN%" with the numbers in its title. R-usage checks the sums.
- **A proper `Harness` trait** (pgm-ai `harness.rs`, Jcode-Mods WORKPLAN 9a): `kind`, `command(&RunContext) ->
  CommandSpec` (program, args, env, cwd, stdin), `map_line(&str) -> Vec<HubEvent>`, `session_resume_args`, `banner`,
  `ended`; `ClaudeHarness` (stream-json passes through unchanged) and `JcodeHarness` (wraps the existing `Mapper`);
  one `HubEvent` enum (init, system, assistant, user, result, unknown, raw) in the page's shape. `Work::run` no longer
  branches on the harness: it builds a `RunContext`, asks the harness for the command and feeds each stdout line
  through `map_line`. A refactor only: no behaviour change, the page receives the same events; 6 unit tests.

## 5.6.1 — 2026-10-22

PATCH: **the library law** (LAWS.md). Sponge: code that two projects need is written once, in a library (pgm-libs and
what grows next to it: the Jcode PGM plugin SDK and host, the harness interface), and used from there; look for an
existing crate before writing, extend it rather than copy; copying a function between projects is the signal to move it
into the library. A library change follows the product release checklist (bump, lock, `--locked` build, tag, bump the
users). No code change.

## 5.6.0 — 2026-10-22

MINOR: **the full-Rust hub, step 6 (FR6): the Rust hub stands alone.** With the honest meter (R179 probes every
`/api/` path with the method the JavaScript hub expects) only `/api/logout` and `/api/admin/set-admin` were still
answered by the JavaScript hub; both are the Rust hub's now (`modules/mod.rs`, `modules/admin.rs`).
- **Alone mode:** `vr-hub --alone` (no `--back`): no JavaScript hub behind it; what it has no module for is 404 at
  once, never waited for. Config `"rustHub": { "alone": true }`: `run.js` then never starts `server.js` and starts a
  failing Rust hub again instead of handing the port to JavaScript; `vr-run --alone` (or that config) does the same
  and falls back to the previous good Rust build instead of the JavaScript hub. `/__vr-front` says `alone`.
- **The suite's third mode:** `node bridge/test/regress.js --rust-alone` runs every check against the Rust hub alone
  (R166 expects no JavaScript hub). The normal and `--rust-hub` modes stay until the JavaScript hub is deleted.
- **vr-run, the first swap's last net:** while `bridge/server.js` exists and every kept Rust build failed, the
  JavaScript hub takes the port alone (as run.js did), said in the chat; the newest build is tried again later.
  R177 proves it. With `alone`, or once server.js is gone, there is no such net: the previous good build is the net.
- The server stays on `run.js` + the JavaScript hub behind until the swap is made by hand (see plans/full-rust-hub.md
  § the swap): the swap is one config line (`rustHub.alone`), one service line (`vr-run`) and one restart at a quiet
  moment. bridge/run.js 1.6.0.

## 5.5.0 — 2026-10-22

MINOR: **the full-Rust hub, steps 2–5 (FR2–FR5 of plans/full-rust-hub.md): kept builds, a trial before the swap, a
Rust supervisor, bad data moved aside.** The JavaScript hub still runs behind the Rust one (FR6 retires it).
- **FR3 kept builds** (`native/keep-builds.sh`, `native/use-build.sh`; `build.sh` stages each build under
  `native/dist/<target>/<commit>/` and puts it in service through use-build.sh, which copies its files to
  `dist/<target>/` itself — the layout run.js, the Downloads and the hosts' updates read never changed — writes
  `current` and keeps the current build + the 2 newest good ones). The auto-deploy records a verified version's
  build in `dist/<target>/good` and, on a rollback, puts the last good build back in service with the checkout
  (before this a rollback kept running the new binary).
- **FR5 trial before the swap** (`deploy/trial.sh <vr-hub> <checkout>`): the staged build runs on a side port
  against a private copy of the settings, data and page; it must answer `/api/status` with the checkout's version,
  `/` 200 and `/api/version` 401 within 30 s. The auto-deploy stages (`VR_STAGE_ONLY=1`), tries, then puts the build
  in service and asks for the restart; a failed trial keeps the old build and says so in the team chat
  (`bridge/.announce/`). A build that cannot start never reaches anyone.
- **FR4 vr-run** (`native/crates/vr-run`, Windows + Linux): the supervisor in Rust. Runs the hub from the kept
  builds (`current`), the JavaScript hub behind it while `bridge/server.js` exists; health-checks `/api/status`
  every 10 s (3 misses = hung or dead → killed); a build that crashes 3 times within a minute or fails its health
  checks gives way to the previous good build (`bridge/.fell-back`, posted to the chat), the newest is tried again
  after 10 minutes, then hourly; exit 75 = restart on new code; Ctrl-C / SIGTERM stop it. `bridge/start.sh` runs it
  when it is built; the server's service still runs run.js until it is switched by hand (one line in
  deploy/viberoller-hub.service), so nothing changes there by itself.
- **FR2 bad data** (pgm-libs 5.6.0): a data file that is there but is not JSON is moved aside as
  `<file>.bad-<yyyymmdd-hhmmss>` (kept, never overwritten by the next save), the hub starts with defaults for that
  part and says so in the team chat (pgm-core `notices`). The chat's notice loop also posts `.fell-back` and
  `.announce/*.txt` (every 10 s).
- Suite: R175, R176, R177, R178 pass and are plain checks now; R179 (FR6) probes every `/api/` path the JavaScript
  hub names and lists the ones it still answers.

## 5.4.1 — 2026-10-22

PATCH: `bridge/unity.json` (the Rust hub's copy of Unity's state, data) is gitignored. It was untracked in the live
checkout, which made `worktree.js live` refuse ("main has uncommitted changes") until it was excluded by hand.

## 5.4.0 — 2026-10-22

MINOR: **the full-Rust hub, step 1 (FR1): a bad request never takes the Rust hub down.** Spec: team note
plans/full-rust-hub.md (board T-151 … T-157).
- `native/Cargo.toml`: the release build unwinds on panic instead of aborting. A panic inside one request answers that
  request 500 (`That request failed inside the hub; it was logged.`) and is logged with its method and path
  (`front.rs guarded`); the hub, its other connections and its pid go on. Before this any panic killed the whole hub
  and only the JavaScript hub taking the port kept the site up.
- Every std Mutex lock in the crates (690, both trees) recovers from a poisoning: `lock().unwrap()` →
  `unwrap_or_else(|e| e.into_inner())`. A lock held during a panic keeps working afterwards.
- Background loops (the Forgejo poll, the files sweep, the AI-hosts push, the notes watch) are started again after a
  panic, with a log line, never silently gone (`modules::forever`).
- Every `/api/` answer says who answered: `x-vr-by: rust` or `node` (FR6's progress meter).
- Test hook `GET /__vr-test/panic[?lock=gateway]`, only with `VR_TEST_HOOKS=1` in the environment (the regression
  runner's); 404 otherwise.
- Suite: `spec()` checks, which print `SPEC … not built yet` and never block a release (`--spec-strict` makes them
  fail): R174 FR1 (passes now), R175 FR2, R176 FR3, R177 FR4, R178 FR5, R179 FR6 (each names today's gap).
  The summary line counts them as "spec pending".

## 5.3.1 — 2026-10-22

PATCH: **"VibeRoller 4.1.0 is ready" on 5.x** (Sponge). The page compares the build every answer names (X-VR-Version)
with the one `/api/check` named. Since the Rust hub answers `/api/check` itself, those were two programs' builds,
each read when that program started: the Rust hub's, and the JavaScript hub's behind it on every answer it passes
on. When the two started apart (one restarted alone after a crash, or an older JavaScript hub kept running behind
a newer Rust hub), every page offered an update to the other build, reloaded onto it, and stayed put with that build
in its address. Now the Rust hub puts its own build on every `/api/` answer it passes on, so a page only ever sees
one; a JavaScript hub naming another build is logged once (a restart brings the two together). The page also drops
`?v=` from its address once loaded (it only busts the cache while reloading). Suite: R173. web/index.html 1.14.3.

## 5.3.0 — 2026-10-22

MINOR: Forgejo, fully, from a Work run: **`fj` (the Forgejo CLI) signed in as you**, and Forgejo's API through
`worktree.js`.
- `bridge/fj.js` (new) + `pgm-ai-internal` `fj.rs`: fj keeps its logins in one keys file per operating-system account,
  so on a shared machine everyone's runs would be one login. Every run now gets the person's own: a folder of theirs
  with that file (their token from Settings → My Forgejo, owner-only) and an `fj` wrapper first on the PATH that points
  fj at it (XDG_DATA_HOME / APPDATA for the fj process alone). The hub does it for runs here (under their profile),
  a host for the runs it takes (`bridge/.fj/<account>`, gitignored); the JavaScript and Rust hub / host all the same.
  No fj on the machine or no token: nothing is made, as before. Hosts that have not updated: fj unauthenticated, as
  before (nothing else changes; the token already travelled in the run's environment).
- `worktree.js`: `repos [words]` (the Forgejo repos you can see, private ones too), `repo-create <owner/name>`
  (`--private`, `--description`), `publish <owner/name> --project <name>` (the repo made when missing, a GitHub
  origin kept as `upstream`, origin = Forgejo, every branch + tag pushed, a `develop` made), `tag <name> [message]`
  (a tag on Forgejo at the project's integration branch, fetched here). As you, through your token: a run's allowed
  command, so Claude never needs an approval for it.
- `deploy/setup-server.sh` installs the pre-built forgejo-cli binary under tools/bin (building it needs OpenSSL
  headers, root-only); the run's system prompt and LAWS.md say what a run has.
- Suite: R172 (the wrapper, the keys file, owner-only, nobody else's, gone on disconnect; the static checks).
  bridge/fj.js 1.0.0, bridge/server.js 4.2.0, bridge/ai-node.js 3.4.0, bridge/worktree.js 2.3.0.

## 5.2.3 — 2026-10-22

PATCH: Admin → accounts has **Make admin / Remove admin** (`POST /api/admin/set-admin {username, admin}`), so the
founders (Gee, Sponge, Mills) are all admins without editing files. Nobody can remove their own admin, so there is
always one left. A profile's flag goes into its `config.json`. The default account's flag goes into
`config.local.json` (its permissions kept), and the Rust hub now reads it there too (pgm-identity `admin_in` /
`accounts`, mirrored to pgm-libs). `bridge/common.js` no longer lets the default account's `admin` reach the profiles.
Suite: R171. bridge/common.js 1.2.1, bridge/server.js 4.1.2, web/index.html 1.14.2.

## 5.2.2 — 2026-10-22

PATCH: `native/build-products.sh` also builds the products' Linux desktop apps (a tar.gz each) when the WebKitGTK
sysroot is there (`native/tauri-env.sh setup`, user space, no root; it is there on the server now, so VibeRoller's own
Linux desktop app is built and offered by the Downloads too), and attaches both the Windows and the Linux app to the
product's release on Forgejo.

## 5.2.1 — 2026-10-22

PATCH: the libraries' copy here is brought level with pgm-libs 5.4.0 (the products' needs; nothing the hub uses
changed): pgm-hcom-internal gets `profile` (profiles, prefs, pictures), the everyone-server's name from the config
(`homeServerName`, default "VibeRoller"), a "Tasks" permission category (VIEW_TASKS, MANAGE_TASKS; not given to
@everyone) and `Guilds::task_access`; pgm-collab-internal gets `Board::ensure_board` / `board_of`. The hub's own
behaviour is unchanged: the same servers, roles, boards and routes.
- The menu links to the products served here (`web/index.html` 1.14.1: "Also here: PGM Prod Suit · ShaDow Chat ·
  Hyper Prod Man"), on the hub's own page only.
- The desktop app takes its name from the build (`VR_APP_NAME`: the window title, the taskbar count, the tray), so
  the same app is each product's (native/crates/vr-desktop). `native/build-products.sh` builds the products' Windows
  apps (the product's address, name and identity built in) and attaches them to the product's release on Forgejo;
  `native/zip.js` zips them (this server has no zip program).

## 5.2.0 — 2026-10-22

**MINOR: PGM Gateway serves its products on this site** (board T-147 / T-150). A product registered with its port is
reachable at `/p/<id>/` (PGM Prod Suit: `/p/prodsuit/`) through the hub, so it needs no server set-up of its own
(no DNS, certificate or nginx change) and no change on any host. A subdomain of its own can come later; a product's
page works under both.
- The hub passes `/p/<id>/…` to the product on 127.0.0.1:port (pgm-net-internal `Backend::plain`, `proxy_to`):
  streamed, with the caller's address as nginx saw it, `X-Forwarded-Prefix`, and never anything a caller sent as
  `x-vr-*`, `x-pgm-*` or a forwarded address. `/p/<id>` redirects to `/p/<id>/`; a product's `/internal/` and `/__…`
  are never reachable this way; an unknown product, one without a port, or one that is down answers 404 / 503 for
  that path only. Nothing of the hub's own routes moved.
- Admin → PGM Gateway products takes the port and shows where each product is served (`web/index.html` 1.14.0).
- **The page is also the products' page** (`web/index.html` 1.14.0, `web/app.js` 1.1.2; the pgm-libs web kit): a
  product's server fills `__MILLS_PRODUCT__` (its id, name, base path, screens) and the same page shows that product:
  its name, only its screens on the menu, no Downloads / Connections, and everything it keeps in the browser (session,
  chat keys, settings, device id) under the product's own name, so on the shared site it never touches VibeRoller's.
  The hub fills nothing in and the page is VibeRoller's as before.
- Regression R170 (with `--rust-hub`) also runs a stand-in product behind `/p/`: the redirect, GET / POST with the
  path and body as sent, the forwarded headers, forged headers dropped, `/internal/` and `/__front/` closed, unknown /
  portless / down products.

## 5.1.1 — 2026-10-22

PATCH: what VibeRoller needs for the first PGM product (PGM Prod Suit, its own repository UnityAILab/pgm-prodsuit;
board T-147, plan: team note plans/pgm-products.md).
- **Admin → PGM Gateway products** (`web/index.html` 1.13.4): add a product (id, name, AI on or off), give it a new
  secret, remove it. It shows how many people each one linked and the file its secret is in; never the secret. The
  box shows only when the Rust hub is in front (the gateway is its own).
- **The board is shared with the products** (`web/board.js` 1.0.2, also the pgm-libs web kit 5.1.1): a page may set
  `window.BOARD_OPTS = { ai: false, product }` before loading it. Then there are no Claude buttons, the product's name
  shows in reminders, and it works on a page without Work. VibeRoller sets nothing and nothing changes here.
- The libraries' own repository: UnityAILab/pgm-libs (tags v5.1.0, v5.1.1), noted in native/crates/NAMES.md.
- Regression R170 also checks the products box and the board's options [static].

## 5.1.0 — 2026-10-22

**MINOR: the hub is also PGM Gateway** (board T-145, plan: team note plans/pgm-products.md). This is the first step
towards separate products (PGM Prod Suit, ShaDow Chat, Hyper Prod Man), each its own program with its own data and
accounts. The gateway gives them what only it has. Nothing changes for VibeRoller, its pages or any AI host: the host
protocol, its address and every route stay the same.

- **Products:** an admin registers one (`/api/admin/gateway/products`: list, add or renew its secret, remove). The
  secret is kept only in owner-only files (`bridge/gateway/products.json`, and `bridge/gateway/<id>.secret` for the
  product's program on this machine); no answer ever shows it.
- **The product link** (pgm-net-internal `product`): every request a product makes is signed with its secret (method,
  path, time, a one-time nonce, the person, the body). The gateway takes it only from this machine, never through a
  proxy, at most a minute old, never twice. `/internal/` stays closed from outside (nginx).
- **Sign in with your VibeRoller login:** `identity/verify` checks a VibeRoller username and password for the product
  (pgm-identity-internal `verify_password`: no session, no device lock, the same sign-in limits) and links that person
  to that product. A product acts only for people it linked.
- **AI for linked people:** `ai/providers` and `/internal/gateway/v1/*` (the same OpenAI- / Anthropic-compatible API
  as `/v1`, pgm-ai-internal `v1_as`) run as that VibeRoller account, so every host share applies with nothing changed
  on hosts. Only for products registered with AI on.
- The gateway's data is gitignored, in the deploy snapshot and in the data pack (`bridge/handoff.js` 1.2.4,
  deploy/pack-data, deploy/autodeploy.sh).
- Regression R170 (with `--rust-hub`): registering, signing, refusals (unsigned, replayed, moved, proxied, too old,
  wrong secret, not linked, not admin, renewed, removed), the sign-in limits, AI as the linked person.

## 5.0.0 — 2026-10-22

**MAJOR: the Rust code is rearranged into reusable libraries** (board T-136 … T-144, plan: team note
plans/pgm-libraries.md). Nothing behaves differently: no route, field, header, host-protocol message or data file
changed, and every regression check passes as before (normal and `--rust-hub`). The libraries know nothing about
VibeRoller's hub, so any other project can use them. Names: native/crates/NAMES.md.

### The libraries
- **pgm-core-internal** (PGM_Core_Internal, PsyGraphMediaCoreInternal): errors, base64, time (ISO exactly as
  JavaScript), SHA-256 / HMAC / AES-GCM / HKDF / ids, JSON files written atomically (and privately), file protection
  (Linux mode 600, Windows ACL), text helpers. The hub's five copies of the JSON / time helpers are now this one.
- **pgm-platform-internal** (PGM_Platform_Internal): starting programs the same way on Windows and Linux, standard
  folders, the Windows service and systemd units, start at boot, elevation.
- **pgm-net-internal** (PGM_Net_Internal): the HTTP server kit the hub's front runs on (requests, answers, CORS,
  hardening, the reverse proxy to the JavaScript hub), HTTP clients, long polls, the encrypted host link.
- **pgm-identity-internal** (PGM_Identity_Internal): accounts, passwords, sessions, device locks, sign-in limits,
  admins. The hub keeps only its own sign-in answer.
- **pgm-collab-internal** (PGM_Collab_Internal): the board, notes, projects / worktrees, Forgejo.
- **pgm-dist-internal** (PGM_Dist_Internal): signed releases, self-update, zips, version stamps.
- **pgm-hcom-internal** (PGM_HCom_Internal, PsyGraphMediaHumanCommunicationInternal): the chat and its end-to-end
  encryption, servers / channels / roles / moderation, calls, attachments, the Files library. What it needs from the
  hub is one trait (`ChatHost`).
- **pgm-ai-internal** (PGM_AI_Internal, PsyGraphMediaAIInternal): AI hosts, providers and the `/v1` APIs, Work runs,
  usage, Unity, the AI host program's job loop and the desktop's local API proxy. What it needs from the hub is one
  trait (`AiHub`).

### The programs
- vr-hub, vr-host and vr-desktop are thin around the libraries; vr-core only re-exports, so every older path works.
- The host link, its messages and its caps are unchanged: hosts that have not updated keep connecting and answering,
  and an updated host works with an older hub.
- How to use a library in another project: each crate's README.md and native/crates/NAMES.md.

## 4.1.4 — 2026-10-22

### Fixed (what Sponge ran into on the portal)
- **A Work reply survives a reload.** A reply's progress only came over the answer to the message that started it.
  After a reload the page could not see the reply at all until it was over. Opening a past session said "Claude is
  working, stop it first". Worse, the page sent the next queued message at once; the hub refused it because a reply
  was still going, and that message was lost.
  - Now the Rust hub keeps what a running reply has sent (`GET /api/work/attach`). The page saves, with the
    conversation, how far into the reply it has shown it.
  - After a reload, opening Work shows the reply live from exactly there, to its end, and only then sends what is
    queued. A PC tool request goes out again only while it still waits for an answer, so it never runs twice.
  - A reply whose stream breaks off (the network, a proxy) is picked up the same way.
  - A reply that just ended is still there for 5 minutes, so a reload right at the end sees how it ended.
  - The message when opening a past session during a reply now says what is going on.
- **No reload in front of you.** A new version is offered in a small bar ("VibeRoller X is ready. Reload now /
  Later"). The page takes it by itself only when its tab is in the background, and still never during a reply, a call
  or unsaved work.
- **Never a black page.** When opening the page fails, or takes over 20 s, and no screen is showing, the sign-in form
  comes back and says what went wrong (the session is kept). Before, an error after the sign-in form was hidden could
  leave just the background (seen after a hard refresh).
- **The GitHub Pages copy is retired:** opened there, the page goes to the hub (portal.unityailab.com).

### Tests
- R169 (joining a reply after a reload, `--rust-hub`; static checks for the update bar, the black-page guard and the
  Pages redirect).

## 4.1.3 — 2026-10-22

### Fixed: a page that reloads itself over and over
- **The page's self-update can no longer loop.** A signed-in page reloads onto a new build when a hub answer names
  another build than the one it loaded (X-VR-Version). After 4.1.1 went live, a Chrome tab kept reloading. Now the tab
  remembers the build it just reloaded for. If a hub answer still names that build within 10 minutes of the reload,
  and the page itself has another one, the page stays where it is: it says so once in the chat (both builds and the
  request) and writes the same to the browser console, so the cause can be found.

## 4.1.2 — 2026-10-21

### Fixed: the auto-deploy stopped deploying
- **The Rust hub's own data files are gitignored now** (`bridge/front-sessions.json`, `device-locks.json`,
  `api-keys.json`, `work.json`; also the auto-deploy's `bridge/.rolled-back` note). Without that, the live checkout
  looked as if it had uncommitted changes as soon as the Rust hub first ran there (4.1.0, 07:17), and the auto-deploy
  refused every deploy after it ("live checkout has uncommitted changes"). That is why 4.1.1 did not come up.
  (On the server, those four names were listed in the live checkout's own `.git/info/exclude` once, by hand, to let
  this version through.)

## 4.1.1 — 2026-10-21

### Fixed (found by Gee's Windows check, board T-133)
- **One account, several devices.** The device lock allowed exactly one device, and the app and the browser on one PC
  are two devices (the app's window keeps its own storage). Now an admin's **"Allow one more device"** (Admin →
  accounts) lets the next sign-in from a new device join the account's devices (up to 5). The devices it has keep
  working, and any further new device is refused again until an admin allows it. "Reset lock" still clears all of them.
  The account list says how many devices an account has and whether one more is allowed. Existing locks keep their
  device (`device-locks.json` gets an optional `devices` list and `allowNext`; the JavaScript fallback the same in
  state.json). The refusal now says to ask for one more device.
- **A hard reload no longer signs you out or leaves a blank page.** The page started before its last scripts had
  loaded (on a hard reload they come over the network), and any error while opening signed you out, which could then
  fail too and hide everything. It now starts once every script is there. A session ends only when the hub says it is
  over (401); any other failure keeps you signed in and shows what went wrong.
- **Old shortcuts go:** installing the app (`vr-desktop --install`) or the native AI host (`vr-host install`) on
  Windows removes the earlier JavaScript host's separate "Start / Stop VibeRoller AI Host" shortcuts from the Desktop
  and the Start menu.
- **The new Rust hub really runs after a deploy.** The auto-deploy builds the native programs after the deploy is
  verified, and nothing restarted the hub after that, so a deploy ran the new JavaScript with the previous `vr-hub`
  until some later restart. A finished native build now asks the hub for a graceful restart (`bridge/.restart`: it
  waits until nobody is busy, nobody is signed out).

### Tests
- R168 (several devices: admins only, the next new device joins, the first keeps working, a further one is refused);
  R6 follows the new message.

## 4.1.0 — 2026-10-21

### Security: only Gee works on Gee's computer (Sponge's decisions on the T-135 assessment)
- **An AI host's computer is only for its owner.** PC tools reach a host only when the hub registered it to that
  person (Settings → My AI hosts, or "Run on this PC" in the native app), never for the name a host says it belongs to
  in its hello (an older config-listed host could name anyone). PC tools elsewhere are unchanged: Work on the server,
  the native app working on your own computer, the browser's open folder.
- **An older AI host (no relay) would run a whole Work run on its own computer:** that is now refused for anyone but its
  owner, with a message saying why (its AI through the API is unchanged: a sandboxed answer, no tools). A current host
  only lends its AI; the run happens on the server.
- **A custom endpoint (`openai`) or a Claude config folder on the hub's machine (`claude-cli`)** can be added only by an
  admin signed in on an AI host of their own (online then), and counts only while its owner is an admin. An Anthropic
  API key works for everyone, as before.
- Both hubs (the JavaScript fallback too).

### Tests
- R112 (providers: the admin with a host of theirs makes them; no host / not an admin → refused), R152 (Work on an
  older host's computer → refused for others).

## 4.0.0 — 2026-10-21

**MAJOR: the Rust hub is the hub** (board T-134, item 4). Every request is answered by `vr-hub` now; the JavaScript
hub (`bridge/server.js`) answers nothing while it runs and stays behind it only as the **fallback**: `run.js` starts it
alone when there is no `vr-hub` binary, when the Rust hub keeps failing, or with config `rustHub: false`. The pieces
that changed on purpose, and stop working the old way:

### Changed: the last routes and restarts move to the Rust hub
- **`/api/status` and `/api/version`** are answered by the Rust hub. From this machine `/api/status` names the Rust
  hub's own process (`pid`), whether anyone's AI is busy (Work, the API, Unity, Unity in the chat), `supervised`,
  version and commit; from outside (the tunnel, or nginx with `behindProxy`) still only `{ ok, hub }`.
- **Restarts are the Rust hub's.** It watches `bridge/.restart` (`node bridge/restart.js`, the admin's restart): as
  soon as nobody is busy it ends with 75, and `run.js` starts **both** hubs again on the new code (the JavaScript one
  first, then the Rust one, which reads the new module list). Before, only the JavaScript hub restarted, so a new
  `vr-hub` build waited for a full stop. Behind the Rust hub the JavaScript hub no longer acts on the flag.

### Changed: Downloads are the Rust hub's, native only, and need an account
- **The Download panel hands out only the native programs:** the VibeRoller app and the native AI host (Windows +
  Linux, with your own host's config when asked). The earlier script packages are gone: the browser launcher
  (`bridge/desktop/`) and the Node.js AI host zip. `bridge/downloads.js` is removed; the JavaScript hub on its own says
  downloads come from the Rust hub (503).
- **Nothing is public any more.** `/api/pub/versions`, `/api/pub/native[/file]` and `/api/pub/*.zip` answer 410 to
  everyone (signed in or not) with what to do instead; the list, the zips and the app's release need a session (401
  without one).
- **The desktop app updates itself with an account:** the hub's page hands the app its session when you sign in
  (`set_session`, new and allowed for the hub's page) and clears it when you sign out. The app keeps it in its private
  `desktop.json`, sends it only to its own hub (changing the hub address drops it), asks the new
  `/api/native?app=vr-desktop&target=` with it, and its background update waits until someone is signed in. Against a
  hub before 4.0.0 it still uses the old public route. **An app installed before 4.0.0 cannot update itself from a
  4.0.0 hub** (it only knows the public route): download it once more from the Download panel.
- AI hosts are unchanged: they update over their own authenticated link (`/node/update*`).
- The Download panel says so when nothing is built on the hub yet.

### Changed: Unity in the chat queues like an agent, one conversation at a time
- **Every call is answered in its own conversation's turn.** Before, a call that came while she was busy took the one
  waiting slot (a second call replaced the first, so one was never answered), and her next turn read **every** unseen
  call across all conversations and answered them all in one place, so a private message to her could be answered in a
  channel or to someone else.
- Now, like a standard agent's message queue: calls that come while she is busy wait in order; more calls in a
  conversation that is already waiting merge into that conversation's next turn; each turn sees only its own
  conversation's messages (# Everyone, one channel / group, or one person's private messages). What she has answered is
  kept per message in `Chat/agent-seen.json` (`lastSeq` + `handled`; an older file is read as before).
- **On a Claude brain each conversation has its own session** (`Chat/agent-state.json` `threads`; # Everyone keeps
  `sessionId`), so nothing said in one conversation is remembered in another. Sign-in greetings go to # Everyone's turn
  only.
- No per-person quotas (decided 2026-10-21).

### Tests
- R142 (the Download panel), R143 (a host's config, now from `/api/hosts/config`), R155 (updates need an account; it
  replaces the script packages' installer checks) and R167 (the native downloads, `--rust-hub` only) follow.

## 3.25.0 — 2026-10-21

### Changed: Downloads and new projects in Rust behind the Rust hub (board T-134, toward 4.0.0)
- **The Download panel** (`modules/downloads.rs`): the same packages, READMEs, zip files and VERSION.txt fingerprints:
  - the native app and the native AI host (with your own host's config), and the earlier script packages
  - the public versions, native releases and Desktop packages
- **Starting or pulling in a project** (Work's header) is answered here; it runs `bridge/worktree.js new / clone` as
  that person, with their Forgejo token.
- The JavaScript hub now answers only `/api/status` and `/api/version`; it stays behind the Rust hub as the fallback.

### Security (board T-135, the assessment's findings in the Rust hub)
- **The hub can no longer be crashed by an AI host's answer.** A status code outside 100–599, or a header that is not
  valid HTTP, made building the answer fail, which aborted the whole process. Such status codes now become 502 and
  such headers are dropped.
- **Unity's engines come only from a host in the hub's config or one owned by a hub admin**, unless config
  `assistant.node` names one. Before, any person's host that announced an engine could receive everyone's Unity
  prompts, voice and pictures.
- **A Work run's tools (and Unity's Claude brain's) answer only as its own person.** The MCP key is now per account
  (an HMAC of the hub's secret and the account), so a run that names another account in `x-mills-account` is
  refused.
- **`team_say` follows the person's own posting rules:** timeouts, permissions, the new-member wait, slowmode.
- Read receipts and typing only for conversations that exist; nothing made up is kept.
- **Unity's `read_page`** connects to exactly the address it checked (no DNS rebinding) and reads at most 2 MB within
  20 s.
- **Calls to an AI provider's endpoint follow no redirects.**
- **The page server** refuses paths with a drive letter or a stream name: on Windows, `C:…` would name a path outside
  `web/`.
- **A linked Linux account's `~/uploaded_files`** is used only when it is a real folder in that home, not a link;
  otherwise uploads go to the hub's own area for them. A link could have pointed at the hub's own data.
- A person owns at most 100 group conversations.

## 3.24.0 — 2026-10-21

## 3.24.0 — 2026-10-21

### Changed: the page, profiles and the admin's accounts in Rust behind the Rust hub (board T-134, toward 4.0.0)
- **The page itself** (`modules/site.rs`): web/ as files, and index.html with this hub's values filled in, every script
  and stylesheet asked for under this build's name, and its CSP pinned to the sha256 of its own inline scripts.
  `/api/check` is answered here, and every API answer names the build (X-VR-Version).
- **Profiles, prefs and pictures** (`modules/profile.rs`): the same rules and the same places (`state.json`
  "profile" / "prefs", `Avatars/`).
- **The admin's accounts** (`modules/admin.rs`): the list, making an account with its first password, deleting one
  (moved to `profiles-deleted/`), Stop, and asking for a restart. **My Forgejo** (connect / disconnect) is here too.
- **Still in the JavaScript hub:** `/api/status` and `/api/version`, the Download panel, and adding a project. It
  re-reads the accounts when the Rust hub makes or deletes one.

## 3.23.0 — 2026-10-21

### Changed: Unity in Rust behind the Rust hub (board T-134, toward 4.0.0)
- **Unity's section** (`native/crates/vr-hub/src/modules/unity*.rs`) runs in the Rust hub:
  - her local brain (Ollama with native tool calls, through the AI host that lends her engines or here), or a Claude
    brain (`claude -p` with her tools through `bridge/assistant-tools-mcp.js`, with this hub's own secret)
  - every tool: time, place, weather, news, web search, public pages only, YouTube, pictures (make / edit / inpaint),
    the calculator, tasks, calendar, reminders, memory, knowledge, and the PC / code tools done by the person's browser
  - yes / no for destructive tools, voice and speech, uploads, and the reminders' notices
- **The same files:** `<profile>/assistant.json` and `Images/`. Her brain choice and Claude session, and the admin's
  PC / code switches, move to `<profile>/unity.json` (taken over from `state.json`); the admin's switches are answered
  here too.
- **The team chat's Unity** runs in the Rust hub as well: called by @<her name> or a private message, on her local
  brain or a Claude model. She greets people at sign-in, with their local time, weather and news.
- The JavaScript hub's Unity starts no engines and fires no reminders while the Rust hub runs her.

## 3.22.0 — 2026-10-21

### Changed: the Rust hub is on by default (board T-134, item 3)
- `bridge/run.js` puts the Rust hub (vr-hub) in front whenever its binary is there; every module passes the whole suite
  through it. Config `"rustHub": false` (or `{ "enabled": false }`) runs the JavaScript hub alone. Without the binary,
  or when it keeps failing, the JavaScript hub runs alone by itself, as before.
- The suite's normal run sets `rustHub: false`; `--rust-hub` runs it through the Rust hub.

### Fixed: the native programs on Windows (board T-133, what the server can check)
- **The desktop app starts on a clean Windows.** `vr-desktop.exe` loads `WebView2Loader.dll` from its own folder (the
  windows-gnu build cannot link it in). The DLL now ships with it: `native/dist`, the native app download, and
  `vr-desktop --install` all include it. Without it, the app stopped with "WebView2Loader.dll was not found".
- **The host config is private on Windows too.** `vr_core::settings::private` locks a file's ACL on Windows when
  someone else could read it: the person, SYSTEM and Administrators only, named by their well-known ids. Before, this
  only happened on Linux. The native host now locks `ai-node.json` by itself, as it does on Linux, and `vr-host
  lockdown` works the same way on Windows in any language. This matters for an install in `C:\VibeRollerAIHost`,
  which every user can read.
- **The AI host service:**
  - Reinstalling it waits for the old one to stop and to be gone before making it again. A host finishing its work
    took longer than the fixed 2 s wait, and the new service failed with "marked for deletion" (1072).
  - Its access list is set without an audit part, which an elevated prompt cannot set; that would refuse the whole
    change and leave non-admins unable to start or stop the service.
- Checked on the server: the Windows programs load only Windows' own DLLs and the UCRT (no MinGW runtime);
  `vr-desktop.exe` and `vr-hostw.exe` are window programs and `vr-host.exe` / `vr-hub.exe` console ones. The
  hands-on list for a Windows PC is the team note `how-to/windows-verification.md`.

## 3.21.0 — 2026-10-21

### Changed: the chat in Rust behind rustHub (board T-131, the last of its modules)
- **vr-hub's chat module** (`native/crates/vr-hub/src/modules/chat.rs`, `guilds.rs`, `perms.rs`) runs the chat itself:
  - messages: send, edit, delete, voice clips, attachments, end-to-end encrypted as before (ciphertext only; each
    reader gets only their own key slot)
  - keys, receipts, typing, presence, and the room's long poll
  - servers, channels and groups, with Discord-style roles, permissions, invites, moderation, the audit log and pins
  - calls (the encrypted set-up relay; who is in which call)
  - the admin's "clear the chat"
  - the team tools of Work runs
- **Unity's side**: her key stays in `Chat/agent-key.json`. The Rust hub opens what she is sent, sees when she is
  called, and posts what she answers. Her brain stays in the JavaScript hub, which hears she was called and reads what
  she was sent through `/__front/chat/*`. What she has read is kept in `Chat/agent-seen.json`, taken over from
  `agent-state.json`.
- Same files: `Chat/messages.jsonl`, `keys.json`, `seen.json`, `guilds.json`. Nothing moves and nothing is
  re-encrypted.
- **What stays in the JavaScript hub:** profiles, prefs and pictures (it tells the Rust hub when one changes, so the
  member list reloads), and Unity's section.

## 3.20.0 — 2026-10-21

### Changed: the external API and the AI providers in Rust behind rustHub (board T-131)
- **vr-hub's api module** (`native/crates/vr-hub/src/modules/openai.rs`) answers `/v1` itself:
  - `/v1/models`, `/v1/chat/completions` (OpenAI) and `/v1/messages` + `count_tokens` (Anthropic), streamed or not, in
    the same shapes, errors and limits (one answer at a time per key; the caller hanging up cancels it)
  - every provider kind: this hub's Claude and a Claude Code login (`claude -p` in `Api/sandbox`), an Anthropic key, an
    OpenAI-compatible endpoint, and an AI host's endpoint, Claude login, Codex login or legacy run
- **Settings → API access** (`/api/apikey*`): the keys move to `bridge/api-keys.json` (sha256 only), taken over from
  each account's `state.json` the first time.
- **Settings → AI providers** (`/api/providers*`, `bridge/providers.json`): a removed provider is dropped from
  everyone's Work and API choice.
- **Settings → My AI hosts** (the list): answered here too. `/api/check` gets the providers and the default provider
  from here.
- The data lists (`handoff.js`, the auto-deploy's snapshots, `pack-data.sh`) include `bridge/api-keys.json`.
- R111 reads the key's record from `api-keys.json` when the Rust hub is in front.

## 3.19.0 — 2026-10-21

### Changed: Work runs in Rust behind rustHub (board T-131)
- **vr-hub's work module** (`native/crates/vr-hub/src/modules/work.rs`) runs Work itself:
  - Claude Code in the person's own worktree, with the same arguments, instructions (the worktree law with the latest
    background check), tools, model, provider and resume rules
  - its stream to the page, Stop, and the PC tools relayed to the person's own AI host or their browser
  - the board, notes and team tools of a run, here and on a host
  - a host's shared login relayed for a run (`/llm/<token>/…`)
  - the legacy runs on a host
- Around it:
  - the model / provider choice, the project, `/api/usage` (`usage.json` is written here now)
  - shared Work sessions (watch-only), the Work conversation + queue (`work-current.json`), past sessions (`Archive/`)
- **Each person's Work state** moves to `<profile>/work.json` (provider, model, Claude session, context, project, last
  run), taken over from their `state.json` the first time.
- **What stays in the JavaScript hub:**
  - Settings → AI providers (`providers.json`, which the Rust hub reads) and adding projects
  - the chat, presence, calls and servers, which the team tools still reach through it
- **How the two hubs share the rest:**
  - The Rust hub patches `/api/check`, `/api/status` (busy) and the admin's account list with what it knows.
  - It tells the JavaScript hub its shared sessions and when a run is going, so a requested restart still waits for it.
  - It runs the admin's Stop and stops runs on account deletion.
  - `run.js` gives it the Node.js path for the tools of its runs.
- `deploy/pack-data.sh`, the auto-deploy's snapshots and `handoff.js` include `bridge/work.json` and
  `bridge/work-current.json`. `pack-data.sh` also now includes the Rust hub's files and the AI host registry.

## 3.18.0 — 2026-10-21

### Changed: the AI hosts run in Rust behind rustHub (board T-131)
- **vr-hub's aihosts module** (`native/crates/vr-hub/src/modules/ai_hosts.rs`) answers every AI host itself: the
  registry (`bridge/ai-hosts.json` + config `aiNodes`), the protocol (`/node/hello`, the long poll with the hub's
  heartbeat, reply, stream, events, the JavaScript host's file updates, the native host's signed binary updates), the
  sessions file (`bridge/ai-host-sessions.json`: a restart keeps every host's session), the up / down log, the probe of
  older hosts, caps from the usage headers, and Settings → My AI hosts (new, rename, remove, share, config). The same
  files and the same protocol, so a host (JavaScript or native, old or new) cannot tell which hub it talks to.
- **The JavaScript hub uses them through the front** (`bridge/ai-nodes-front.js`, the same calls as
  `bridge/ai-nodes.js`): it knows what the hosts offer from the front's snapshot (sent on every change and every 5 s;
  online counted from each host's last poll), and carries Unity's engine calls, a host's endpoint and login calls (the
  answer streams back as it comes), Work runs on a host (one line per event) and PC tools through `/__front/ai/*`. A Work
  run's tools on a host (`/node/job/<id>/internal/<tool>`) come with the account the front checked the job's token for.
  A host's usage windows reach the JavaScript hub's `/api/usage` as they come.
- `native_releases.rs`: the release manifests and their signatures in Rust (the same text, Ed25519 + the host's HMAC).
- Without rustHub (or with an older vr-hub that does not name `aihosts`) nothing changes: `bridge/ai-nodes.js` runs them.

## 3.17.0 — 2026-10-20

### Added: the Downloads are the pre-built native programs (board T-134, items 1 + 2)
- **Download panel**: first the native programs, pre-built for Windows and Linux, nothing to install first:
  - **VibeRoller (native app)** (`app-windows` / `app-linux`): vr-desktop + the AI host it switches on. It runs from its
    folder or installs itself (`vr-desktop --install`, or Tools → Settings → Install on this computer: the standard
    folder with Start-menu + Desktop shortcuts / an application-menu entry and `~/.local/bin/viberoller`, an earlier
    install updated). Public, like the Desktop packages.
  - **VibeRoller AI Host (native)** (`host-windows` / `host-linux`): vr-host (+ vr-hostw), with the person's own host
    config inside from Settings → My AI hosts (those buttons now hand out the native host when this hub has one built).
    `vr-host install [--boot …]` installs it or updates an earlier install (the JavaScript host's folder too, taking its
    ai-node.json and settings over; a running host there is stopped first and started again on the new version).
  - The earlier script packages (browser launcher, the Node.js AI host) stay listed after them, for machines using them.
- **Built automatically**: the server's auto-deploy rebuilds the native programs in the background whenever the running
  version's `native/` differs from what `native/dist` was built from (a systemd unit of its own, so it outlives the
  timer's run; a failed build keeps the last one; `native-build.log`). `native/build.sh` finds the server's own Node.js
  so every build carries the release key. The data snapshots now include the Rust hub's files and the release key.
- R167: the panel lists them, the zips hold the binaries (and the host config), the app is public and the host is not,
  `/api/pub/versions` names them, and the downloaded host installs itself.

## 3.16.0 — 2026-10-20

### Changed: files run in Rust (board T-131, module 3 of 7)
- Behind `rustHub`, vr-hub's files module (`modules/files.rs`) answers the chat's attachments (ciphertext only, the
  uploader's own seal), Work uploads (into the linked Linux account's `~/uploaded_files/<date>/`, else the hub's area),
  and the Files library (list with files put there by hand, delete, edit in place, executable on / off), plus the link
  status of the Linux account; the same files as before (`Chat/files`, `uploads-index.json`, the uploads).
- The chat (still in the JavaScript hub) asks it to attach a message's files (the message number is taken first, so a
  message sent meanwhile cannot take it), tells it when messages are gone or the chat is cleared, and answers whether
  someone may read a message before one of its files is handed out (`/internal/front/may-read`). A Work run's attached
  files get their paths from it. The Rust front also checks a page's origin and adds the hardening headers itself.

## 3.15.0 — 2026-10-20

### Changed: the board and team notes run in Rust (board T-131, module 2 of 7)
- Behind `rustHub`, vr-hub owns the team board (`modules/board.rs`: tasks, claims, revisions, month-end aware repeats,
  the calendar, the long poll; the same `Board/board.json`), its Forgejo issue mirror (`modules/forgejo.rs`: outbound
  as the person who made the change, the poll as "Forgejo"; the personal tokens stay in the JavaScript hub, which it
  reads), and team notes (`modules/notes.rs`: the same `Notes/` folder and `.index.json`). Due dates are read in the
  machine's local time, as before.
- Claude's board and notes tools (Work runs) still come in through the JavaScript hub, which checks the run's token and
  hands them over (`/__front/board/tool`, `/__front/notes/tool`, with the front's secret); a notes change wakes the
  pages' chat poll there (`/internal/front/room-changed`), and the notes' version rides along on every request.
- `bridge/run.js` asks vr-hub which modules it answers (`vr-hub --modules`), and the JavaScript hub leaves those alone
  (its own Forgejo mirror stays off). While moving house (`bridge/.maintenance`) the Rust hub answers changes "moved"
  exactly as the JavaScript one does; `handoff.js pack` takes the Rust sign-in module's files along.

## 3.14.0 — 2026-10-20

### Changed: accounts & authentication run in Rust (board T-131, module 1 of 7)
- Behind `rustHub`, vr-hub's auth module (`native/crates/vr-hub/src/modules/auth.rs`) does sign-in (scrypt, the same
  auth.json; the per-address limits; the same cost for unknown names), the device lock, the 12-hour sessions (sha256
  only, `bridge/front-sessions.json`), sign-out, the session gate for every request, and the admin's new password /
  unlock / sign-out; the admin list gets its locks and sign-ins from it. On its first start it takes over the
  JavaScript hub's sessions and device locks, so nobody is signed out or loses their lock.
- The JavaScript hub, behind it, trusts who a request belongs to (`X-VR-User`) only with the front's secret and never
  reads a token itself; a caller's own `X-VR-User` / `X-VR-Front-*` headers are dropped at the front. A sign-in there is
  told to the JavaScript hub (`/internal/front/signed-in`: the client details, Unity's greeting).
- Without `rustHub` nothing changes. The whole suite passes both ways.

## 3.13.0 — 2026-10-20

### Added: the Rust hub, in front (board T-130)
- **vr-hub** (`native/crates/vr-hub`): the hub in Rust, growing module by module in front of the JavaScript hub. With
  config `"rustHub": { "enabled": true, "backPort": 7779 }`, `bridge/run.js` starts it on the hub's port (what nginx
  already sends the portal to, so nginx needs no change) and the JavaScript hub behind it on 127.0.0.1:backPort. It
  answers the modules it has and passes everything else through, streamed both ways (long polls, streamed answers,
  uploads up to 32 MB); while the JavaScript hub restarts, requests wait up to 30 s for it instead of failing. If its
  binary is missing or it fails three times in a minute, the JavaScript hub takes the port back by itself.
  `/__vr-front` names it and its modules; every answer carries `X-VR-Front`.
- **The whole regression suite runs through it**: `node bridge/test/regress.js --rust-hub` (all checks pass; R166 checks
  it is really in front and the JavaScript hub sits behind it). Off by default until the modules have moved (T-131).

## 3.12.0 — 2026-10-20

### Added: VibeRoller Desktop, native (Rust + Tauri), Linux and Windows (board T-128, T-129)
- **Two windows, two levels of trust** (`native/crates/vr-desktop`): the main window shows the hub's own page (always
  current; it updates itself as in the browser) and may ask the app only harmless things: its version, desktop
  notifications, the unread count on the tray / taskbar, the Tools window, links in the browser, the AI host switch.
  The **Tools** window is the app's own page (built in, never loaded from the network) and is the only one allowed to
  touch the computer, so a script injected into a hub page could not.
- **Tools**: the local projects folder (browse, edit, create, delete; no browser permission prompts), an integrated
  terminal (a real pseudo-terminal: bash / pwsh / cmd), build & run with saved buttons per project, git with Forgejo
  sign-in (the token goes along per call, never into the repo), the local API proxy (`http://127.0.0.1:<port>/v1` →
  the hub's OpenAI- and Anthropic-compatible API with the person's key; this computer only; web pages refused), the AI
  host switch (start / pause / resume / stop / update / start at boot) and the app's updates.
- **Hosting this PC's AI from the app**: Settings → My AI hosts → **Run on this PC** (shown in the desktop app) fetches
  that host's settings (`POST /api/hosts/config`, the owner only) and the app's own native AI host runs it.
- **Tray** (show, Tools, AI host on / pause, updates, quit), close to tray, one instance at a time, native
  notifications for chat messages while the window is in the background.
- **Updates** signed with VibeRoller's release key: `/api/pub/native` + `/api/pub/native/file` (public: the binaries hold
  nothing private and are signed); checked at start and every 6 hours, applied when no terminal or run is open.
- **Built without root**: WebKitGTK / GTK development files from Debian's own packages in a user-space sysroot
  (`native/tauri-env.sh setup`); Windows needs nothing more. `native/smoke-desktop.sh` starts the Linux app headless
  (Xvfb in a user namespace) and checks both windows; R165 runs it against the test hub.
- The page: `NATIVE` (window.__TAURI__ inside the app), the Tools tile, Run on this PC, the badge and notifications;
  its CSP lets the app's IPC through (`ipc:` / `http://ipc.localhost`, which no browser has).

## 3.11.0 — 2026-10-20

### Added: the native AI host (Rust), pre-built for Linux and Windows (board T-122 … T-127)
- **Toolchains on the server, all user space** (T-122, T-123): rustup / cargo / rustc 1.99.1 in the hub account, the
  `x86_64-pc-windows-gnu` target, and llvm-mingw (`~/.local/opt/llvm-mingw`) as the Windows linker, its compiler-rt
  and libunwind standing in for libgcc. `sh native/build.sh` tests, then builds release binaries for both
  (`native/dist/<target>/` with `BUILD.json` + `SHA256SUMS`); `check` / `test` for less.
- **vr-core** (T-125): the AI host protocol + session envelope (HKDF + AES-256-GCM), update signatures (HMAC + Ed25519),
  the chat's end-to-end encryption exactly as the page does it (formats 3 / 4, files, own seals, voice clips), ai-node.json
  with the control app's keys, defaults and checks (unknown keys kept), and a hub API client. Checked against Node and
  WebCrypto both ways (R163).
- **vr-host** (T-126, T-127): the AI host and its heart & knife control app in one program: the same folder, settings,
  status file and control requests as the JavaScript host, so it can take that one's place and either control app works
  with either. Login relays (Claude / Codex) with token refresh, engines with the engine guard, OpenAI-compatible
  endpoints, streaming back, PC file tools, Work runs (with its own MCP servers for the PC / board / team tools), usage
  caps, the heartbeat and reconnects, pause, a terminal dashboard (ratatui) with every setting, start at boot (Windows:
  the VibeRollerAIHost service via the SCM, or sign-in through the window-less `vr-hostw`; Linux: system or user
  systemd unit), and `vr-host run`, which supervises it (restart on exit 3, back off after crashes, log rotation).
  The whole regression suite passes with it as the test host (`node bridge/test/regress.js --rust-host`); R164 runs it
  through set / settings / its MCP tools / status / an update / pause / stop.
- **Signed native releases from the hub** (`bridge/native-releases.js`): the binaries in `native/dist`, described in a
  manifest signed with VibeRoller's release key (Ed25519, `bridge/release-key.json`, gitignored, made on first use; its
  public half is built into every binary) and, for a host, with its own secret too. `GET /node/update/bin` +
  `/node/update/bin/file` for hosts that say `update-bin`; a host checks, self-tests, swaps in its new binary (the old
  one kept as `.old`), restarts on it and confirms it once it reached the hub; three starts that never reach it put the
  old one back.

## 3.10.0 — 2026-10-20

### Security (board T-132)
- **Sign-in sessions are stored as hashes**: `hub-state.json` keeps the sha256 of each session token, never the token,
  so a copy of the file (a backup, a data snapshot) signs nobody in. Sessions an older hub saved in the clear are hashed
  on the first start, so nobody is signed out by the update (a rollback to an older hub would sign people out once).
- **No inline script runs but the page's own**: the hub serves the page with its CSP's `'unsafe-inline'` for scripts
  replaced by the sha256 of each of the page's own inline scripts, so injected script and inline event handlers are
  refused by the browser. `worker-src blob:` lets the code sandbox (run_code) start its workers, which the old policy
  silently blocked. A static copy of the file with no hub in front still says `'unsafe-inline'`.
- **No more hanging requests**: every request runs through `handleRequest(...).catch(...)`, so a route that hands back a
  promise without awaiting it is answered when that promise fails, instead of leaving the connection open (the 3.8.0
  upload hang, fixed for every route at once).
- nginx rate limits: unchanged in the repo (`deploy/nginx-portal.conf` has them); installing them needs root. R162.

### Added
- **The Rust workspace** (board T-124): `native/` is one Cargo workspace (resolver 2, edition 2021, a small stripped
  release profile) with the shared `vr-core` library crate, its planned modules named after their JavaScript
  references; `native/target/` is gitignored and
  `native/` is published (the whitelist .gitignore). Not compiled yet: the toolchain (T-122) is not installed.

## 3.9.0 — 2026-10-20

### Added
- **Protocol adapters, both directions, one key** (bridge/openai.js; board T-120): `POST /v1/messages` takes
  Anthropic's Messages format (system and content blocks, `max_tokens`, `stream`) and is answered by whichever provider
  the key uses, an OpenAI-compatible endpoint or a host's local model too (Anthropic → OpenAI), in Anthropic's message
  shape, streamed as Anthropic's events (`message_start` … `content_block_delta` … `message_stop`), errors in
  Anthropic's shape. `POST /v1/chat/completions` (OpenAI format) keeps reaching every Claude (OpenAI → Anthropic).
  `/v1/models` answers in Anthropic's list shape when `anthropic-version` is sent; `/v1/messages/count_tokens` gives a
  rough count. The same `mills_…` key works as `Authorization: Bearer` or `x-api-key` on both. Text only: tool calls,
  tool results and pictures are passed on as text.
- **Files, complete** (board T-121): a Work file is edited in place (text up to 2 MB; Ctrl+S; its permissions kept),
  made executable or not (chmod), and sent to Work as it is ("Use in Work", or "Run in Work": Claude runs it and
  reports). Files put in `~/uploaded_files` outside VibeRoller (over SSH, by a Work run) show in the library too and
  open, download, edit, run and delete like the rest. `POST /api/library/save?id=`, `POST /api/library/exec`. R160, R161.

## 3.8.0 — 2026-10-20

### Added
- **VibeRoller accounts linked to the server's Linux accounts** (bridge/linux-accounts.js): sponge → sponge, gee → gee,
  mills → mills (config `linuxUsers` overrides; same name by default). Each person links once, as themselves, with no
  root: `sh /srv/apps/VibeRoller/app/deploy/link-linux-account.sh` (over SSH or by their AI agent there). It makes
  `~/uploaded_files` and lets the hub's Linux account read and write that folder only (ACLs; passing through the home
  folder, never listing or reading it); `… unlink` takes it back. Linked, their Work uploads land in
  `~/uploaded_files/<date>/<name>`: theirs to work on, edit and run in their own account (the shared projects stay in
  /srv/apps/sharedwork, which everyone's group reaches). Not linked: VibeRoller's own area, as before.
- **Files** (a menu tile; web/library.js, on the web and in the Desktop app): everything you uploaded, with its name,
  type and size, when, where it went (Work · project, or the chat conversation, and whether that message was deleted
  since), and when it was last opened or used; search, Work / Chat filter; Open (pictures, players, the text / code
  viewer), Download, Delete (for good), and for a chat file "Copy to my uploaded_files" (decrypted in the browser and
  uploaded as a normal file). The top says whether your server account is linked, and how to link it.
- **Chat files stay end-to-end encrypted, and stay yours:** the uploader's browser hands over the file's name, type and
  key sealed to the uploader alone (only their chat key opens it), so when a message is deleted its readers lose its
  files while the uploader keeps them in Files (marked "message deleted") until they delete them there. Clearing the
  chat works the same way. Files from older pages (no seal) still go with their message.
- Check R159; R158 follows (uploads in uploaded_files when linked).
- Modules: bridge/files.js 1.1.0, bridge/linux-accounts.js 1.0.0 (new), bridge/server.js 3.5.0, web/attach.js 1.1.0,
  web/index.html 1.8.0, web/library.js 1.0.0 (new), web/sw.js 1.0.3.

## 3.7.0 — 2026-10-20

### Added
- **Attachments, in the team chat and in Work.** A + button on both message boxes (drop and paste work too) attaches one
  or more files, pictures or videos (up to 24 MB each, 20 per message), with or without text.
  - **Chat, end-to-end encrypted like the messages:** each file is encrypted in the browser with its own key; only the
    ciphertext reaches the hub (`POST /api/room/file`), and the file's name, type, size and key travel inside the
    encrypted message body. The hub only learns which file ids a message has, to let exactly that message's readers
    fetch them (`GET /api/room/file/<id>`); a file is sent once, never with someone else's upload; deleting the message
    (or clearing the chat) deletes its files; uploads never sent are removed after a day. Store: Chat/files/ (part of
    the data snapshots and the data move). Unity, when called, sees the files' names.
  - **Work:** files go to the person's own upload area on the hub (bridge/profiles/<user>/uploads, kept 30 days); their
    Claude gets the paths and read access to that folder (`--add-dir`), so it reads pictures, code and documents. The
    message carries its files as a marker block at its end, so the queue, the saved conversation and Past sessions
    keep them with no change. `GET /api/work/file/<id>` serves them to their owner only.
  - **How they show (web/attach.js), by what they are:** pictures inline (click for full size), video and audio with a
    player loaded on play, text / markdown / code in a viewer (markdown rendered, code highlighted for its language),
    and anything else (binary, unknown) only its name and size with Download: never opened, shown or played. Text is
    text only when it really is (no NUL byte, valid UTF-8), whatever its name says. Files are never served with a type a
    browser would run (octet-stream, nosniff, attachment).
- **Auto-scroll is a setting** (Settings → App settings), off by default: a conversation (Work, the team chat, Unity)
  follows new content only while you are at its bottom; with the setting on it always follows, until you scroll up,
  which switches the setting off by itself. When something new arrives below while you read further up, a "Newest"
  button sticks to the bottom and takes you there. Your own messages and opening a conversation still go to the bottom.
- Check R158.
- Modules: bridge/files.js 1.0.0 (new), bridge/server.js 3.4.0, web/attach.js 1.0.0 (new), web/index.html 1.7.0,
  web/sw.js 1.0.2.

## 3.6.0 — 2026-10-20

### Added
- **The heart & knife control app** (bridge/vr-host.js; Windows and Linux, in a terminal). One app replaces the separate
  heart (start) and knife (stop):
  - a live dashboard: running (process, service, how it starts at boot), connected to the hub (since when, the last
    heartbeat, the hub's version), in use (answers in flight, Work runs, the last job), updates (automatic or not, the
    last one), who may use each provider, the engines, a security summary;
  - [s] start, [x] stop, [r] restart (Shift = at once; otherwise as soon as nothing is in flight), [p] pause / resume
    (the old knife), [u] update now, [l] the log;
  - [c] every setting, written to ai-node.json and applied by the host at its next quiet moment: the hub's address
    (https only), the token (never shown), automatic updates and their timing, the reconnect delay, every provider (on
    / off, shared with the hub's **team group** and / or **named users**, 5-hour / 7-day caps), Unity's engines on / off,
    and the security switches (Work on this machine, PC file access, a plain-http hub, the engine guard), plus locking
    the config file down;
  - [b] start at boot: the service from boot (Windows: administrator once; Linux: sudo once), at sign-in / a user
    service (no administrator), or off;
  - the same as commands for scripts: `node vr-host.js status | start | stop | restart | pause | resume | update | log
    | boot … | settings | set <setting> <value>`.
  - Windows: host-tools\build.cmd builds the service and ONE shortcut, "VibeRoller AI Host" (a heart & knife icon), on
    the Desktop and in the Start menu, and removes the old heart / knife programs and shortcuts. Linux:
    host-tools/viberoller-host-control.sh; start-viberoller-host.sh / stop-viberoller-host.sh call the app. An
    installed package (VibeRoller AI Host.cmd / viberoller-ai-host.sh) opens the control app; a fresh install starts the
    host in the background and opens it.
- **The host reports and obeys:** ai-node.status.json (running, connected, heartbeat, in flight, paused, last update,
  last error), and stop / restart requests within 2 s (gently: after what is in flight, unless "now").
- **Settings the host honours:** `update.quietMinutes` / `update.checkMinutes`, `reconnect.maxDelaySeconds`, a provider's
  `enabled` and `shareWithGroup`, `enginesOff`, `security.*`. Older ai-node.json files work unchanged (safe defaults).
- **Sharing with the team group:** a provider shared with "@group" is open to the hub's team group (config hostGroup),
  whatever names are in it; named users besides. New hosts made in Settings share with the group by default.

### Security
- The host refuses a hub over plain http on another machine (the token would cross the network in the clear) unless
  `security.allowInsecureHub` is set; ai-node.json is made readable by its owner only (Linux / macOS; the control app
  locks it down on Windows).
- **Engine guard:** the hub may use a host's engines, never manage them: only GET / POST, no model delete / pull / push
  / create / copy, no `..` or `//` in paths (`security.engineGuard: false` lifts it).

### Changed
- Check R157; R136, R154, R156 follow.
- Modules: bridge/ai-node.js 3.3.0, bridge/ai-nodes.js 2.5.0, bridge/downloads.js 1.2.1, bridge/vr-setup.js 1.1.0,
  bridge/vr-host.js 1.0.0 (new).

## 3.5.0 — 2026-10-20

### Changed
- **The web page updates itself, with nothing for anyone to do.** It checks the hub's build every 5 minutes
  (`/api/version`) as well as on every answer (`X-VR-Version` now names the build: version + commit). When the build
  changed, it no longer waits for you to clear what you are typing:
  - it waits only for what finishes by itself or cannot be saved for you: a reply still streaming in (Work, Unity), a
    call, a file or a note with unsaved changes (it says so once);
  - it saves the session: the Work conversation and its queue on the hub (only when Work was opened in that tab, so an
    empty one never overwrites the saved one), and in the tab what you were typing in Work / Chat / Unity and the screen
    you were on;
  - it hard-reloads with every cache busted: the service worker's caches are emptied and the worker updated, the page
    is loaded under the new build's name, and the hub now serves every script and stylesheet under the build's name too
    (the page itself with no-store); then it restores the screen and the drafts and says it updated.
- AI hosts look for updates every 5 minutes (was 10), besides after every hello and when the hub's heartbeat names a new
  version. The hub's auto-deploy already checks Forgejo every minute; an installed Desktop checks at every start, and
  its window is this same page, so it follows every 5 minutes too.
- Check R156; R154 adjusted.
- Modules: bridge/server.js 3.3.0, bridge/ai-node.js 3.2.1, web/index.html 1.6.0, web/notes.js 1.0.2.

## 3.4.0 — 2026-10-20

### Added
- **Every download is its own installer, launcher and updater** (Windows and Linux), installed or portable:
  - **Vibe Roller AI Host**: run `VibeRoller AI Host.cmd` / `viberoller-ai-host.sh` (bridge/vr-setup.js). It finds earlier
    installs (the standard folder, the VibeRollerAIHost service's folder, C:\VibeRollerAIHost / ~/VibeRollerAIHost, a
    running host's lock) and updates them, keeping that machine's ai-node.json, logs and settings; a running host
    switches at its next quiet moment, and if an older launcher lets it stop, the setup starts it again. A launcher that
    is running is swapped at its next start, never under it. A host that runs from a git checkout (Gee's PC) is never
    overwritten: it updates itself. Nothing installed → Install (standard folder) or Portable. `--install`,
    `--portable`, `--update`, `--status`, `--yes`. The hub's host updates now include vr-setup.js too.
  - **Vibe Roller Desktop**: run `VibeRoller Desktop.cmd` (PowerShell, bridge/desktop/vr-desktop.ps1) or
    `viberoller-desktop.sh` (bridge/desktop/). It finds earlier installs (its folder, its shortcuts / the launcher older
    packages put in ~/.local/bin) and updates them; nothing → Install (with Start-menu / Desktop shortcuts or an
    application-menu entry) or Portable. Installed, it checks the hub at every start and updates itself when its
    package changed.
  - Every package carries **VERSION.txt**: the hub's version + a fingerprint of the package's contents, so installs
    update only when something in them changed. `GET /api/pub/versions` names them, public, as are the Desktop packages
    (`/api/pub/desktop-<os>.zip`: nothing in them but this hub's address); the AI Host packages stay signed-in only.
  - Check R155 (runs the Linux installers end to end; the Windows ones are checked in source). R142 adjusted.
- Modules: bridge/downloads.js 1.2.0, bridge/vr-setup.js 1.0.0 (new), bridge/ai-nodes.js 2.4.1, bridge/server.js 3.2.1.

## 3.3.1 — 2026-10-20

### Changed
- **Downloads have their own place.** Settings has a fourth tab, **Downloads**: Vibe Roller Desktop and Vibe Roller AI
  Host for Windows and Linux, how each one stays up to date (the page and the Desktop app follow the hub by themselves;
  an AI Host updates itself between answers, or by hand with `node ai-node.js --update`), the version the downloads
  contain, and installing the chat app from the browser (moved here from Connections). Work's side bar has a
  **Download** button right above Settings, like the menu; every Download button opens Settings on that tab (the
  separate Download pop-up is gone). The AI Host's description now says what it shares (its logins, local models,
  Unity's engines, never the computer). Check R142 (extended).
- Modules: web/index.html 1.5.1, web/app.js 1.1.1.

## 3.3.0 — 2026-10-20

### Fixed
- **Going live no longer cuts off Gee's AI host.** The hub kept each host's session (what it offers + the session key)
  in memory only. Every restart or deploy forgot it, while the host, still holding its key, kept polling and never said
  hello again: its Claude vanished for everyone until someone restarted the host by hand, usually as Gee was leaving.
  Sessions are now kept in `bridge/ai-host-sessions.json` (gitignored) and restored at start, so a host carries on
  through a hub restart as if nothing happened. This works with the host Gee runs today; nothing to do on his side. If
  a session is missing anyway, the hub asks the host to say hello again (428 for hosts from this version, 401 for older
  ones, which re-hello on it). 1.x hosts, which never say hello, keep polling as before. Check R154.

### Added
- **Heartbeats both ways.** A host's poll is its heartbeat; every poll answer now carries the hub's (time, version,
  commit). The hub logs each host going down / coming back with how long it lasted; a host from this version logs the
  same about the hub, reconnects within 1-5 s, says hello again at once when asked, and looks for an update when the hub's
  version changes. `hub_status` (team tools) lists every AI host: up or down, since when, its version.
- **Hosts never restart in the middle of an answer:** a restart for new code or an update waits until nothing is in
  flight (relayed answers, engine and PC jobs, Work runs) and nothing came for 3 minutes (1 minute for new code).
  `node bridge/ai-node.js --update` asks a running host to update from the hub at its next quiet moment.
- **The page updates itself.** Every signed-in answer names the hub's version (`X-VR-Version`); a page loaded on an older
  version reloads itself as soon as nothing would be lost (no reply streaming, no call, no unsent text, no open editor),
  and says so until then. The desktop app is the same page, so it follows too.
- **The versioning law** (LAWS.md): MAJOR for reworks of half the codebase or more, MINOR for moderate to large features
  or anything that might break, PATCH for fixes and small changes; lower numbers reset; bump before merging into
  develop, and bump again past a teammate who merged the same number. `worktree.js merge` refuses a branch whose version
  is not above develop's and names the right next numbers. Check R41 (extended).
- **The compatibility law** and **going live never cuts anyone off** (LAWS.md): Windows and Linux always; forwards and
  backwards compatible (a feature may be missing on the older side, everything else keeps working); everything updates
  itself.

### Changed
- Modules: bridge/ai-node.js 3.2.0, bridge/ai-nodes.js 2.4.0, bridge/server.js 3.2.0, bridge/team.js 1.1.0,
  bridge/worktree.js 2.2.0, web/index.html 1.5.0.

## 3.2.1 — 2026-10-19

### Fixed
- `LAWS.md` is published: the whitelist `.gitignore` (only listed top-level files go to the remotes) kept it out of
  3.2.0, so the server's Work runs did not get the worktree law. Check R150 now makes sure it is not ignored.
- The auto-deploy runs from a copy of itself (`deploy-state/autodeploy.run.sh`): a deploy rewrites `autodeploy.sh`
  while it runs, and sh reads a script as it goes (the 3.2.0 deploy ran half old, half new and skipped its log line).
  No module changed.

## 3.2.0 — 2026-10-19

The stability pass (board T-114). Sponge: worktrees that stay fresh, Forgejo used as intended, older AI hosts accepted,
everything updating itself, nothing breaking, data always kept and a bad version rolled back by itself.

### Added
- **The worktree law** (`LAWS.md`, a tracked laws file every Work run now reads next to the host's own `CLAUDE.md`):
  never build on a stale worktree. `node bridge/worktree.js check <user>` fetches Forgejo and says FRESH or STALE (exit
  3): behind Forgejo, or on the wrong branch. `update <user>` fast-forwards a clean one, merges Forgejo's integration
  branch into your own commits, or renews it. `renew <user>` makes a NEW worktree from Forgejo and carries over your
  commits, uncommitted changes and untracked files, then deletes just the old one. If something does not come over, the
  old one stays next to it with the reason. Its state is kept under `refs/viberoller/renewed/` either way, so nothing is
  ever lost. The hub checks worktrees in the background (when a run starts, on a project switch, every 5 minutes for
  anyone active) and fast-forwards a clean one by itself. Each run's instructions carry the latest finding. Check R150.
- **Forgejo is the source of truth.** `merge` merges onto Forgejo's develop in a scratch checkout and pushes FIRST; `live`
  merges Forgejo's develop into Forgejo's main and pushes it FIRST. A failed push changes nothing anywhere (it says to
  connect your Forgejo account if that is why). The server's auto-deploy then ships it. Local integration branches are
  brought level with Forgejo whenever the tool runs.
- **Deploys roll themselves back.** `deploy/autodeploy.sh` snapshots the hub's data before every deploy (the last 10, in
  `snapshots/`), then checks the hub really comes up on the new commit (`/api/status` now reports `version` + `commit`
  locally). A version that does not come up within 2 minutes of its restart (or never answers) is put back to the last
  good commit by itself. The team chat is told on the next start, and that commit is skipped until main moves on. A
  version whose scripts do not parse never starts. Data is never touched. Check R151.
- **AI hosts update themselves from the hub** (`GET /node/update`: the host's files with their sha256, signed with that
  host's own secret; `/node/update/file/<name>`). A host from this version on checks after every hello and every 10
  minutes, between answers only. It downloads what changed, verifies it, starts the new version once with
  `--selftest`, swaps it in with a backup and restarts on it. After 3 starts that never reach the hub it goes back by
  itself. A host running from a git checkout (Gee's PC) fast-forwards the checkout to the hub's commit instead.
  Launchers are never swapped while running. `"autoUpdate": false` in `ai-node.json` switches it off. Check R152.

### Changed
- **Older AI hosts keep working.** A host that does not say it can relay a login (every host before this version) is
  asked once with a relay job to an address no host forwards. A 3.x host refuses it (nothing leaves that machine); a
  2.x host does not know relays, and its Claude then runs Work the way it did then, instead of every run failing. Gee's
  3.0 host keeps working exactly as now; updating it once brings the self-updater, after which it never needs a hand.
- `start-node.bat` / `start-node.sh` start the host again on exit 3 (new code or an update) and 10 s after a crash; they
  used to close, so a host restarting itself for new code stayed off until someone started it.
- **Sign-in limits are per address.** The lockout used to be per username, so five wrong guesses from anywhere locked
  a teammate out; and flooding made-up usernames wiped every counter. Now: 5 failures for one username from one address
  or 20 from one address in total → that address waits 15 minutes; at most 3 sign-ins in flight per address; counters
  expire one by one. Pre-sign-in bodies are capped (16 KB for sign-in; too large → 413). `deploy/nginx-portal.conf` adds
  matching nginx rate and connection limits (applied when the site file is installed again; the hub's own limits work
  without it).
- The hub keeps running after an unexpected error in a callback (logged), and system errors are answered without
  server paths. The internal secret is compared in constant time.
- `worktree.js` run from inside a worktree reads the main checkout's `config.local.json` (it looked for worktrees in
  the wrong folder on the server).
- The regression runner drops a Work run's Forgejo login from its own environment (it leaked into the test hub's runs).
- Modules: bridge/ai-node.js 3.1.0, bridge/ai-nodes.js 2.3.0, bridge/server.js 3.1.0, bridge/worktree.js 2.1.0.

## 3.1.1 — 2026-10-19

### Fixed
- **AI hosts no longer drop off every minute.** When the server's checkout held commits that were not on Forgejo yet, the
  auto-deploy "deployed" the same commit every minute and restarted the hub each time, so every AI host (turned on with
  the heart) lost its line with "hub answered 502". `deploy/autodeploy.sh` now restarts only when Forgejo's `main` really
  has something new. The 3.1.0 commits that were made on the server are now on every remote. Check R149.

### Changed
- No module versions moved (deploy script and regression runner only).

## 3.1.0 — 2026-10-19

### Added
- **Direct messages are their own place in the chat.** The rail starts with a DM button (its own icon, with an unread
  count) above every server. It opens the Direct messages view: the one-to-one DMs, then the group DMs as DM channels
  ("New group DM"), and the key fingerprints. A server shows only its channels; groups are no longer listed inside it.
  Opening a DM or group DM from anywhere (a profile card, Unity in the member list) switches to that view, and the DM
  button reopens the last one. The rail also counts unread messages per server. Check R148.

### Fixed
- **Accurate 5h / 7d.** The exact numbers Anthropic sends with every call through an AI host's Claude (both the 5-hour
  and the 7-day window) now reach the usage bar: they are kept in `bridge/usage.json`, so a hub restart or deploy no
  longer forgets them, and Claude Code's own usage events, which often carry no number, no longer wipe them. A missing
  number counts as unknown instead of 0 %. The team tools' hub_status reads the windows of the AI the person actually
  uses (it read the hub's old login before). Nothing changes on the AI host. Check R147.

### Changed
- Modules: bridge/usage.js 1.2.0, bridge/ai-nodes.js 2.2.0, bridge/server.js 3.0.1, web/guilds.js 1.1.0,
  web/index.html 1.4.0, web/guild-settings.js 1.1.2.

## 3.0.0 — 2026-10-19

**An AI host shares its AI, never its computer.** MAJOR because a host stops doing what it did: it no longer runs Work
(Claude Code, files, tools) on its own machine.

### Changed
- **Work happens on the server, in sharedwork.** With a host's Claude chosen, Claude Code runs on the hub in the person's own
  worktree; only its model calls travel to the host (`/llm/<token>` on the hub, local only, a 12-hour token per person and
  provider), and the host adds its own login and forwards them to Anthropic. The login never leaves the host; no file on the
  host is read or written. Usage and caps come from Anthropic's own usage headers. Check R144 (rewritten).
- **The host refuses work and file jobs** unless its config says `"allowWork": true`; a host's `claude-cli` provider is
  shared as a login relay. Modules: bridge/ai-node.js 3.0.0, bridge/ai-nodes.js 2.1.0, bridge/server.js 3.0.0,
  bridge/providers.js 1.3.0.

### Added
- **ChatGPT / Codex shared by a host** (`codex-relay`, the Codex CLI's ChatGPT login): answers the API and Unity through
  the Responses API, streamed. Work stays Claude. Settings show it as "AI host, ChatGPT / Codex". Check R145 (extended).
- `bridge/host-relay.js` 1.0.0: the login relays (Claude → api.anthropic.com/v1/messages, Codex →
  chatgpt.com/backend-api/codex/responses, nothing else), token refresh through the provider's own CLI, usage headers.
- The host restarts itself on new code or config (within 20 s, between answers), so updates reach Gee's PC by themselves.
- `node bridge/handoff.js probe` (one tiny real call per shared login, no token printed), `service` (starts the boot-service
  installer: one administrator click at that PC), `restart-host`. Module: bridge/handoff.js 1.2.0.
- The AI Host download carries host-relay.js; a new host's config offers Claude and Codex relays (bridge/downloads.js 1.1.1).
- Gee's PC: shares Claude (fable-5.1, opus-5.5, sonnet-5.5, haiku-5.5; 90 % caps) and ChatGPT / Codex (gpt-6.1-sol) with
  mills, sponge and gee. Probed live: both answered "OK".

### Removed
- Remote Work runs on a host by default (still possible only with `allowWork: true` in that host's own config).
- The board: finished AI cards closed (T-45 … T-112); the Local / Cloud switch (T-109) is superseded.

## 2.2.1 — 2026-10-19

### Added
- `node bridge/handoff.js tools` builds the heart (`start-viberoller-ai-host.exe`), the knife (`stop-viberoller-ai-host.exe`)
  and the service program on a Windows host and puts "Start / Stop VibeRoller AI Host" on its Desktop, so a Work run can do
  it for the host's owner. Used on Gee's PC for the move. Module: bridge/handoff.js 1.1.0. (Project bumped by a MINOR
  change in a PATCH number because the move was already under way; noted here so it is not mistaken for a fix.)

## 2.2.0 — 2026-10-19

### Added
- **The hand-off: the move with nothing for Gee to do.** `node bridge/handoff.js pack --to ovh` makes the running hub pack
  its own data (accounts with their password hashes and device locks, chat + key, board, notes, pictures, saved sessions,
  settings; a tar.gz written by the hub itself), carry it to the server over ssh and run the restore there; meanwhile this
  hub pauses writes (`bridge/.maintenance`: sign-ins, chat, board and notes answer "VibeRoller has moved to …", the Work
  run doing the move keeps going). `node bridge/handoff.js switch` then hands off: `bridge/.handoff` makes `run.js`
  (start.bat, the autostart launcher, the service) run the **AI host** here instead of the hub, from the next graceful
  restart and at every start, with no tunnel. `undo` brings the hub back. A Work run may run it (allowed tool). Check R146.
  Modules: bridge/handoff.js 1.0.0 (new), bridge/run.js 1.1.0, bridge/server.js 2.2.0.
- Gee's PC's AI host config now offers his Claude to the group (mills, sponge, gee) besides Unity's engines, so once handed
  off his PC is the team's Claude with his login staying there.

### Changed
- **The portal is a normal address.** Sponge: "All of this is actually way too much for gee or mills to directly handle with
  this hyper security shit, I think instead of 404, people who go there with no username and password cant do anything."
  Both nginx site files drop the inside-only rule and the droids 404: anyone can reach the sign-in page at
  https://portal.unityailab.com, and the sign-in (username + password + device lock) is the protection. No SSH tunnel or
  proxy is needed any more. README, deploy/README and check R139 follow.

## 2.1.1 — 2026-10-19

### Fixed
- `deploy/setup-server.sh` sets `core.fileMode false` on the live checkout, so marking the deploy script executable on the
  server no longer counts as a local change that blocks the auto-deploy (it blocked the 2.1.0 deploy once; the server
  was fixed by hand). No module changed.

### Changed
- The portal is live: nginx sites installed, `portal.unityailab.com` has its DNS record and certificate, and the server
  hub's `publicUrl` is `https://portal.unityailab.com`.
- Both nginx site files now open `/node/` to everyone (an AI host connects from its home and answers only to its own id +
  secret) while everything else stays inside-only, and `viberoller.git.unityailab.com` follows the same rules as the
  portal, so there is no second, public sign-in page. (Needs the root reload once more.)

## 2.1.0 — 2026-10-19

**AI hosts become providers.** Nobody's login sits on the server: Gee's PC (or anyone's) runs the VibeRoller AI Host
with its own Claude login, the hub on the server hands it the Work runs and API calls of the people it allows, and relays
the answers back. The hub itself needs no Claude.

### Added
- **Host identity.** Every AI host has a UUID, a secret and a **nickname** the hub issues (adjective-animal, e.g.
  silly-panda; renameable). Settings → Connections → **My AI hosts**: New host, rename, remove, who may use each of its
  providers, and the AI Host download **with that host's config inside** (unzip, run; nothing to type). Registry:
  `bridge/ai-hosts.json` (gitignored). The legacy `aiNodes` config still works (name = id). Check R143.
- **The handshake.** The host says hello with what it offers (user, providers with models, caps and allowed users, Unity's
  engines, computer access) and both sides derive one session key (HKDF of the secret and two nonces; the key id `vr-…`
  shows in Settings). Work jobs and their events travel sealed with it (AES-256-GCM) on top of TLS.
- **Host providers.** What a host offers appears in everyone's AI pickers as `nickname · label (owner)`: its **Claude**
  (Work runs and API answers happen on the host, with its login), its **local models** (OpenAI-compatible endpoints such as
  Ollama, carried to the host and back, no port opened at home). Each provider names who may use it (the host's config,
  overridable by its owner in Settings) and its usage caps (`max5h`, `max7d`, default 90 %): the hub refuses a run past the
  cap until the window resets, and the host refuses too. The usage bars show the windows of whichever Claude you use.
- **Default = Gee's host.** Config `defaultProvider: "host:gee"` makes Gee's online Claude host the default for everyone
  who may use it; `hubClaude: false` tells a hub it has no Claude of its own. Settings → **AI source** picks host → provider
  → model per person (the Work dropdown shows the same, with offline / capped marked). Check R144, R145.
- **Remote Work runs.** Claude Code runs on the host in that machine's own worktree of the project (cloning VibeRoller or a
  sharedwork project from the hub's address when it has no copy: `hubRepoUrl`, `projectsGitBase`), the page says which
  host runs the reply, Stop stops it there, a follow-up resumes the same session there, and the PC / board / team tools of
  the run reach the hub through `/node/job/<id>/internal/<tool>` with a per-run token.
- **Direct computer access.** A host with `pc.folder` answers its owner's PC tools on that folder itself (the native app
  on your own PC), instead of the browser's open folder; the browser remains the fallback.
- **Streaming through a host.** A streamed answer (SSE, NDJSON: a local model, Unity's brain) is forwarded by the host piece
  by piece as its engine produces it (`POST /node/stream`), so words arrive as they are made instead of in one block at the
  end; whole answers (pictures, voice clips) still come in one go.
- The AI Host download now carries the MCP relays and the worktree tool (`common.js`, `worktree.js`, `pc-tools-mcp.js`,
  `board-mcp.js`, `team-mcp.js`); `ai-node.example.json` shows the full 2.0 config.

### Changed
- Modules: bridge/ai-nodes.js 2.0.0 and bridge/ai-node.js 2.0.0 (the protocol above), bridge/providers.js 1.2.0,
  bridge/usage.js 1.1.0 (per-source windows), bridge/server.js 2.1.0, bridge/openai.js 1.1.0 (default provider when the
  hub has no Claude), bridge/downloads.js 1.1.0, bridge/worktree.js 2.0.1 (`VIBEROLLER_HUB_REPO` / `hubRepo`),
  web/index.html 1.3.0 (AI source + My AI hosts panels, host-aware model dropdown). The Windows / Linux app is unchanged
  (Work and Settings → Connections are the site's); its shell list is unchanged.
- `/api/check` adds `effectiveProvider`, `defaultProvider`, `hubClaude`, `pcHost`; `/api/usage` adds `of` (the source).

## 2.0.0 — 2026-10-19

The hub's home is the lab server. This release makes the server layout real (the team's shared accounts, no root), turns
Work into a projects area, gives every computer a way to become an AI host from boot, and puts both applications behind a
Download button. MAJOR because one thing stops working the old way: Work's "shared folder" choice is gone (see Removed).

### Added
- **Projects (the sharedwork area).** Work's header now picks a **project** instead of "my worktree / shared folder". Every
  project is worked on in your own worktree of it (branch `work/<you>`), so people never overlap. **＋ New project…** starts
  an empty repo in the team's shared projects area (`projectsRoot`; `/srv/apps/sharedwork` on the server), **⤓ Pull in a
  repo…** clones an existing one by its https:// or ssh address (your saved Forgejo token signs you in; local paths and
  other git helpers are refused). Layout: `<projects root>/<project>/_repo` (main checkout, integration branch checked out)
  + one worktree per person. VibeRoller itself is the default project. Claude is told which project and worktree it is in,
  and merges with `worktree.js --project <name>` (commit, merge into the integration branch and push, sync); the hub's own
  tooling stays VibeRoller-only. `node bridge/worktree.js projects | new <name> | clone <url> [name]`, and every command
  takes `--project`. Checks R140, R141.
- **The private front door.** `deploy/nginx-portal.conf`: `portal.unityailab.com` (and `portal.git.unityailab.com`, which the
  lab's wildcard certificate already covers) shows the hub's sign-in only to connections that come from the server itself
  (an SSH tunnel used as a SOCKS proxy, a VPN that ends there); everyone else gets a real 404 page, *These are not the
  droids you are looking for.* The page the hub serves now always talks to the hub that served it, whatever name reached it.
- **VibeRollerAIHost, the boot-time service.** `bridge/host-tools/AiHostService.cs` is a Windows service that runs this PC's
  AI node from boot (before anyone signs in), restarts it, logs to `ai-node.log`; `install-ai-host-service.cmd` registers it
  (asks for administrator rights once) and lets signed-in users start and stop it; `build.cmd` builds it with the heart and
  the knife and offers the install. The heart (`start-viberoller-ai-host.exe`) starts the service, the knife
  (`stop-viberoller-ai-host.exe`) stops it; without the service they fall back to the pause switch as before. Linux:
  `viberoller-ai-host.service` + `install-ai-host-service.sh`, and the heart / knife scripts drive it. Check R136 (extended).
- **Download.** A Download button above Settings in the menu (and a download icon in the app's user panel) opens the two
  applications for Windows and Linux, built by the hub from its own code so they point back at this hub
  (`bridge/downloads.js` 1.0.0, a dependency-free zip writer): **Vibe Roller Desktop** (VibeRoller Chat in its own window:
  the browser's own install card, plus a launcher for Chrome / Edge / Brave with a Start-menu / application-menu entry) and
  **Vibe Roller AI Host** (the node, the service, the heart and the knife, a README with the steps, an example config that
  already names this hub). Signed-in people only. Check R142.
- **The deploy kit for the real server layout** (`deploy/README.md`): `setup-server.sh` now runs as the hub's account without
  root (user-local Node 22 + Claude Code, the live checkout, settings with a fresh node secret, the systemd user services,
  the nginx files in `deploy-ready/`, the printed root steps); `autodeploy.sh` on a user timer fast-forwards every push to
  `main` within a minute (syntax check, graceful restart), so no deploy key, runner or secret is needed; `pack-data … ovh`
  copies the archive over by scp; `restore-data.sh` runs as the account and shares the files with the group. Check R139.

### Changed
- `bridge/config.local.json` merges nested objects one level deep, so `assistant.via` can be set alone (bridge/common.js 1.2.0).
- `/api/check` answers `project` + `projects` (the list) instead of `workspace`; `/api/workspace` takes `{ project }` (an old
  `{ workspace }` still lands in VibeRoller); new `/api/projects` (GET list, POST new / pull in) and `/api/downloads`.
- Modules: bridge/server.js 2.0.0, bridge/worktree.js 2.0.0, bridge/common.js 1.2.0, bridge/downloads.js 1.0.0 (new),
  web/index.html 1.2.0, web/app.js 1.1.0, web/polish.css 1.0.2. The Windows / Linux app (VibeRoller Chat) gains the Download
  entry in its user panel; its shell list is unchanged (the page, app.js and polish.css load network-first).
- README: the address is the portal; the Work section describes projects; the host section describes the VibeRollerAIHost
  service. `.forgejo/workflows/deploy.yml` is the optional path now.

### Removed
- Work's **"shared folder"** choice (Claude working in the hub's own checkout). Everyone works in their own worktree of a
  project; a stored "shared" choice simply means VibeRoller. The old `start-viberoller-host.exe` / `stop-viberoller-host.exe`
  names are replaced by `start-viberoller-ai-host.exe` / `stop-viberoller-ai-host.exe` (the build removes the old ones).

## 1.5.1 — 2026-10-19

### Changed
- Work runs may run `ssh ovh …`: the host PC's SSH alias for the lab server (Gee's key, set up on that PC only), so
  the move to the server can be finished from a Work session instead of by hand. No module changed.

## 1.5.0 — 2026-10-18

### Added
- **The move kit is complete** (`deploy/README.md`): `deploy/setup-server.sh` does every root step on the server in
  one go (service user, live checkout, settings, systemd service, a deploy key locked to one command, the nginx site)
  and prints what is left for people; `deploy/pack-data.cmd` / `.sh` pack exactly the hub's data on the old host with
  the hub stopped; `deploy/restore-data.sh` puts it on the server, refusing anything that is not hub data and never
  overwriting existing accounts. Checks R139.
- **No AI host, everything still reachable.** When the machine lending Unity's engines is off or paused, the hub counts
  its node offline within a minute (`aiNodeOfflineMs`), refuses new engine calls at once instead of waiting, fails a
  job no node picks up within 40 s, and Unity says "my AI host is offline" plainly in her section and in the chat.
  Chat, the board, notes, Work's saved conversation, sign-in and people's own AI keys never wait on it. Checks R138.
- **Gee's PC after the move runs the AI node**: `bridge/start-node.bat` / `.sh`, `bridge/ai-node.example.json`; the
  autostart launcher and the heart start the node when `bridge/ai-node.json` exists (the hub otherwise); the node has
  a single-instance lock (`bridge/ai-node.lock`), so a second copy just closes.
- `node bridge/worktree.js repair [--repo <host folder>]`: after the host folder is renamed or moved (it became
  `VibeRoller` today), every person's worktree pointer is fixed; a Work run also heals its own worktree by itself.

### Fixed
- The GitHub Pages workflow ran on Forgejo too (and failed there); it now runs on GitHub only.
- Gee's autostart launcher pointed at the old `Mills` folder after the rename.

### Changed
- Modules: bridge/ai-node.js 1.1.0, bridge/ai-nodes.js 1.1.0, bridge/assistant.js 1.1.1, bridge/server.js 1.4.1,
  bridge/worktree.js 1.1.0. The deploy workflow now makes one SSH call to the key's fixed command.

## 1.4.0 — 2026-10-18

### Added
- **The new repo:** https://git.unityailab.com/GFourteen/VibeRoller (Forgejo), created through Forgejo's API
  and filled with main, develop and the work branches. Every release now goes to it as well as to the
  original Forgejo repo and GitHub (the go-live script pushes to every remote).
- **The server kit** (`deploy/`, hand-off in `deploy/README.md`): a Forgejo workflow that deploys every push to
  `main` (fast-forward the live checkout, check the scripts, graceful restart), off until the repo variable
  `VIBEROLLER_DEPLOY` is `on`; a locked-down systemd service (its own user, writes only under `/srv/viberoller`,
  no privileges); an nginx site (TLS, streaming unbuffered, WebSocket-ready, `/internal/` blocked, forged
  forwarding headers dropped); the server's own settings; the steps for the data move with Gee's approval.
- **Server mode:** `bridge/config.local.json` (gitignored) is laid over `bridge/config.json`; `publicUrl` gives
  the hub a fixed address (its page learns it, that origin may call the API), `behindProxy` treats nginx-forwarded
  requests as coming from outside.
- **AI nodes:** `bridge/ai-node.js` lends a machine's local engines (Unity's Ollama brain, image, voice, speech)
  to a hub running elsewhere, connecting out over HTTPS with its own name + secret; the hub (`bridge/ai-nodes.js`,
  `assistant.via = "node"`) sends only engine names and paths. The knife pauses a node. `/api/check` lists nodes.
  The throwaway test hub now runs every Unity check through a real node. Checks R137.

### Changed
- Modules: bridge/ai-node.js 1.0.0 (new), bridge/ai-nodes.js 1.0.0 (new), bridge/assistant.js 1.1.0,
  bridge/common.js 1.1.0, bridge/server.js 1.4.0.
- Hub law 10 now names the third remote (`viberoller`).

## 1.3.1 — 2026-10-18

### Fixed
- The version checks (R132, R133) counted Windows line endings as a change. `.bat`, `.cmd` and `.ps1`
  files are checked out with CRLF on purpose (`.gitattributes`), so the checks now compare files with line
  endings ignored. No module changed.

## 1.3.0 — 2026-10-18

### Added
- Autostart, so the host is always there for AI: `bridge/autostart-windows.cmd` puts a launcher into the
  Windows Startup folder that opens `start.bat` minimized at every sign-in (`remove` undoes it), and
  `bridge/viberoller.service` does the same on Linux as a systemd user service, at boot with lingering on.
  A second copy is harmless. Gee's PC already has the launcher.
- The host's AI switch and the host tools. `start-viberoller-host.exe` (black heart) and
  `stop-viberoller-host.exe` (knife) switch THIS machine's AI hosting on and off, never the system. Stopping
  pauses only the AI that runs here: Work runs on the host's Claude, the API's answers from it, Unity's
  assistant and Unity in the chat (who says she is paused). Chat, the board, calls, notes and people's own
  AI keys keep working for everyone. Starting brings it back at once, and starts VibeRoller here if it is
  not running. Build them once with `bridge/host-tools/build.cmd`, which draws the icons and compiles both
  tools with the C# compiler that ships with Windows, then puts shortcuts on the Desktop. Linux twins:
  `start-viberoller-host.sh` / `stop-viberoller-host.sh`. `/api/check` reports `aiHost`. Regression check
  R136. Modules: bridge/server.js 1.3.0, bridge/providers.js 1.1.0.

### Changed
- **Mills is now VibeRoller.** The new name shows everywhere people see it: the site, the sign-in card, the
  menu, Settings, the installed app (now "VibeRoller Chat"), the team-chat welcome lines, Claude's and
  Unity's instructions, the hub's messages and the README. The everyone-server takes the name once. Stored
  names stay as they were so nothing breaks: the `mills` account and server id, conversation ids, folders,
  `MILLS_*` settings and the `X-Mills-*` internal headers. Older sections of this changelog keep the old name.
- Modules: bridge/assistant.js 1.0.1, bridge/board-mcp.js 1.0.1, bridge/guild-perms.js 1.1.1,
  bridge/guilds.js 1.1.1, bridge/openai.js 1.0.1, bridge/pc-tools-mcp.js 1.0.1, bridge/run.js 1.0.1,
  bridge/server.js 1.2.1, bridge/team-mcp.js 1.0.1, bridge/team.js 1.0.1, web/app.js 1.0.1,
  web/board.js 1.0.1, web/calls.js 1.0.1, web/guild-settings.js 1.1.1, web/guilds.js 1.0.2,
  web/index.html 1.1.1, web/md.js 1.0.1, web/notes.js 1.0.1, web/polish.css 1.0.1, web/profile.js 1.0.1,
  web/sw.js 1.0.1 (app cache renamed, so installed apps refresh).
- Work runs may now also create Forgejo repos and inspect them (`fj repo create`, `fj repo view`,
  `fj whoami`), and manage git remotes, push, fetch and list remote branches (`git remote`, `git push`,
  `git fetch`, `git ls-remote`). Needed for the VibeRoller repo, because Forgejo does not create repos
  on push. No module changed.

## 1.2.0 — 2026-10-18

### Added
- Work keeps your place. The conversation on screen and your message queue, including a pending "Send now",
  are kept on the hub per person, in your own profile folder. They survive hub restarts, page reloads,
  closing the browser and switching devices.
- Opening Work brings back your previous conversation with its saved-session title, and Claude continues it.
  Queued messages come back too and start running. "New chat" clears the saved conversation.
- New module bridge/work-state.js 1.0.0 (routes /api/work/current and /api/work/queue, with size caps).
- Regression check R135: the conversation and the queue come back unchanged after a hub restart, and belong
  only to their person.

### Changed
- Modules: bridge/server.js 1.2.0, web/index.html 1.1.0.

## 1.1.0 — 2026-10-18

### Added
- The Mills server can have a named owner, shown to everyone, and the owner can name co-owners like on any
  other server. The hub's admin accounts keep owner rights there, so the host can always recover it. The
  Mills server can be handed on (Server Settings → Ownership) but never deleted.
- Host-set owners: `bridge/server-owners.json` (gitignored, so names stay off the remotes) gives any server
  its owner and co-owners when the hub starts. Each entry applies once, so later changes in Server Settings
  stick. Unknown accounts are skipped, and the audit log shows the change by "host".
- On this hub: Gee is the Mills server's owner, with Mills and Sponge as co-owners.
- Regression check R134.

### Changed
- Modules: bridge/guild-perms.js 1.1.0, bridge/guilds.js 1.1.0, bridge/server.js 1.1.0,
  web/guild-settings.js 1.1.0, web/guilds.js 1.0.1 (the OWNER tag shows on the Mills server too).
- The regression runner starts its throwaway hub with a pre-made server and a seed file (R113 ignores it).

## 1.0.1 — 2026-10-18

### Added
- Regression check R133: a change against production without a higher project version and its dated section
  at the top of this file fails the suite.

### Changed
- Hub law 15: every change of any tracked file (code, page, README, docs, tests, workflows) is logged here in
  the same commit, and moves the project version (PATCH at least). No module changed, so every module stays
  at its version.
- README: the Versions section names the changelog rule.
- Regression check R111 (the OpenAI-compatible API) failed once with "key none" and passed on the rerun; it now
  prints the hub's answer when making the key fails, so the next time shows the cause.

## 1.0.0 — 2026-10-18

The first versioned release: everything Mills does today, with every module at 1.0.0.

### Added
- Versioning itself: `versions.json` (project + 38 modules), this changelog, the version in Settings (site and
  the Windows / Linux app) and in `/api/check`, and a regression check (R132) that every changed module and the
  project move to a higher version with a changelog section.

### In this release (already shipped before versioning)
- Work: Claude Code in the browser with per-person worktrees, files, editor, past sessions, shared sessions,
  slash commands, usage bars, the OpenAI-compatible API with per-person keys, AI providers, My Forgejo.
- Chat: end-to-end encrypted, Discord-shaped: servers with built-in role levels (Owner, Co-owner, Super Admin,
  Admin, Super Moderator, Moderator, Member, @everyone), Discord's permission model with channel overwrites,
  invites (links, expiry, uses, temporary), password lock, moderation (timeout, mute, kick, ban), pins,
  slowmode, welcome / rules channels, coloured and mentionable / self-assignable roles, groups, private
  messages, calls with theater and screen share, YouTube embeds, markdown with Mermaid and KaTeX, Unity as a bot.
- Profiles (bio, pronouns, status, links, banner, local time, picture) apart from app settings.
- Board, Calendar, My day, Notes, Forgejo issue mirroring, the Unity assistant.
- Mills Chat, the installable app for Windows and Linux, with its own user panel.
- The look-and-feel layer (theme-driven, 58 custom icons) and themed scrollbars.
