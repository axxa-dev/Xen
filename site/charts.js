// One application with several windows, as `examples/carry.rs` is one on a desktop. Which windows there are, what each of
// them holds, what is attached to which and what is held is `state`; the desk shows that and nothing else. The rules of
// the engine are repeated here for the browser, and no part of the engine runs.
const SLOP = 8; // Gestures::slop
const EDGE = 12;
const SVG = 'http://www.w3.org/2000/svg';
const still = matchMedia('(prefers-reduced-motion: reduce)');

// Each star: name, right ascension and declination in degrees (J2000), magnitude. Then the lines between them.
const CHARTS = {
  orion: ['Orion', [['Betelgeuse', 88.79, 7.41, .5], ['Bellatrix', 81.28, 6.35, 1.6], ['', 83.78, 9.93, 3.5], ['', 83, -.3, 2.2],
    ['Alnilam', 84.05, -1.2, 1.7], ['', 85.19, -1.94, 1.8], ['Saiph', 86.94, -9.67, 2.1], ['Rigel', 78.63, -8.2, .1]],
    [[0, 2], [2, 1], [0, 1], [0, 5], [1, 3], [3, 4], [4, 5], [5, 6], [3, 7], [6, 7]]],
  lyra: ['Lyra', [['Vega', 279.23, 38.78, 0], ['', 281.08, 39.67, 4.6], ['', 281.19, 37.6, 4.4], ['', 283.63, 36.9, 4.2],
    ['Sulafat', 284.74, 32.69, 3.2], ['Sheliak', 282.52, 33.36, 3.5]], [[0, 1], [1, 2], [2, 0], [2, 3], [3, 4], [4, 5], [5, 2]]],
  cassiopeia: ['Cassiopeia', [['Caph', 2.29, 59.15, 2.3], ['Schedar', 10.13, 56.54, 2.2], ['', 14.18, 60.72, 2.5],
    ['Ruchbah', 21.45, 60.24, 2.7], ['Segin', 28.6, 63.67, 3.4]], [[0, 1], [1, 2], [2, 3], [3, 4]]],
  cygnus: ['Cygnus', [['Deneb', 310.36, 45.28, 1.2], ['Sadr', 305.56, 40.26, 2.2], ['Aljanah', 311.55, 33.97, 2.5],
    ['Fawaris', 296.24, 45.13, 2.9], ['Albireo', 292.68, 27.96, 3.1], ['', 299.08, 35.08, 3.9], ['', 318.23, 30.23, 3.2],
    ['', 292.43, 51.73, 3.8], ['', 289.28, 53.37, 3.8]], [[0, 1], [1, 5], [5, 4], [1, 2], [2, 6], [1, 3], [3, 7], [7, 8]]],
  ursa: ['Ursa Major', [['Dubhe', 165.93, 61.75, 1.8], ['Merak', 165.46, 56.38, 2.4], ['', 178.46, 53.69, 2.4], ['', 183.86, 57.03, 3.3],
    ['Alioth', 193.51, 55.96, 1.8], ['Mizar', 200.98, 54.93, 2.2], ['Alkaid', 206.89, 49.31, 1.9]],
    [[0, 1], [1, 2], [2, 3], [3, 0], [3, 4], [4, 5], [5, 6]]],
  crux: ['Crux', [['Acrux', 186.65, -63.1, .8], ['Mimosa', 191.93, -59.69, 1.3], ['Gacrux', 187.79, -57.11, 1.6],
    ['Imai', 183.79, -58.75, 2.8], ['', 185.34, -60.4, 3.6]], [[0, 2], [1, 3]]],
};

function make(tag, parent, cls, text) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  parent?.append(node);
  return node;
}
function draw(tag, parent, attributes) {
  const node = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
  parent?.append(node);
  return node;
}
// The same sky on every visit.
function dice(seed) {
  return () => (seed = Math.imul(seed ^ seed >>> 15, 0x2c1b3c6d) + 0x9e3779b9 | 0, (seed >>> 0) / 2 ** 32);
}
const sparkle = (x, y, r) => `M${x} ${y - r}Q${x} ${y} ${x + r} ${y}Q${x} ${y} ${x} ${y + r}Q${x} ${y} ${x - r} ${y}Q${x} ${y} ${x} ${y - r}Z`;

