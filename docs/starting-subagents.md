# Starting subagents inside a Work run

A Work run's `swarm` tool (spawn / await_members / stop) talks to a LOCAL agent daemon over a unix socket at
`$JCODE_RUNTIME_DIR/jcodepgm.sock`. The hub's PGM server is a different program (one `jcodepgm server --listen ... --hub
...` per hub, HTTP only), so `swarm spawn` answers

    Failed to spawn agent: jcode server is not running; start it with jcode server start

even though the run itself is a `jcodepgm run` child of that server, and `jcode` is not even the binary's name here
(`/srv/apps/VibeRoller/tools/jcodepgm/jcodepgm`; `jcodepgm serve` is the daemon subcommand).

## What works (checked 2026-12-15, VibeRoller 5.101.0)

```
R=/srv/apps/VibeRoller/tools/jcodepgm/jcodepgm
PID=<your run's own `jcodepgm run ...` process>
env JCODE_PGM_RUN_URL=$(tr '\0' '\n' < /proc/$PID/environ | sed -n 's/^JCODE_PGM_RUN_URL=//p') \
    JCODE_PGM_RUN_TOKEN=<JCODE_PGM_RUN_TOKEN_1c9a4d_40>
    nohup $R serve -p viberoller > /tmp/jcodepgm-serve.log 2>&1 &
```

The daemon binds `$JCODE_RUNTIME_DIR/jcodepgm.sock` (the run's runtime dir, e.g.
`/srv/apps/VibeRoller/pgm-server/homes/<user>/run`), which is what the swarm tool connects to. The run's provider
variables are required: without them the daemon refuses `-p viberoller` with "sign in to VibeRoller first", and a hub
machine usually has no provider keys of its own (`jcodepgm accounts list` empty). With them a spawned worker runs on the
same model and token budget as the run.

Then `swarm spawn label=<lane> prompt=<brief> working_dir=<worktree>`, `swarm list`, `await_members` on the session ids,
and `swarm stop target_session=<id>` per worker when its lane is done (a finished worker stays parked; `stop` rejects
`session_ids`).

## Traps

- Two workers editing one file lose each other's edits (seen on `bridge/test/regress.js`, `work.rs`, `web/index.html`):
  one lane, its own files, and the lead reviews and wires the joins.
- A worker told "do not run the suite" cannot verify its own page changes: the lead runs `--only R<id>` in both modes.
- Never kill a suite run: it leaves its scratch hub and a `/tmp/vr-trial-*` copy, and R178 then reports "copies left 1".
  `ps -ef | grep mills-test-` and `pkill -f mills-test-` clean up.
- `pkill -f "node -e"` to stop a stray one-liner also kills the run's MCP servers, which then answer `Not found` until
  `mcp reload`.
