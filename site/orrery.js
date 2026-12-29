// The workspace as an instrument. Every body is a crate of the published map and every ring one layer of it, so what
// turns here is what a build contains. Dependencies point inwards; the beams of the chosen crate follow them.
const TAU = Math.PI * 2;
const SIZE = 1000, CENTRE = SIZE / 2, UNIT = 400;

// From the centre outwards: ring radius, half width, inclination, turn of its node, radians a second.
const RINGS = [
  null,
  {r: .27, w: .010, inc: .82, node: .6, speed: .3},
  {r: .435, w: .020, inc: .98, node: -.75, speed: -.15},
  {r: .585, w: .014, inc: .66, node: 1.5, speed: .115},
  {r: .735, w: .012, inc: 1.02, node: .28, speed: -.085},
  {r: .90, w: .024, inc: .74, node: -.3, speed: .055},
];

// Which layer a package is in follows from where it lives, so a crate added to the workspace finds its ring.
export function layerOf({manifest}) {
  if (manifest === 'core/Cargo.toml') return 0;
  if (manifest === 'draw/Cargo.toml') return 1;
  if (manifest === 'Cargo.toml') return 3;
  if (manifest === 'kit/Cargo.toml') return 4;
  return manifest.startsWith('extensions/') ? 5 : 2;
}

const mix = (a, b, t) => a.map((v, i) => Math.round(v + (b[i] - v) * t));
const css = c => `rgb(${c.join(' ')})`;
const METAL = Array.from({length: 64}, (_, i) => {
  const t = i / 63;
  return css(t < .55 ? mix([26, 15, 8], [168, 112, 52], t / .55) : mix([168, 112, 52], [255, 238, 192], (t - .55) / .45));
});
const ease = t => 1 - (1 - Math.min(1, Math.max(0, t))) ** 4;

function canvas(size) {
  const c = document.createElement('canvas');
  c.width = c.height = size;
  return c;
}

// A lit sphere, its light at the left; it is turned towards the sun when it is drawn.
function sphere(tint) {
  const c = canvas(160), g = c.getContext('2d');
  const body = g.createRadialGradient(52, 80, 4, 80, 80, 76);
  const stops = [[0, [255, 250, 226]], [.16, mix([255, 226, 160], tint, .35)], [.5, mix([150, 96, 42], tint, .45)], [.82, [44, 25, 13]], [1, [10, 6, 4]]];
  for (const [at, colour] of stops) body.addColorStop(at, css(colour));
  g.fillStyle = body;
  g.beginPath(); g.arc(80, 80, 76, 0, TAU); g.fill();
  const rim = g.createRadialGradient(80, 80, 60, 80, 80, 77);
  rim.addColorStop(0, 'rgb(255 214 140 / 0)'); rim.addColorStop(1, 'rgb(255 214 140 / .4)');
  g.fillStyle = rim;
  g.beginPath(); g.arc(80, 80, 76, 0, TAU); g.fill();
  return c;
}

function halo(colour) {
  const c = canvas(256), g = c.getContext('2d');
  const glow = g.createRadialGradient(128, 128, 0, 128, 128, 128);
  glow.addColorStop(0, `rgb(${colour} / .85)`); glow.addColorStop(.22, `rgb(${colour} / .3)`); glow.addColorStop(1, `rgb(${colour} / 0)`);
  g.fillStyle = glow; g.fillRect(0, 0, 256, 256);
  return c;
}