function chart(id) {
  const [, stars, lines] = CHARTS[id];
  const svg = draw('svg', null, {viewBox: '0 0 320 200', 'aria-hidden': 'true'});
  // Lines of equal declination, and the meridians across them.
  const grid = draw('g', svg, {class: 'grid'});
  for (let r = 380; r < 760; r += 46) draw('circle', grid, {cx: 160, cy: -400, r});
  for (let a = -40; a <= 40; a += 8) {
    const t = a * Math.PI / 180;
    draw('path', grid, {d: `M${160 + 360 * Math.sin(t)} ${-400 + 360 * Math.cos(t)}L${160 + 780 * Math.sin(t)} ${-400 + 780 * Math.cos(t)}`});
  }
  const random = dice([...id].reduce((sum, letter) => sum * 31 + letter.charCodeAt() | 0, 7));
  const dust = draw('g', svg, {class: 'dust'});
  for (let i = 0; i < 46; i++) draw('circle', dust, {cx: random() * 460 - 70, cy: random() * 260 - 30, r: .35 + random() ** 3 * .9});
  // Right ascension grows to the left, as one sees it from the ground.
  const middle = at => { const all = stars.map(star => star[at]); return (Math.min(...all) + Math.max(...all)) / 2; };
  const [ra, dec] = [middle(1), middle(2)];
  const flat = stars.map(([, a, d]) => [(ra - a) * Math.cos(d * Math.PI / 180), dec - d]);
  const wide = Math.max(...flat.map(p => Math.abs(p[0]))), tall = Math.max(...flat.map(p => Math.abs(p[1])));
  const scale = Math.min(108 / wide, 72 / tall);
  const points = flat.map(([x, y]) => [160 + x * scale, 100 + y * scale]);
  const figure = draw('g', svg, {class: 'figure'});
  for (const [a, b] of lines) {
    // A line ends beside its star, not in it.
    const [[x0, y0], [x1, y1]] = [points[a], points[b]], length = Math.hypot(x1 - x0, y1 - y0), gap = Math.min(7, length / 4) / length;
    draw('path', figure, {d: `M${x0 + (x1 - x0) * gap} ${y0 + (y1 - y0) * gap}L${x1 - (x1 - x0) * gap} ${y1 - (y1 - y0) * gap}`});
  }
  const brightest = stars.reduce((best, star, i) => star[3] < stars[best][3] ? i : best, 0);
  // What a name must not cover: the lines, the stars and the names before it.
  const taken = [...points];
  for (const [a, b] of lines) for (let t = 0; t <= 1; t += .04) taken.push(points[a].map((from, axis) => from + (points[b][axis] - from) * t));
  stars.forEach(([name, , , magnitude], i) => {
    const [x, y] = points[i], r = Math.max(1, 3.5 - magnitude * .58);
    if (i === brightest) draw('path', svg, {class: 'first', d: sparkle(x, y, 11)});
    draw('circle', svg, {class: 'star', cx: x, cy: y, r});
    if (!name) return;
    const width = name.length * 4.9;
    const [place] = [[9, 3], [-9 - width, 3], [8, -6], [8, 12], [-8 - width, -6], [-8 - width, 12], [-width / 2, -11], [-width / 2, 18]]
      .map(([dx, dy], order) => {
        const [x0, y0] = [x + dx, y + dy], within = ([px, py]) => px > x0 - 3 && px < x0 + width + 3 && py > y0 - 10 && py < y0 + 4;
        const outside = x0 < 6 || x0 + width > 314 || y0 < 12 || y0 > 192;
        return {x0, y0, cost: taken.filter(within).length * 10 + (outside ? 1000 : 0) + order};
      }).sort((a, b) => a.cost - b.cost);
    for (let at = 0; at <= width; at += 6) taken.push([place.x0 + at, place.y0 - 3]);
    draw('text', svg, {x: place.x0, y: place.y0}).textContent = name;
  });
  return svg;
}

const clamp = (least, value, most) => Math.max(least, Math.min(most, value));
const label = id => CHARTS[id][0].replace(' ', '');
const pause = time => new Promise(done => setTimeout(done, time));
const FACING = {left: 'right', right: 'left', top: 'bottom', bottom: 'top'};
const GRIP = [40, 18]; // Where a window is held that no pointer holds.
const FLUSH = 12; // So near to an end of a side is at that end.
// How large the window of each chart is, in parts of a common one.
const SIZES = {cassiopeia: [1, .9], orion: [.8, 1.12], lyra: [.72, .94], cygnus: [1, 1], ursa: [1, .72], crux: [.7, .8]};

// ---- Windows as values -----------------------------------------------------------------------------------------------
// A pane has tabs, of which one is shown. A window holds a pane, or panes side by side (`axis` 0) or one above the other
// (1), and these again. What is attached to it are windows too, each at a `side` of it and so far `along` that, and they
// can have others attached. One that is attached to none has a place on the desk. So whatever a person arranges is one
// value, and what is below makes a new one of it.
let keys = 0;
const pane = charts => ({key: ++keys, charts, shown: charts[0]});
const panesOf = node => node.parts ? node.parts.flatMap(panesOf) : [node];
const chartsIn = w => panesOf(w.holds).flatMap(({charts}) => charts);
const group = w => [w, ...w.beside.flatMap(group)];

/** Nodes in a line. One in the same direction is no node of its own there, and one alone is no line. */
function line(axis, nodes) {
  const parts = nodes.flatMap(node => node.parts && node.axis === axis ? node.parts : [node]);
  return parts.length > 1 ? {axis, parts} : parts[0];
}
const next = (node, more, side) => line(side === 'left' || side === 'right' ? 0 : 1, side === 'left' || side === 'top' ? [more, node] : [node, more]);
/** Each pane as `to` makes it, and none where that gives none. */
function each(node, to) {
  if (!node.parts) return to(node);
  const parts = node.parts.map(part => each(part, to)).filter(Boolean);
  return parts.length ? line(node.axis, parts) : null;
}
/** The window `id` of a group as `to` makes it, and none with what is attached to it where that gives none. */
function change(w, id, to) {
  const now = w.id === id ? to(w) : w;
  return now && {...now, beside: now.beside.map(other => change(other, id, to)).filter(Boolean)};
}
/** A group in the place of what one window holds: what is attached is a panel at the same side. */
const merged = w => w.beside.reduce((node, other) => next(node, merged(other), other.side), w.holds);
/** The same group, held together by another of its windows. */
function hungAt(w, id) {
  if (w.id === id) return w;
  const way = w.beside.find(other => group(other).some(one => one.id === id));
  return hungAt({...way, beside: [...way.beside, {...w, side: FACING[way.side], along: -way.along, beside: w.beside.filter(other => other !== way)}]}, id);
}
/** What is left without a chart, or without a window and what is attached to it, and that alone. */
function lifted(windows, w, chart, number) {
  if (chart && chartsIn(w).length > 1) {
    const rest = node => {
      const at = node.charts.indexOf(chart), charts = node.charts.filter(one => one !== chart);
      return charts.length ? {...node, charts, shown: node.shown === chart ? charts[Math.min(at, charts.length - 1)] : node.shown} : null;
    };
    return {windows: windows.map(one => change(one, w.id, found => ({...found, holds: each(found.holds, rest)}))), held: {id: number, holds: pane([chart]), beside: [], zoom: [1, 1]}};
  }
  return {windows: windows.map(one => change(one, w.id, () => null)).filter(Boolean), held: w};
}
/** The windows with what was held at its place, or on the desk where it has none. */
function put(windows, held, place) {
  if (!place) return [...windows, held];
  const to = {
    attached: w => ({...w, beside: [...w.beside, {...hungAt(held, place.by), side: place.side, along: place.along}]}),
    panel: w => ({...w, holds: each(w.holds, one => one.key === place.pane ? next(one, merged(held), place.side) : one)}),
    tab: w => ({...w, holds: each(w.holds, one => one.key === place.pane ? {...one, charts: one.charts.toSpliced(place.at, 0, ...group(held).flatMap(chartsIn)), shown: panesOf(held.holds)[0].shown} : one)}),
  }[place.kind];
  return windows.map(w => change(w, place.window, to));
}
/** The size of what a window holds: a pane is as large as the largest of its charts. Panels are smaller than windows, and
 * a window with some is larger than one. */
