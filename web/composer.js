// VibeRoller (T-529): what you type is what you see. The message boxes (the Work box, the team chat and Unity's) start
// at three lines, grow with the text up to a third of the conversation they belong to, and then scroll inside
// themselves; the buttons keep their own narrow column instead of eating the width of the box. This file is the
// arithmetic and the wiring; the sizes and the breakpoints are in index.html's rules for #composer / #roomComposer.
//
// Loaded after the page script; uses $ at call time. Every rule here is a pure function so a check can hold it
// (bridge/test/regress.js, R921) without a browser layout.
const COMPOSER = (() => {
  const LINE_PX = 24;    // the line height the CSS gives the boxes (1.5 × 16px), used when nothing is measured yet
  const MIN_LINES = 3;   // an empty box is this many lines tall
  const SLACK_LINES = 1; // the box never shrinks under min + one line, so a short conversation still has room to type

  /** The smallest a box may be: MIN_LINES of the box's own line height. */
  function minPx(linePx) {
    const line = linePx > 0 ? linePx : LINE_PX;
    return Math.round(line * MIN_LINES);
  }
  /** The largest: a third of the conversation it sits in, but never under MIN_LINES + SLACK_LINES of text. */
  function maxPx(logH, linePx) {
    const line = linePx > 0 ? linePx : LINE_PX;
    const floor = Math.round(line * (MIN_LINES + SLACK_LINES));
    return Math.max(floor, Math.round((logH > 0 ? logH : 0) / 3));
  }
  /** What the box's height should be for its content: the content's own height, between min and max (beyond max it scrolls). */
  function fitPx(scrollH, min, max) {
    const h = scrollH > 0 ? scrollH : 0;
    const top = max > 0 ? max : Infinity;
    return Math.round(Math.min(Math.max(h, min || 0), top));
  }
  /** The line height the browser gives a box right now (0 when it cannot be measured: a check, a hidden panel). */
  function lineOf(el) {
    try {
      const lh = parseFloat(getComputedStyle(el).lineHeight);
      if (lh > 0) return lh;
      const fs = parseFloat(getComputedStyle(el).fontSize);
      return fs > 0 ? fs * 1.5 : 0;
    } catch { return 0; }
  }

  /** Sizes one box to its text. Returns the height it used, so a check can call it with stand-ins. */
  function fit(box, conversation) {
    if (!box || !box.style) return 0;
    const line = lineOf(box);
    const logH = conversation && conversation.clientHeight ? conversation.clientHeight : 0;
    box.style.height = 'auto';
    const content = box.scrollHeight || 0;
    const h = fitPx(content, minPx(line), maxPx(logH, line));
    box.style.height = h + 'px';
    box.style.overflowY = content > maxPx(logH, line) ? 'auto' : 'hidden';
    return h;
  }

  /** Makes a box follow its text: on every input, and when the window or the conversation changes size. */
  function attach(box, conversation) {
    if (!box || box._vrGrow) return;
    box._vrGrow = true;
    const go = () => fit(box, conversation);
    box.addEventListener('input', go);
    box.addEventListener('compositionend', go);
    box.addEventListener('paste', () => setTimeout(go, 0));
    addEventListener('resize', go);
    go();
  }

  /** After the page has drawn: the Work box, the team chat's, Unity's. */
  function init() {
    const pairs = [['input', 'log'], ['roomInput', 'roomLog'], ['assistInput', 'assistLog']];
    for (const [boxId, logId] of pairs) {
      const box = typeof $ === 'function' ? $(boxId) : null;
      if (box) attach(box, typeof $ === 'function' ? $(logId) : null);
    }
  }

  return { LINE_PX, MIN_LINES, minPx, maxPx, fitPx, fit, attach, init };
})();
if (typeof window !== 'undefined') window.COMPOSER = COMPOSER;
if (typeof W !== 'undefined') W.COMPOSER = COMPOSER;
