// The Company screen (T-461 phases 5–6, plans/company.md): a Paperclip-style company of agents over one project folder,
// drawn from the company service (`/api/company/` on the hub, `/api/company/` of `jcodepgm company serve` standalone).
//   window.COMPANY = { mount(host, { base, token, api, by, icon, aiChoices, openBoard, hub, refreshMs }) → { refresh, show(view), destroy, state, client } }
// One screen, seven views in a left rail: Overview (the company, its goal, the month's budget, pause / resume, the hub
// switch), Org (the org chart: every agent with its title, status, budget bar and buttons: wake, pause, resume, terminate;
// Hire), Issues (columns by status with an issue drawer: ancestry, comments, status, assignee, checkout), Approvals (what
// waits for the board: approve / reject / ask for a revision, with the payload), Runs (every heartbeat with its agent, issue,
// cost, and its log), Costs (the month by agent and model, every budget with its state), Routines (the recurring work).
// Round 2 (5.96.0): Chat (the board and the orchestrator, the root agent) comes first; Inbox (questions that reached the
// board, mostly through the orchestrator, then approvals and reviews) replaces Approvals; agents show what they are good
// at; the issue drawer has the reviewer, the documents and the issue's questions.
// Nothing is assigned as HTML: all text goes in through textContent. The screen refreshes itself every `refreshMs` (10 s)
// while it is on screen; every action refreshes at once.

