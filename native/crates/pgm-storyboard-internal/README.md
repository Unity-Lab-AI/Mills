# pgm-storyboard-internal (PGM_Storyboard_Internal)

A shared thinking surface over a folder of files, for people and AI (board T-461, phase 1; the idea:
plans/storyboard-and-company.md; the contract every part builds to: plans/storyboard-contract.md). One library behind
the VibeRoller hub's `/api/storyboard/*`, `jcodepgm storyboard serve`, the Jcode PGM plugin's tools and the web UI's
command JSON. Uses Core (json, sha256, time) and Workflow (the export) only; serde / serde_json besides, no other crate.

```rust
use pgm_storyboard_internal::{Service, Reply, call_tool, tool_specs};

let svc = Service::new("/path/to/folder");                         // boards live in <folder>/.storyboard/
// an HTTP host: forward the request (paths relative to the mount), get a status + JSON or bytes back
match svc.handle("POST", "board/apply", "", br#"{ "name": "plan", "etag": "...", "commands": [...] }"#, "sponge") {
    Reply::Json(status, body) => { /* answer it */ }
    Reply::Bytes { status, mime, headers, bytes } => { /* a file: content-type = mime, plus the headers */ }
}
// board/watch blocks up to 25 s: call handle for it on a blocking thread (tokio: spawn_blocking), or svc.watch(name, etag, ms)
// a tool host (the hub's Work tools, Jcode PGM's plugin, `jcodepgm mcp serve`): the same tools everywhere
for t in tool_specs() { /* name, description, inputSchema */ }
let answer = call_tool(&svc, "storyboard_add", &args, "jcode:deepseek@team-openrouter", true);  // { ok, id, etag, proposed }
```

Without HTTP, the pieces are plain functions: `model::normalize(&json) -> Doc`, `ops::apply(&doc, &commands)`,
`ops::propose(..)`, `ops::accept / reject`, `file::read_board / write_board / safe_path / list_files / watch`,
`layout::breakdown / near / free_spot / fit_bounds`, `outline::outline / search`, `export::to_workflow / to_markdown`,
`ask::prompt / prompt_parts / parse`.

## What the contract left open: the decisions here (the JavaScript side must match)

**Ids.** One counter (`seq`), a prefix per kind: `c` card, `i` image, `f` frame, `t` thread, `r` reply, `s` sticky,
`o` outline, `l` link; `nextId` as the editor core's (seq goes up until the id is free). An explicit `id` in `add` /
`connect` / `group` does **not** move `seq` (the editor core's behaviour; `normalize` catches it up on read, and the
service re-normalizes before it hands out an etag, so a returned etag always equals the etag of the file read back).

