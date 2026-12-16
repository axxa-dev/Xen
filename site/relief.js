// The live heading supplies the glyphs. Intersect perspective rays with their
// extrusion in em units; the first hit gives the bevel and wall lighting.
const vertex = `#version 300 es
out vec2 screen;
void main() {
  vec2 p = vec2(gl_VertexID == 1 ? 2.0 : 0.0, gl_VertexID == 2 ? 2.0 : 0.0);
  screen = (p - 0.5) * vec2(1.0, -1.0);
  gl_Position = vec4(2.0 * p - 1.0, 0.0, 1.0);
}`;

const fragment = `#version 300 es
precision highp float;
in vec2 screen;
uniform highp sampler2D letters;
uniform vec2 tilt;
out vec4 color;

vec3 turn(vec3 p) {
  vec2 c = cos(tilt), s = sin(tilt);
  p.xz = mat2(c.x, -s.x, s.x, c.x) * p.xz;
  p.yz = mat2(c.y, -s.y, s.y, c.y) * p.yz;
  return p;
}

float ink(vec2 p, float lod) {
  return textureLod(letters, p, lod).a;
}

void main() {
  vec2 texels = vec2(textureSize(letters, 0));
  vec2 extent = texels / 256.0;
  vec3 eye = turn(vec3(0, 0, -24));
  vec3 ray = turn(vec3(screen * extent, 24));
  ray /= ray.z;
  vec2 uv = 0.5 + (eye.xy - eye.z * ray.xy) / extent;
  vec2 travel = 0.24 * ray.xy / extent;
  float face = ink(uv, 1.65), coverage = face, depth = 0.0;
  if (face < 0.998) {
    // Reject empty rays with the coarse coverage map before testing the walls.
    if (ink(uv + 0.5 * travel, 5.0) < 0.001) discard;
    for (int i = 1; i <= 12; ++i) {
      float z = float(i) / 12.0;
      float a = ink(uv + z * travel, 1.65);
      if (a > coverage) {
        depth = z - clamp((a - 0.5) / (a - coverage), 0.0, 1.0) / 12.0;
        coverage = a;
      }
      if (a > 0.998) break;
    }
    if (coverage < 0.001) discard;
  }

  vec2 hit = uv + travel * depth;
  vec2 d = 2.5 / texels;
  vec2 edge = vec2(ink(hit - vec2(d.x, 0), 2.35) - ink(hit + vec2(d.x, 0), 2.35),
                   ink(hit - vec2(0, d.y), 2.35) - ink(hit + vec2(0, d.y), 2.35));
  vec3 normal = normalize(vec3(1.15 * edge, 1));
  vec3 light = normalize(vec3(-0.45 - tilt.x, -0.75 - tilt.y, 0.8));
  vec3 metal = hit.y < 0.5 ? vec3(0.98, 0.95, 0.89) : vec3(0.99, 0.78, 0.48);
  float shine = pow(max(dot(normal, normalize(light + vec3(-ray.xy, 1))), 0.0), 24.0);
  vec3 front = metal * (0.50 + 0.62 * dot(normal, light)) + 0.18 * shine;
  vec3 side = metal * vec3(0.60, 0.49, 0.38) * (0.95 - 0.5 * depth + 0.16 * edge.x);
  color = vec4(mix(side, front, face) * coverage, coverage);
}`;

function programFor(gl) {
  const program = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    return null;
  }
  return program;
}

// Rasterize once at high resolution, preserving the font's counters and spacing.
function lettering(title) {
  const mask = document.createElement('canvas');
  const ctx = mask.getContext('2d');
  const lines = [title.firstChild.data, title.querySelector('em').textContent];
  const font = '256px "XEN Umbra"';
  ctx.font = font;
  const advance = Math.max(...lines.map(line => ctx.measureText(line).width));
  mask.width = Math.ceil(advance + 128);
  mask.height = Math.ceil(2 * 1.06 * 256 + 128);
  ctx.font = font;
  // 0.85em ascender, half the 0.06em leading and a 0.25em projection margin.
  lines.forEach((line, i) => ctx.fillText(line, 64, 64 + (0.88 + i * 1.06) * 256));
  return mask;
}

export async function createRelief(title) {
  const faces = await document.fonts.load('1em "XEN Umbra"').catch(() => []);
  if (!faces.length) return;
  const canvas = document.createElement('canvas');
  canvas.setAttribute('aria-hidden', 'true');
  const gl = canvas.getContext('webgl2', {antialias:false, depth:false});
  if (!gl) return;
  const program = programFor(gl);
  if (!program) return;
  gl.useProgram(program);
  const tilt = gl.getUniformLocation(program, 'tilt');
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, lettering(title));
  gl.generateMipmap(gl.TEXTURE_2D);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  if (gl.getError() !== gl.NO_ERROR) return;

  let x = 0, y = 0, targetX = 0, targetY = 0;
  function draw() {
    gl.uniform2f(tilt, -0.11 + 0.095 * x, -0.18 + 0.08 * y);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
  const hero = title.closest('.hero');
  function point(event) {
    if (event.pointerType !== 'mouse') return;
    const rect = hero.getBoundingClientRect();
    targetX = 2 * (event.clientX - rect.left) / rect.width - 1;
    targetY = 2 * (event.clientY - rect.top) / rect.height - 1;
  }
  function center() { targetX = targetY = 0; }
  const observer = new ResizeObserver(([entry]) => {
    const {width, height} = entry.contentRect;
    const em = parseFloat(getComputedStyle(title).fontSize);
    // If user font preferences force additional wrapping, show the HTML instead.
    if (!width || height > 2.2 * em) {
      canvas.remove();
      title.classList.remove('relief');
      return;
    }
    const scale = Math.min(2, Math.max(1.5, devicePixelRatio));
    canvas.width = Math.round((width + 0.5 * em) * scale);
    canvas.height = Math.round((height + 0.5 * em) * scale);
    gl.viewport(0, 0, canvas.width, canvas.height);
    draw();
    if (!gl.isContextLost() && gl.getError() === gl.NO_ERROR) {
      title.append(canvas);
      title.classList.add('relief');
    }
  });
  observer.observe(title);
  hero.addEventListener('pointermove', point);
  hero.addEventListener('pointerleave', center);
  canvas.addEventListener('webglcontextlost', () => {
    observer.disconnect();
    hero.removeEventListener('pointermove', point);
    hero.removeEventListener('pointerleave', center);
    title.classList.remove('relief');
    canvas.remove();
  });
  return dt => {
    if (!canvas.isConnected || (x === targetX && y === targetY)) return;
    const follow = 1 - Math.exp(-dt / 0.36);
    x += (targetX - x) * follow;
    y += (targetY - y) * follow;
    if (Math.hypot(targetX - x, targetY - y) < 0.002) { x = targetX; y = targetY; }
    draw();
  };
}