(function (root) {
  'use strict';
  const h = (tag, attrs, kids) => { const e = document.createElement(tag); for (const k of Object.keys(attrs || {})) { const v = attrs[k]; if (k === 'text') e.textContent = v; else if (k === 'class') e.className = v; else if (k === 'html') throw new Error('no html'); else if (k === 'on') { for (const ev of Object.keys(v)) e.addEventListener(ev, v[ev]); } else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? '' : v); } for (const c of kids || []) if (c !== null && c !== undefined && c !== false) e.append(c); return e; };
  const enc = encodeURIComponent;
  const STATUSES = ['backlog', 'todo', 'in_progress', 'in_review', 'blocked', 'done', 'cancelled'];
  const STATUS_LABEL = { backlog: 'Backlog', todo: 'To do', in_progress: 'In progress', in_review: 'In review', blocked: 'Blocked', done: 'Done', cancelled: 'Cancelled' };
  const PRIORITIES = ['critical', 'high', 'medium', 'low'];
  const VIEWS = [['chat', 'Chat', 'chat'], ['inbox', 'Inbox', 'mail'], ['overview', 'Overview', 'board'], ['org', 'Org', 'users'], ['issues', 'Issues', 'tasks'], ['runs', 'Runs', 'play'], ['costs', 'Costs', 'chart'], ['routines', 'Routines', 'repeat']];
  const REASON = { timer: 'timer', assigned: 'assigned work', commented: 'a comment', on_demand: 'woken by hand', routine: 'a routine', approval_decided: 'an approval decided', blockers_resolved: 'blockers resolved', children_completed: 'sub-issues done', chat: 'the board in the chat', question: 'a question', answered: 'an answer', review_requested: 'a review', changes_requested: 'changes requested' };

  // ---- the client over the service: request(method, path, body) through the page's api() when given, else fetch
  function client(o) {
    o = o || {}; const base = String(o.base || '/api/company/').replace(/\/?$/, '/'), f = o.fetch || root.fetch;
    const raw = async (method, path, body) => {
      const init = { method, body: body === undefined ? undefined : JSON.stringify(body) };
      if (o.api) return o.api(base + path, init);
      init.headers = Object.assign({ 'Content-Type': 'application/json' }, o.token ? { Authorization: 'Bearer ' + o.token } : {});
      return f(base + path, init);
    };
    const request = async (method, path, body) => {
      const res = await raw(method, path, body), text = await res.text(); let data = null; try { data = text ? JSON.parse(text) : null; } catch { data = null; }
      if (res.status >= 200 && res.status < 300) return data || {};
      const e = new Error((data && (data.error || data.message)) || 'The company service answered ' + res.status + '.'); e.status = res.status; e.data = data || {}; throw e;
    };
    const get = (p) => request('GET', p), post = (p, b) => request('POST', p, b || {});
    return {
      base, request, get, post,
      company: () => get('company'), create: (b) => post('company', b), update: (b) => post('company/update', b), pause: () => post('company/pause'), resume: () => post('company/resume'),
      agents: () => get('agents'), hire: (b) => post('agent', b), agentUpdate: (b) => post('agent/update', b), agentPause: (name) => post('agent/pause', { name }), agentResume: (name) => post('agent/resume', { name }), agentTerminate: (name) => post('agent/terminate', { name }), wake: (name, note) => post('agent/wake', { name, note }),
      issues: (q) => get('issues' + (q ? '?' + q : '')), issue: (id) => get('issue?id=' + enc(id)), newIssue: (b) => post('issue', b), issueUpdate: (b) => post('issue/update', b), comment: (id, text) => post('issue/comment', { id, text }), release: (id) => post('issue/release', { id, force: true }),
      runs: (q) => get('runs' + (q ? '?' + q : '')), run: (id, log) => get('run?id=' + enc(id) + (log ? '&log=1' : '')), cancelRun: (id) => post('run/cancel', { id }),
      approvals: (status) => get('approvals' + (status ? '?status=' + enc(status) : '')), decide: (b) => post('approval/decide', b),
      costs: (month) => get('costs' + (month ? '?month=' + enc(month) : '')),
      routines: () => get('routines'), routine: (b) => post('routine', b), routineRun: (id) => post('routine/run', { id }), routinePause: (id) => post('routine/pause', { id }), routineResume: (id) => post('routine/resume', { id }),
      activity: (limit) => get('activity?limit=' + (limit || 60)), queue: () => get('queue'), tick: () => post('tick'),
      board: () => post('board/sync'), hubGet: () => get('hub'), hubSet: (on) => post('hub', { on }),
      // round 2 (5.96.0): the chat with the orchestrator, questions up the chain, the board's inbox, documents
      chat: (limit) => get('chat?limit=' + (limit || 100)), chatPost: (text) => post('chat', { text }),
      inbox: () => get('inbox'), questions: (q) => get('questions' + (q ? '?' + q : '')), question: (id) => get('question?id=' + enc(id)),
      ask: (b) => post('question', b), answer: (id, text, choice) => post('question/answer', { id, text, choice }), escalate: (id, note) => post('question/escalate', { id, note }), withdraw: (id) => post('question/withdraw', { id }),
      document: (id, key, text, baseRev) => post('issue/document', { id, key, text, baseRev }),
    };
  }

  const ago = (ms) => { if (!ms) return ''; const d = Date.now() - ms; if (d < 60e3) return 'just now'; if (d < 3600e3) return Math.round(d / 60e3) + ' min ago'; if (d < 86400e3) return Math.round(d / 3600e3) + ' h ago'; return Math.round(d / 86400e3) + ' d ago'; };
  const usd = (x) => (x === null || x === undefined || !isFinite(x)) ? '—' : '$' + (x < 10 ? x.toFixed(2) : x.toFixed(0));
  const dur = (a, b) => { if (!a) return ''; const s = Math.max(0, Math.round(((b || Date.now()) - a) / 1000)); return s < 90 ? s + ' s' : Math.round(s / 60) + ' min'; };
  const initials = (n) => String(n || '?').replace(/^agent:/, '').split(/[\s._-]+/).map((p) => p[0] || '').join('').slice(0, 2).toUpperCase();
  const whoName = (by) => String(by || '').replace(/^agent:/, '');

  function mount(host, opts) {
    opts = opts || {};
    const cl = client(opts), by = opts.by || 'you', refreshMs = opts.refreshMs === undefined ? 10000 : opts.refreshMs;
    const icon = (name) => { if (opts.icon) return opts.icon(name); const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), u = document.createElementNS('http://www.w3.org/2000/svg', 'use'); s.setAttribute('class', 'ic'); s.setAttribute('aria-hidden', 'true'); u.setAttribute('href', '#i-' + name); s.appendChild(u); return s; };
    const S = { view: 'chat', company: null, agents: [], issues: [], approvals: [], runs: [], costs: null, routines: [], activity: [], chat: [], inbox: { questions: [], approvals: [], reviews: [], chatUnread: 0 }, questions: [], docKey: 'plan', hub: null, open: null, openRun: null, month: '', error: '', loading: false, gen: 0, timer: null, destroyed: false };
    const btn = (label, onclick, cls, title, ico) => h('button', { type: 'button', class: 'co-btn' + (cls ? ' ' + cls : ''), title, on: { click: (ev) => { ev.stopPropagation(); return onclick(ev); } } }, [ico ? icon(ico) : null, label ? label : null]);
    const field = (label, input) => h('label', { class: 'co-field' }, [h('span', { text: label }), input]);
    const input = (attrs) => h('input', Object.assign({ type: 'text' }, attrs));
    const select = (options, value, attrs) => { const s = h('select', attrs || {}); for (const o of options) { const [v, l] = Array.isArray(o) ? o : [o, o]; s.append(h('option', { value: v, text: l })); } if (value !== undefined) s.value = value; return s; };
    const say = (t, bad) => { S.error = bad ? t : ''; const m = S.msgEl; if (m) { m.textContent = t || ''; m.classList.toggle('bad', !!bad); } };
    const act = async (f) => { try { await f(); await refresh(); } catch (e) { say(e.message, true); } };

    // ---- data
    async function refresh() {
      if (S.destroyed) return; const g = ++S.gen; S.loading = true;
      try {
        let c = null; try { c = await cl.company(); } catch (e) { if (e.status === 404) c = null; else throw e; }
        if (g !== S.gen) return;
        S.company = c;
        if (c) {
          const [agents, issues, approvals, runs, costs, routines, activity] = await Promise.all([cl.agents(), cl.issues(), cl.approvals(), cl.runs('limit=60'), cl.costs(S.month), cl.routines(), cl.activity(40)]);
          if (g !== S.gen) return;
          S.agents = agents.agents || agents || []; S.issues = issues.issues || issues || []; S.approvals = approvals.approvals || approvals || []; S.runs = runs.runs || runs || []; S.costs = costs; S.routines = routines.routines || routines || []; S.activity = activity.activity || activity || [];
          // round 2 (an older service has none of these: empty, never an error)
          const [chat, inbox, questions] = await Promise.all([cl.chat().catch(() => ({})), cl.inbox().catch(() => ({})), cl.questions().catch(() => ({}))]);
          if (g !== S.gen) return;
          S.chat = chat.messages || []; S.inbox = Object.assign({ questions: [], approvals: [], reviews: [], chatUnread: 0 }, inbox); S.questions = questions.questions || [];
          if (opts.hub) { try { S.hub = await cl.hubGet(); } catch { S.hub = null; } }
        }
        say('');
      } catch (e) { if (g === S.gen) say(e.message, true); }
      S.loading = false; if (g === S.gen) draw();
    }
    const agent = (name) => S.agents.find((a) => a.name === name);
    const issue = (id) => S.issues.find((i) => i.id === id);
    const pending = () => S.approvals.filter((a) => a.status === 'pending');
    const boardQuestions = () => S.questions.filter((q) => q.to === 'board' && q.status === 'open');
    const waiting = () => pending().length + boardQuestions().length;
    // the orchestrator: the root agent (no boss), the one the board talks to
    const orchestrator = () => S.agents.filter((a) => !a.reportsTo && a.status !== 'terminated').sort((a, b) => (a.createdAt || 0) - (b.createdAt || 0))[0] || null;

    // ---- the frame
    const rail = h('nav', { class: 'co-rail', 'aria-label': 'Company views' }), body = h('div', { class: 'co-body' }), top = h('div', { class: 'co-top' }), msg = h('span', { class: 'co-msg' }); S.msgEl = msg;
    const el = h('div', { class: 'co' }, [top, h('div', { class: 'co-main' }, [rail, body])]);
    host.textContent = ''; host.append(el);
    function drawTop() {
      top.textContent = '';
      const c = S.company;
      top.append(h('span', { class: 'co-brand' }, [icon('users'), c ? c.name : 'Company']));
      if (c) {
        top.append(h('span', { class: 'co-goal', text: c.goal || '', title: c.goal || '' }));
        top.append(h('span', { class: 'co-chip st-' + (c.status || 'active'), text: c.status === 'paused' ? 'Paused' + (c.pausedReason ? ' · ' + c.pausedReason : '') : 'Active' }));
        const pend = waiting(); if (pend) top.append(btn(pend + ' waiting for you', () => show('inbox'), 'warn', 'Questions and approvals that wait for the board'));
      }
      top.append(h('span', { class: 'grow' }));
      top.append(msg);
      if (c) {
        top.append(btn('Board', () => act(async () => { const r = await cl.board(); say('The storyboard "' + (r.name || 'company') + '" is level with the company: ' + (r.cards || 0) + ' cards.'); if (opts.openBoard) opts.openBoard(r.name || 'company'); }), '', 'Draw the company on the storyboard (a frame per goal, a card per issue)', 'board'));
        top.append(btn('Tick', () => act(async () => { const r = await cl.tick(); say((r.started || []).length ? 'Started ' + r.started.length + ' heartbeat' + (r.started.length > 1 ? 's' : '') + ': ' + r.started.map((x) => x.agent).join(', ') : 'Nothing is due: no agent had a wake or a timer.'); }), '', 'One step of the scheduler now (what the daemon does on its own)', 'play'));
      }
      top.append(btn('', () => refresh(), 'icon', 'Refresh', 'refresh'));
      top.append(h('span', { class: 'co-who', title: 'You act as ' + by }, [h('span', { class: 'co-avatar', text: initials(by) }), by]));
    }
    function drawRail() {
      rail.textContent = '';
      for (const [id, label, ico] of VIEWS) {
        const b = h('button', { type: 'button', class: 'co-tab' + (S.view === id ? ' on' : ''), 'data-view': id, on: { click: () => show(id) } }, [icon(ico), h('span', { text: label })]);
        if (id === 'inbox' && waiting()) b.append(h('b', { class: 'co-count', text: String(waiting()) }));
        if (id === 'chat' && S.inbox.chatUnread) b.append(h('b', { class: 'co-count live', text: String(S.inbox.chatUnread) }));
        if (id === 'runs') { const running = S.runs.filter((r) => r.status === 'running' || r.status === 'queued').length; if (running) b.append(h('b', { class: 'co-count live', text: String(running) })); }
        rail.append(b);
      }
    }
    function show(view) { S.view = view; S.open = null; S.openRun = null; draw(); }
    function draw() {
      drawTop(); drawRail(); body.textContent = '';
      if (!S.company) return body.append(drawCreate());
      const v = { chat: drawChat, inbox: drawInbox, approvals: drawInbox, overview: drawOverview, org: drawOrg, issues: drawIssues, runs: drawRuns, costs: drawCosts, routines: drawRoutines }[S.view] || drawOverview;
      body.append(v());
    }

    // ---- no company yet
    function drawCreate() {
      const name = input({ placeholder: 'Acme', 'aria-label': 'Company name' }), goal = h('textarea', { placeholder: 'What the company is for, in a sentence or two', 'aria-label': 'Company goal', rows: 3 }), prefix = input({ placeholder: 'ACME', 'aria-label': 'Issue prefix', maxlength: 8 }), budget = input({ type: 'number', min: 0, step: 1, placeholder: '50', 'aria-label': 'Monthly budget in USD' });
      const make = btn('Make the company', () => act(async () => {
        if (!name.value.trim()) throw new Error('Give the company a name.');
        await cl.create({ name: name.value.trim(), goal: goal.value.trim(), prefix: prefix.value.trim() || undefined, monthlyUsd: budget.value ? Number(budget.value) : undefined });
        S.view = 'org'; say('The company is made in .company/ of the project. Hire its CEO first: the first agent reports to you, the board.');
      }), 'primary');
      return h('div', { class: 'co-empty' }, [
        h('h2', { text: 'No company in this project yet' }),
        h('p', { text: 'A company is a team of AI agents that work the project\'s issues in heartbeats: each wakes when it is given work, checks the issue out, works in the project folder, comments and stops. You are the board: you hire, approve the strategy, set budgets and decide what waits for you. Everything is saved in .company/ next to the project\'s files, so it travels with the project.' }),
        h('div', { class: 'co-form' }, [field('Name', name), field('Goal', goal), field('Issue prefix', prefix), field('Monthly budget (USD, empty = none)', budget), make]),
      ]);
    }

    // ---- Overview
    function budgetBar(b) {
      if (!b) return null; const ratio = Math.max(0, Math.min(1, b.ratio || 0));
      return h('div', { class: 'co-budget st-' + (b.state || 'open'), title: b.limitUsd ? usd(b.spentUsd) + ' of ' + usd(b.limitUsd) + ' this month (' + Math.round(ratio * 100) + '%)' : usd(b.spentUsd) + ' this month, no limit' }, [
        h('div', { class: 'co-bar' }, [h('div', { class: 'co-fill', style: 'width:' + (b.limitUsd ? Math.round(ratio * 100) : 0) + '%' })]),
        h('small', { text: b.limitUsd ? usd(b.spentUsd) + ' / ' + usd(b.limitUsd) + (b.state === 'hard_stop' ? ' · stopped' : b.state === 'warning' ? ' · over 80 %' : '') : usd(b.spentUsd) + ' · no limit' }),
      ]);
    }
    function drawOverview() {
      const c = S.company, budgets = (S.costs && S.costs.budgets) || [], cb = budgets.find((b) => b.scope === 'company');
      const by = {}; for (const i of S.issues) by[i.status] = (by[i.status] || 0) + 1;
      const goals = S.issues.filter((i) => i.kind === 'goal');
      const wrap = h('div', { class: 'co-view co-overview' });
      const hubSwitch = h('input', { type: 'checkbox', on: { change: (ev) => act(() => cl.hubSet(ev.target.checked)) } }); if (opts.hub && S.hub) hubSwitch.checked = !!S.hub.on;
      wrap.append(h('section', { class: 'co-card' }, [
        h('h3', { text: c.name }), h('p', { class: 'co-goaltext', text: c.goal || 'No goal written yet.' }),
        h('div', { class: 'co-row' }, [
          c.status === 'paused' ? btn('Resume the company', () => act(() => cl.resume()), 'primary', '', 'play') : btn('Pause the company', () => act(() => cl.pause()), '', 'No agent wakes until you resume', 'stop'),
          btn('Edit', () => editCompany(), '', 'Name, goal, budget, whether hires need your approval', 'edit'),
          opts.hub ? h('label', { class: 'co-switch', title: 'When on, this hub runs the heartbeats itself (as Work runs of yours, every 15 s a tick); off, only your own ticks or the local daemon run them' }, [hubSwitch, h('span', { text: 'Run heartbeats on this hub' })]) : null,
        ]),
        cb ? h('div', { class: 'co-kv' }, [h('span', { text: 'Budget this month' }), budgetBar(cb)]) : null,
      ]));
      const stats = h('section', { class: 'co-card co-stats' });
      stats.append(h('div', { class: 'co-stat' }, [h('b', { text: String(S.agents.filter((a) => a.status === 'active').length) }), h('span', { text: 'agents active' })]));
      for (const s of ['todo', 'in_progress', 'in_review', 'blocked']) stats.append(h('div', { class: 'co-stat' }, [h('b', { text: String(by[s] || 0) }), h('span', { text: STATUS_LABEL[s].toLowerCase() })]));
      stats.append(h('div', { class: 'co-stat' }, [h('b', { text: String(pending().length) }), h('span', { text: 'approvals waiting' })]));
      stats.append(h('div', { class: 'co-stat' }, [h('b', { text: usd(S.costs ? S.costs.totalUsd : null) }), h('span', { text: 'spent this month' })]));
      wrap.append(stats);
      const gl = h('section', { class: 'co-card' }, [h('h3', { text: 'Goals' })]);
      if (!goals.length) gl.append(h('p', { class: 'co-muted', text: 'No goal yet. A goal is an issue of kind "goal" at the top of the tree; every issue hangs under one, so each agent sees why its work exists.' }), btn('New goal', () => newIssue('goal'), '', '', 'plus'));
      for (const g of goals) { const kids = S.issues.filter((i) => i.parent === g.id), done = kids.filter((i) => i.status === 'done').length; gl.append(h('button', { type: 'button', class: 'co-goal-row', on: { click: () => { S.view = 'issues'; S.open = g.id; draw(); } } }, [h('b', { text: g.title }), h('small', { text: kids.length ? done + ' of ' + kids.length + ' sub-issues done' : 'no sub-issues yet' })])); }
      wrap.append(gl);
      const actv = h('section', { class: 'co-card' }, [h('h3', { text: 'Activity' })]);
      for (const a of S.activity.slice(0, 25)) actv.append(h('div', { class: 'co-act' }, [h('span', { class: 'co-avatar sm', text: initials(a.actor) }), h('span', { text: whoName(a.actor) + ' · ' + String(a.action || '').replace(/[._]/g, ' ') + (a.id ? ' ' + a.id : '') }), h('small', { text: ago(a.at) })]));
      if (!S.activity.length) actv.append(h('p', { class: 'co-muted', text: 'Nothing has happened yet.' }));
      wrap.append(actv);
      return wrap;
    }
    function editCompany() {
      const c = S.company, name = input({ value: c.name || '' }), goal = h('textarea', { rows: 3 }), budget = input({ type: 'number', min: 0, step: 1, value: c.budget && c.budget.monthlyUsd != null ? c.budget.monthlyUsd : '' }), hires = h('input', { type: 'checkbox' });
      goal.value = c.goal || ''; hires.checked = c.requireApprovalForHires !== false;
      dialog('The company', [field('Name', name), field('Goal', goal), field('Monthly budget (USD, empty = none)', budget), h('label', { class: 'co-switch' }, [hires, h('span', { text: 'Hires by agents need my approval' })])], () => act(() => cl.update({ name: name.value.trim(), goal: goal.value.trim(), budget: { monthlyUsd: budget.value === '' ? null : Number(budget.value) }, requireApprovalForHires: hires.checked })));
    }

    // ---- Org
    function drawOrg() {
      const wrap = h('div', { class: 'co-view co-org' });
      const bar = h('div', { class: 'co-row' }, [btn('Hire an agent', () => hireForm(), 'primary', '', 'plus'), h('span', { class: 'co-muted', text: S.agents.length ? S.agents.length + ' agent' + (S.agents.length > 1 ? 's' : '') + '. Each reports to one other; the first reports to you.' : 'No agent yet. Hire the CEO first: it plans the company, proposes hires and files its strategy for your approval.' })]);
      wrap.append(bar);
      const roots = S.agents.filter((a) => !a.reportsTo || !agent(a.reportsTo));
      const tree = h('div', { class: 'co-tree' });
      const node = (a, depth) => {
        const b = ((S.costs && S.costs.budgets) || []).find((x) => x.scope === a.name || x.scope === 'agent:' + a.name);
        const card = h('div', { class: 'co-agent st-' + a.status, style: 'margin-left:' + (depth * 28) + 'px' }, [
          h('div', { class: 'co-agent-head' }, [h('span', { class: 'co-avatar', text: initials(a.name) }), h('div', {}, [h('b', { text: a.name }), h('small', { text: (a.title || '') + (a.reportsTo ? ' · reports to ' + a.reportsTo : ' · reports to the board') })]), h('span', { class: 'co-chip st-' + a.status, text: a.status.replace('_', ' ') + (a.pausedReason ? ' · ' + a.pausedReason : '') })]),
          h('p', { class: 'co-role', text: (a.role || '').slice(0, 240) }),
          a.capabilities || (a.skills || []).length ? h('div', { class: 'co-agent-meta' }, [a.capabilities ? h('small', { text: 'Good at: ' + a.capabilities }) : null, (a.skills || []).length ? h('small', { text: 'Skills: ' + a.skills.join(', ') }) : null]) : null,
          !a.reportsTo && a.status !== 'terminated' ? h('span', { class: 'co-chip live', text: 'orchestrator', title: 'The board talks to this agent in the Chat; it hands work to the others' }) : null,
          h('div', { class: 'co-agent-meta' }, [h('small', { text: (a.runtime && (a.runtime.provider || a.runtime.model)) ? [a.runtime.provider, a.runtime.model].filter(Boolean).join(' · ') : 'the default AI' }), h('small', { text: a.heartbeat && a.heartbeat.enabled ? 'timer every ' + Math.round((a.heartbeat.intervalSec || 3600) / 60) + ' min' : 'wakes on demand' }), h('small', { text: a.lastRunAt ? 'last run ' + ago(a.lastRunAt) : 'never ran' })]),
          b ? budgetBar(b) : null,
          h('div', { class: 'co-row' }, [
            a.status === 'active' ? btn('Wake', () => act(() => cl.wake(a.name)), '', 'Queue a heartbeat now', 'play') : null,
            a.status === 'active' ? btn('Pause', () => act(() => cl.agentPause(a.name)), '', '', 'stop') : null,
            a.status === 'paused' ? btn('Resume', () => act(() => cl.agentResume(a.name)), 'primary', '', 'play') : null,
            a.status === 'pending_approval' ? btn('Decide', () => show('approvals'), 'warn', 'This hire waits for your approval') : null,
            btn('Edit', () => hireForm(a), '', '', 'edit'),
            a.status !== 'terminated' ? btn('Terminate', () => { if (confirm('Terminate ' + a.name + '? Its issues stay; it never wakes again.')) act(() => cl.agentTerminate(a.name)); }, 'danger', '', 'trash') : null,
          ]),
        ]);
        tree.append(card);
        for (const r of S.agents.filter((x) => x.reportsTo === a.name)) node(r, depth + 1);
      };
      for (const r of roots) node(r, 0);
      wrap.append(tree);
      return wrap;
    }
    function hireForm(a) {
      const edit = !!a; a = a || {};
      const name = input({ value: a.name || '', placeholder: 'ceo', disabled: edit, 'aria-label': 'Agent name' }), title = input({ value: a.title || '', placeholder: 'Chief Executive Officer', 'aria-label': 'Title' });
      const role = h('textarea', { rows: 5, placeholder: 'The job description: what it owns, how it works, what it never does', 'aria-label': 'Role' }); role.value = a.role || '';
      const caps = input({ value: a.capabilities || '', placeholder: 'What it is good at, in a line (the orchestrator picks by this)', 'aria-label': 'Capabilities' }), skills = input({ value: (a.skills || []).join(', '), placeholder: 'rust, frontend, docs', 'aria-label': 'Skills' });
      const reports = select([['', 'the board (you)']].concat(S.agents.filter((x) => x.name !== a.name && x.status !== 'terminated').map((x) => [x.name, x.name + (x.title ? ' · ' + x.title : '')])), a.reportsTo || '', { 'aria-label': 'Reports to' });
      const budget = input({ type: 'number', min: 0, step: 1, value: a.budget && a.budget.monthlyUsd != null ? a.budget.monthlyUsd : '', placeholder: '20', 'aria-label': 'Monthly budget in USD' });
      const choices = (opts.aiChoices ? opts.aiChoices() : []) || [], rt = a.runtime || {}, cur = (rt.provider || '') + '|' + (rt.model || '');
      const ai = select([['|', 'Default AI']].concat(choices.map((c) => [c.value, c.label])), choices.some((c) => c.value === cur) ? cur : '|', { 'aria-label': 'Which AI runs this agent' });
      const perm = select([['', 'as configured'], ['ask', 'ask before risky tools'], ['allow_list', 'allow list'], ['always', 'allow everything'], ['planner', 'planner (no changes)']], rt.permissionMode || '', { 'aria-label': 'Permission mode' });
      const hb = a.heartbeat || {}, timer = h('input', { type: 'checkbox' }); timer.checked = !!hb.enabled; const every = input({ type: 'number', min: 1, step: 1, value: Math.round((hb.intervalSec || 3600) / 60), 'aria-label': 'Timer interval in minutes' });
      dialog(edit ? 'Edit ' + a.name : 'Hire an agent', [
        field('Name (a slug)', name), field('Title', title), field('Role', role), field('Good at', caps), field('Skills (comma separated)', skills), field('Reports to', reports), field('Monthly budget (USD, empty = none)', budget), field('AI', ai), field('Permissions', perm),
        h('label', { class: 'co-switch' }, [timer, h('span', { text: 'Also wake on a timer, every' }), every, h('span', { text: 'minutes (otherwise it wakes only when given work, a comment or a wake)' })]),
      ], () => act(async () => {
        const [prov, model] = ai.value.split('|');
        const b = { name: name.value.trim(), title: title.value.trim(), role: role.value.trim(), capabilities: caps.value.trim(), skills: skills.value.split(',').map((x) => x.trim()).filter(Boolean), reportsTo: reports.value || null, budget: { monthlyUsd: budget.value === '' ? null : Number(budget.value) }, runtime: Object.assign({}, rt, { provider: prov || null, model: model || null, permissionMode: perm.value || null }), heartbeat: Object.assign({}, hb, { enabled: timer.checked, intervalSec: Math.max(1, Number(every.value) || 60) * 60 }) };
        if (!b.name) throw new Error('Give the agent a name.');
        if (edit) await cl.agentUpdate(b); else { const r = await cl.hire(b); say(r.approval ? 'The hire waits for the board: approve it under Approvals.' : b.name + ' is hired and active.'); }
      }));
    }

    // ---- Issues
    function drawIssues() {
      const wrap = h('div', { class: 'co-view co-issues' });
      wrap.append(h('div', { class: 'co-row' }, [btn('New issue', () => newIssue('issue'), 'primary', '', 'plus'), btn('New goal', () => newIssue('goal'), '', '', 'flag'), h('span', { class: 'co-muted', text: S.issues.length + ' issue' + (S.issues.length === 1 ? '' : 's') })]));
      const cols = h('div', { class: 'co-cols' });
      for (const st of STATUSES) {
        const list = S.issues.filter((i) => i.status === st && i.kind !== 'goal').sort((a, b) => PRIORITIES.indexOf(a.priority || 'medium') - PRIORITIES.indexOf(b.priority || 'medium'));
        if (!list.length && (st === 'cancelled' || st === 'backlog')) continue;
        const col = h('div', { class: 'co-col st-' + st }, [h('h4', {}, [STATUS_LABEL[st], h('small', { text: String(list.length) })])]);
        for (const i of list) col.append(issueCard(i));
        cols.append(col);
      }
      wrap.append(cols);
      if (S.open) wrap.append(drawer(S.open));
      return wrap;
    }
    function issueCard(i) {
      const a = i.assignee ? whoName(i.assignee) : '';
      return h('button', { type: 'button', class: 'co-issue pr-' + (i.priority || 'medium') + (S.open === i.id ? ' on' : ''), 'data-id': i.id, on: { click: () => { S.open = i.id; draw(); } } }, [
        h('small', { class: 'co-id', text: i.id }), h('b', { text: i.title }),
        h('div', { class: 'co-issue-meta' }, [a ? h('span', { class: 'co-avatar sm', text: initials(a), title: a }) : null, i.checkout ? h('span', { class: 'co-chip live', text: 'checked out', title: 'Held by ' + i.checkout.agent + ' (run ' + i.checkout.run + ')' }) : null, (i.blockedBy || []).length ? h('span', { class: 'co-chip', text: 'blocked by ' + i.blockedBy.join(', ') }) : null, h('small', { text: (i.comments || []).length ? i.comments.length + ' comments' : '' })]),
      ]);
    }
    function ancestry(id) { const out = []; let cur = issue(id); const seen = new Set(); while (cur && cur.parent && !seen.has(cur.parent)) { seen.add(cur.parent); cur = issue(cur.parent); if (cur) out.unshift(cur); } return out; }
    function drawer(id) {
      const i = issue(id); if (!i) return h('div');
      const d = h('aside', { class: 'co-drawer', 'aria-label': 'Issue ' + i.id });
      d.append(h('div', { class: 'co-drawer-head' }, [h('small', { class: 'co-id', text: i.id + ' · ' + (i.kind === 'goal' ? 'goal' : i.priority || 'medium') }), h('span', { class: 'grow' }), btn('', () => { S.open = null; draw(); }, 'icon', 'Close', 'close')]));
      d.append(h('h3', { text: i.title }));
      const anc = ancestry(id); if (anc.length) d.append(h('div', { class: 'co-crumbs' }, anc.map((p) => h('button', { type: 'button', class: 'co-crumb', text: p.title, on: { click: () => { S.open = p.id; draw(); } } }))));
      d.append(h('p', { class: 'co-desc', text: i.description || '' }));
      const agents = S.agents.filter((x) => x.status !== 'terminated').map((x) => [x.name, x.name + (x.title ? ' · ' + x.title : '')]);
      const st = select(STATUSES.map((s) => [s, STATUS_LABEL[s]]), i.status, { 'aria-label': 'Status' }), as = select([['', 'nobody']].concat(agents, [['@' + by, 'me (' + by + ')']]), i.assignee || '', { 'aria-label': 'Assignee' }), pr = select(PRIORITIES, i.priority || 'medium', { 'aria-label': 'Priority' });
      st.onchange = () => act(() => cl.issueUpdate({ id, status: st.value })); as.onchange = () => act(() => cl.issueUpdate({ id, assignee: as.value || null })); pr.onchange = () => act(() => cl.issueUpdate({ id, priority: pr.value }));
      const rv = select([['', 'nobody']].concat(agents, [['@' + by, 'me (' + by + ')']]), i.reviewer || '', { 'aria-label': 'Reviewer' });
      rv.onchange = () => act(() => cl.issueUpdate({ id, reviewer: rv.value || null }));
      d.append(h('div', { class: 'co-form inline' }, [field('Status', st), field('Assignee', as), field('Priority', pr), field('Reviewer', rv)]));
      if (i.waitingOn) d.append(h('p', { class: 'co-muted', text: 'Waiting on the answer to ' + i.waitingOn }));
      if (i.checkout) d.append(h('div', { class: 'co-row' }, [h('span', { class: 'co-chip live', text: 'Checked out by ' + i.checkout.agent + ' · run ' + i.checkout.run + ' · ' + ago(i.checkout.at) }), btn('Release', () => act(() => cl.release(id)), '', 'Take the lock away (the run may still be going)')]));
      if ((i.blockedBy || []).length) d.append(h('p', { class: 'co-muted', text: 'Blocked by ' + i.blockedBy.join(', ') }));
      const kids = S.issues.filter((x) => x.parent === id);
      if (kids.length) { const k = h('div', { class: 'co-kids' }, [h('h4', { text: 'Sub-issues' })]); for (const c of kids) k.append(h('button', { type: 'button', class: 'co-kid st-' + c.status, on: { click: () => { S.open = c.id; draw(); } } }, [h('small', { text: c.id }), h('span', { text: c.title }), h('small', { text: STATUS_LABEL[c.status] })])); d.append(k); }
      d.append(h('div', { class: 'co-row' }, [btn('Sub-issue', () => newIssue('issue', id), '', '', 'plus'), btn('Edit', () => editIssue(i), '', '', 'edit'), i.assignee && agent(whoName(i.assignee)) ? btn('Wake ' + whoName(i.assignee), () => act(() => cl.wake(whoName(i.assignee), 'Please look at ' + i.id)), '', 'A heartbeat for its assignee now', 'play') : null]));
      // documents (a plan, notes, the result): tabs, the text, edit and save with its revision
      const docs = i.documents || {}, keys = Object.keys(docs);
      const dv = h('div', { class: 'co-docs' }, [h('h4', { text: 'Documents' })]);
      const key = keys.includes(S.docKey) ? S.docKey : (keys[0] || 'plan');
      dv.append(h('div', { class: 'co-row' }, keys.map((k) => btn(k, () => { S.docKey = k; draw(); }, k === key ? 'on' : ''))));
      const dt = h('textarea', { rows: 6, placeholder: 'A ' + key + ' for this issue (markdown)', 'aria-label': 'Document ' + key }); dt.value = docs[key] ? docs[key].text : '';
      const dk = input({ value: key, 'aria-label': 'Document name', maxlength: 32 });
      dv.append(dt, h('div', { class: 'co-row' }, [dk, docs[key] ? h('small', { class: 'co-muted', text: 'rev ' + docs[key].rev + ' by ' + whoName(docs[key].by) + ' · ' + ago(docs[key].at) }) : null, h('span', { class: 'grow' }), btn('Save', () => act(async () => { const k = (dk.value.trim() || key).toLowerCase(); await cl.document(id, k, dt.value, docs[k] ? docs[k].rev : undefined); S.docKey = k; }), '', '', 'check')]));
      d.append(dv);
      const iq = S.questions.filter((q) => q.issue === id);
      if (iq.length) { const qv = h('div', { class: 'co-comments' }, [h('h4', { text: 'Questions' })]); for (const q of iq) qv.append(h('div', { class: 'co-comment' }, [h('span', { class: 'co-avatar sm', text: initials(q.from) }), h('div', {}, [h('small', { text: whoName(q.from) + ' → ' + whoName(q.to) + ' · ' + q.status }), h('p', { text: q.text }), q.answer ? h('p', { class: 'co-muted', text: '↳ ' + whoName(q.answer.by) + ': ' + (q.answer.choice || q.answer.text) }) : null])])); d.append(qv); }
      const cm = h('div', { class: 'co-comments' }, [h('h4', { text: 'Comments' })]);
      for (const c of (i.comments || []).slice(-30)) cm.append(h('div', { class: 'co-comment' + (c.by === by ? ' me' : '') }, [h('span', { class: 'co-avatar sm', text: initials(c.by) }), h('div', {}, [h('small', { text: whoName(c.by) + ' · ' + ago(c.at) }), h('p', { text: c.text })])]));
      const ta = h('textarea', { rows: 2, placeholder: 'A comment (it wakes the assignee)', 'aria-label': 'Comment on ' + i.id });
      const send = () => { const t = ta.value.trim(); if (!t) return; ta.value = ''; act(() => cl.comment(id, t)); };
      ta.onkeydown = (ev) => { if (ev.key === 'Enter' && !ev.shiftKey) { ev.preventDefault(); send(); } };
      cm.append(h('div', { class: 'co-compose' }, [ta, btn('', send, 'icon primary', 'Send', 'send')]));
      d.append(cm);
      return d;
    }
    function newIssue(kind, parent) {
      const title = input({ placeholder: kind === 'goal' ? 'The goal, in a line' : 'What needs doing', 'aria-label': 'Title' }), desc = h('textarea', { rows: 4, placeholder: 'Enough for an agent to start: what, why, done when', 'aria-label': 'Description' });
      const goals = S.issues.filter((i) => i.kind === 'goal' || true).map((i) => [i.id, i.id + ' · ' + i.title]);
      const par = select([['', kind === 'goal' ? 'none (a goal is a root)' : 'none']].concat(goals), parent || '', { 'aria-label': 'Parent', disabled: kind === 'goal' });
      const as = select([['', 'nobody yet']].concat(S.agents.filter((x) => x.status !== 'terminated').map((x) => [x.name, x.name + (x.title ? ' · ' + x.title : '')])), '', { 'aria-label': 'Assignee' }), pr = select(PRIORITIES, 'medium', { 'aria-label': 'Priority' });
      dialog(kind === 'goal' ? 'New goal' : 'New issue', [field('Title', title), field('Description', desc), kind === 'goal' ? null : field('Parent (the goal or issue it serves)', par), field('Assignee (it wakes)', as), field('Priority', pr)].filter(Boolean), () => act(async () => {
        if (!title.value.trim()) throw new Error('Give it a title.');
        const r = await cl.newIssue({ title: title.value.trim(), description: desc.value.trim(), kind, parent: kind === 'goal' ? null : (par.value || null), assignee: as.value || null, priority: pr.value });
        S.view = 'issues'; S.open = (r.issue && r.issue.id) || r.id || null;
      }));
    }
    function editIssue(i) {
      const title = input({ value: i.title }), desc = h('textarea', { rows: 6 }); desc.value = i.description || '';
      const blocked = input({ value: (i.blockedBy || []).join(', '), placeholder: 'ACME-3, ACME-4', 'aria-label': 'Blocked by' }), labels = input({ value: (i.labels || []).join(', '), 'aria-label': 'Labels' });
      dialog('Edit ' + i.id, [field('Title', title), field('Description', desc), field('Blocked by (ids, comma separated)', blocked), field('Labels', labels)], () => act(() => cl.issueUpdate({ id: i.id, title: title.value.trim(), description: desc.value, blockedBy: blocked.value.split(',').map((s) => s.trim()).filter(Boolean), labels: labels.value.split(',').map((s) => s.trim()).filter(Boolean) })));
    }

    // ---- Chat: the board and the orchestrator (round 2). The board always talks to the orchestrator; it hands the work to
    // the specialists and brings their questions up.
    function drawChat() {
      const wrap = h('div', { class: 'co-view co-chat' }), o = orchestrator();
      if (!o) { wrap.append(h('div', { class: 'co-empty' }, [h('h2', { text: 'No orchestrator yet' }), h('p', { text: 'The company\'s first agent (the one that reports to you) is its orchestrator: you talk to it here, it breaks the work down and hands it to the specialists, and brings their questions up to you. Hire it under Org.' }), btn('Hire the orchestrator', () => { show('org'); hireForm(); }, 'primary', '', 'plus')])); return wrap; }
      const busy = S.runs.some((r) => r.agent === o.name && (r.status === 'running' || r.status === 'queued'));
      wrap.append(h('div', { class: 'co-row' }, [h('span', { class: 'co-avatar', text: initials(o.name) }), h('b', { text: o.name }), h('small', { class: 'co-muted', text: (o.title || 'Orchestrator') + ' · the board talks to it; it hands work to the specialists and brings their questions to you' }), h('span', { class: 'grow' }), boardQuestions().length ? btn(boardQuestions().length + ' question' + (boardQuestions().length > 1 ? 's' : '') + ' for you', () => show('inbox'), 'warn', '', 'mail') : null]));
      const log = h('div', { class: 'co-chatlog', role: 'log', 'aria-label': 'The conversation with ' + o.name });
      if (!S.chat.length) log.append(h('p', { class: 'co-muted', text: 'Tell ' + o.name + ' what you want the company to do. It answers here, makes the goals and issues, and hands them to the right agents.' }));
      for (const m of S.chat) {
        const mine = m.who === 'person';
        log.append(h('div', { class: 'co-msg-row' + (mine ? ' me' : '') }, [h('span', { class: 'co-avatar sm', text: initials(m.by) }), h('div', { class: 'co-bubble' }, [h('small', { text: whoName(m.by) + ' · ' + ago(m.at) }), h('p', { text: m.text })])]));
      }
      if (busy) log.append(h('p', { class: 'co-muted co-typing', text: o.name + ' is working on it…' }));
      wrap.append(log);
      const ta = h('textarea', { rows: 3, placeholder: 'A message to ' + o.name + ' (Enter sends, Shift+Enter a new line)', 'aria-label': 'Message to the orchestrator' });
      const send = () => { const t = ta.value.trim(); if (!t) return; ta.value = ''; act(async () => { await cl.chatPost(t); say(o.name + ' wakes to answer (the next tick starts it).'); }); };
      ta.onkeydown = (ev) => { if (ev.key === 'Enter' && !ev.shiftKey) { ev.preventDefault(); send(); } };
      wrap.append(h('div', { class: 'co-compose' }, [ta, btn('', send, 'icon primary', 'Send', 'send')]));
      return wrap;
    }

    // ---- Inbox: what waits for the board. Questions (most come up through the orchestrator; a specialist's direct one is
    // marked with its reason), then approvals, then reviews a person was asked for. Your answer goes to the agent who asked.
    function drawInbox() {
      const wrap = h('div', { class: 'co-view co-inbox' });
      const qs = boardQuestions(), pend = pending(), reviews = S.inbox.reviews || [];
      wrap.append(h('h3', { text: waiting() || reviews.length ? 'Waiting for you' : 'Nothing waits for you' }));
      if (qs.length) wrap.append(h('h4', { class: 'co-muted', text: 'Questions' }));
      for (const q of qs) wrap.append(questionCard(q));
      if (pend.length) wrap.append(h('h4', { class: 'co-muted', text: 'Approvals' }));
      for (const a of pend) wrap.append(approvalCard(a, true));
      if (reviews.length) { wrap.append(h('h4', { class: 'co-muted', text: 'Reviews' })); for (const i of reviews) wrap.append(h('button', { type: 'button', class: 'co-goal-row', on: { click: () => { S.view = 'issues'; S.open = i.id; draw(); } } }, [h('b', { text: i.id + ' · ' + i.title }), h('small', { text: 'in review, waiting for ' + whoName(i.reviewer || '') })])); }
      const answered = S.questions.filter((q) => q.to === 'board' && q.status !== 'open'), hist = S.approvals.filter((a) => a.status !== 'pending');
      if (answered.length || hist.length) wrap.append(h('h3', { class: 'co-muted', text: 'Decided' }));
      for (const q of answered.slice(-10).reverse()) wrap.append(questionCard(q));
      for (const a of hist.slice(-10).reverse()) wrap.append(approvalCard(a, false));
      return wrap;
    }
    const chainOf = (q) => { const out = []; let cur = q; const seen = new Set(); while (cur && cur.escalatedFrom && !seen.has(cur.escalatedFrom)) { seen.add(cur.escalatedFrom); cur = S.questions.find((x) => x.id === cur.escalatedFrom); if (cur) out.unshift(whoName(cur.from)); } return out; };
    function questionCard(q) {
      const open = q.status === 'open', via = chainOf(q);
      const card = h('section', { class: 'co-card co-question st-' + q.status + (q.direct ? ' direct' : '') });
      card.append(h('div', { class: 'co-row' }, [h('span', { class: 'co-avatar sm', text: initials(q.from) }), h('b', { text: whoName(q.from) }), via.length ? h('small', { class: 'co-muted', text: 'asked first by ' + via.join(' → ') }) : null, q.direct ? h('span', { class: 'co-chip warn', text: 'direct', title: 'Sent straight to the board: ' + (q.direct.reason || '') }) : null, q.issue ? h('button', { type: 'button', class: 'co-chip', text: q.issue, on: { click: () => { S.view = 'issues'; S.open = q.issue; draw(); } } }) : null, h('span', { class: 'grow' }), h('small', { text: ago(q.createdAt) })]));
      card.append(h('p', { class: 'co-pre', text: q.text }));
      if (q.direct && q.direct.reason) card.append(h('small', { class: 'co-muted', text: 'Why directly: ' + q.direct.reason }));
      if (open) {
        const ta = h('textarea', { rows: 2, placeholder: 'Your answer (it wakes ' + whoName(q.from) + ')', 'aria-label': 'Answer to ' + q.id });
        const opts2 = (q.options || []).map((o) => btn(o, () => act(() => cl.answer(q.id, ta.value.trim() || o, o)), '', 'Answer: ' + o));
        card.append(h('div', { class: 'co-row' }, opts2));
        card.append(h('div', { class: 'co-compose' }, [ta, btn('Answer', () => { if (!ta.value.trim()) return say('Write an answer or pick an option.', true); act(() => cl.answer(q.id, ta.value.trim())); }, 'primary', '', 'send')]));
      } else if (q.answer) card.append(h('small', { class: 'co-muted', text: 'Answered by ' + whoName(q.answer.by) + (q.answer.choice ? ': ' + q.answer.choice : '') + (q.answer.text && q.answer.text !== q.answer.choice ? ' · ' + q.answer.text : '') }));
      else card.append(h('small', { class: 'co-muted', text: q.status }));
      return card;
    }
    function approvalCard(a, open) {
      const p = a.payload || {}, card = h('section', { class: 'co-card co-approval tp-' + a.type + ' st-' + a.status });
      card.append(h('div', { class: 'co-row' }, [h('span', { class: 'co-chip', text: String(a.type || '').replace(/_/g, ' ') }), h('b', { text: a.title || a.id }), h('span', { class: 'grow' }), h('small', { text: 'asked by ' + whoName(a.requestedBy) + ' · ' + ago(a.createdAt) })]));
      if (a.summary) card.append(h('p', { text: a.summary }));
      if (a.type === 'hire_agent' && p.agent) card.append(h('div', { class: 'co-kv' }, [h('span', { text: 'Agent' }), h('span', { text: p.agent.name + ' · ' + (p.agent.title || '') + (p.agent.reportsTo ? ' · reports to ' + p.agent.reportsTo : '') + (p.agent.budget && p.agent.budget.monthlyUsd != null ? ' · ' + usd(p.agent.budget.monthlyUsd) + ' a month' : '') }), h('span', { text: 'Role' }), h('span', { class: 'co-pre', text: p.agent.role || '' })]));
      if (a.type === 'strategy' && (p.plan || p.hires)) card.append(h('div', { class: 'co-kv' }, [h('span', { text: 'Plan' }), h('span', { class: 'co-pre', text: typeof p.plan === 'string' ? p.plan : JSON.stringify(p.plan, null, 1) }), p.hires ? h('span', { text: 'Hires' }) : null, p.hires ? h('span', { class: 'co-pre', text: (Array.isArray(p.hires) ? p.hires : [p.hires]).map((x) => typeof x === 'string' ? x : (x.name || '') + (x.title ? ' · ' + x.title : '')).join('\n') }) : null].filter(Boolean)));
      if (a.type === 'budget_override') card.append(h('p', { class: 'co-muted', text: 'The scope ' + (p.scope || '') + ' spent ' + usd(p.spentUsd) + ' of ' + usd(p.limitUsd) + ' this month and is paused. Approving with a new limit raises it and resumes.' }));
      if (p.recommended) card.append(h('p', { text: 'Recommended: ' + p.recommended }));
      if (p.risks) card.append(h('p', { class: 'co-muted', text: 'Risks: ' + (Array.isArray(p.risks) ? p.risks.join('; ') : p.risks) }));
      if ((a.issues || []).length) card.append(h('p', { class: 'co-muted', text: 'Issues: ' + a.issues.join(', ') }));
      if (open) {
        const note = input({ placeholder: 'A note for the requester (optional)', 'aria-label': 'Decision note' }), limit = a.type === 'budget_override' ? input({ type: 'number', min: 0, step: 1, placeholder: 'new monthly limit in USD', 'aria-label': 'New limit' }) : null;
        card.append(h('div', { class: 'co-row' }, [note, limit, btn('Approve', () => act(() => cl.decide({ id: a.id, decision: 'approve', note: note.value, newLimitUsd: limit && limit.value ? Number(limit.value) : undefined })), 'primary', '', 'check'), btn('Ask for a revision', () => act(() => cl.decide({ id: a.id, decision: 'revise', note: note.value })), '', ''), btn('Reject', () => act(() => cl.decide({ id: a.id, decision: 'reject', note: note.value })), 'danger', '', 'close')]));
      } else card.append(h('small', { class: 'co-muted', text: a.status + (a.decidedBy ? ' by ' + a.decidedBy : '') + (a.decisionNote ? ' · ' + a.decisionNote : '') }));
      return card;
    }

    // ---- Runs
    function drawRuns() {
      const wrap = h('div', { class: 'co-view co-runs' });
      wrap.append(h('h3', { text: S.runs.length ? 'Heartbeats' : 'No heartbeat yet' }));
      if (!S.runs.length) wrap.append(h('p', { class: 'co-muted', text: 'A heartbeat is one run of an agent: it wakes when it is given work (an issue assigned, a comment, a wake, a routine, a timer), checks the issue out, works and stops. Assign an issue to an agent, then Tick (or let the daemon or the hub tick).' }));
      const table = h('div', { class: 'co-table' });
      for (const r of S.runs.slice().sort((a, b) => (b.startedAt || b.createdAt || 0) - (a.startedAt || a.createdAt || 0))) {
        const row = h('button', { type: 'button', class: 'co-run st-' + r.status + (S.openRun === r.id ? ' on' : ''), on: { click: () => { S.openRun = S.openRun === r.id ? null : r.id; draw(); if (S.openRun) loadLog(r.id); } } }, [
          h('small', { class: 'co-id', text: r.id }), h('span', { class: 'co-avatar sm', text: initials(r.agent) }), h('b', { text: r.agent }), h('span', { text: r.issue || '' }), h('small', { text: (r.reasons || [r.reason]).map((x) => REASON[x] || x).join(', ') }),
          h('span', { class: 'co-chip st-' + r.status, text: String(r.status || '').replace('_', ' ') }), h('small', { text: dur(r.startedAt, r.finishedAt) }), h('small', { text: r.usd != null ? usd(r.usd) : (r.usage ? 'unpriced' : '') }), h('small', { text: ago(r.startedAt || r.createdAt) }),
        ]);
        table.append(row);
        if (S.openRun === r.id) {
          const det = h('div', { class: 'co-run-detail' });
          if (r.error) det.append(h('p', { class: 'bad', text: r.error }));
          if (r.text) det.append(h('p', { class: 'co-pre', text: r.text.slice(0, 2000) }));
          if (r.usage) det.append(h('small', { text: 'tokens in ' + (r.usage.input || 0) + ' · out ' + (r.usage.output || 0) + (r.usage.cacheRead ? ' · cached ' + r.usage.cacheRead : '') + (r.session ? ' · session ' + r.session : '') }));
          S.logEl = h('pre', { class: 'co-log', 'data-run': r.id, text: 'Loading the log…' }); det.append(S.logEl);
          if (r.status === 'running' || r.status === 'queued') det.append(btn('Cancel', () => act(() => cl.cancelRun(r.id)), 'danger', '', 'stop'));
          table.append(det);
        }
      }
      wrap.append(table);
      return wrap;
    }
    async function loadLog(id) {
      try { const r = await cl.run(id, true); const pre = S.logEl; if (!pre || pre.getAttribute('data-run') !== id) return; const lines = (r.log || []).map((l) => { try { const ev = typeof l === 'string' ? JSON.parse(l) : l; if (ev.type === 'text_delta') return ev.text; if (ev.type === 'tool_start' || ev.type === 'tool_exec') return '\n[' + (ev.name || 'tool') + '] '; if (ev.type === 'done') return '\n— done' + (ev.cost_usd != null ? ' · ' + usd(ev.cost_usd) : ''); if (ev.type === 'error') return '\n! ' + (ev.message || ev.error || ''); return ''; } catch { return String(l) + '\n'; } }).join(''); pre.textContent = lines.trim() || '(no log yet)'; } catch (e) { say(e.message, true); }
    }

    // ---- Costs
    function drawCosts() {
      const c = S.costs || {}, wrap = h('div', { class: 'co-view co-costs' });
      const month = input({ type: 'month', value: c.month || '', 'aria-label': 'Month' }); month.onchange = () => { S.month = month.value; refresh(); };
      wrap.append(h('div', { class: 'co-row' }, [h('h3', { text: 'Costs · ' + (c.month || 'this month') }), month, h('span', { class: 'grow' }), h('b', { text: usd(c.totalUsd) }), c.unpricedRuns ? h('small', { class: 'co-muted', text: c.unpricedRuns + ' run' + (c.unpricedRuns > 1 ? 's' : '') + ' without a price (local or unknown models; counted as tokens, never as $0)' }) : null]));
      const bud = h('section', { class: 'co-card' }, [h('h4', { text: 'Budgets' })]);
      for (const b of c.budgets || []) bud.append(h('div', { class: 'co-kv' }, [h('span', { text: b.scope === 'company' ? 'The company' : whoName(b.scope.replace(/^agent:/, '')) }), budgetBar(b)]));
      if (!(c.budgets || []).length) bud.append(h('p', { class: 'co-muted', text: 'No budget set. Set one on the company (Overview · Edit) or per agent (Org · Edit): at 80 % you are warned once, at 100 % the scope pauses and asks you for a new limit.' }));
      wrap.append(bud);
      const byA = h('section', { class: 'co-card' }, [h('h4', { text: 'By agent' })]);
      for (const [name, v] of Object.entries(c.byAgent || {})) byA.append(h('div', { class: 'co-kv' }, [h('span', { text: name }), h('span', { text: usd(v.usd) + ' · ' + (v.runs || 0) + ' runs · ' + ((v.usage && (v.usage.input + v.usage.output)) || 0) + ' tokens' })]));
      wrap.append(byA);
      const byM = h('section', { class: 'co-card' }, [h('h4', { text: 'By model' })]);
      for (const [name, v] of Object.entries(c.byModel || {})) byM.append(h('div', { class: 'co-kv' }, [h('span', { text: name }), h('span', { text: usd(v.usd) + ' · ' + (v.runs || 0) + ' runs' })]));
      wrap.append(byM);
      return wrap;
    }

    // ---- Routines
    function drawRoutines() {
      const wrap = h('div', { class: 'co-view co-routines' });
      wrap.append(h('div', { class: 'co-row' }, [btn('New routine', () => routineForm(), 'primary', '', 'plus'), h('span', { class: 'co-muted', text: 'Recurring work: each time it is due, an issue is made and its agent wakes.' })]));
      for (const r of S.routines) {
        const sch = r.schedule || {}, when = sch.every ? 'every ' + sch.every.n + ' ' + sch.every.unit : sch.recur ? sch.recur + (sch.at ? ' at ' + sch.at + ' UTC' : '') : 'no schedule';
        wrap.append(h('section', { class: 'co-card co-routine' + (r.enabled === false ? ' off' : '') }, [
          h('div', { class: 'co-row' }, [h('b', { text: r.title }), h('span', { class: 'co-chip', text: when }), h('span', { class: 'co-chip', text: r.agent || 'no agent' }), h('span', { class: 'grow' }), h('small', { text: r.nextAt ? 'next ' + new Date(r.nextAt).toLocaleString() : '' }), h('small', { text: r.lastRunAt ? 'last ' + ago(r.lastRunAt) + (r.lastIssue ? ' (' + r.lastIssue + ')' : '') : 'never ran' })]),
          h('p', { class: 'co-muted', text: (r.instructions || '').slice(0, 300) }),
          h('div', { class: 'co-row' }, [btn('Run now', () => act(() => cl.routineRun(r.id)), '', '', 'play'), r.enabled === false ? btn('Resume', () => act(() => cl.routineResume(r.id)), 'primary') : btn('Pause', () => act(() => cl.routinePause(r.id)), '', '', 'stop'), btn('Edit', () => routineForm(r), '', '', 'edit')]),
        ]));
      }
      return wrap;
    }
    function routineForm(r) {
      const edit = !!r; r = r || {}; const sch = r.schedule || {};
      const title = input({ value: r.title || '', placeholder: 'Morning standup', 'aria-label': 'Routine title' }), instr = h('textarea', { rows: 4, placeholder: 'What to do each time', 'aria-label': 'Instructions' }); instr.value = r.instructions || '';
      const ag = select(S.agents.filter((x) => x.status !== 'terminated').map((x) => [x.name, x.name]), r.agent || '', { 'aria-label': 'Agent' });
      const kind = select([['every', 'every N'], ['daily', 'daily at'], ['weekly', 'weekly at'], ['monthly', 'monthly at']], sch.every ? 'every' : (sch.recur || 'daily'), { 'aria-label': 'Schedule kind' });
      const n = input({ type: 'number', min: 1, value: sch.every ? sch.every.n : 1, 'aria-label': 'Every N' }), unit = select(['minutes', 'hours', 'days'], sch.every ? sch.every.unit : 'hours', { 'aria-label': 'Unit' }), at = input({ type: 'time', value: sch.at || '09:00', 'aria-label': 'At (UTC)' });
      const parent = select([['', 'none']].concat(S.issues.map((i) => [i.id, i.id + ' · ' + i.title])), r.parent || '', { 'aria-label': 'Parent issue' });
      const conc = select([['coalesce', 'coalesce: not again while the last one is open'], ['skip', 'skip while the last one is open'], ['enqueue', 'always make another']], r.concurrency || 'coalesce', { 'aria-label': 'Concurrency' });
      dialog(edit ? 'Edit routine' : 'New routine', [field('Title', title), field('Instructions', instr), field('Agent', ag), field('Schedule', h('div', { class: 'co-row' }, [kind, n, unit, at])), field('Issues go under', parent), field('When the last one is still open', conc)], () => act(async () => {
        if (!title.value.trim()) throw new Error('Give it a title.'); if (!ag.value) throw new Error('Pick the agent that does it.');
        const schedule = kind.value === 'every' ? { every: { n: Math.max(1, Number(n.value) || 1), unit: unit.value } } : { recur: kind.value, at: at.value || '09:00' };
        await cl.routine(Object.assign(edit ? { id: r.id } : {}, { title: title.value.trim(), instructions: instr.value.trim(), agent: ag.value, parent: parent.value || null, schedule, concurrency: conc.value, enabled: r.enabled !== false }));
      }));
    }

    // ---- a small modal dialog with OK / Cancel
    function dialog(title, fields, onOk) {
      const ok = btn('OK', async () => { ok.disabled = true; try { await onOk(); close(); } catch (e) { say(e.message, true); ok.disabled = false; } }, 'primary'), cancel = btn('Cancel', () => close());
      const box = h('div', { class: 'co-dialog', role: 'dialog', 'aria-label': title }, [h('h3', { text: title }), h('div', { class: 'co-form' }, fields), h('div', { class: 'co-row end' }, [cancel, ok])]);
      const back = h('div', { class: 'co-backdrop', on: { click: (ev) => { if (ev.target === back) close(); }, keydown: (ev) => { if (ev.key === 'Escape') close(); } } }, [box]);
      const close = () => back.remove(); el.append(back);
      const first = box.querySelector ? box.querySelector('input:not([disabled]), textarea, select') : null; if (first && first.focus) first.focus();
    }

    // ---- life
    function tickRefresh() { if (S.destroyed) return; if (refreshMs > 0) S.timer = setTimeout(async () => { if (el.isConnected === false || (typeof document !== 'undefined' && document.hidden)) return tickRefresh(); await refresh(); tickRefresh(); }, refreshMs); }
    function destroy() { S.destroyed = true; S.gen++; if (S.timer) clearTimeout(S.timer); host.textContent = ''; }
    draw(); refresh(); tickRefresh();
    return { refresh, show, destroy, state: S, client: cl, element: el, hireForm, newIssue };
  }

  root.COMPANY = { mount, client, STATUSES, STATUS_LABEL };
})(typeof window !== 'undefined' ? window : globalThis);