function sizeOf(node, unit) {
  if (!node.parts) return unit.map((size, axis) => size * Math.max(...node.charts.map(id => SIZES[id][axis])));
  const parts = node.parts.map(part => sizeOf(part, unit));
  return unit.map((_, axis) => axis === node.axis ? parts.reduce((sum, size) => sum + size[axis], 0) * .76 : Math.max(...parts.map(size => size[axis])));
}
const sizeIn = (w, unit) => sizeOf(w.holds, unit).map((size, axis) => Math.round(size * w.zoom[axis]));
/** Where each pane is within a box. */
function panesIn(node, [x, y, w, h], unit) {
  if (!node.parts) return [[node, [x, y, w, h]]];
  const sizes = node.parts.map(part => sizeOf(part, unit)[node.axis]), all = sizes.reduce((sum, size) => sum + size);
  let from = 0;
  return node.parts.flatMap((part, i) => {
    const [a, b] = [from, from += sizes[i]].map(at => Math.round(at / all * (node.axis ? h : w)));
    return panesIn(part, node.axis ? [x, y + a, w, b - a] : [x + a, y, b - a, h], unit);
  });
}
/** Where each window of a group is. One that is attached and the other share one line, for all of a side or a part. */
function boxes(w, unit, x = w.x, y = w.y, on = null) {
  const [width, tall] = sizeIn(w, unit), mine = {w, box: [x, y, width, tall], on};
  return [mine, ...w.beside.flatMap(other => {
    const [ow, oh] = sizeIn(other, unit), {side, along} = other;
    const [ox, oy] = {right: [x + width - 1, y + along], left: [x - ow + 1, y + along], bottom: [x + along, y + tall - 1], top: [x + along, y - oh + 1]}[side];
    return boxes(other, unit, ox, oy, mine);
  })];
}
/** The box around a group. */
function around(all) {
  const [left, top] = [0, 1].map(axis => Math.min(...all.map(({box}) => box[axis])));
  const [right, bottom] = [0, 1].map(axis => Math.max(...all.map(({box}) => box[axis] + box[axis + 2])));
  return [left, top, right - left, bottom - top];
}
/** How much of two boxes is the same along one axis. */
const common = (a, b, axis) => Math.min(a[axis] + a[axis + 2], b[axis] + b[axis + 2]) - Math.max(a[axis], b[axis]);
const holdsPoint = ([left, top, w, h], x, y) => x >= left && x <= left + w && y >= top && y <= top + h;

