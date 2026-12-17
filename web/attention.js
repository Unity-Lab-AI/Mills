// VibeRoller (T-528): the page side of the attention ladder. A Work run whose person has shown no sign of life for 15
// minutes asks "Are you still there?": the hub decides and sends an `attention` event (kind check / resume / leave), this
// file rings, shows the question with the time left, and posts the answer back (POST /api/work/attention). Yes goes on
// from where the run was held; no, or nobody answering, and the hub saves the work and stops.
//
// The sounds are made here with Web Audio: nothing to download, and one voice per thing that happens, electronic and a
// little mystical. `check` is a slow bell with a shimmer under it, `resume` a short rising triad, `leave` a low fall.
// A person can silence them for good (stored in this browser, `vr-attention-muted`).
const ATTENTION = (() => {
  const MUTE_KEY = 'vr-attention-muted';
  const S = { el: null, count: null, run: '', until: 0, timer: 0, muted: false, watch: false };
  try { S.muted = localStorage.getItem(MUTE_KEY) === '1'; } catch {}

  // ── sound: one AudioContext, created on the first ring (a browser only allows it after a gesture, and by then the
  // person has moved the mouse or typed, unless nobody is there at all, which is exactly when we do not need it)
  let ctx = null;
  function audio() {
    if (S.muted) return null;
    try {
      if (!ctx) { const AC = window.AudioContext || window.webkitAudioContext; if (!AC) return null; ctx = new AC(); }
      if (ctx.state === 'suspended') ctx.resume().catch(() => {});
      return ctx;
    } catch { return null; }
  }
  /** One voice: an oscillator with its own envelope, an optional glide and a delay line for the shimmer. */
  function voice(c, { f, at = 0, dur = 0.9, type = 'sine', gain = 0.1, to = 0, shimmer = 0 }) {
    const t = c.currentTime + at;
    const o = c.createOscillator(), g = c.createGain();
    o.type = type; o.frequency.setValueAtTime(f, t);
    if (to) o.frequency.exponentialRampToValueAtTime(Math.max(20, to), t + dur);
    g.gain.setValueAtTime(0.0001, t);
    g.gain.exponentialRampToValueAtTime(gain, t + Math.min(0.08, dur / 3));
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
    o.connect(g);
    if (shimmer) {
      const d = c.createDelay(0.5), fb = c.createGain(), wet = c.createGain();
      d.delayTime.value = 0.14; fb.gain.value = shimmer; wet.gain.value = 0.5;
      g.connect(d); d.connect(fb); fb.connect(d); d.connect(wet); wet.connect(c.destination);
    } else { g.connect(c.destination); }
    o.start(t); o.stop(t + dur + 0.05);
  }
  // A browser keeps its sound asleep until the person has touched the page: the first input opens it (silently), so the
  // ring 15 minutes later really plays even though nobody has clicked since.
  { const warm = () => { audio(); window.removeEventListener('pointerdown', warm); window.removeEventListener('keydown', warm); };
    window.addEventListener('pointerdown', warm); window.addEventListener('keydown', warm); }
  /** "Are you still there?": a rising shimmer into a soft two-note bell. */
  function ringCheck() {
    const c = audio(); if (!c) return;
    voice(c, { f: 220, to: 587.33, at: 0, dur: 0.55, type: 'triangle', gain: 0.05, shimmer: 0.25 });
    voice(c, { f: 587.33, at: 0.5, dur: 1.6, gain: 0.11, shimmer: 0.35 });
    voice(c, { f: 880, at: 0.52, dur: 1.4, gain: 0.05, shimmer: 0.3 }); // the fifth above, detuned by the delay
    voice(c, { f: 293.66, at: 0.62, dur: 2.2, type: 'sine', gain: 0.08, shimmer: 0.2 });
  }
  /** Back to work: a short rising triangle triad. */
  function ringResume() {
    const c = audio(); if (!c) return;
    [523.25, 659.25, 783.99].forEach((f, i) => voice(c, { f, at: i * 0.09, dur: 0.4, type: 'triangle', gain: 0.07 }));
  }
  /** Letting go: a low fall, twice, with a sub under it. */
  function ringLeave() {
    const c = audio(); if (!c) return;
    voice(c, { f: 392, to: 196, at: 0, dur: 1.1, type: 'sine', gain: 0.1, shimmer: 0.2 });
    voice(c, { f: 196, to: 98, at: 0.5, dur: 1.6, type: 'sine', gain: 0.09, shimmer: 0.15 });
    voice(c, { f: 65.41, at: 0.5, dur: 1.8, type: 'sine', gain: 0.06 });
  }

  // ── the question
  function el() {
    if (S.el && S.el.isConnected) return S.el;
    const wrap = document.createElement('div');
    wrap.id = 'attentionAsk';
    wrap.hidden = true;
    wrap.style.cssText = 'position:fixed;inset:0;z-index:2147483600;display:flex;align-items:center;justify-content:center;background:rgba(6,10,18,.62);backdrop-filter:blur(3px)';
    wrap.innerHTML = `<div role="dialog" aria-modal="true" aria-labelledby="attentionTitle" style="max-width:520px;width:calc(100% - 48px);background:var(--panel,#12182a);color:var(--fg,#e8ecf6);border:1px solid var(--line,#2a3450);border-radius:16px;padding:26px 26px 20px;box-shadow:0 24px 60px rgba(0,0,0,.55)">
      <div id="attentionTitle" style="font-size:1.35rem;font-weight:700;letter-spacing:.2px">Are you still there?</div>
      <p id="attentionWhat" style="margin:.6rem 0 1rem;line-height:1.5;color:var(--dim,#aab4cc)"></p>
      <div id="attentionLeft" style="margin:0 0 1.1rem;font-variant-numeric:tabular-nums;color:var(--accent,#7aa2ff)"></div>
      <div style="display:flex;gap:10px;flex-wrap:wrap">
        <button id="attentionYes" class="btn primary" style="flex:1 1 160px;padding:.7rem 1rem;font-size:1rem">Yes, go on</button>
        <button id="attentionNo" class="btn" style="flex:0 0 auto;padding:.7rem 1rem">No, save it and stop</button>
      </div>
      <label style="display:flex;align-items:center;gap:.5rem;margin-top:1rem;font-size:.85rem;color:var(--dim,#8f9ab5)">
        <input type="checkbox" id="attentionMute"> Silence these sounds in this browser</label>
    </div>`;
    document.body.appendChild(wrap);
    wrap.querySelector('#attentionYes').addEventListener('click', () => answer(true));
    wrap.querySelector('#attentionNo').addEventListener('click', () => answer(false));
    const m = wrap.querySelector('#attentionMute');
    m.checked = S.muted;
    m.addEventListener('change', () => { S.muted = m.checked; try { localStorage.setItem(MUTE_KEY, m.checked ? '1' : '0'); } catch {} });
    S.el = wrap;
    return wrap;
  }
  function post(url, body) {
    if (typeof json === 'function') return json(url, { method: 'POST', body: JSON.stringify(body) });
    return fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + (typeof token !== 'undefined' ? token : '') }, body: JSON.stringify(body) }).then((r) => r.json().catch(() => ({})));
  }
  function answer(yes) {
    const run = S.run;
    S.run = ''; // one answer per question: a click reaches this twice (the pointerdown and the button)
    hide();
    if (!run) return;
    if (yes) ringResume(); else ringLeave();
    if (run) post('/api/work/attention', { run, yes: !!yes }).catch(() => {});
  }
  function left(ms) {
    const s = Math.max(0, Math.round(ms / 1000)), m = Math.floor(s / 60), r = s % 60;
    return `${m}:${String(r).padStart(2, '0')} until the work is saved and the run stops`;
  }
  function show(ev, text) {
    const wrap = el();
    S.run = ev.run || S.run;
    S.until = Date.now() + Math.max(0, Number(ev.waitMs) || 0);
    wrap.querySelector('#attentionWhat').textContent = text;
    wrap.hidden = false;
    wrap.querySelector('#attentionYes').focus();
    const tick = () => { const c = wrap.querySelector('#attentionLeft'); if (c) c.textContent = left(S.until - Date.now()); };
    tick(); clearInterval(S.timer); S.timer = setInterval(tick, 1000);
    // the person is here: a mouse move, a key, a touch IS the yes (that is exactly what the hub watches for), and Escape
    // is a no. Both are added once per question.
    if (!S.watch) {
      S.watch = true;
      const here = () => { if (!S.el || S.el.hidden) return; answer(true); };
      for (const ev of ['pointerdown', 'keydown', 'wheel', 'touchstart']) window.addEventListener(ev, here, true);
    }
  }
  function hide() {
    clearInterval(S.timer); S.timer = 0;
    if (S.el) S.el.hidden = true;
  }

  /** One `attention` event from the hub. */
  function on(ev) {
    const kind = ev && ev.kind;
    if (kind === 'check') {
      ringCheck();
      show(ev, ev.paused === false
        ? 'No sign of you for a while. Yes goes on from where I stopped; no (or nothing) saves the work and stops.'
        : 'No sign of you for a while, so I held the run where it is. Yes goes on from there; no (or nothing) saves the work and stops.');
    } else if (kind === 'resume') { hide(); }
    else if (kind === 'leave') { hide(); }
  }

  return { on, answer, hide, sounds: { check: ringCheck, resume: ringResume, leave: ringLeave }, muted: () => S.muted };
})();
if (typeof W !== 'undefined') W.ATTENTION = ATTENTION;
