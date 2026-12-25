// A strip of paper under a small scene. What a hand does leaves a trace on it, and what the engine would have told the
// application stands above: the target and the event. The paper moves while something happens and stops with it, as a run
// of the engine does. The rules are repeated here for the browser; no part of the engine runs.
const SLOP = 8; // Gestures::slop
const SWIPE = 48;
const RATE = .07; // pixels of paper in a millisecond
const REST = 1100;

function make(tag, parent, cls, text) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  parent?.append(node);
  return node;
}

/** Fills `place`. `told(kind)` hears which entry of the guide an event belongs to. */
export function recorder(place, told) {
  const scene = make('div', place, 'targets');
  const target = (kind, action) => {
    const box = make('div', scene, 'target');
    box.dataset.kind = kind;
    make('code', box, null, action);
    return box;
  };
  const lamp = make('button', target('Press', 'Action::Lamp'), 'lamp', 'Off');
  lamp.setAttribute('aria-pressed', 'false');
  const level = make('input', target('Drag', 'Action::Level'));
  Object.assign(level, {type: 'range', min: 0, max: 100, value: 38, ariaLabel: 'Level'});
  const rows = make('div', target('Scroll & swipe', 'Action::Rows'), 'rows');
  Object.assign(rows, {tabIndex: 0, role: 'group', ariaLabel: 'Rows that scroll'});
  for (let i = 1; i <= 40; i++) make('span', rows, null, 'Row ' + i);
  const name = make('input', target('Text', 'Action::Name'));
  Object.assign(name, {type: 'text', placeholder: 'Type here', maxLength: 40, ariaLabel: 'Name', autocomplete: 'off', spellcheck: false});
  const stars = make('div', target('Custom intent', 'Action::Rate(n)'), 'stars');
  for (let i = 1; i <= 5; i++) make('button', stars).ariaLabel = 'Rate ' + i;

  const paper = make('canvas', place, 'paper');
  paper.setAttribute('aria-hidden', 'true');
  const line = make('output', place, 'resolved');
  const tuple = make('code', line, null, '(target, event)'), count = make('span', line, null, 'At rest. Nothing is drawn.');
  const ctx = paper.getContext('2d');

  // ---- What was recorded ---------------------------------------------------------------------------------------
  const trace = [], ticks = [], marks = [];
  let at = 0, height = 0, aim = 0, last = -Infinity, before = 0, moving = false, raws = 0, events = 0;
  function wake() { last = performance.now(); if (!moving) { moving = true; before = last; requestAnimationFrame(step); } }
  function raw(event) {
    const box = place.getBoundingClientRect();
    if (event?.clientY) aim = Math.max(.08, Math.min(1, 1 - (event.clientY - box.top) / Math.max(1, scene.offsetHeight)));
    raws++; ticks.push(at); wake();
  }
  function resolved(kind, action, text, label = kind) {
    events++;
    tuple.textContent = `(Action::${action}, ${text})`;
    // A drag that goes on is one mark that grows, not a mark for each step.
    const mark = marks.at(-1);
    if (mark?.label === label && (at - mark.to < 26 || press?.began && mark.press === press)) mark.to = at;
    else marks.push({from: at, to: at, label, press});
    aim = Math.max(aim, .5);
    told(kind); wake();
  }

  // ---- The rules -----------------------------------------------------------------------------------------------
  let press = null;
  scene.addEventListener('pointerdown', event => { raw(event); press = {x: event.clientX, y: event.clientY, over: event.target, began: false}; });
  scene.addEventListener('pointermove', event => {
    if (event.pointerType !== 'mouse' && !press) return;
    raw(event);
    if (!press || press.over !== level) return;
    if (!press.began) {
      if (Math.hypot(event.clientX - press.x, event.clientY - press.y) <= SLOP) return;
      press.began = true;
      return resolved('Drag', 'Level', 'Event::Drag { phase: Start, .. }', 'Drag');
    }
    resolved('Drag', 'Level', 'Event::Drag { phase: Move, .. }', 'Drag');
  });
  const release = phase => event => {
    if (!press) return;
    raw(event);
    const {x, y, over, began} = press, dx = event.clientX - x, dy = event.clientY - y;
    if (began) resolved('Drag', 'Level', `Event::Drag { phase: ${phase}, .. }`, 'Drag');
    else if (phase === 'End' && rows.contains(over) && Math.abs(dx) >= SWIPE && Math.abs(dx) > Math.abs(dy) * 1.5)
      resolved('Scroll & swipe', 'Rows', `Event::Swipe { dx: ${Math.round(dx)}. }`, 'Swipe');
    press = null;
  };
  addEventListener('pointerup', release('End'));
  addEventListener('pointercancel', release('Cancel'));
  lamp.onclick = () => {
    const on = lamp.getAttribute('aria-pressed') !== 'true';
    lamp.setAttribute('aria-pressed', String(on));
    lamp.textContent = on ? 'On' : 'Off';
    resolved('Press', 'Lamp', 'Event::Press');
  };
  let top = 0;
  rows.addEventListener('wheel', raw, {passive: true});
  rows.addEventListener('scroll', () => {
    const dy = rows.scrollTop - top;
    top = rows.scrollTop;
    if (dy) resolved('Scroll & swipe', 'Rows', `Event::Scroll { dy: ${Math.round(dy)}., .. }`, 'Scroll');
  }, {passive: true});
  name.oninput = () => { raw(); aim = .3 + Math.random() * .4; resolved('Text', 'Name', 'Event::Input(Type)', 'Type'); };
  name.onblur = () => resolved('Text', 'Name', 'Event::Input(Blur)', 'Blur');
  name.onkeydown = event => {
    if (event.key === 'Enter') { event.preventDefault(); resolved('Text', 'Name', 'Event::Input(Submit)', 'Submit'); }
    else if (event.key === 'Escape') resolved('Text', 'Name', 'Event::Input(Cancel)', 'Cancel');
  };
  [...stars.children].forEach((star, i) => star.onclick = () => {
    [...stars.children].forEach((other, k) => other.classList.toggle('lit', k <= i));
    resolved('Custom intent', `Rate(${i + 1})`, 'Event::Press', 'Rate');
  });
  // Shortcuts come before the target that has the keyboard, but for what a field takes as text.
  scene.addEventListener('keydown', event => {
    if (event.target === name || ['Tab', 'Shift', 'Control', 'Alt', 'Meta', 'Enter', ' '].includes(event.key)) return;
    raw();
    tuple.textContent = `Render::key(${event.key.length === 1 ? `Char('${event.key}')` : event.key})`;
    events++; marks.push({from: at, to: at, label: 'Key'}); told('Keys & focus'); aim = .6; wake();
  });

  // ---- The paper -----------------------------------------------------------------------------------------------
  function fit() {
    const {width, height: tall} = paper.getBoundingClientRect(), scale = Math.min(2, devicePixelRatio || 1);
    paper.width = Math.round(width * scale); paper.height = Math.round(tall * scale);
    ctx.setTransform(scale, 0, 0, scale, 0, 0);
    paint();
  }
  function step(now) {
    const passed = Math.min(50, now - before);
    before = now;
    at += passed * RATE;
    if (now - last > 160 && !press) aim = 0;
    height += (aim - height) * (1 - Math.exp(-passed / 90));
    trace.push([at, height]);
    moving = now - last < REST;
    count.textContent = moving ? `${raws} raw ${raws === 1 ? 'sample' : 'samples'}, ${events} ${events === 1 ? 'event' : 'events'}` : 'At rest. Nothing is drawn.';
    paint();
    if (moving) requestAnimationFrame(step);
  }
  function paint() {
    const {width, height: tall} = paper.getBoundingClientRect(), pen = width - 28, from = at - pen;
    while (trace.length > 2 && trace[1][0] < from) trace.shift();
    while (ticks[0] < from) ticks.shift();
    while (marks[0]?.to < from - 90) marks.shift();
    ctx.clearRect(0, 0, width, tall);
    const x = t => t - from, base = tall - 34, reach = tall - 82;
    // The ruling of the paper goes with it.
    ctx.strokeStyle = '#f2cb9016'; ctx.lineWidth = 1; ctx.beginPath();
    for (let t = Math.ceil(from / 35) * 35; t < at + 28; t += 35) { ctx.moveTo(Math.round(x(t)) + .5, 34); ctx.lineTo(Math.round(x(t)) + .5, tall - 14); }
    ctx.stroke();
    // One hand, drawn as the relief of a range of hills.
    for (let k = 10; k >= 0; k--) {
      ctx.beginPath();
      ctx.moveTo(0, base - k * 1.4);
      for (const [t, h] of trace) ctx.lineTo(x(t), base - k * 1.4 - h * reach * (1 - k * .078));
      ctx.lineTo(width, base - k * 1.4);
      ctx.strokeStyle = k ? `rgba(242,203,144,${.34 - k * .025})` : '#f6d6a0';
      ctx.lineWidth = k ? .8 : 1.4;
      ctx.stroke();
    }
    ctx.strokeStyle = '#ffffff70'; ctx.lineWidth = 1; ctx.beginPath();
    for (const t of ticks) { ctx.moveTo(x(t), tall - 14); ctx.lineTo(x(t), tall - 7); }
    ctx.stroke();
    ctx.font = '500 12px "Space Grotesk",sans-serif'; ctx.fillStyle = '#f2cb90'; ctx.strokeStyle = '#f2cb90';
    let free = -Infinity;
    for (const {from: a, to: b, label} of marks) {
      ctx.beginPath(); ctx.moveTo(x(a), 30.5); ctx.lineTo(Math.max(x(b), x(a) + 1), 30.5); ctx.moveTo(x(a) + .5, 26); ctx.lineTo(x(a) + .5, 35); ctx.stroke();
      if (x(a) < free) continue;
      ctx.fillText(label, x(a), 19);
      free = x(a) + ctx.measureText(label).width + 10;
    }
  }
  new ResizeObserver(fit).observe(paper);
  return {
    /** Shows which of the targets an entry of the guide speaks of. */
    point(kind) { for (const box of scene.children) box.classList.toggle('named', box.dataset.kind === kind); },
  };
}
