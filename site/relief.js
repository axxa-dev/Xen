// Pass one bakes the face, bevel and extrusion once per layout. Pointer frames
// only project a strip of vertices and sample the cached surface once per pixel.
const plane = `#version 300 es
out vec2 uv;
void main() {
  uv = vec2(gl_VertexID == 1 ? 2.0 : 0.0, gl_VertexID == 2 ? 2.0 : 0.0);
  gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}`;

const engrave = `#version 300 es
precision highp float;
uniform highp sampler2D letters;
uniform float em;
in vec2 uv;
out vec4 color;
void main() {
  vec2 texel = 1.0 / vec2(textureSize(letters, 0));
  vec2 bevel = texel * em * 0.012;
  vec4 face = texture(letters, uv);
  float a = face.a;
  if (a < 0.999) {
    vec2 stepUV = texel * em * vec2(0.038, 0.054) / 8.0;
    for (int i = 1; i <= 8; i++) {
      vec4 layer = texture(letters, uv - stepUV * float(i));
      if (layer.a > a) {
        a = layer.a;
        vec3 wall = layer.rgb * vec3(0.60, 0.49, 0.38) * (1.0 - 0.063 * float(i));
        face.rgb = mix(wall, face.rgb, face.a);
      }
      if (a > 0.999) break;
    }
    if (a == 0.0) discard;
  }
  float rim = texture(letters, uv + bevel).a - texture(letters, uv - bevel).a;
  vec3 metal = face.rgb + rim * face.a * 0.24;
  color = vec4(clamp(metal, 0.0, 1.0) * a, a);
}`;

const curve = `#version 300 es
uniform vec2 pointer;
uniform vec2 size;
out vec2 uv;
out float light;
void main() {
  uv = vec2(float(gl_VertexID / 2) / 64.0, float(gl_VertexID % 2));
  vec2 local = (uv - 0.5) * size;
  float u = 2.0 * uv.x - 1.0;
  float arc = 1.0 - u * u;
  float yaw = pointer.x * 0.25;
  float pitch = pointer.y * 0.18;
  // The baseline bows, and the centre of the type lifts towards the viewer.
  // Keep the displacement in em units so that the effect scales with the font.
  float bend = (pointer.y * 0.14 + pointer.x * u * 0.21) * arc;
  float z = 0.46 * arc * length(pointer);
  vec3 p = vec3(local.x, local.y + bend, z);
  p.yz = mat2(cos(pitch), sin(pitch), -sin(pitch), cos(pitch)) * p.yz;
  p.xz = mat2(cos(yaw), -sin(yaw), sin(yaw), cos(yaw)) * p.xz;
  float w = 1.0 - p.z / max(24.0, size.x * 3.0);
  gl_Position = vec4(vec2(2.0, -2.0) * p.xy / size, 0.0, w);
  light = 1.0 + 0.11 * pointer.x * u - 0.07 * pointer.y * arc;
}`;

const illuminate = `#version 300 es
precision highp float;
uniform sampler2D surface;
in vec2 uv;
in float light;
out vec4 color;
void main() {
  vec4 pixel = texture(surface, uv);
  color = vec4(min(vec3(pixel.a), pixel.rgb * light), pixel.a);
}`;

function programFor(gl, vertex, fragment) {
  const program = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  gl.linkProgram(program);
  if (gl.getProgramParameter(program, gl.LINK_STATUS)) return program;
  gl.deleteProgram(program);
  return null;
}

// Follow the browser's real line breaks and inline colours rather than guessing
// where a translated title or a narrower viewport will wrap.
function lettering(title, em) {
  const bounds = title.getBoundingClientRect();
  const walker = document.createTreeWalker(title, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  const words = [];
  let left = bounds.right, right = bounds.left;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const style = getComputedStyle(node.parentElement);
    for (const match of node.data.matchAll(/\S+/gu)) {
      range.setStart(node, match.index);
      range.setEnd(node, match.index + match[0].length);
      const rects = range.getClientRects();
      if (rects.length !== 1) return null;
      const rect = rects[0];
      left = Math.min(left, rect.left);
      right = Math.max(right, rect.right);
      words.push({text:match[0], rect, style});
    }
  }
  if (!words.length || right <= left) return null;
  const pad = 0.32 * em;
  const width = right - left + 2 * pad, height = bounds.height + 2 * pad;
  const scale = Math.min(2.5, 2048 / width, 2048 / height);
  const mask = document.createElement('canvas');
  mask.width = Math.ceil(width * scale);
  mask.height = Math.ceil(height * scale);
  const ctx = mask.getContext('2d');
  ctx.scale(scale, scale);
  for (const {text, rect, style} of words) {
    ctx.font = style.fontWeight + ' ' + style.fontSize + ' ' + style.fontFamily;
    ctx.letterSpacing = style.letterSpacing === 'normal' ? '0px' : style.letterSpacing;
    ctx.fillStyle = style.color;
    const metrics = ctx.measureText(text);
    const baseline = (rect.height + metrics.fontBoundingBoxAscent - metrics.fontBoundingBoxDescent) / 2;
    ctx.fillText(text, rect.left - left + pad, rect.top - bounds.top + baseline + pad);
  }
  return {mask, width, height, scale, left:left - bounds.left - pad, top:-pad};
}

function texture(gl) {
  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  return tex;
}