export function charts(desk, ledger, tools) {
  const pictures = Object.fromEntries(Object.keys(CHARTS).map(id => [id, chart(id)]));
  const tabs = new Map(), frames = new Map(), views = new Map(), said = [], note = make('p', desk, 'note');
  note.setAttribute('aria-live', 'polite');
  let state, number, height, flight = null, touched = false;

  // ---- The desk ------------------------------------------------------------------------------------------------
  const room = () => { const {left, top, width, height: tall} = desk.getBoundingClientRect(); return {left: left + 1, top: top + 1, width: width - 2, tall: tall - 2}; };
  /** How large a window with one pane is, how near its edge has to come to that of another and how near the pointer,
   * and how high its bar is. */
  function sizes() {
    const {width} = room();
    if (width < 620) return {unit: [Math.floor(width / 2) - EDGE, 132], snap: 18, near: 24, bar: 33};
    const w = Math.round(clamp(230, width * .26, 318));
    return {unit: [w, Math.round(w * .72)], snap: 34, near: 44, bar: 39};
  }
  const all = (windows = state.windows) => { const {unit} = sizes(); return windows.flatMap(w => boxes(w, unit).map(one => ({...one, root: w}))); };
  /** The pane of a chart, and its window. */
  function find(id) {
    for (const root of state.windows) for (const w of group(root)) for (const one of panesOf(w.holds)) if (one.charts.includes(id)) return {pane: one, w, root};
    return null;
  }
  function mode(id) {
    const {pane: own, w, root} = find(id) ?? {};
    return !own ? null : own.charts.length > 1 ? 'tab' : w.holds.parts ? 'panel' : w === root ? 'free' : 'attached';
  }
  /** Whether a group fits on the desk and none of it lies over another. */
  function stands(w) {
    const {width, tall} = room(), there = boxes(w, sizes().unit), [, , gw, gh] = around(there);
    return gw <= width - 2 * EDGE && gh <= tall - 2 * EDGE && !there.some((a, i) => there.slice(i + 1).some(b => common(a.box, b.box, 0) > 2 && common(a.box, b.box, 1) > 2));
  }
  /** Whether each that is attached still touches the other. */
  const touches = w => boxes(w, sizes().unit).every(({w: {side}, box, on}) => !on || common(box, on.box, side === 'left' || side === 'right' ? 1 : 0) >= 1);
  /** A group, moved so that all of it is on the desk. */
  function kept(w) {
    const {width, tall} = room(), [x, y, gw, gh] = around(boxes(w, sizes().unit));
    return {...w, x: w.x + clamp(EDGE, x, width - gw - EDGE) - x, y: w.y + clamp(EDGE, y, tall - gh - EDGE) - y};
  }
  const lift = root => { if (root.z !== height) state.windows = state.windows.map(w => w.id === root.id ? {...w, z: ++height} : w); };
  const say = (call, answer) => { said.push([call, answer]); if (said.length > 6) said.shift(); };
  const tell = text => { if (note.textContent !== text) note.textContent = text; };
  const tellWindows = () => say('windows(…)', state.windows.map(w => `show(${w.id})`).join(', ') || 'none');
  /** A satellite touches its window, so there is one for each side: what is attached further on is painted in it too. */
  const tellBeside = root => { if (root.beside.length) say('render(…)', root.beside.map(({id}) => `scene.satellite(${id}, …)`).join(', ')); };
  function begin() {
    const {width, tall} = room(), {unit: [w, h]} = sizes(), small = width < 620;
    number = 5; height = 3; said.length = 0;
    const one = (id, charts, more) => ({id, z: id, holds: line(0, charts.map(pane)), beside: [], zoom: [1, 1], ...more});
    state = {held: null, chosen: 'lyra', windows: [
      one(1, [['cassiopeia'], ['orion']], {x: width * .04, y: tall * .07}),
      one(3, [['cygnus', 'crux']], {x: width * .95 - w, y: tall - h - (small ? 46 : tall * .13), beside: [one(4, [['ursa']], {side: 'left', along: -Math.round(h * .13)})]}),
      one(2, [['lyra']], {x: small ? width : width * .72, y: small ? tall * .32 : tall * .06}),
    ].map(kept)};
    tellWindows(); tellBeside(state.windows[1]);
    tell('Take one by its name, and put it anywhere.');
  }

  // ---- Places --------------------------------------------------------------------------------------------------
  /** What becomes of what is held if it is let go at a point: a tab or a panel in a window, attached to one, or a
   * window of its own, which is no place. */
  function placeAt(windows, held, x, y) {
    const {unit, snap, near, bar} = sizes(), there = all(windows).sort((a, b) => b.root.z - a.root.z);
    const fits = place => put(windows, held, place).every(w => !group(w).some(one => one.id === place.window) || stands(w));
    const over = there.find(({box}) => holdsPoint(box, x, y));
    if (over) {
      const [one, [px, py, pw, ph]] = panesIn(over.w.holds, over.box, unit).find(([, box]) => holdsPoint(box, x, y)), place = {window: over.w.id, pane: one.key};
      if (y < py + bar) {
        const {left} = room(), at = one.charts.findIndex(id => { const box = tabs.get(id).getBoundingClientRect(); return x + left < box.left + box.width / 2; });
        return {...place, kind: 'tab', at: at < 0 ? one.charts.length : at};
      }
      // The middle of a pane is for a tab, and what is nearer to a side of it for a panel there.
      const u = (x - px) / pw, v = (y - py - bar) / (ph - bar), [far, side] = [[u, 'left'], [1 - u, 'right'], [v, 'top'], [1 - v, 'bottom']].sort((a, b) => a[0] - b[0])[0];
      const panel = {...place, kind: 'panel', side};
      return far < .3 && fits(panel) ? panel : {...place, kind: 'tab', at: one.charts.length};
    }
    // Two edges that meet, wherever along each other they are: one pixel in common is enough. Near to an end they are flush.
    const at = (w, box, own, mine, side) => {
      const axis = side === 'left' || side === 'right' ? 1 : 0, along = Math.round(mine[axis] - box[axis]), end = box[axis + 2] - mine[axis + 2];
      const place = {kind: 'attached', window: w.id, side, by: own.id, along: [0, end].find(flush => Math.abs(flush - along) < FLUSH) ?? along};
      return common(box, mine, axis) >= 1 && fits(place) ? place : null;
    };
    const mine = boxes(held, unit);
    let best = null, least = snap;
    for (const {w, box} of there) for (const {w: own, box: edge} of mine) {
      const [dx, dy] = [edge[0] - box[0], edge[1] - box[1]];
      for (const [side, gap] of [['right', dx - box[2]], ['left', -dx - edge[2]], ['bottom', dy - box[3]], ['top', -dy - edge[3]]]) {
        const place = Math.abs(gap) < least && at(w, box, own, edge, side);
        if (place) { best = place; least = Math.abs(gap); }
      }
    }
    // Or the pointer is beside an edge.
    for (const {w, box} of best ? [] : there) {
      const [left, top, bw, bh] = box, dx = x - left, dy = y - top, level = dy > 0 && dy < bh, across = dx > 0 && dx < bw;
      const side = level && dx > bw && dx < bw + near ? 'right' : level && dx < 0 && dx > -near ? 'left'
        : across && dy > bh && dy < bh + near ? 'bottom' : across && dy < 0 && dy > -near ? 'top' : null;
      const place = side && at(w, box, held, mine[0].box, side);
      if (place) return place;
    }
    return best;
  }
  const target = ({kind, window: id}) => `${{attached: 'Side', panel: 'Panel', tab: 'Tabs'}[kind]}(${id})`;
  const words = ({kind, window: id}) => ({attached: `attached to window ${id}`, panel: `a panel in window ${id}`, tab: `a tab in window ${id}`})[kind];

  // ---- From place to place -------------------------------------------------------------------------------------
  /** Takes a chart out of its window, or all of the window with what is attached to it. `grip` is where it is held. */
  function take(w, name, x, y, grip) {
    const before = {windows: state.windows, number}, out = lifted(state.windows, w, name, number);
    if (out.held !== w) number++;
    state.windows = out.windows;
    state.held = {window: {...out.held, z: ++height}, grip, place: null, before};
    if (name) state.chosen = name;
    const pair = values => `(${values.map(value => Math.round(value) + '.').join(', ')})`;
    say('take_carry()', `Some(Carry::new(${pair(sizeIn(out.held, sizes().unit))}, ${pair(grip)}))`);
    move(x, y);
  }
  function move(x, y) {
    const {held} = state, before = held.place;
    held.window = {...held.window, x: x - held.grip[0], y: y - held.grip[1]};
    const place = held.place = placeAt(state.windows, held.window, x, y);
    if ((place && target(place)) !== (before && target(before))) {
      if (before) say(`event(${target(before)}, Carry { phase: Leave, .. })`, 'true');
      if (place) say(`event(${target(place)}, Carry { phase: Over, .. })`, 'true');
    }
    tell(place ? `Let go here: ${words(place)}.` : held.window.beside.length ? 'What is attached goes along.' : 'Let go here: a window of its own.');
  }
  function drop() {
    const {window: held, place} = state.held, name = CHARTS[state.chosen][0];
    state.held = null;
    if (place) say(`event(${target(place)}, Carry { phase: Drop, .. })`, 'true');
    say(`carry_ended(${place ? 'Taken' : 'Left'})`, 'true');
    state.windows = put(state.windows, held, place);
    const at = state.windows.findIndex(w => group(w).some(({id}) => id === (place ? place.window : held.id)));
    state.windows = state.windows.with(at, {...kept(state.windows[at]), z: ++height});
    tellWindows(); tellBeside(state.windows[at]);
    tell(place ? `${name} is ${words(place)}${place.kind === 'attached' ? ', and goes where that goes' : ''}.` : held.beside.length ? 'What is attached went along.' : `${name} is a window of its own.`);
  }
  function cancel() {
    ({windows: state.windows, number} = state.held.before);
    state.held = null;
    say('carry_ended(Cancelled)', 'true');
    tell('Everything is where it was.');
  }
  function close(id) {
    const {w} = all().find(one => one.w.id === id);
    state.windows = lifted(state.windows, w).windows;
    if (!find(state.chosen)) state.chosen = state.windows.length ? panesOf(state.windows.at(-1).holds)[0].shown : null;
    say('close_asked()', 'true'); tellWindows();
    tell(w.beside.length ? `Window ${id} is closed, with what was attached to it.` : `Window ${id} is closed.`);
  }

  // ---- The frame -----------------------------------------------------------------------------------------------
  const EASE = 'cubic-bezier(.2,.8,.2,1)';
  function open(id, from) {
    const node = make('div', desk, 'frame'), where = make('small'), shut = make('button', null, 'shut', '×');
    node.setAttribute('role', 'group');
    node.dataset.window = id;
    shut.setAttribute('aria-label', `Close window ${id}`);
    shut.onclick = () => { touched = true; if (!state.held) { close(id); frameNow(true); } };
    make('i', node, 'grip');
    if (from) node.style.transformOrigin = `${from[0]}px ${from[1]}px`;
    if (!still.matches) node.animate([{opacity: 0, scale: '.9'}, {opacity: 1, scale: '1'}], {duration: 220, easing: EASE});
    return {node, where, shut};
  }
  function away({node}) {
    node.inert = true;
    if (still.matches) return node.remove();
    node.animate([{opacity: 1, scale: '1'}, {opacity: 0, scale: '.9'}], {duration: 160, easing: 'ease-in', fill: 'forwards'}).onfinish = () => node.remove();
  }
  function view() {
    const node = make('div', null, 'pane'), bar = make('div', node, 'bar');
    make('div', bar, 'names').setAttribute('role', 'tablist');
    make('div', node, 'chart');
    return node;
  }
  function tab(id) {
    const button = make('button', null, null, CHARTS[id][0]);
    button.setAttribute('role', 'tab');
    button.dataset.chart = id;
    const show = chart => {
      const {w, root} = find(chart);
      state.windows = state.windows.map(one => change(one, w.id, found => ({...found, holds: each(found.holds, own => own.charts.includes(chart) ? {...own, shown: chart} : own)})));
      state.chosen = chart; lift(root); frameNow();
    };
    button.onclick = () => { if (find(id)) show(id); };
    button.onkeydown = event => {
      const step = {ArrowRight: 1, ArrowLeft: -1}[event.key], {charts} = find(id)?.pane ?? {};
      if (!step || !charts) return;
      event.preventDefault();
      const to = charts[(charts.indexOf(id) + step + charts.length) % charts.length];
      show(to); tabs.get(to).focus();
    };
    return button;
  }
  const gap = make('i', null, 'gap'), berth = make('div', null, 'berth');
  /** Gives a node its place. With `slides` it goes there from where it was, and does not jump. */
  function settle(node, to, slides) {
    const from = Object.fromEntries(Object.keys(to).map(name => [name, node.style[name]]));
    Object.assign(node.style, to);
    if (slides && !still.matches && from.width && Object.keys(to).some(name => from[name] !== to[name])) node.animate([from, to], {duration: 280, easing: EASE});
  }

  function frameNow(slides) {
    const focus = document.activeElement, {held} = state, place = held?.place, {unit, bar} = sizes();
    const windows = held ? [...state.windows, held.window] : state.windows, there = new Set(), seen = new Set();
    for (const root of windows) {
      // What is held and has come to an edge stands at it already, and moves along it with the hand.
      const mine = root === held?.window, [dx, dy] = mine && place?.kind === 'attached' ? stepTo(root, place, unit) : [0, 0], together = boxes(root, unit, root.x + dx, root.y + dy);
      for (const {w, box: [x, y, fw, fh], on} of together) {
        there.add(w.id);
        const known = frames.has(w.id), frame = frames.get(w.id) ?? frames.set(w.id, open(w.id, mine && held.grip)).get(w.id), {node, where, shut} = frame;
        settle(node, {translate: `${x}px ${y}px`, width: `${fw}px`, height: `${fh}px`}, slides && known);
        node.style.zIndex = mine ? 990 : root.z;
        // Where two of them touch there are no corners, and the one that is attached has a clasp there.
        node.style.borderRadius = [[x, y], [x + fw, y], [x + fw, y + fh], [x, y + fh]]
          .map(([a, b]) => together.some(other => other.w !== w && holdsPoint([other.box[0] - 2, other.box[1] - 2, other.box[2] + 4, other.box[3] + 4], a, b)) ? '0' : '12px').join(' ');
        const axis = w.side === 'left' || w.side === 'right' ? 1 : 0, [own, other] = [[x, y, fw, fh], on?.box];
        if (on) { node.dataset.clasp = FACING[w.side]; node.style.setProperty('--clasp', `${Math.max(own[axis], other[axis]) + common(own, other, axis) / 2 - own[axis]}px`); } else delete node.dataset.clasp;
        node.classList.toggle('front', chartsIn(w).includes(state.chosen));
        node.classList.toggle('held', mine);
        node.classList.toggle('near', mine && !!place && place.kind !== 'attached');
        node.classList.toggle('takes', place?.window === w.id && !mine);
        const inside = panesIn(w.holds, [0, 0, fw - 2, fh - 2], unit), corner = inside.filter(([, box]) => !box[1]).at(-1)[0];
        node.setAttribute('aria-label', `Window ${w.id}${on ? `, attached to window ${on.w.id}` : ''}: ${inside.map(([{shown}]) => CHARTS[shown][0]).join(', ')}`);
        for (const [own, [px, py, pw, ph]] of inside) {
          seen.add(own.key);
          const part = views.get(own.key) ?? views.set(own.key, view()).get(own.key), [strip, sky] = part.children, [names] = strip.children, stays = part.parentNode === node;
          if (!stays) { node.append(part); part.style.width = ''; }
          settle(part, {left: `${px}px`, top: `${py}px`, width: `${pw}px`, height: `${ph}px`}, slides && stays);
          part.classList.toggle('after', px > 0); part.classList.toggle('below', py > 0);
          part.classList.toggle('now', own.charts.includes(state.chosen));
          const row = own.charts.map(id => {
            const button = tabs.get(id) ?? tabs.set(id, tab(id)).get(id);
            button.setAttribute('aria-selected', String(id === own.shown));
            button.tabIndex = id === own.shown ? 0 : -1;
            return button;
          });
          if (place?.kind === 'tab' && place.pane === own.key) { gap.textContent = CHARTS[state.chosen][0]; row.splice(place.at, 0, gap); }
          if (row.length !== names.childNodes.length || row.some((button, i) => names.childNodes[i] !== button)) names.replaceChildren(...row);
          if (sky.firstChild !== pictures[own.shown]) sky.replaceChildren(pictures[own.shown]);
          if (own !== corner) continue;
          if (shut.parentNode !== strip) strip.append(where, shut);
          where.textContent = on ? `attached to ${on.w.id}` : `window ${w.id}`;
          where.hidden = row.reduce((sum, {textContent}) => sum + textContent.length * 7.4 + 24, 0) + where.textContent.length * 6.6 + 46 > pw;
        }
      }
    }
    for (const [key, node] of views) if (!seen.has(key)) { views.delete(key); if (there.has(Number(node.parentNode?.dataset.window))) node.remove(); }
    for (const [id, frame] of frames) if (!there.has(id)) { frames.delete(id); away(frame); }
    if (place?.kind === 'panel') {
      const [x, y, w, h] = halfOf(place, unit);
      Object.assign(berth.style, {translate: `${x}px ${y}px`, width: `${w}px`, height: `${h}px`});
      if (!berth.isConnected) desk.append(berth);
    } else berth.remove();
    if (focus?.isConnected && document.activeElement !== focus && desk.contains(focus)) focus.focus({preventScroll: true});
    write();
  }
  /** How far what is held is from where it would be attached. */
  function stepTo(held, place, unit) {
    const [to, from] = [all(put(state.windows, held, place)), boxes(held, unit)].map(there => there.find(({w}) => w.id === place.by).box);
    return [to[0] - from[0], to[1] - from[1]];
  }
  /** The half of a pane that would be the panel. */
  function halfOf(place, unit) {
    const {w, box} = all().find(one => one.w.id === place.window), [, [x, y, pw, ph]] = panesIn(w.holds, box, unit).find(([{key}]) => key === place.pane);
    return {left: [x, y, pw / 2, ph], right: [x + pw / 2, y, pw / 2, ph], top: [x, y, pw, ph / 2], bottom: [x, y + ph / 2, pw, ph / 2]}[place.side];
  }

  // ---- The state and the calls, in words -----------------------------------------------------------------------
  const [shown, calls] = ledger.querySelectorAll('pre, ol'), [subject, modes, again, show] = tools.children;
  function write() {
    shown.replaceChildren();
    const word = (text, cls) => cls ? make('span', shown, cls, text) : shown.append(text);
    const list = (parts, to) => parts.forEach((part, i) => { if (i) word(', '); to(part); });
    const holds = node => {
      if (node.parts) { word(node.axis ? 'Column(' : 'Row('); list(node.parts, holds); word(')'); return; }
      word('['); list(node.charts, id => word(label(id), id === state.chosen ? 'now' : '')); word(']');
    };
    const whole = w => {
      word(`(${w.id}, `); holds(w.holds); word(', [');
      list(w.beside, one => { word(`${one.side[0].toUpperCase()}${one.side.slice(1)}(${one.along}., `); whole(one); word(')'); });
      word('])');
    };
    word('// number, what it holds, what is attached and where\nwindows: [\n');
    for (const w of state.windows) { word('    '); whole(w); word(',\n'); }
    word('],\nheld: ');
    if (state.held) { word('Some('); whole(state.held.window); word(')'); } else word('None');
    calls.replaceChildren();
    for (const [call, answer] of said) { const row = make('li', calls); make('code', row, null, call); make('span', row, null, answer); }
    // The chosen one is in one of four places, and can be put in the others.
    const now = mode(state.chosen);
    subject.textContent = state.chosen ? CHARTS[state.chosen][0] : 'Nothing';
    for (const button of modes.children) {
      button.setAttribute('aria-pressed', String(!state.held && button.value === now));
      button.disabled = !state.held && (!now || button.value !== now && !way(button.value));
    }
    desk.dataset.said = state.windows.length || state.held ? '' : 'No window is left, so the run has ended.';
    desk.classList.toggle('over', !!desk.dataset.said);
  }

  // ---- The pointer ---------------------------------------------------------------------------------------------
  let press = null;
  const at = event => { const {left, top} = room(); return [event.clientX - left, event.clientY - top]; };
  /** Where the corner of a window is whose only name is where that of a chart is now. */
  function cornerFor(name) {
    const {left, top, height: tall} = tabs.get(name).getBoundingClientRect(), {left: x, top: y} = room(), {bar} = sizes();
    return [left - x - 8, top - y - (bar - tall) / 2];
  }
  desk.addEventListener('pointerdown', event => {
    touched = true;
    if (event.button || press) return;
    const id = Number(event.target.closest('.frame')?.dataset.window), [x, y] = at(event), {window: held} = state.held ?? {};
    if (flight && held && group(held).some(w => w.id === id)) {
      // What moves by itself is taken out of the air.
      flight = null;
      state.held.grip = [x - held.x, y - held.y];
      press = {pointer: event.pointerId, began: true};
      desk.setPointerCapture(event.pointerId);
      return;
    }
    flight?.land();
    const found = all().find(({w}) => w.id === id);
    if (!found) return;
    const {w, box, root} = found, name = event.target.closest('[role=tab]')?.dataset.chart, key = event.target.closest('.pane');
    state.chosen = name ?? panesOf(w.holds).find(one => views.get(one.key) === key)?.shown ?? state.chosen;
    lift(root); frameNow();
    if (event.target.closest('.grip')) {
      press = {pointer: event.pointerId, id, x, y, sized: sizeOf(w.holds, sizes().unit), from: box};
      desk.setPointerCapture(event.pointerId);
    } else if (event.target.closest('.bar') && !event.target.closest('.shut')) press = {pointer: event.pointerId, id, name, corner: box, x, y, began: false};
  });
  desk.addEventListener('pointermove', event => {
    if (press?.pointer !== event.pointerId) return;
    const [x, y] = at(event);
    if (press.sized) resize(press, x - press.x, y - press.y);
    else if (press.began) move(x, y);
    else {
      if (Math.hypot(x - press.x, y - press.y) <= SLOP) return;
      press.began = true;
      desk.setPointerCapture(event.pointerId);
      desk.classList.add('moves');
      // Its name is one chart, and the rest of the bar is the window. What is taken out stays under the pointer.
      const {w} = all().find(one => one.w.id === press.id), [left, top] = press.name && chartsIn(w).length > 1 ? cornerFor(press.name) : press.corner;
      take(w, press.name, x, y, [press.x - left, press.y - top]);
    }
    frameNow();
  });
  /** A window by its corner, as far as it and what is attached to it have room. */
  function resize({id, sized, from: [, , w, h]}, dx, dy) {
    const to = [w + dx, h + dy].map((size, axis) => clamp(.62, size / sized[axis], 1.9));
    for (const zoom of [to, [to[0], null], [null, to[1]]]) {
      const windows = state.windows.map(one => change(one, id, found => ({...found, zoom: zoom.map((size, axis) => size ?? found.zoom[axis])})));
      const root = windows.find(one => group(one).some(found => found.id === id)), [x, y, gw, gh] = around(boxes(root, sizes().unit)), {width, tall} = room();
      if (!stands(root) || !touches(root) || x + gw > width - EDGE || y + gh > tall - EDGE || x < EDGE || y < EDGE) continue;
      state.windows = windows;
      return;
    }
  }
  function end(event, done) {
    if (press?.pointer !== event.pointerId) return;
    const {began} = press;
    press = null;
    desk.classList.remove('moves');
    if (began && state.held) { done(); frameNow(true); }
  }
  desk.addEventListener('pointerup', event => end(event, drop));
  desk.addEventListener('pointercancel', event => end(event, cancel));
  addEventListener('keydown', event => {
    if (event.key !== 'Escape' || !press?.began) return;
    press = null; desk.classList.remove('moves');
    cancel(); frameNow(true);
  });

  // ---- The same without a pointer ------------------------------------------------------------------------------
  /** Takes a chart, or with `whole` its window, to a point of the desk and lets go of it there. */
  function bring(id, to, whole) {
    const {w} = find(id), alone = whole || chartsIn(w).length < 2, corner = alone ? all().find(one => one.w === w).box : cornerFor(id);
    const start = [corner[0] + GRIP[0], corner[1] + GRIP[1]];
    state.chosen = id;
    take(w, whole ? null : id, ...start, GRIP);
    return new Promise(done => {
      const mine = flight = {
        land() { flight = null; move(...to); drop(); frameNow(true); done(true); },
        gone() { flight = null; done(false); },
      };
      if (still.matches) return mine.land();
      const rise = Math.min(46, Math.hypot(to[0] - start[0], to[1] - start[1]) * .14);
      let began;
      requestAnimationFrame(function step(now) {
        if (flight !== mine) return done(false);
        const t = (now - (began ??= now)) / 1000, e = t < .5 ? 4 * t ** 3 : 1 - (2 - 2 * Math.min(t, 1)) ** 3 / 2;
        // It rests over the place for a moment, so that one sees what will become of it.
        if (t >= 1.35) return mine.land();
        move(start[0] + (to[0] - start[0]) * e, start[1] + (to[1] - start[1]) * e - rise * Math.sin(Math.PI * e));
        frameNow();
        requestAnimationFrame(step);
      });
    });
  }
  /** Where a window that is held covers as little as can be. */
  function* skies(windows, held) {
    const {width, tall} = room(), {unit} = sizes(), there = all(windows), [w, h] = sizeIn(held, unit), spots = [];
    for (let x = EDGE; x <= width - w - EDGE; x += 12) for (let y = EDGE; y <= tall - h - EDGE; y += 12) {
      const covers = there.reduce((sum, {box}) => sum + Math.max(0, common(box, [x, y, w, h], 0)) * Math.max(0, common(box, [x, y, w, h], 1)), 0);
      spots.push([covers, Math.hypot(x + w / 2 - width / 2, y + h / 2 - tall / 2), x, y]);
    }
    for (const [, , x, y] of spots.sort((a, b) => a[0] - b[0] || a[1] - b[1])) yield [x, y];
  }
  /** Where to let go of a chart so that it gets to such a place, in or at the window `first` if that is possible. One that
   * is attached is so far `along` a side, and `below` where there is room. */
  function way(to, id = state.chosen, {first = null, along = 24, below = false} = {}) {
    const {w} = find(id), {width, tall} = room(), {unit, bar} = sizes(), {windows, held} = lifted(state.windows, w, id, -1), [hw, hh] = sizeIn(held, unit);
    const near = ({w: {id: one}}) => one === first ? -1 : (one - w.id + 99) % 99;
    const there = all(windows).sort((a, b) => near(a) - near(b)), inside = there.flatMap(({w: one, box}) => panesIn(one.holds, box, unit).map(([, part]) => part));
    const corners = {
      free: () => skies(windows, held),
      attached: () => there.flatMap(({box: [x, y, bw, bh]}) => {
        const sides = [[x + bw + 10, y + along], [x - hw - 10, y + along], [x + along, y + bh + 10], [x + along, y - hh - 10]];
        return below ? [sides[2], ...sides] : sides;
      }),
      panel: () => inside.flatMap(([x, y, pw, ph]) => [[.86, .5], [.14, .5], [.5, .9], [.5, .1]].map(([u, v]) => [x + pw * u - GRIP[0], y + bar + (ph - bar) * v - GRIP[1]])),
      tab: () => inside.map(([x, y, pw]) => [x + pw * .62 - GRIP[0], y + bar / 2 - GRIP[1]]),
    }[to]();
    for (const [x, y] of corners) {
      const point = [x + GRIP[0], y + GRIP[1]];
      if (point[0] < 0 || point[0] > width || point[1] < 0 || point[1] > tall) continue;
      if ((placeAt(windows, {...held, x, y}, ...point)?.kind ?? 'free') === to) return point;
    }
    return null;
  }
  for (const button of modes.children) button.onclick = () => {
    touched = true;
    flight?.land();
    const to = button.value !== mode(state.chosen) && way(button.value);
    if (to) bring(state.chosen, to);
  };
  const reset = () => { flight?.gone(); press = null; begin(); frameNow(true); };
  again.onclick = () => { touched = true; reset(); };
  show.onclick = () => { reset(); touched = false; tour(); };

  begin();
  frameNow();
  // On a desk of another size each window stands at the same part of it, or everything begins anew if it has no room.
  let had = room();
  new ResizeObserver(() => {
    const has = room();
    if (has.width < 200 || has.width === had.width && has.tall === had.tall) return;
    if (state.held) { flight?.gone(); press = null; cancel(); }
    if (state.windows.every(stands)) state.windows = state.windows.map(w => kept({...w, x: w.x * has.width / had.width, y: w.y * has.tall / had.tall})); else begin();
    had = has;
    frameNow();
  }).observe(desk);
  desk.append(note);

  /** One window through all of its places: its edge comes to a part of another's and it is attached, it goes where
   * that one goes, it is a panel in a third, a tab in a fourth, and a window again. It ends when somebody takes over. */
  async function tour() {
    const goes = async time => { await pause(time); return !touched && !state.held && !!find('lyra'); };
    const to = async (place, where) => { const point = way(place, 'lyra', where); return point && await bring('lyra', point); };
    const {box: [, , wide]} = all().find(({w}) => w.id === 1);
    if (touched || !await to('attached', {first: 1, along: Math.round(wide * .74), below: true}) || !await goes(900)) return;
    const {box: [wx, wy]} = all().find(({w}) => w.id === 1), [dx, dy] = room().width < 620 ? [0, 26] : [16, 30];
    if (!await bring('cassiopeia', [wx + GRIP[0] + dx, wy + GRIP[1] + dy], true) || !await goes(800)) return;
    if (!await to('panel', {first: 3}) || !await goes(1000) || !await to('tab', {first: 4}) || !await goes(900)) return;
    await to('free');
  }
  /** Once, to somebody who only looks. */
  return {demonstrate() { if (!touched && !still.matches && !state.held) tour(); }};
}