**Coordinates are relative to the parent.** `group` makes a **frame** (the storyboard's container, not a `group`
kind) 16 px around the items and turns the members' coordinates frame-relative; `ungroup` and `attach` convert back,
so an item never jumps on the board. `ungroup` works on any container (frame or thread) and drops the links to the
container itself. `move` shifts only the ids whose ancestor is not also listed (the editor core's `topOnly`).

**Container rules.** A `frame` holds anything but a `reply`; a `thread` holds only `reply`; a `reply` must have a
thread parent (`add` without one is refused: "a reply belongs in a thread"). The parent of `add` / `paste` / `attach`
must be a frame or thread ("parent is not a frame or thread: X"). An item cannot be attached inside itself.

**Links.** `connect` accepts `"c1"`, `"c1.out"` or `{ item, port }` on each end (the port defaults to `out` at the
source, `in` at the target; any other port is refused as the core does: `c1 has no output "x"`). Items in different
frames may be linked (the contract: any item to any item). `props.kind` defaults to `flow`; the same two items may carry
one link per kind ("already connected" is the same ends with the same kind). `normalize` gives a link without a kind
`kind: "flow"`. `setLinkProp` may not empty `kind` ("kind is required").

**Prop defaults** on `add`: card `{ status: "idea", tags: [] }`, frame `{ title: "Frame" }`, outline `{ items: [] }`,
the rest none. Schemas (the editor core's subset: type, enum, min / max, lengths, items, pattern, required) are in
`model::KINDS`; `pattern` is only used for colours (`#4a7` or a lower-case name) and nothing else is pattern-checked.
Unknown props are allowed (unknown fields are kept everywhere).

**paste** defaults `dx` / `dy` to 20 when absent (the editor core's grid default; the library itself never snaps).

**Proposals.** `ghost` is `{ by, at, was? }`: `was` is the item or link as it was before a proposed **change**
(absent on a proposed addition). `reject` restores `was` when it is there and deletes otherwise (an item with
everything inside it and its links). `accept` and `reject` are also **commands** (`{ type: "accept", ids }`,
`{ type: "reject", ids }`), so a UI gets them as undo steps; both refuse an id that is not a proposal. `setGhost`
takes items and links; `at` defaults to now when absent.

**by / at.** The service stamps `by` (the body's `by`, else `who`) and `at` (now) on every item and link a patch
added or changed; nothing else is touched. `propose` needs a `by`. A fixture may carry a top-level `by` / `at` to
test the stamping.

**Who proposes.** A `by` with a colon (`jcode:deepseek@team-openrouter`, `claude:opus-5.5`) is a model; its tool
calls land as proposals when `meta.storyboard.aiProposes` says so (the host's default when the meta does not say; the
contract's default is true). The `breakdown` route takes an optional `propose: bool` that overrides this.

**The file.** `items` and `links` entries are one line each, sorted by id, keys in a fixed order (id, kind, x, y, w,
h, parent, from, to, props, by, at, ghost, then the rest sorted), nested values canonical; `meta` and unknown top-level
fields pretty with sorted keys. Whole numbers are written without `.0` (as JavaScript writes them), so canon strings
and files agree between the two implementations. Writes are atomic (temp file + rename).

**Files.** `POST file` takes `{ path, text }` or `{ path, base64 }` (an image dropped on the board); writes into
`.storyboard/` are refused (boards go through the board routes). `GET file` answers `x-sb-kind` and `cache-control:
private, no-store` as headers in `Reply::Bytes`. `GET board`'s `files` lists each referenced `file` with kind, size,
mtime, and `missing: true` when it is not on disk. A path with `\` is read as a Windows path; `..`, absolute paths,
drive letters, NUL and symlinks leading out of the root are refused with 400.

**etag.** Checked when the body gives one (409 with `{ error, etag, doc }` when stale); a write without an etag is
unconditional (the tools always read first and pass what they read).

**Watch.** A stat every 500 ms on the board file; the file is only read (and hashed) when its mtime or size moved.
`max` (ms) in the query, capped at 25 s. Blocking by design (no tokio in this crate).

**Export.** Workflow: cards become `prompt` nodes (config `user` = text, else "Read <file>" / "See <url>", else the
title), stickies / images / outlines `note` nodes; `flow` links between prompts become wires `a.text → b.in`; prompts
with no incoming flow are fed by `start.inputs`, those with no outgoing flow feed `end.result`, so the draft validates
(`pgm-workflow-internal::validate`). Links touching a note are not wires; frames, threads and replies are left out.
Markdown: a frame is a heading with its items in reading order (nested frames one level deeper), a card a heading
with a meta line (status, owner, file, link, tags), its text and the thread replies about it as quotes, an outline a
task list, a sticky a quote.

**Outline / search.** Frames first, items in reading order (top to bottom, left to right), replies by `order`,
threads shown under the item they are `about`. `search` wants every word (case-insensitive) in title, text, file,
url, caption, owner, tags or outline items; title hits sort first.

**Tools.** `storyboard_reply` makes the thread when there is none (placed `near` the item, same level, `about` set),
adds the reply with `order` = max + 1 and grows the thread to fit; no `answers` link is made (the kind stays for
explicit use). `storyboard_add` without `x`, `y`: `near` an item (right of it, else below), else under everything at
that level. `storyboard_export { what: "markdown", ids }` takes the first id.

## Fixtures (`tests/fixtures/*.json`)

`{ about, doc, commands, expect, by?, at? }`. `doc` is normalized first (terse is fine); `expect` is the whole document
after the commands, compared as canonical JSON exactly as written, or `{ error, index?, path? }`. The JavaScript editor
core runs the same files (R453 style). `cargo test -p pgm-storyboard-internal` runs them (`tests/fixtures.rs`) with the
unit tests.