function renderer(title) {
  const canvas = document.createElement('canvas');
  canvas.setAttribute('aria-hidden', 'true');
  const gl = canvas.getContext('webgl2', {antialias:false, depth:false});
  if (!gl) return null;
  const bake = programFor(gl, plane, engrave);
  const project = programFor(gl, curve, illuminate);
  if (!bake || !project) return null;
  const surface = texture(gl);
  const pointer = gl.getUniformLocation(project, 'pointer');
  canvas.addEventListener('webglcontextlost', () => {
    title.classList.remove('relief');
    canvas.remove();
  });

  function resize(data, em) {
    const {mask, scale, width, height, left, top} = data;
    const ratio = Math.min(2, devicePixelRatio, 2048 / width, 2048 / height);
    canvas.width = Math.ceil(width * ratio);
    canvas.height = Math.ceil(height * ratio);
    Object.assign(canvas.style, {left:left+'px', top:top+'px', width:width+'px', height:height+'px'});
    gl.bindTexture(gl.TEXTURE_2D, surface);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, mask.width, mask.height, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    const buffer = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, buffer);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, surface, 0);
    const glyphs = texture(gl);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, mask);
    gl.useProgram(bake);
    gl.uniform1f(gl.getUniformLocation(bake, 'em'), em * scale);
    gl.viewport(0, 0, mask.width, mask.height);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.deleteFramebuffer(buffer);
    gl.deleteTexture(glyphs);
    gl.bindTexture(gl.TEXTURE_2D, surface);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.useProgram(project);
    gl.uniform2f(gl.getUniformLocation(project, 'size'), width / em, height / em);
    draw(0, 0);
    if (gl.isContextLost() || gl.getError() !== gl.NO_ERROR) return false;
    if (!canvas.isConnected) title.append(canvas);
    title.classList.add('relief');
    return true;
  }

  function draw(x, y) {
    gl.uniform2f(pointer, x, y);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 130);
  }
  return {resize, draw};
}

// A single frame request serves the visible headings. Neither scrolling off
// screen nor leaving the pointer at rest keeps a render loop alive.
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const motion = document.getElementById('motion');
const active = new Set();
const titles = new Map();
let frame = null, last = null;

function paused() {
  return document.hidden || (motion ? motion.getAttribute('aria-pressed') === 'true' : reduced.matches);
}

function wake() {
  if (frame === null && active.size && !paused()) frame = requestAnimationFrame(update);
}

function update(now) {
  frame = null;
  if (paused()) { last = null; return; }
  const dt = last === null ? 1/60 : Math.min(0.10, (now - last) / 1000);
  const follow = 1 - Math.exp(-dt / 0.30);
  for (const state of active) {
    state.x += (state.tx - state.x) * follow;
    state.y += (state.ty - state.y) * follow;
    if (Math.hypot(state.tx - state.x, state.ty - state.y) < 0.002) {
      state.x = state.tx;
      state.y = state.ty;
      active.delete(state);
    }
    state.gpu.draw(state.x, state.y);
  }
  last = active.size ? now : null;
  wake();
}

function aim(state, x, y) {
  if (!state.visible || !state.ready || (state.tx === x && state.ty === y && state.x === x && state.y === y)) return;
  state.tx = x;
  state.ty = y;
  active.add(state);
  wake();
}

function reset() {
  for (const state of titles.values()) aim(state, 0, 0);
}

function paint(title, state) {
  const em = parseFloat(getComputedStyle(title).fontSize);
  const glyphs = lettering(title, em);
  state.ready = false;
  active.delete(state);
  state.x = state.y = state.tx = state.ty = 0;
  if (glyphs) {
    if (state.gpu === undefined) state.gpu = renderer(title);
    state.ready = state.gpu?.resize(glyphs, em) ?? false;
  }
  if (!state.ready) title.classList.remove('relief');
}

const size = new ResizeObserver(entries => {
  for (const {target, contentRect} of entries) {
    const state = titles.get(target);
    if (!state.visible) continue;
    state.nextSize = contentRect;
    if (state.ready && state.width === contentRect.width && state.height === contentRect.height) continue;
    // Let text layout paint first. If scrolling moves a title past the
    // viewport before the browser is idle, skip its GPU work entirely.
    if (state.pending) continue;
    state.pending = true;
    const prepare = () => {
      state.pending = false;
      if (!state.visible) return;
      state.width = state.nextSize.width;
      state.height = state.nextSize.height;
      paint(target, state);
    };
    if (window.requestIdleCallback) requestIdleCallback(prepare, {timeout: 180});
    else requestAnimationFrame(prepare);
  }
});
const view = new IntersectionObserver(entries => {
  for (const {target, isIntersecting} of entries) {
    const state = titles.get(target);
    state.visible = isIntersecting;
    if (isIntersecting) {
      size.observe(target);
      if (state.ready) aim(state, 0, 0);
    } else {
      size.unobserve(target);
      active.delete(state);
    }
  }
});

function init() {
  for (const title of document.querySelectorAll('main h1, .intro h2, .split h2, .chapter > h2, .applications article h2')) {
    const state = {visible:false, ready:false};
    titles.set(title, state);
    view.observe(title);
    const zone = title.closest('section, article') ?? title;
    zone.addEventListener('pointermove', event => {
      if (!state.visible || !state.ready || paused() || event.pointerType !== 'mouse') return;
      const rect = title.getBoundingClientRect();
      const x = (event.clientX - rect.left - rect.width / 2) / Math.max(220, rect.width * .72);
      const y = (event.clientY - rect.top - rect.height / 2) / Math.max(140, rect.height * 1.15);
      aim(state, Math.tanh(x * 1.6), Math.tanh(y * 1.5));
    });
    zone.addEventListener('pointerleave', () => aim(state, 0, 0));
  }
  window.addEventListener('blur', reset);
  document.addEventListener('visibilitychange', wake);
  reduced.addEventListener('change', wake);
  if (motion) new MutationObserver(wake).observe(motion, {attributes:true, attributeFilter:['aria-pressed']});
}

document.fonts.ready.then(init);
