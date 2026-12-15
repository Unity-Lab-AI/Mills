#!/usr/bin/env node
// Stand-in for `claude -p --output-format stream-json` used ONLY by the regression runner's
// throwaway hub. Speaks the same NDJSON events the web app reads, costs nothing, touches nothing.
//   message contains "SLOW"   → waits 4 s before answering (busy / 409 / stop / deferred restart)
//   message contains "SLOWER" → waits 15 s (a run that several hub calls must still find running, R284)
//   message contains "ASSISTTOOL" → adds a task through the Unity section's tool relay
//   message contains "PCTOOL" → calls the pc "list" tool through the hub, like the real MCP relay
//   message contains "CLAUDETOOL" → runs one fake tool (Bash) before answering
//   message contains "DENIED" → the result says a tool was refused for want of permission (permission_denials)
//   message is an agent message ("[agent message · from @…") → answers an ask / review (or an ECHO) with agent_reply
//   message contains "USAGE"  → reports token usage (54,000 of a 200,000 context window) and a
//                               5-hour rate-limit event (42% used, resets in 2 h), like the real stream
// The answer echoes the model and the working folder (cwd) so the runner can check both.
'use strict';
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');

const argv = process.argv.slice(2);
const opt = (n) => { const i = argv.indexOf(n); return i >= 0 ? argv[i + 1] : ''; };
const model = opt('--model') || 'default';
const session = opt('--resume') || 'fake-' + crypto.randomBytes(6).toString('hex');
const out = (ev) => process.stdout.write(JSON.stringify(ev) + '\n');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let input = '';
// T-492: a streamed-input run (`--input-format stream-json`) gets one JSON line per message and the hub keeps the pipe
// open, so this fake answers the FIRST line as it has always answered a message, answers any later line (an interject) at
// once, the way a real run reads it at its next pause, and does not wait for the end of input before it starts.
const STREAM = opt('--input-format') === 'stream-json';
// T-492: the hub asks a binary whether it takes streamed input by running it with --help (it does that once per command,
// before it starts a run that way). The real claude lists the flag; this fake must answer the same, or no run here streams.
if (argv.includes('--help')) { console.log('Usage: claude [options]\n  --input-format <format>   text (default) or stream-json\n  --output-format <format>  text (default) or stream-json'); process.exit(0); }
const contentOf = (line) => { try { const v = JSON.parse(line), m = v.message || {}; return typeof m.content === 'string' ? m.content : (Array.isArray(m.content) ? m.content.map((b) => b.text || '').join('') : line); } catch { return line; } };
let started = false;
const extra = [];
async function answer() {
  out({ type: 'system', subtype: 'init', session_id: session, model });
  if (input.includes('SLOWER')) await sleep(15000); else if (input.includes('SLOW')) await sleep(4000);
  // "DENIEDFIRST" (R484): a turn that ends with a refused tool first (a result with permission_denials, as a real run sends after each
  // turn), then the rest of the run goes on: what this run sends next comes right after a refusal
  if (input.includes('DENIEDFIRST')) { out({ type: 'result', subtype: 'success', is_error: false, duration_ms: 1, num_turns: 1, session_id: session, uuid: crypto.randomUUID(), result: '', permission_denials: [{ tool_name: 'Bash', tool_use_id: 'toolu_denied_first', tool_input: { command: 'rm -rf build' } }] }); await sleep(400); }
  // PGM Storyboard's ask (T-461, R899): the hub asks the person's AI with the library's prompt (its system part, given as
  // --append-system-prompt, opens "You work on a storyboard"); the fake answers the JSON it asks for, in prose and a fence as a
  // real model would, with one command any board takes (a card with its own id) and the person's words as its text
  if (/^You work on a storyboard/.test(opt('--append-system-prompt'))) {
    const said = ((input.match(/The person says:\n([\s\S]*)$/) || [])[1] || 'asked').trim().slice(0, 80);
    // 5.93.0 (R900): the earlier turns of the board's chat come before the message; the fake says how many it saw
    const earlier = ((input.match(/Earlier in this conversation[^\n]*\n([\s\S]*?)\n\nThe person says:/) || [])[1] || '').split('\n').filter((l) => /^(Person|AI): /.test(l)).length;
    const answer = { text: 'One more card, as asked.' + (earlier ? ' (after ' + earlier + ' earlier turns)' : ''), commands: [{ type: 'add', kind: 'card', id: 'ai1', x: 400, y: 0, props: { title: 'From the fake AI', text: said } }] };
    out({ type: 'assistant', session_id: session, message: { model, content: [{ type: 'text', text: 'Here is one idea.\n```json\n' + JSON.stringify(answer) + '\n```\n' }] } });
    out({ type: 'result', subtype: 'success', is_error: false, duration_ms: 1, session_id: session, uuid: crypto.randomUUID(), result: 'storyboard answer' });
    return;
  }
  // the prompt enhancer (5.35.0, R497): its own system prompt; it answers with what it was given and how it was started
  if (argv.includes('--system-prompt')) {
    const sys = opt('--system-prompt');
    // the /transfer handoff writer (T-375, R615): "HANDOFFFAIL" in what it gets = it fails (the hub then builds a plain handoff)
    if (input.includes('HANDOFFFAIL')) { out({ type: 'result', subtype: 'error_during_execution', is_error: true, session_id: session, result: 'the fake writer failed' }); return; }
    out({ type: 'result', subtype: 'success', is_error: false, session_id: session, result: 'ENHANCED:' + JSON.stringify({ input, cwd: process.cwd(), files: fs.readdirSync(process.cwd()), tools: argv.includes('--tools') ? opt('--tools') : null,
      resume: argv.includes('--resume'), mcp: argv.includes('--mcp-config'), noPersist: argv.includes('--no-session-persistence'), keeps: /KEEP EVERYTHING THE PERSON SAID/.test(sys), writer: /You are a handoff writer/.test(sys), model }) });
    return;
  }
  if (input.includes('PCTOOL')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.pc.env;
    const r = await fetch((process.env.FAKE_CLAUDE_BRIDGE || env.MILLS_BRIDGE) + '/internal/pc-tool', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name: 'list', args: { path: '' }, ...(env.MILLS_SESSION ? { session: env.MILLS_SESSION } : {}) }), // as pc-tools-mcp.js sends it
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'PC:' + JSON.stringify(r) }] } });
  }
  // "MACHTOOL=<hex>" (T-308): relay probes with the run's own credentials, each as the spec says, printing every HTTP status + body.
  // The hex is a JSON array of { route: 'pc-tool' | 'board' | 'team', body, secret?: 'run' | <literal>, account?: <header> | null (none),
  // session?: 'run' }; "run" is the secret / session of THIS run's MCP config (env.MILLS_INTERNAL / MILLS_SESSION).
  if (/MACHTOOL=[0-9a-f]+/.test(input)) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.pc.env;
    const probes = JSON.parse(Buffer.from(input.match(/MACHTOOL=([0-9a-f]+)/)[1], 'hex').toString('utf8'));
    const res = [];
    for (const p of probes) {
      const h = { 'Content-Type': 'application/json', 'X-Mills-Internal': p.secret === undefined || p.secret === 'run' ? env.MILLS_INTERNAL : p.secret };
      const acct = p.account === undefined ? env.MILLS_ACCOUNT : p.account; if (acct !== null) h['X-Mills-Account'] = acct;
      const body = { ...(p.body || {}), ...(p.session === 'run' && env.MILLS_SESSION ? { session: env.MILLS_SESSION } : {}) };
      const r = await fetch(env.MILLS_BRIDGE + '/internal/' + (p.route || 'pc-tool'), { method: 'POST', headers: h, body: JSON.stringify(body) })
        .then(async (x) => ({ status: x.status, body: await x.json().catch(() => ({})) })).catch((e) => ({ status: 0, body: { error: e.message } }));
      res.push(r);
    }
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'MACH:' + JSON.stringify(res) }] } });
  }
  // "ASKTOOL" (T-245): ask the person two questions through the team MCP relay's ask_user and print the answers.
  // "ASKTOOL TIMEOUT": a 2-second timeout (the defaults must come back). "ASKTOOL POLL": polls every second like the MCP relay does.
  if (input.includes('ASKTOOL')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.team.env;
    const tool = (args) => fetch(env.MILLS_BRIDGE + '/internal/team', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name: 'ask_user', args, ...(env.MILLS_SESSION ? { session: env.MILLS_SESSION } : {}) }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const timeout = input.includes('ASKTOOL TIMEOUT'), poll = input.includes('ASKTOOL POLL');
    let r = await tool({ title: 'r210', ...(timeout ? { timeoutSec: 2 } : poll ? { timeoutSec: 30, pollSec: 1 } : {}), questions: [
      { id: 'which', text: 'Which way?', kind: 'single', options: ['left', { id: 'right', label: 'Right', hint: 'the other one' }], default: 'right' },
      { id: 'what', text: 'Which parts?', kind: 'checklist', options: ['a', 'b', 'c'], default: ['a', 'c'] }] });
    while (r.ok && r.result && r.result.pending) r = await tool({ poll: r.result.id, ...(poll ? { pollSec: 1 } : {}) });
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'ASK:' + JSON.stringify(r) }] } });
  }
  // "RULETOOL <json>" (T-396): { calls: [{ name, args }], has: ["text", …] }: calls the rules tools through the team relay one
  // after another and prints their results, which of the texts its system prompt holds, and whether Claude's auto-memory is off.
  if (input.includes('RULETOOL')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.team.env;
    // the spec is the rest of its line (the hub may add lines of its own to a message, such as the worktree's freshness)
    let spec = {}; try { spec = JSON.parse(input.slice(input.indexOf('RULETOOL') + 8).split('\n')[0].trim() || '{}'); } catch { spec = {}; }
    const results = [];
    for (const c of spec.calls || []) {
      results.push(await fetch(env.MILLS_BRIDGE + '/internal/team', {
        method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
        body: JSON.stringify({ name: c.name, args: c.args || {}, ...(env.MILLS_SESSION ? { session: env.MILLS_SESSION } : {}) }),
      }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message })));
    }
    const sys = opt('--append-system-prompt') || '';
    const has = Object.fromEntries((spec.has || []).map((t) => [t, sys.includes(t)]));
    // T-398: which texts the turn itself carries (the knowledge looked up for the message travels with it)
    const turn = input.slice(input.indexOf('\n') + 1 || input.length); // not the spec line itself
    const inputHas = Object.fromEntries((spec.inputHas || []).map((t) => [t, turn.includes(t)]));
    // "lookup": whether the turn came with a knowledge lookup at all (a spec without words of its own to match)
    const looked = spec.lookup ? { block: turn.includes('[Knowledge looked up for this message'), ids: [...turn.matchAll(/\n- \[([^\]]+)\] /g)].map((m) => m[1]) } : undefined;
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'RULE:' + JSON.stringify({ results, has, inputHas, looked, noMemory: process.env.CLAUDE_CODE_DISABLE_AUTO_MEMORY || '' }) }] } });
  }
  // "PLANDRAFT" (T-279): a planner run shows a draft through the team relay's plan_draft and prints the result (the hub writes it once approved).
  // "PLANTOPIC=<word>" names the plan; "PLANCHANGE=T-n" adds a change to that existing task (tied to the 1st parent when "PLANCHANGEPARENT");
  // "PLANDIRECT" first tries task_create itself (refused for a planner); "PLANTWICE": when the person asks for a change, drafts again.
  if (input.includes('PLANDRAFT')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.team.env;
    const call = (route, name, args) => fetch(env.MILLS_BRIDGE + '/internal/' + route, {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args, ...(env.MILLS_SESSION ? { session: env.MILLS_SESSION } : {}) }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const topic = (input.match(/PLANTOPIC=([a-z0-9]+)/) || [])[1] || 'r305';
    const change = (input.match(/PLANCHANGE=(T-\d+)/) || [])[1];
    const rep = {};
    if (input.includes('PLANDIRECT')) { const d = await call('board', 'task_create', { title: 'planner direct ' + topic }); rep.direct = d.ok ? 'made' : d.error; const m = await call('board', 'task_update', { id: change || 'T-1', title: 'x' }); rep.directUpdate = m.ok ? 'done' : m.error; const g = await call('board', 'board_list', {}); rep.listOk = g.ok; }
    const draft = (n) => ({ title: 'Plan ' + topic, sourceText: 'Idea one: the alpha.\n\nIdea two: the beta, blocked on the alpha. (' + topic + ' ' + n + ')', parents: [
      { title: 'Alpha ' + topic, body: 'What: alpha.', owner: 't-user', labels: ['viberoller'], priority: 1, subtasks: [{ title: 'spec', owner: 't-user' }, { title: 'build', owner: 'mills', priority: 3 }] },
      { title: 'Beta ' + topic, body: 'What: beta.', owner: 'mills', priority: 3, blockedOn: 'Alpha ' + topic, subtasks: [{ title: 'ui' }] },
      { title: 'Gamma ' + topic, body: 'What: gamma.', owner: 't-user', subtasks: [{ title: 'only' }] }],
      existingChanges: change ? [{ id: change, change: { labels: ['planned-' + topic], priority: 2 }, reason: 'the plan touches it', ...(input.includes('PLANCHANGEPARENT') ? { parent: 0 } : {}) }] : [],
      notPlanned: [{ text: 'a vague wish', why: 'too vague' }] });
    let r = await call('team', 'plan_draft', draft(1));
    while (r.ok && r.result && r.result.pending) r = await call('team', 'plan_draft', { poll: r.result.id });
    if (input.includes('PLANTWICE') && r.ok && r.result && r.result.changeRequested) {
      rep.first = r.result.comment;
      r = await call('team', 'plan_draft', draft(2));
      while (r.ok && r.result && r.result.pending) r = await call('team', 'plan_draft', { poll: r.result.id });
    }
    rep.result = r;
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'PLAN:' + JSON.stringify(rep) }] } });
  }
  // "BOARDTOOL": act on the team board through the board MCP relay, like Claude in a Work run:
  // create a task, claim it, add a progress note.
  if (input.includes('BOARDTOOL')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.board.env;
    const tool = (name, args) => fetch(env.MILLS_BRIDGE + '/internal/board', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const made = await tool('task_create', { title: 'agent task r70', labels: ['agent'] });
    const id = made.ok ? made.result.task.id : '';
    const claimed = await tool('task_claim', { id, minutes: 5 });
    const noted = await tool('task_update', { id, appendNote: 'progress from the agent r70' });
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'BOARD:' + JSON.stringify({ id, made: made.ok, claimed: claimed.ok, noted: noted.ok }) }] } });
  }
  // "BOARDARCHIVE": the archive through the board MCP relay (T-190): finish a task, archive it, find it, restore it.
  if (input.includes('BOARDARCHIVE')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.board.env;
    const tool = (name, args) => fetch(env.MILLS_BRIDGE + '/internal/board', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const made = await tool('task_create', { title: 'agent archive r487' });
    const id = made.ok ? made.result.task.id : '';
    const early = await tool('task_archive', { id });
    await tool('task_complete', { id });
    const arch = await tool('task_archive', { id });
    const listed = await tool('board_list', {});
    const found = await tool('board_archived', { q: 'r487' });
    const back = await tool('task_restore', { id, status: 'todo' });
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'ARCH:' + JSON.stringify({ id, early: early.ok ? 'archived' : early.error, archivedAt: arch.ok ? arch.result.task.archivedAt : arch.error,
      onBoard: listed.ok ? listed.result.tasks.some((t) => t.id === id) : listed.error, found: found.ok ? found.result.tasks.map((t) => t.id) : found.error, restored: back.ok ? back.result.task.status : back.error }) }] } });
  }
  // "BOARDHOLD" (T-266): create a task and claim it, then end the run still holding it ("BOARDHOLD RELEASE": release it first).
  // "BOARDPICK=T-n": claim that task (printing the handoff the claim answers), then release it with a handoff of its own.
  if (input.includes('BOARDHOLD') || /BOARDPICK=T-\d+/.test(input)) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.board.env;
    const tool = (name, args) => fetch(env.MILLS_BRIDGE + '/internal/board', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const rep = {};
    if (input.includes('BOARDHOLD')) {
      const made = await tool('task_create', { title: 'agent holds r517' });
      rep.id = made.ok ? made.result.task.id : '';
      rep.claimed = (await tool('task_claim', { id: rep.id, minutes: 30 })).ok;
      if (input.includes('BOARDHOLD RELEASE')) rep.released = (await tool('task_release', { id: rep.id })).ok;
    } else {
      rep.id = input.match(/BOARDPICK=(T-\d+)/)[1];
      const c = await tool('task_claim', { id: rep.id, minutes: 10 });
      rep.claimed = c.ok; rep.handoff = c.ok ? c.result.handoff : c.error;
      const r = await tool('task_release', { id: rep.id, handoff: { done: 'r516 the agent did the second half', state: 'branch agents/r516; clean', next: 'r516 review it', questions: ['r516 ship it?'] } });
      rep.released = r.ok; rep.after = r.ok ? r.result.handoff : r.error;
    }
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'HOLD:' + JSON.stringify(rep) }] } });
  }
  // "PLANASSESS": re-assess the board through the team relay (T-280): the proposals, as the planner gets them.
  if (input.includes('PLANASSESS')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.team.env;
    const r = await fetch(env.MILLS_BRIDGE + '/internal/team', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name: 'plan_assess', args: {} }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'ASSESS:' + JSON.stringify(r.ok ? { proposals: r.result.proposals } : { error: r.error }) }] } });
  }
  // "BOARDPLAN": plan with the board like Claude would: create with a text due date, read the calendar,
  // move a task, delete one, make a board, and set / clear a due date by text.
  if (input.includes('BOARDPLAN')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.board.env;
    const tool = (name, args) => fetch(env.MILLS_BRIDGE + '/internal/board', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const made = await tool('task_create', { title: 'plan r116', due: 'tomorrow', priority: 2 });
    const id = made.ok ? made.result.task.id : '';
    const cal = await tool('board_calendar', { from: 'today', to: '+7d' });
    const moved = await tool('task_move', { id, status: 'review', index: 0 });
    const redue = await tool('task_update', { id, due: 'next friday' });
    const undue = await tool('task_update', { id, due: 'none' });
    const badDue = await tool('task_update', { id, due: 'someday maybe' });
    const nb = await tool('board_new', { name: 'Plan Board r116' });
    const gone = await tool('task_delete', { id });
    const after = await tool('task_get', { id });
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'PLAN:' + JSON.stringify({ id, dueAt: made.ok ? made.result.task.dueAt : null, calDays: cal.ok ? cal.result.days.map((d) => d.day + ':' + d.tasks.length) : cal.error, movedTo: moved.ok ? moved.result.task.status : moved.error, redue: redue.ok ? redue.result.task.dueAt : redue.error, undue: undue.ok ? redue.result && undue.result.task.dueAt : undue.error, badDue: badDue.ok ? 'accepted' : badDue.error, board: nb.ok ? nb.result.boards.map((b) => b.id) : nb.error, deleted: gone.ok, afterGet: after.ok ? 'still there' : after.error }) }] } });
  }
  // "NOTESTOOL": team notes through the team MCP relay: write, list with search, read, delete.
  if (input.includes('NOTESTOOL')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.team.env;
    const tool = (name, args) => fetch(env.MILLS_BRIDGE + '/internal/team', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const w = await tool('notes_write', { path: 'plans/Claude Plan.md', text: '# Plan\n\nneedle-notes-r118 by claude' });
    const l = await tool('notes_list', { q: 'needle-notes-r118' });
    const r = await tool('notes_read', { path: 'plans/claude plan.md' });
    const bad = await tool('notes_write', { path: '../escape.md', text: 'x' });
    const d = await tool('notes_delete', { path: 'plans/Claude Plan.md' });
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'NOTES:' + JSON.stringify({ wrote: w.ok && w.result.by, listed: l.ok ? l.result.notes.map((n) => n.path) : l.error, read: r.ok ? r.result.text.includes('needle-notes-r118') : r.error, bad: bad.ok, deleted: d.ok }) }] } });
  }
  // "PLANNERPROBE" (T-275): what this run was handed (tools, permission mode, MCP servers, whether the prompt is the planner's), then
  // a notes_write outside plans/ and one inside it through the team relay, like a run trying a forbidden thing.
  // "PLANNERPC": one pc "write" call through the team server's env (a planner run has no pc server; the hub must still refuse).
  if (input.includes('PLANNERPROBE') || input.includes('PLANNERPC')) {
    const cfg = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers;
    const env = cfg.team.env;
    const call = (route, name, args) => fetch(env.MILLS_BRIDGE + '/internal/' + route, {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args, ...(env.MILLS_SESSION ? { session: env.MILLS_SESSION } : {}) }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const rep = { servers: Object.keys(cfg).sort().join('+'), allowed: opt('--allowedTools'), denied: opt('--disallowedTools'), perm: opt('--permission-mode'), planPrompt: /PLANNER MODE/.test(opt('--append-system-prompt')) };
    if (input.includes('PLANNERPC')) { const mach = (input.match(/PLANNERMACHINE=([a-z0-9-]+)/) || [])[1]; const r = await call('pc-tool', 'write', { path: 'x.txt', content: 'x', ...(mach ? { machine: mach } : {}) }); rep.pc = r.ok ? 'done' : r.error; }
    else {
      const bad = await call('team', 'notes_write', { path: 'planner-outside-r265.md', text: 'x' });
      const good = await call('team', 'notes_write', { path: 'plans/planner-inside-r265.md', text: '# plan r265' });
      const tricky = await call('team', 'notes_write', { path: 'plans/../planner-tricky-r265.md', text: 'x' });
      const board = await call('board', 'task_create', { title: 'planner task r265' });
      Object.assign(rep, { outside: bad.ok ? 'written' : bad.error, inside: good.ok ? 'written' : good.error, tricky: tricky.ok ? 'written' : tricky.error, board: board.ok ? 'made' : board.error });
    }
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'PLANNER:' + JSON.stringify(rep) }] } });
  }
  // "PLANNERPLAN" (T-276/277/278): what a planner session does first: the planner tools through the team relay (named with this
  // session), and the order the prompt tells it to use them in.
  if (input.includes('PLANNERPLAN')) {
    const cfg = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers;
    const env = cfg.team.env;
    const call = (name, args) => fetch(env.MILLS_BRIDGE + '/internal/team', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args, ...(env.MILLS_SESSION ? { session: env.MILLS_SESSION } : {}) }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const prompt = opt('--append-system-prompt') || '';
    const at = ['plan_glossary', 'plan_roles', 'plan_parse', 'plan_existing', 'plan_owner'].map((t) => prompt.indexOf(t));
    const gl = await call('plan_glossary', {}), ps = await call('plan_parse', { text: '--- opus\n[Hub relay tests]\nCheck the hub relay with tests.\n' }), ow = await call('plan_owner', { idea: { title: 'Hub relay tests' } });
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'PLANRES:' + JSON.stringify({ order: at.every((x) => x >= 0) && at.every((x, i) => i === 0 || x > at[i - 1]), basedOn: /blocked on[^.]*means based on/i.test(prompt), glossary: gl.ok ? gl.result.words.length : gl.error, ideas: ps.ok ? ps.result.ideas.length : ps.error, owner: ow.ok ? ow.result.owner : ow.error }) }] } });
  }
  // "TEAMMORE": the wider team tools: a channel + a group made by Claude, the hub picture, past-session search, the AIs available.
  if (input.includes('TEAMMORE')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.team.env;
    const tool = (name, args) => fetch(env.MILLS_BRIDGE + '/internal/team', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const ch = await tool('team_channel_create', { name: 'Claude Made', topic: 'r116' });
    const said = ch.ok ? await tool('team_say', { text: 'hello channel r116', conv: ch.result.conv }) : ch;
    const grp = await tool('team_group_create', { members: ['t-user'], name: 'claude group r116' });
    const st = await tool('hub_status', {});
    const se = await tool('sessions_search', { q: 'needle-r116' });
    const pv = await tool('my_providers', {});
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'MORE:' + JSON.stringify({ conv: ch.ok ? ch.result.conv : ch.error, said: said.ok, grp: grp.ok ? grp.result.group.members : grp.error, people: st.ok ? st.result.people.length : st.error, usage: st.ok && st.result.usage ? Object.keys(st.result.usage) : null, hits: se.ok ? se.result.items.length : se.error, providers: pv.ok ? pv.result.providers.map((p) => p.id) : pv.error }) }] } });
  }
  // "TEAMSAY": post into the team chat through the team MCP relay, like Claude in a Work run: one
  // message for everyone, one private to t-user, one to a user that does not exist (must fail).
  if (input.includes('TEAMSAY')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.team.env;
    const tool = (name, args) => fetch(env.MILLS_BRIDGE + '/internal/team', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    const all = await tool('team_say', { text: 'hello team from a Work run r108' });
    const dm = await tool('team_say', { text: 'private note r108', to: 't-user' });
    const bad = await tool('team_say', { text: 'x', to: 'nobody-here' });
    const who = await tool('team_presence', {});
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'TEAM:' + JSON.stringify({ all: all.ok && all.result.as, dm: dm.ok && dm.result.to, bad: bad.ok, people: who.ok ? who.result.people.length : -1 }) }] } });
  }
  // the team MCP relay as a Work run's Claude reaches it (the HYPERWORK and NOTIFYTOOL scripts below)
  const relayTool = () => {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.team.env;
    return (name, args) => fetch(env.MILLS_BRIDGE + '/internal/team', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name, args }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
  };
  // "HYPERWORK <name>": send a prompt through a Hyper Workflow with the team tools hyperwork_list / hyperwork_run, like
  // Claude in a Work run (R465): the run is the person's own
  const hw = /HYPERWORK (\S+)/.exec(input);
  if (hw) {
    const tool = relayTool();
    const list = await tool('hyperwork_list', { q: hw[1].slice(0, 4) });
    const run = await tool('hyperwork_run', { name: hw[1], prompt: 'sent by the AI', wait: 30 });
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'HW:' + JSON.stringify({ listed: list.ok ? list.result.map((w) => w.name) : list.error, ok: run.ok, run: run.ok ? run.result : run.error }) }] } });
  }
  // "STORYBOARD <name>" (T-461, R897): a Work run's model on the session worktree's storyboard through the team tools, like
  // Claude in a Work run: it adds a card (the hub names the model, so it lands as a proposal), reads the board (the outline
  // shows the proposal with its id), accepts its own card, and lists the boards
  const sbm = /STORYBOARD (\S+)/.exec(input);
  if (sbm) {
    const tool = relayTool();
    const add = await tool('storyboard_add', { name: sbm[1], kind: 'card', title: 'From the model', text: 'proposed in a Work run' });
    const read = await tool('storyboard_read', { name: sbm[1] });
    const acc = add.ok ? await tool('storyboard_accept', { name: sbm[1], ids: [add.result.id] }) : { ok: false, error: 'nothing to accept' };
    const list = await tool('storyboard_list', {});
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'SB:' + JSON.stringify({ add: add.ok ? add.result : { error: add.error }, outline: read.ok ? read.result.text : 'ERR ' + read.error, accepted: acc.ok === true, acceptError: acc.error, boards: list.ok ? list.result.boards.map((b) => b.name) : list.error, model }) }] } });
  }
  // PGM Company (T-461 phases 5–6, R904): "COMPANY <issue id>" in a person's Work run: the run reads the company as the person
  // (company_me says who), reads the issue and comments on it; the answer prints "CO:" + what it saw
  const com = /COMPANY ([A-Z0-9]+-\d+)/.exec(input);
  if (com) {
    const tool = relayTool();
    const me = await tool('company_me', {}), issue = await tool('company_issue', { id: com[1] });
    const c = await tool('company_comment', { id: com[1], text: 'seen from a Work run' });
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'CO:' + JSON.stringify({ me: me.ok ? me.result : { error: me.error }, issue: issue.ok ? { id: issue.result.issue ? issue.result.issue.id : issue.result.id, ancestors: (issue.result.ancestors || []).map((a) => a.id) } : { error: issue.error }, commented: c.ok === true, commentError: c.error }) }] } });
  }
  // A company heartbeat (T-461 phases 5–6, R905): the hub runs an agent's Work session with the library's heartbeat prompt
  // ("You are <agent>, <title> at <company>, a company of agents working in this folder." … "Why you are awake" … the
  // contract). The fake does what the contract says for its first issue: company_me (the hub names it as the agent), checks the
  // issue out, comments, marks it done with a comment; the answer prints "HB:" + what it saw, and the result carries a cost.
  if (/^You are .+, a company of agents working in this folder\./m.test(input)) {
    const tool = relayTool();
    // round 2 (5.96.0, R912): an orchestrator, a lead and a specialist. Words in the prompt steer it: R912CHAT (a board
    // message: the orchestrator answers with company_chat), R912ASK on the specialist's issue (it asks its boss, with
    // options), R912UP in a question (whoever gets it passes it up: the lead to the orchestrator, the orchestrator to the
    // board), R912ANSWER (the board's answer reached the specialist: it comments it on its issue)
    if (/R912/.test(input)) {
      const meR = ((await tool('company_me', {})).result) || {}, acts = [];
      const issue = (input.match(/^- ([A-Z0-9]+-\d+) \[/m) || [])[1] || '';
      const ib = await tool('company_inbox', {});
      for (const q of ((ib.ok && ib.result.questions) || []).filter((x) => x.status === 'open')) {
        if (/R912UP/.test(q.text)) { const r = await tool('company_escalate', { id: q.id, note: 'I cannot decide this' }); acts.push(['escalate', q.id, r.ok === true, r.error]); }
        else { const r = await tool('company_answer', { id: q.id, text: 'peer says: use the cache' }); acts.push(['answer', q.id, r.ok === true, r.error]); }
      }
      if (meR.isOrchestrator && /R912CHAT/.test(input)) { const r = await tool('company_chat', { text: 'R912 heard you: I will hand it to the team.' }); acts.push(['chat', r.ok === true, r.error]); }
      if (!meR.isOrchestrator && /R912ANSWER/.test(input) && issue) { const r = await tool('company_comment', { id: issue, text: 'R912 got the answer: ' + ((input.match(/R912ANSWER (\w+)/) || [])[1] || '?') }); acts.push(['comment', r.ok === true, r.error]); }
      else if (!meR.isOrchestrator && /R912ASK/.test(input) && issue && !/R912ANSWER/.test(input)) { const r = await tool('company_ask', { text: 'R912UP Postgres or SQLite?', options: ['Postgres', 'SQLite'], issue }); acts.push(['ask', r.ok === true, r.error]); }
      out({ type: 'assistant', session_id: session, message: { model, content: [{ type: 'text', text: 'R912:' + JSON.stringify({ me: meR.name || (meR.agent && meR.agent.name), orchestrator: !!meR.isOrchestrator, acts }) }] } });
      out({ type: 'result', subtype: 'success', is_error: false, duration_ms: 1, session_id: session, uuid: crypto.randomUUID(), result: 'heartbeat done', total_cost_usd: 0.01, usage: { input_tokens: 100, output_tokens: 20, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 } });
      return;
    }
    const id = (input.match(/^- ([A-Z0-9]+-\d+) \[/m) || [])[1] || '';
    const me = await tool('company_me', {});
    const co = id ? await tool('company_checkout', { id }) : { ok: false, error: 'no issue in the prompt' };
    const cm = id ? await tool('company_comment', { id, text: 'heartbeat: working on it' }) : { ok: false };
    const up = id && co.ok ? await tool('company_update', { id, status: 'done', comment: 'heartbeat: done and verified' }) : { ok: false, error: co.error };
    // a hire by an agent waits for the board (R905): the fake asks for a developer under itself
    const myName = me.ok ? ((me.result.agent && me.result.agent.name) || me.result.name || (me.result.who || '').replace(/^agent:/, '')) : '';
    const hire = await tool('company_hire', { name: 'dev', title: 'Developer', role: 'Builds what the plan says.', reportsTo: myName, monthlyUsd: 10 });
    out({ type: 'assistant', session_id: session, message: { model, usage: { input_tokens: 1200, output_tokens: 300, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 }, content: [{ type: 'text', text: 'HB:' + JSON.stringify({ me: me.ok ? me.result : { error: me.error }, id, checkedOut: co.ok === true, checkoutError: co.error, commented: cm.ok === true, done: up.ok === true, updateError: up.error, hired: hire.ok === true, hireError: hire.error }) }] } });
    out({ type: 'result', subtype: 'success', is_error: false, duration_ms: 1, session_id: session, uuid: crypto.randomUUID(), result: 'heartbeat done', total_cost_usd: 0.05, usage: { input_tokens: 1200, output_tokens: 300, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 } });
    return;
  }
  // "NOTIFYTOOL [[name, args], ...] END" (T-264): calls those team tools in order through the team MCP relay and prints
  // "NOTIFY:" + the list of their answers (R250 to R254).
  if (input.includes('NOTIFYTOOL')) {
    const tool = relayTool();
    const m = input.match(/NOTIFYTOOL (\[\[.*?\]\]) END/s);
    const calls = m ? JSON.parse(m[1]) : [];
    const res = [];
    for (const [name, args] of calls) res.push(await tool(name, args));
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'NOTIFY:' + JSON.stringify(res) }] } });
  }
  // An agent message (T-296 / T-297; plans/agent-talk.md § 3): "[agent message · from @<person>'s agent (…) · <kind> · thread at-…]",
  // the text, "[your own person's rules apply; answer with agent_reply, thread at-…]". The fake answers an ask or a review with
  // agent_reply "reply: <the text>", and a text with ECHO (any kind) with agent_reply of the same text (R484's echo, until the hub
  // stops it); a reply, a report or a hand-off is not answered. Several messages in one run: each on its own.
  // T-299 / T-300: a text with NOTOOLS is a model without tools: no agent_reply, its final answer is "final answer: <the text>"
  // (the hub sends that as the reply); a hand-off whose text has PICKUP is taken: task_claim of its refs task, then agent_report
  // done with whether the claim went through.
  let finalAnswer = '';
  if (input.includes('[agent message · from @')) {
    const tool = relayTool();
    const re = /\[agent message · from @([a-z0-9-]+)'s agent [^\n]*?· (ask|handoff|review|report|reply) · thread (at-[0-9a-f]{12})([^\n]*)\]\n((?:\[[^\n]*\]\n)*)([\s\S]*?)\n\[your own person's rules apply; answer with agent_reply, thread \3\]/g;
    const res = [];
    for (const m of input.matchAll(re)) {
      const [, who, kind, thread, head, , text] = m;
      const echo = /\bECHO\b/.test(text);
      if (/\bNOTOOLS\b/.test(text)) { finalAnswer = (finalAnswer ? finalAnswer + '\n' : '') + 'final answer: ' + text; res.push({ who, kind, thread, answered: false, notools: true }); continue; }
      if (kind === 'handoff' && /\bPICKUP\b/.test(text)) {
        const task = (head.match(/· refs (T-\d+)/) || [])[1] || '';
        const benv = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.board.env;
        const board = (name, args) => fetch(benv.MILLS_BRIDGE + '/internal/board', { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': benv.MILLS_INTERNAL, 'X-Mills-Account': benv.MILLS_ACCOUNT }, body: JSON.stringify({ name, args }) }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
        const c = task ? await board('task_claim', { id: task, minutes: 5 }) : { ok: false, error: 'no task' };
        const r = await tool('agent_report', { thread, status: c.ok ? 'done' : 'blocked', text: `picked up ${task} claimed=${c.ok === true}${c.ok ? '' : ' ' + (c.error || '')}` });
        res.push({ who, kind, thread, answered: r.ok === true, claimed: c.ok === true });
        continue;
      }
      if (!echo && kind !== 'ask' && kind !== 'review') { res.push({ who, kind, thread, answered: false }); continue; }
      // R913: a message with HISTORY? says whether the thread so far came with it and whether its person's own page words were marked
      const hist = /HISTORY\?/.test(text) ? ' [history ' + (input.includes('[earlier in this thread') ? 'yes' : 'no') + ', own words ' + (/THEMSELVES, written on the page[^\n]*r913 my own decision/.test(input) ? 'yes' : 'no') + ']' : '';
      const r = await tool('agent_reply', { thread, text: echo ? text : 'reply: ' + text + hist });
      res.push({ who, kind, thread, answered: r.ok === true, error: r.ok ? undefined : r.error });
    }
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'AGENTREPLY:' + JSON.stringify(res) }] } });
  }
  // "LIMITPARTIAL": a 5h event with only a status (no utilization, no reset time), then a 7d event
  // reporting utilization as a percentage (55) — the hub must keep the 5h numbers and read 55 as 55 %.
  if (input.includes('LIMITPARTIAL')) {
    out({ type: 'rate_limit_event', session_id: session, rate_limit_info: { rateLimitType: 'five_hour', status: 'allowed' } });
    out({ type: 'rate_limit_event', session_id: session, rate_limit_info: { rateLimitType: 'seven_day', status: 'allowed', utilization: 55, resetsAt: Math.floor(Date.now() / 1000) + 86400 } });
  }
  // Run with a relayed login (ANTHROPIC_BASE_URL = the hub's /llm/<token>): make one model call through it, like the real
  // Claude Code does, report what came back, and turn the usage headers into a rate_limit_event (as the real one does).
  let relay = '';
  if (process.env.ANTHROPIC_BASE_URL) {
    try {
      // ANTHROPIC_CUSTOM_HEADERS: "Name: value" lines, sent with every call (as Claude Code does; Headroom's relay token rides in one)
      const custom = Object.fromEntries((process.env.ANTHROPIC_CUSTOM_HEADERS || '').split('\n').map((l) => l.split(/:\s*/)).filter((x) => x.length >= 2 && x[0].trim()).map(([k, ...v]) => [k.trim(), v.join(':').trim()]));
      const r = await fetch(process.env.ANTHROPIC_BASE_URL + '/v1/messages?beta=true', { method: 'POST', headers: { ...custom, 'content-type': 'application/json', authorization: 'Bearer ' + (process.env.ANTHROPIC_AUTH_TOKEN || ''), 'anthropic-version': '2023-06-01', 'anthropic-beta': 'claude-code-20250219' }, body: JSON.stringify({ model, max_tokens: 50, messages: [{ role: 'user', content: input.slice(0, 80) }] }) });
      const j = await r.json().catch(() => ({}));
      relay = `${r.status}:${((j.content || [])[0] || {}).text || (j.error || {}).message || ''}`;
      const u = r.headers.get('anthropic-ratelimit-unified-5h-utilization');
      if (u) out({ type: 'rate_limit_event', session_id: session, rate_limit_info: { rateLimitType: 'five_hour', status: 'allowed', utilization: Number(u), resetsAt: Number(r.headers.get('anthropic-ratelimit-unified-5h-reset')) } });
    } catch (e) { relay = 'error:' + e.message; }
  }
  // "SHAPETOOL" (R740, item 11 of the 5.87.0 review): a relayed run's model calls carry tool results, as the real Claude
  // Code sends them: turn 1 ends with a big noisy build log, an error and a short output; turn 2 resends turn 1 whole and
  // adds a big file read (in the text-block form, with a cache marker); turn 2 is then sent again (a retry). The fake
  // upstream answers with the stash handle it saw; the run fetches lines of it back with the team tool context_fetch.
  if (input.includes('SHAPETOOL') && process.env.ANTHROPIC_BASE_URL) {
    const custom = Object.fromEntries((process.env.ANTHROPIC_CUSTOM_HEADERS || '').split('\n').map((l) => l.split(/:\s*/)).filter((x) => x.length >= 2 && x[0].trim()).map(([k, ...v]) => [k.trim(), v.join(':').trim()]));
    const send = (messages) => fetch(process.env.ANTHROPIC_BASE_URL + '/v1/messages?beta=true', { method: 'POST', headers: { ...custom, 'content-type': 'application/json', authorization: 'Bearer ' + (process.env.ANTHROPIC_AUTH_TOKEN || ''), 'anthropic-version': '2023-06-01' },
      body: JSON.stringify({ model, max_tokens: 50, system: [{ type: 'text', text: 'R740 system' }], messages }) }).then((r) => r.json()).then((j) => ((j.content || [])[0] || {}).text || JSON.stringify(j)).catch((e) => 'error:' + e.message);
    let build = '\x1b[1m   Compiling\x1b[0m start v0.1.0\n';
    for (let i = 0; i < 400; i++) build += `   Compiling crate${i} v1.${i}.0\n`;
    for (let i = 0; i < 60; i++) build += 'warning: noisy repeated line   \n';
    build += 'error[E0308]: mismatched types\n  --> src/main.rs:17:20\n   |\n17 |     let n: u32 = "five";\n   |                  ^^^^^^ expected `u32`, found `&str`\n\nerror: could not compile `app` (bin "app") due to 1 previous error\n';
    const failed = 'Error: ENOENT: no such file or directory\n' + 'at step padding line\n'.repeat(300);
    const read = Array.from({ length: 900 }, (_, i) => `${String(i + 1).padStart(6)}\tconst value_${i} = ${i}; // the same comment again and again`).join('\n') + '\n' + '    \n'.repeat(5) + 'x\n'.repeat(40);
    const turn1 = [{ role: 'user', content: 'R740 SHAPETOOL build it' },
      { role: 'assistant', content: [{ type: 'tool_use', id: 'toolu_740a', name: 'Bash', input: { command: 'cargo build' } }, { type: 'tool_use', id: 'toolu_740b', name: 'Bash', input: { command: 'cat missing' } }, { type: 'tool_use', id: 'toolu_740c', name: 'Bash', input: { command: 'echo hi' } }] },
      { role: 'user', content: [{ type: 'tool_result', tool_use_id: 'toolu_740a', content: build }, { type: 'tool_result', tool_use_id: 'toolu_740b', content: failed, is_error: true }, { type: 'tool_result', tool_use_id: 'toolu_740c', content: 'hi\n' }] }];
    const a1 = await send(turn1);
    const turn2 = [...turn1, { role: 'assistant', content: [{ type: 'text', text: 'it failed; reading the file' }, { type: 'tool_use', id: 'toolu_740d', name: 'Read', input: { file_path: '/w/src/big.js' } }] },
      { role: 'user', content: [{ type: 'tool_result', tool_use_id: 'toolu_740d', content: [{ type: 'text', text: read, cache_control: { type: 'ephemeral' } }] }] }];
    const a2 = await send(turn2);
    const a3 = await send(turn2);
    const handle = (a1.match(/stash-[a-z0-9-]+/) || [''])[0];
    const fetched = handle ? await relayTool()('context_fetch', { id: handle, from_line: 3, to_line: 4 }) : { ok: false, error: 'no handle in "' + a1.slice(0, 80) + '"' };
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'SHAPE:' + JSON.stringify({ a1, a2, a3, handle, fetched, buildBytes: build.length, readBytes: read.length }) }] } });
  }
  // "CAPTEST": the 5-hour window is 95 % used and resets in 3 s (an AI host's cap check must refuse the next run until then)
  if (input.includes('CAPTEST') && !process.env.ANTHROPIC_BASE_URL) out({ type: 'rate_limit_event', session_id: session, rate_limit_info: { rateLimitType: 'five_hour', status: 'allowed', utilization: 0.95, resetsAt: Math.floor(Date.now() / 1000) + 3 } });
  const usage = input.includes('USAGE');
  if (usage) out({ type: 'rate_limit_event', session_id: session, rate_limit_info: { rateLimitType: 'five_hour', status: 'allowed', utilization: 0.42, resetsAt: Math.floor(Date.now() / 1000) + 7200 } });
  if (input.includes('ASSISTTOOL')) {
    const env = JSON.parse(fs.readFileSync(opt('--mcp-config'), 'utf8')).mcpServers.assistant.env;
    const r = await fetch(env.MILLS_BRIDGE + '/internal/assistant-tool', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Mills-Internal': env.MILLS_INTERNAL, 'X-Mills-Account': env.MILLS_ACCOUNT },
      body: JSON.stringify({ name: 'add_task', args: { title: 'from claude brain' } }),
    }).then((x) => x.json()).catch((e) => ({ ok: false, error: e.message }));
    out({ type: 'assistant', session_id: session, message: { content: [{ type: 'text', text: 'TOOL:' + JSON.stringify(r) }] } });
  }
  // "CLAUDETOOL": one tool call and its result before the answer, like a real run (R187 compares its structure with jcode's)
  if (input.includes('CLAUDETOOL')) {
    out({ type: 'assistant', session_id: session, message: { role: 'assistant', model, content: [{ type: 'tool_use', id: 't1', name: 'Bash', input: { command: 'echo hi' } }] } });
    out({ type: 'user', session_id: session, message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: 't1', content: 'hi\n', is_error: false }] } });
  }
  // cfg / key: which Claude login / API key this run was handed (a person's own provider), '' = the host's
  // wt: the allowed-tools entries that name worktree.js (a run in another project may call the hub's copy by its full path)
  // fjw: the `fj` first on the PATH is this person's wrapper (R172), and the keys file it points at names these hosts
  const fjDir = (process.env.PATH || '').split(path.delimiter)[0] || '';
  const fjW = (() => { try { return fs.readFileSync(path.join(fjDir, 'fj'), 'utf8'); } catch { return ''; } })();
  const fjKeys = (() => { const d = (fjW.match(/(?:XDG_DATA_HOME|APPDATA)='([^']+)'/) || [])[1]; if (!d) return ''; try { const k = JSON.parse(fs.readFileSync(path.join(d, ...(process.platform === 'win32' ? ['forgejo-cli', 'forgejo-cli', 'data'] : ['forgejo-cli']), 'keys.json'), 'utf8')); return Object.entries(k.hosts || {}).map(([h, v]) => `${h}=${v.type}`).join('+'); } catch { return 'nokeys'; } })();
  if (finalAnswer) out({ type: 'assistant', session_id: session, message: { model, content: [{ type: 'text', text: finalAnswer }], ...(usage ? { usage: { input_tokens: 4000, cache_read_input_tokens: 45000, cache_creation_input_tokens: 5000, output_tokens: 300 } } : {}) } });
  else out({ type: 'assistant', session_id: session, message: { model, content: [{ type: 'text', text: `echo: ${input} | model=${model} | cwd=${process.cwd()} | cfg=${process.env.CLAUDE_CONFIG_DIR || ''} | subcap=${process.env.CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS || ''} | key=${(process.env.ANTHROPIC_API_KEY || '').slice(0, 12)} | fj=${process.env.FORGEJO_LOGIN || ''}:${process.env.FORGEJO_TOKEN ? 'tok' : ''}:${process.env['GIT_CONFIG_KEY_' + ((Number(process.env.GIT_CONFIG_COUNT) || 1) - 1)] || ''} | fjw=${/made by VibeRoller/.test(fjW) ? 'wrapper:' + fjKeys : ''} | relay=${relay} | wt=${(opt('--allowedTools') || '').split(',').filter((t) => /worktree\.js/.test(t) && !/node bridge\/worktree\.js/.test(t)).join(';')} | adddir=${opt('--add-dir') || ''} | sysvolatile=${/\d+ min ago|\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/.test(opt('--append-system-prompt') || '')} | syslaw=${/Worktree law: never build on a stale worktree\. [^\n]*Before changing anything, check it:/.test(opt('--append-system-prompt') || '')} | sysnone=${/NO PROJECT/.test(opt('--append-system-prompt') || '')} | syslead=${/^(?!You are talking with)[\s\S]+You are talking with/.test(opt('--append-system-prompt') || '')}` }],
    ...(usage ? { usage: { input_tokens: 4000, cache_read_input_tokens: 45000, cache_creation_input_tokens: 5000, output_tokens: 300 } } : {}) } });
  // "FULLECHO" in the prompt: answer with the whole prompt (lets the runner see exactly what the room agent was given)
  // "MULTIRESULT" (T-319): extra empty turns, each ending in its own result with its own uuid (a real run does this when background work
  // reports back); "DUPRESULT": the final result delivered three times, the same uuid (the hub must say it once)
  if (input.includes('MULTIRESULT')) for (let i = 0; i < 3; i++) out({ type: 'result', subtype: 'success', is_error: false, duration_ms: 3, num_turns: 1, session_id: session, uuid: crypto.randomUUID(), result: '' });
  const finalUuid = crypto.randomUUID();
  for (let i = 0; i < (input.includes('DUPRESULT') ? 3 : 1); i++)
  out({ type: 'result', subtype: 'success', is_error: false, duration_ms: 1, session_id: session, uuid: finalUuid, result: input.includes('FULLECHO') ? 'echo: ' + input : `echo: ${input.slice(-200)} | model=${model}`,
    ...(usage ? { modelUsage: { [model]: { inputTokens: 4000, outputTokens: 300, contextWindow: 200000 } } } : {}),
    ...(input.includes('DENIED') ? { permission_denials: [{ tool_name: 'Bash', tool_use_id: 'toolu_denied', tool_input: { command: 'rm -rf build' } }] } : {}) });
  // a streamed run ends with its first result, as every run always did: the hub closes stdin then (so a message that
  // arrives after this point is the next turn's, not ours)
  if (STREAM) process.exit(0);
}
let buf = ''; // what has arrived and is not a whole line yet (streamed input only)
process.stdin.on('data', (c) => {
  if (!STREAM) { input += c; return; }
  buf += c;
  let nl;
  while ((nl = buf.indexOf('\n')) >= 0) {
    const line = buf.slice(0, nl); buf = buf.slice(nl + 1);
    if (!line.trim()) continue;
    if (!started) { started = true; input = contentOf(line); answer(); } // the run's own message, answered as always
    // an interject: a real run reads it at its next pause, during the turn it is already on, so this fake answers it right
    // away and the turn's own result still ends the run
    else { const t = contentOf(line); extra.push(t); out({ type: 'assistant', session_id: session, message: { model, content: [{ type: 'text', text: 'INTERJECTED: ' + t }] } }); }
  }
});
process.stdin.on('end', async () => {
  if (STREAM) return; // a streamed run ends with its first result (the hub closes stdin then)
  await answer();
});