/** The sky behind the windows: an engraved plate and its stars. */
export function plate(desk) {
  const svg = draw('svg', null, {viewBox: '-620 -300 1240 600', preserveAspectRatio: 'xMidYMid slice', 'aria-hidden': 'true', class: 'plate'});
  const random = dice(1729), rings = draw('g', svg, {class: 'grid'});
  for (const r of [96, 150, 214, 222, 300, 392, 400, 512, 640]) draw('circle', rings, {r});
  for (let i = 0; i < 24; i++) {
    const a = i * Math.PI / 12, [c, s] = [Math.cos(a), Math.sin(a)], inner = i % 2 ? 400 : 96;
    draw('path', rings, {d: `M${c * inner} ${s * inner}L${c * 700} ${s * 700}`});
  }
  const ticks = draw('g', svg, {class: 'ticks'});
  for (let i = 0; i < 180; i++) {
    const a = i * Math.PI / 90, [c, s] = [Math.cos(a), Math.sin(a)], long = i % 5 ? 218 : 214;
    draw('path', ticks, {d: `M${c * 222} ${s * 222}L${c * long} ${s * long}M${c * 400} ${s * 400}L${c * (i % 5 ? 396 : 392)} ${s * (i % 5 ? 396 : 392)}`});
  }
  const dust = draw('g', svg, {class: 'dust'});
  for (let i = 0; i < 190; i++) draw('circle', dust, {cx: random() * 1240 - 620, cy: random() * 600 - 300, r: .5 + random() ** 4 * 1.7});
  for (let i = 0; i < 9; i++) draw('path', dust, {d: sparkle(random() * 1200 - 600, random() * 560 - 280, 4 + random() * 5)});
  desk.prepend(svg);
}
