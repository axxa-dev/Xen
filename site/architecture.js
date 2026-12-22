const get = id => document.getElementById(id);
const diagram = get('diagram');
const nodes = get('nodes');
const detail = get('detail');
const edges = get('edges');
const paths = get('paths');
let workspace, selected, activeFlow;

// A mouse drags the map; touch and trackpads already scroll it. A press that moved the map selects nothing.
const view = diagram.parentElement;
const overflows = () => view.scrollWidth > view.clientWidth || view.scrollHeight > view.clientHeight;
let pan = null, panned = false;
view.addEventListener('pointerdown', event => {
  const box = view.getBoundingClientRect();
  // A press on a scrollbar keeps the scrollbar's own behaviour.
  const inside = event.clientX - box.left < view.clientWidth && event.clientY - box.top < view.clientHeight;
  panned = false;
  if (event.pointerType === 'mouse' && event.button === 0 && inside && overflows())
    pan = {x: event.clientX, y: event.clientY, left: view.scrollLeft, top: view.scrollTop};
});
const release = () => {
  pan = null;
  view.classList.remove('panning');
  // The click that ends a drag arrives before this timer; a later keyboard activation must not be swallowed.
  if (panned) setTimeout(() => { panned = false; });
};
view.addEventListener('pointermove', event => {
  if (!pan) return;
  // Released outside the map before the drag began: no release reached it.
  if (!(event.buttons & 1)) return release();
  const dx = event.clientX - pan.x, dy = event.clientY - pan.y;
  if (!panned) {
    if (Math.hypot(dx, dy) < 4) return;
    panned = true;
    view.setPointerCapture(event.pointerId);
    view.classList.add('panning');
    getSelection()?.removeAllRanges();
  }
  view.scrollTo(pan.left - dx, pan.top - dy);
});
for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) view.addEventListener(type, release);
view.addEventListener('click', event => {
  if (!panned) return;
  event.preventDefault();
  event.stopPropagation();
}, true);
view.addEventListener('dragstart', event => event.preventDefault());
const fit = new ResizeObserver(() => view.classList.toggle('pannable', overflows()));
fit.observe(view);
fit.observe(diagram);

function element(parent, tag, text, className) {
  const item = document.createElement(tag);
  if (text) item.textContent = text;
  if (className) item.className = className;
  parent.append(item);
  return item;
}

function link(parent, text, href, className) {
  const item = element(parent, 'a', text, className);
  item.href = href;
  return item;
}

function select(parent, text, route, current, className) {
  const item = link(parent, text, '#' + route, className);
  if (current) item.setAttribute('aria-current', 'location');
  return item;
}

// Draw arrows from a consumer to its dependencies. A package sits one rank
// above its deepest dependency, regardless of workspace order or the root name.
function layout(packages) {
  const index = new Map(packages.map(p => [p.name, p]));
  const ranks = new Map();
  const visiting = new Set();
  function rank(name) {
    if (ranks.has(name)) return ranks.get(name);
    if (visiting.has(name) || !index.has(name)) throw Error('Invalid workspace graph');
    visiting.add(name);
    const level = Math.max(-1, ...index.get(name).dependencies.map(rank)) + 1;
    ranks.set(name, level);
    visiting.delete(name);
    return level;
  }
  const rows = [];
  for (const p of packages) (rows[rank(p.name)] ??= []).push(p);
  return rows.reverse();
}

function draw() {
  if (!workspace || activeFlow) return;
  edges.replaceChildren();
  const bounds = diagram.getBoundingClientRect();
  const boxes = new Map([...nodes.querySelectorAll('a')].map(a => [a.dataset.name, a.getBoundingClientRect()]));
  for (const pkg of workspace.packages) {
    for (const dependency of pkg.dependencies) {
      const a = boxes.get(pkg.name), b = boxes.get(dependency);
      const x = a.left + a.width / 2 - bounds.left, y = a.bottom - bounds.top;
      const u = b.left + b.width / 2 - bounds.left, v = b.top - bounds.top - 3;
      const middle = (y + v) / 2;
      const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
      path.setAttribute('d','M'+x+' '+y+' C'+x+' '+middle+' '+u+' '+middle+' '+u+' '+v);
      if (pkg.conditions[dependency]) path.classList.add('conditional');
      if (pkg.name === selected.name || dependency === selected.name) path.classList.add('related');
      edges.append(path);
    }
  }
}