// The graduated dial, drawn once and only turned afterwards.
function dial(scale) {
  const c = canvas(SIZE * scale), g = c.getContext('2d');
  g.scale(scale, scale); g.translate(CENTRE, CENTRE);
  g.strokeStyle = '#e6b873';
  const ring = (r, width, alpha) => { g.globalAlpha = alpha; g.lineWidth = width; g.beginPath(); g.arc(0, 0, r, 0, TAU); g.stroke(); };
  const ticks = (count, from, to, width, alpha) => {
    g.globalAlpha = alpha; g.lineWidth = width; g.beginPath();
    for (let i = 0; i < count; i++) {
      const x = Math.cos(TAU * i / count), y = Math.sin(TAU * i / count);
      g.moveTo(x * from, y * from); g.lineTo(x * to, y * to);
    }
    g.stroke();
  };
  ring(386, 1.4, .8); ring(414, 1.4, .8); ring(424, .8, .4); ring(372, .7, .3);
  ticks(180, 389, 411, 3.2, .34); ticks(36, 386, 414, 1.6, .9); ticks(12, 372, 424, 1.8, .9);
  // Twelve needles, each with a bead at its point.
  for (let i = 0; i < 12; i++) {
    g.save(); g.rotate(TAU * i / 12);
    g.globalAlpha = .75; g.lineWidth = 1; g.beginPath();
    g.moveTo(424, -11); g.lineTo(476, 0); g.lineTo(424, 11); g.moveTo(424, 0); g.lineTo(484, 0); g.stroke();
    g.globalAlpha = 1; g.fillStyle = '#ffe2a8'; g.beginPath(); g.arc(486, 0, 2.8, 0, TAU); g.fill();
    g.restore();
  }
  return c;
}

function strings(scale) {
  const c = canvas(SIZE * scale), g = c.getContext('2d');
  g.scale(scale, scale); g.translate(CENTRE, CENTRE);
  g.strokeStyle = '#d9a964'; g.lineWidth = .7;
  for (const [points, step, r, alpha] of [[24, 7, 352, .2], [12, 5, 300, .22], [16, 5, 236, .16]]) {
    g.globalAlpha = alpha; g.beginPath();
    for (let i = 0; i < points; i++) {
      const a = TAU * i / points, b = TAU * (i + step) / points;
      g.moveTo(Math.cos(a) * r, Math.sin(a) * r); g.lineTo(Math.cos(b) * r, Math.sin(b) * r);
    }
    g.stroke(); g.beginPath(); g.arc(0, 0, r, 0, TAU); g.stroke();
  }
  return c;
}

export function orrery(view, packages, {onselect}) {
  const g = view.getContext('2d');
  const names = new Map(packages.map((p, i) => [p.name, i]));
  const layers = packages.map(layerOf);
  const users = packages.map(p => packages.flatMap((q, i) => q.dependencies.includes(p.name) ? [i] : []));
  const bodies = packages.map((p, i) => {
    const peers = layers.flatMap((l, k) => l === layers[i] ? [k] : []);
    return {
      name: p.name, layer: layers[i],
      phase: TAU * peers.indexOf(i) / peers.length + layers[i] * 1.7,
      size: layers[i] === 0 ? 46 : 11 + 3.6 * Math.sqrt(Math.min(p.files.length, 40)),
      uses: p.dependencies.flatMap(d => names.has(d) ? [names.get(d)] : []),
      x: 0, y: 0, z: 0, scale: 1, glow: 0, shown: 1,
    };
  });
  const sun = Math.max(0, layers.indexOf(0));
  const planet = sphere([214, 152, 76]), engine = sphere([255, 206, 122]);
  const warm = halo('255 196 104'), cool = halo('214 233 255');
  const dust = Array.from({length: 190}, (_, i) => {
    const a = i * 2.39996, r = 60 + 430 * Math.sqrt((i * .61803) % 1);
    return [CENTRE + Math.cos(a) * r, CENTRE + Math.sin(a) * r, .5 + (i * 7 % 11) / 9, i * 1.31];
  });

  let scale = 0, face, web, time = 0, opened = 0, last = 0, frame = 0, playing = false;
  let chosen = sun, held = 0, tour = 0, yaw = 0, pitch = 0, toYaw = 0, toPitch = 0, over = -1;

  // What the chosen crate touches stays lit and named; the rest steps back.
  const related = i => i === chosen || bodies[chosen].uses.includes(i) || users[chosen].includes(i);

  // A place on a ring, seen by a camera that leans with the pointer and never quite rests.
  function place(ring, angle, r) {
    const open = ease(opened * 1.15), inc = ring.inc * open;
    const x0 = Math.cos(angle) * r, y0 = Math.sin(angle) * r;
    const y1 = y0 * Math.cos(inc), z1 = y0 * Math.sin(inc);
    const x2 = x0 * Math.cos(ring.node) - y1 * Math.sin(ring.node), y2 = x0 * Math.sin(ring.node) + y1 * Math.cos(ring.node);
    const x3 = x2 * Math.cos(yaw) + z1 * Math.sin(yaw), z3 = z1 * Math.cos(yaw) - x2 * Math.sin(yaw);
    const y4 = y2 * Math.cos(pitch) - z3 * Math.sin(pitch), z4 = y2 * Math.sin(pitch) + z3 * Math.cos(pitch);
    const s = 2.7 / (2.7 + z4);
    return [CENTRE + x3 * s * UNIT, CENTRE + y4 * s * UNIT, z4, s];
  }

  function band(ring, index, front) {
    const parts = 112, reach = ease(opened * 1.3 - index * .07);
    const spin = time * ring.speed * .5, r = ring.r * reach;
    if (r <= 0) return;
    const own = index === layers[chosen], alpha = reach * (own ? 1 : layers[chosen] ? .42 : .7);
    let a = place(ring, spin, r - ring.w), b = place(ring, spin, r + ring.w);
    for (let i = 1; i <= parts; i++) {
      const angle = spin + TAU * i / parts;
      const c = place(ring, angle, r - ring.w), d = place(ring, angle, r + ring.w);
      if ((a[2] + d[2] < 0) === front) {
        // Brushed metal: the light slides along the band as it turns.
        const shine = Math.abs(Math.sin(angle * 1.5 + ring.node * 2 + time * .11)) ** 4;
        const depth = Math.min(1, Math.max(.12, .6 - (a[2] + d[2]) * .5));
        g.fillStyle = g.strokeStyle = METAL[Math.min(63, Math.round((.12 + .88 * shine) * depth * 63))];
        g.globalAlpha = alpha; g.lineWidth = .6;
        g.beginPath(); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); g.lineTo(d[0], d[1]); g.lineTo(c[0], c[1]); g.closePath();
        g.fill(); g.stroke();
        if (front && i % 2 === 0) {
          g.strokeStyle = '#1c0f05'; g.lineWidth = 1; g.globalAlpha = alpha * .55;
          g.beginPath(); g.moveTo(c[0], c[1]); g.lineTo((c[0] + d[0]) / 2, (c[1] + d[1]) / 2); g.stroke();
        }
      }
      a = c; b = d;
    }
    g.lineWidth = own ? 2 : 1; g.strokeStyle = own ? '#fff0c9' : '#ffdf9f'; g.globalAlpha = (front ? .8 : own ? .4 : .2) * alpha;
    for (const edge of [r - ring.w, r + ring.w]) {
      g.beginPath();
      let drawing = false;
      for (let i = 0; i <= 96; i++) {
        const [x, y, z] = place(ring, TAU * i / 96, edge);
        if ((z < 0) !== front) { drawing = false; continue; }
        if (drawing) g.lineTo(x, y); else g.moveTo(x, y);
        drawing = true;
      }
      g.stroke();
    }
  }

  function star() {
    const {x, y, glow} = bodies[sun], grow = ease(opened * 2), beat = 1 + .035 * Math.sin(time * 1.7);
    const power = .26 + .74 * glow;
    g.globalCompositeOperation = 'lighter';
    g.globalAlpha = .3 * grow * power; g.drawImage(warm, x - 250 * beat, y - 250 * beat, 500 * beat, 500 * beat);
    g.globalAlpha = .7 * grow * power; g.drawImage(warm, x - 84 * beat, y - 84 * beat, 168 * beat, 168 * beat);
    g.save(); g.translate(x, y); g.fillStyle = '#ffc25e';
    for (let i = 0; i < 16; i++) {
      const long = i % 2 === 0, reach = (long ? 84 : 54) * (1 + .13 * Math.sin(time * 2.1 + i * 2.7)) * grow;
      g.save(); g.rotate(TAU * i / 16 + time * .05); g.globalAlpha = (long ? .5 : .32) * power;
      g.beginPath(); g.moveTo(0, -6); g.quadraticCurveTo(reach * .3, -1.8, reach, 0); g.quadraticCurveTo(reach * .3, 1.8, 0, 6); g.fill();
      g.restore();
    }
    g.restore();
    g.globalCompositeOperation = 'source-over';
    const disc = g.createRadialGradient(x - 7, y - 7, 2, x, y, 27 * beat);
    disc.addColorStop(0, '#fffdf2'); disc.addColorStop(.6, '#ffeab4'); disc.addColorStop(1, '#ffb547');
    g.fillStyle = '#000'; g.globalAlpha = 1; g.beginPath(); g.arc(x, y, 27 * beat * grow, 0, TAU); g.fill();
    g.globalAlpha = .62 + .38 * glow; g.fillStyle = disc; g.fill();
  }

  // Light travels along a dependency from the crate that is used to the one that uses it.
  function beam(from, to, colour, sprite) {
    const a = bodies[from], b = bodies[to];
    const mx = (a.x + b.x) / 2 + (b.y - a.y) * .2, my = (a.y + b.y) / 2 - (b.x - a.x) * .2;
    const along = g.createLinearGradient(a.x, a.y, b.x, b.y);
    along.addColorStop(0, `rgb(${colour} / .15)`); along.addColorStop(1, `rgb(${colour} / 1)`);
    g.globalCompositeOperation = 'lighter'; g.strokeStyle = along;
    for (const [width, alpha] of [[9, .13], [2.2, .95]]) {
      g.lineWidth = width; g.globalAlpha = alpha;
      g.beginPath(); g.moveTo(a.x, a.y); g.quadraticCurveTo(mx, my, b.x, b.y); g.stroke();
    }
    for (let k = 0; k < 3; k++) {
      const t = (time * .42 + k / 3) % 1, u = 1 - t;
      const x = u * u * a.x + 2 * u * t * mx + t * t * b.x, y = u * u * a.y + 2 * u * t * my + t * t * b.y;
      g.globalAlpha = Math.sin(t * Math.PI); g.drawImage(sprite, x - 15, y - 15, 30, 30);
    }
    g.globalCompositeOperation = 'source-over';
  }

  function body(i) {
    const p = bodies[i], size = p.size * p.scale * ease(opened * 1.5 - .3);
    if (size <= 0) return;
    if (p.glow > .01) {
      g.globalCompositeOperation = 'lighter'; g.globalAlpha = p.glow * .8;
      g.drawImage(warm, p.x - size * 3.2, p.y - size * 3.2, size * 6.4, size * 6.4);
      g.globalCompositeOperation = 'source-over';
    }
    const light = Math.atan2(bodies[sun].y - p.y, bodies[sun].x - p.x) + Math.PI;
    // Behind a body that steps back nothing shines through.
    g.globalAlpha = 1; g.fillStyle = '#000'; g.beginPath(); g.arc(p.x, p.y, size, 0, TAU); g.fill();
    g.globalAlpha = p.shown; g.save(); g.translate(p.x, p.y); g.rotate(light);
    g.drawImage(p.layer === 3 ? engine : planet, -size, -size, size * 2, size * 2);
    g.restore();
  }

  // Names last, over everything, each where it covers no other.
  function lettering() {
    const wanted = bodies.map((_, i) => i).filter(i => i === chosen || i === over || (view.clientWidth > 520 && related(i)));
    wanted.sort((a, b) => (b === chosen) - (a === chosen) || (b === over) - (a === over) || bodies[a].z - bodies[b].z);
    const taken = [];
    for (const i of wanted) {
      const p = bodies[i], marked = i === chosen, height = marked ? 40 : 31;
      const size = i === sun ? 34 : p.size * p.scale;
      g.font = `${marked ? 600 : 500} ${marked ? 24 : 18}px 'Space Grotesk',system-ui,sans-serif`;
      const width = g.measureText(p.name).width + 22, gap = marked ? 26 : 9;
      const places = [[p.x + size + gap, p.y], [p.x - size - gap - width, p.y], [p.x - width / 2, p.y + size + gap + 14], [p.x - width / 2, p.y - size - gap - 14]];
      const free = places.map(([x, y]) => [Math.min(SIZE - width - 4, Math.max(4, x)), y - height / 2, width, height])
        .find(([x, y, w, h]) => taken.every(([l, t, r, b]) => x + w < l || x > r || y + h < t || y > b)
          && bodies.every((q, k) => k === i || k === sun || Math.hypot(Math.max(x, Math.min(q.x, x + w)) - q.x, Math.max(y, Math.min(q.y, y + h)) - q.y) > q.size * q.scale * .8));
      if (!free) { if (!marked) continue; }
      const [x, y] = free ?? [places[0][0], places[0][1] - height / 2];
      taken.push([x - 4, y - 4, x + width + 4, y + height + 4]);
      g.globalAlpha = ease(opened * 2 - 1) * (marked ? 1 : .96);
      g.fillStyle = marked ? '#f2cb90' : '#000000d9'; g.strokeStyle = '#f2cb9066'; g.lineWidth = 1;
      g.beginPath(); g.roundRect(x, y, width, height, height / 2); g.fill(); if (!marked) g.stroke();
      g.textBaseline = 'middle'; g.fillStyle = marked ? '#17100a' : '#f7dcae';
      g.fillText(p.name, x + 11, y + height / 2 + 1);
    }
  }

  function reticle(x, y, r) {
    g.save(); g.translate(x, y); g.rotate(time * .5);
    g.strokeStyle = '#fff3d6'; g.lineWidth = 2.6; g.globalAlpha = ease(opened * 2 - 1);
    for (let i = 0; i < 4; i++) { g.beginPath(); g.arc(0, 0, r, TAU * i / 4 + .25, TAU * (i + 1) / 4 - .25); g.stroke(); }
    g.rotate(time * -.9); g.lineWidth = 1.4; g.globalAlpha *= .6; g.setLineDash([3, 9]);
    g.beginPath(); g.arc(0, 0, r + 10, 0, TAU); g.stroke();
    g.restore();
  }

  function turned(sprite, angle, alpha, size) {
    g.save(); g.translate(CENTRE, CENTRE); g.rotate(angle); g.globalAlpha = alpha;
    g.drawImage(sprite, -size / 2, -size / 2, size, size); g.restore();
  }

  function draw() {
    if (!scale) return;
    g.setTransform(scale, 0, 0, scale, 0, 0);
    g.globalCompositeOperation = 'source-over'; g.globalAlpha = 1;
    g.clearRect(0, 0, SIZE, SIZE);
    for (const p of bodies) {
      const ring = RINGS[p.layer];
      if (!ring) { [p.x, p.y, p.z, p.scale] = [CENTRE, CENTRE, 0, 1]; continue; }
      const out = ease(opened * 1.3 - p.layer * .07);
      [p.x, p.y, p.z, p.scale] = place(ring, p.phase + time * ring.speed - (1 - out) * 2.4, ring.r * out);
    }
    g.fillStyle = '#ffe3b0';
    for (const [x, y, r, phase] of dust) {
      g.globalAlpha = (.12 + .38 * Math.sin(time * .8 + phase) ** 2) * ease(opened);
      g.fillRect(x + yaw * 26 * r, y + pitch * 26 * r, r, r);
    }
    const spin = (1 - ease(opened)) * 1.5;
    turned(face, time * .021 + spin, ease(opened * 1.4), SIZE * (.86 + .14 * ease(opened)));
    turned(web, -time * .034 - spin, ease(opened * 1.2 - .1), SIZE);
    const order = bodies.map((_, i) => i).filter(i => i !== sun).sort((a, b) => bodies[b].z - bodies[a].z);
    RINGS.forEach((ring, i) => ring && band(ring, i, false));
    for (const i of order) if (bodies[i].z >= 0) body(i);
    star();
    if (opened >= .75) {
      for (const i of bodies[chosen].uses) beam(i, chosen, '255 207 126', warm);
      for (const i of users[chosen]) beam(chosen, i, '190 219 255', cool);
    }
    RINGS.forEach((ring, i) => ring && band(ring, i, true));
    for (const i of order) if (bodies[i].z < 0) body(i);
    const p = bodies[chosen];
    reticle(p.x, p.y, chosen === sun ? 46 : p.size * p.scale + 11);
    lettering();
  }

  function step(now) {
    frame = 0;
    if (!playing) return;
    const passed = Math.min(.05, (now - (last || now)) / 1000);
    last = now; time += passed; opened = Math.min(1, opened + passed / 2.6);
    yaw += (toYaw + .12 * Math.sin(time * .19) - yaw) * Math.min(1, passed * 3);
    pitch += (toPitch + .1 * Math.sin(time * .13 + 1) - pitch) * Math.min(1, passed * 3);
    bodies.forEach((p, i) => {
      p.glow += ((i === chosen ? 1 : i === over ? .6 : 0) - p.glow) * Math.min(1, passed * 7);
      p.shown += ((related(i) || i === over ? 1 : .34) - p.shown) * Math.min(1, passed * 5);
    });
    tour += passed; held = Math.max(0, held - passed);
    // Left alone it goes from crate to crate, from the centre outwards.
    if (!held && opened === 1 && tour > 5.5) {
      const path = bodies.map((_, i) => i).sort((a, b) => layers[a] - layers[b] || a - b);
      choose(path[(path.indexOf(chosen) + 1) % path.length], false);
    }
    draw();
    frame = requestAnimationFrame(step);
  }

  // Without motion the instrument stands open and answers all the same.
  function still() {
    opened = 1; [yaw, pitch] = [.1, .08];
    bodies.forEach((p, i) => { p.glow = i === chosen ? 1 : 0; p.shown = related(i) || i === over ? 1 : .34; });
    draw();
  }

  function choose(i, person) {
    if (i < 0) return;
    if (person) held = 14;
    tour = 0;
    if (i !== chosen) { chosen = i; onselect(packages[i], users[i].map(k => packages[k]), person); }
    if (!playing) still();
  }

  function at(event) {
    const box = view.getBoundingClientRect();
    const x = (event.clientX - box.left) / box.width * SIZE, y = (event.clientY - box.top) / box.height * SIZE;
    let best = -1, nearest = Infinity;
    bodies.forEach((p, i) => {
      const reach = Math.max(p.size * p.scale + 12, 24), d = Math.hypot(p.x - x, p.y - y);
      if (d < reach && d < nearest) { best = i; nearest = d; }
    });
    return [best, x, y];
  }
  view.addEventListener('pointermove', event => {
    const [i, x, y] = at(event);
    toYaw = (x - CENTRE) / SIZE * .55; toPitch = (y - CENTRE) / SIZE * -.45;
    view.style.cursor = i < 0 ? '' : 'pointer';
    if (i === over) return;
    over = i;
    if (i >= 0 && event.pointerType === 'mouse') choose(i, true);
  });
  view.addEventListener('pointerleave', () => { over = -1; toYaw = toPitch = 0; held = Math.min(held, 4); });
  view.addEventListener('click', event => choose(at(event)[0], true));

  new ResizeObserver(([entry]) => {
    const wanted = Math.min(1700, Math.round(entry.contentRect.width * Math.min(devicePixelRatio, 2)));
    if (!wanted || wanted === view.width) return;
    view.width = view.height = wanted; scale = wanted / SIZE;
    face = dial(scale); web = strings(scale);
    if (!playing) still();
  }).observe(view);
  onselect(packages[chosen], users[chosen].map(k => packages[k]), false);
  // The face it is lettered with can arrive after the first drawing.
  document.fonts?.ready.then(() => { if (!playing) still(); });

  return {
    select(name) { choose(names.get(name) ?? -1, true); },
    play(on) {
      if (on === playing) return;
      playing = on; last = 0;
      if (on && !frame) frame = requestAnimationFrame(step);
      if (!on) { cancelAnimationFrame(frame); frame = 0; if (!opened) still(); }
    },
  };
}