function crateInfo(pkg) {
  const {source, packages} = workspace;
  const uses = packages.filter(p => pkg.dependencies.includes(p.name));
  const clients = packages.filter(p => p.dependencies.includes(pkg.name));
  const base = source ? 'https://github.com/' + source.repository + '/blob/' + source.commit + '/' : get('revision').href + '/blob/main/';
  const top = element(detail, 'div', '', 'identity');
  element(top, 'h2', pkg.name);
  element(top, 'span', 'v' + pkg.version);
  if (pkg.description) element(detail, 'p', pkg.description);
  if (pkg.manifest) link(detail, 'View manifest ↗', base + pkg.manifest, 'source-link');
  for (const [label, group] of [['Depends on', uses], ['Used by', clients]]) {
    if (!group.length) continue;
    element(detail, 'h3', label);
    for (const other of group) {
      const [from, to] = group === uses ? [pkg, other] : [other, pkg];
      const a = link(detail, other.name, '#crates/' + other.name, 'relation');
      const alias = from.aliases?.[to.name];
      if (alias) element(a, 'small', 'as ' + alias);
      if (from.conditions[to.name]) element(a, 'small', from.conditions[to.name]);
    }
  }
  if (pkg.files?.length) {
    const files = element(detail, 'details');
    element(files, 'summary', 'Rust sources (' + pkg.files.length + ')');
    for (const file of pkg.files) link(files, file, base + file);
  }
  if (pkg.features?.length) {
    const features = element(detail, 'details');
    element(features, 'summary', 'Features (' + pkg.features.length + ')');
    for (const name of pkg.features) element(features, 'code', name);
  }
}

function showCrates(id) {
  const {packages, rows} = workspace;
  selected = packages.find(p => p.name === id) ?? workspace.root;
  for (const [rank, layer] of rows.entries()) {
    const row = element(nodes, 'div', '', 'rank');
    for (const pkg of layer) {
      const a = select(row, '', 'crates/' + pkg.name, selected === pkg, 'crate');
      a.dataset.name = pkg.name;
      // The highlighted plate corresponds to the crate's dependency depth.
      const plates = element(a, 'span', '', 'plates');
      plates.setAttribute('aria-hidden', 'true');
      for (let i = 0; i < rows.length; i++) element(plates, 'i', '', i === rank ? 'level' : '');
      const name = element(a, 'strong', pkg.name);
      name.title = pkg.name;
      element(a, 'small', pkg.files ? pkg.files.length + (pkg.files.length === 1 ? ' Rust file' : ' Rust files') : 'v' + pkg.version);
    }
  }
  crateInfo(selected);
  get('legend').hidden = false;
  draw();
}

function showFlow(id) {
  const {steps, title} = activeFlow;
  const index = steps[Number(id) - 1] ? Number(id) - 1 : 0;
  const route = i => activeFlow.id + '/' + (i + 1);
  const sequence = element(nodes, 'div', '', 'sequence');
  steps.forEach((step, i) => {
    const a = select(sequence, '', route(i), index === i, 'operation');
    element(a, 'strong', step.name);
    element(a, 'small', step.group);
  });
  const step = steps[index];
  element(detail, 'h2', step.name);
  element(detail, 'p', step.text);
  element(detail, 'code', step.api);
  link(detail, index === steps.length - 1 ? 'Start again' : 'Next step →', '#' + route((index + 1) % steps.length), 'next');
  link(detail, 'Read “' + title + '” ↗', '/docs/flows/' + activeFlow.id, 'source-link');
  get('legend').hidden = true;
}

function show() {
  const [mode, id] = location.hash.slice(1).split('/');
  activeFlow = workspace.flows.find(flow => mode === flow.id);
  const keepFocus = nodes.contains(document.activeElement) || detail.contains(document.activeElement);
  for (const tab of paths.children) {
    if (tab.dataset.mode === (activeFlow?.id ?? 'crates')) tab.setAttribute('aria-current', 'location');
    else tab.removeAttribute('aria-current');
  }
  nodes.replaceChildren();
  detail.replaceChildren();
  edges.replaceChildren();
  if (activeFlow) showFlow(id); else showCrates(id);
  if (keepFocus) nodes.querySelector('[aria-current]')?.focus({preventScroll:true});
}

async function load() {
  const response = await fetch('/architecture/map.json');
  if (!response.ok) throw Error('Unavailable');
  const {packages, source, flows = []} = await response.json();
  const rows = layout(packages);
  const root = packages.find(p => p.manifest === 'Cargo.toml') ?? packages.reduce((a, b) => a.dependencies.length > b.dependencies.length ? a : b);
  workspace = {packages, source, rows, root, flows};
  const summary = get('summary');
  const count = packages.reduce((sum, p) => sum + p.dependencies.length, 0);
  summary.textContent = packages.length + (packages.length === 1 ? ' crate' : ' crates') + ' · ' + count + (count === 1 ? ' dependency' : ' dependencies');
  if (source) {
    const revision = get('revision');
    revision.href = 'https://github.com/' + source.repository + '/commit/' + source.commit;
    revision.textContent = (source.current ? 'GitHub · ' : 'Saved copy · ') + source.commit.slice(0, 9) + ' ↗';
    revision.title = source.checked ? 'Last check: ' + new Date(source.checked).toLocaleString() : 'Checking GitHub';
  }
  link(paths, 'Workspace', '#crates/' + root.name).dataset.mode = 'crates';
  for (const flow of flows) link(paths, flow.title, '#' + flow.id + '/1').dataset.mode = flow.id;
  get('atlas').hidden = false;
  show();
  addEventListener('hashchange', show);
  new ResizeObserver(draw).observe(diagram);
  document.fonts.ready.then(draw);
}

load().catch(() => {
  get('atlas').hidden = true;
  get('summary').textContent = 'The map is unavailable. Read the architecture guide below.';
});
