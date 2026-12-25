// Shared by the offscreen worker and browsers that need the main-thread path.
// Cache the engraved layers; the frame clock only changes their placement.
function layer(w, h, scale, paint) {
  const width = Math.round(w * scale), height = Math.round(h * scale);
  const canvas = typeof OffscreenCanvas === 'function'
    ? new OffscreenCanvas(width, height)
    : Object.assign(document.createElement('canvas'), {width, height});
  const ctx = canvas.getContext('2d');
  ctx.scale(scale, scale);
  paint(ctx);
  return canvas.transferToImageBitmap?.() ?? canvas;
}

let seed = 25;
function random() {
  seed = (1664525 * seed + 1013904223) >>> 0;
  return seed / 4294967296;
}

function skyLayers() {
  const sparks = [];
  const stars = layer(760, 740, 1.25, ctx => {
    ctx.fillStyle = '#f2cb90';
    for (let i = 0; i < 480; i++) {
      const x = 760 * random(), y = 680 * random();
      const size = i % 29 ? random() * 1.25 : 3 + random() * 5;
      if (size > 2) {
        sparks.push({x, y, size, offset: i % 2 ? 0 : 3});
      } else {
        ctx.globalAlpha = random() * .8;
        ctx.beginPath();
        ctx.arc(x, y, size, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  });
  const orbit = layer(596, 596, 1.25, ctx => {
    ctx.translate(298, 298);
    ctx.strokeStyle = '#ffcf90';
    ctx.lineWidth = .85;
    for (const r of [241, 246, 295]) {
      ctx.beginPath();
      ctx.globalAlpha = r === 246 ? .34 : .17;
      ctx.arc(0, 0, r, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.strokeStyle = '#d6af7c';
    for (let i = 0; i < 120; i++) {
      ctx.globalAlpha = i % 5 ? .28 : .68;
      ctx.beginPath();
      ctx.moveTo(0, -252);
      ctx.lineTo(0, i % 5 ? -249 : -242);
      ctx.stroke();
      ctx.rotate(Math.PI / 60);
    }
    ctx.globalAlpha = 1;
    ctx.fillStyle = '#f2cb90';
    for (const angle of [43,177,278,325]) {
      const a = angle * Math.PI / 180;
      ctx.beginPath();
      ctx.arc(246 * Math.sin(a), -246 * Math.cos(a), angle === 43 ? 7 : 3, 0, Math.PI * 2);
      ctx.fill();
    }
  });
  const light = layer(732, 732, 1.25, corona);
  const sparkle = new Path2D('M0 -1Q.05 -.05 .72 0Q.05 .05 0 1Q-.05 .05 -.72 0Q-.05 -.05 0 -1');
  return function paint(ctx, time) {
    ctx.clearRect(0, 0, 760, 740);
    ctx.save();
    ctx.translate(380, 310);
    ctx.rotate(time * 2 * Math.PI / 95);
    ctx.drawImage(light, -366, -366, 732, 732);
    ctx.restore();
    ctx.drawImage(stars, 0, 0, 760, 740);
    ctx.fillStyle = '#f2cb90';
    for (const {x, y, size, offset} of sparks) {
      ctx.save();
      ctx.translate(x, y);
      ctx.scale(size, size);
      ctx.globalAlpha = .59 - .41 * Math.cos((time + offset) * Math.PI / 4.7);
      ctx.fill(sparkle);
      ctx.restore();
    }
    ctx.save();
    ctx.translate(380, 310);
    ctx.rotate(time * 2 * Math.PI / 135);
    ctx.drawImage(orbit, -298, -298, 596, 596);
    ctx.restore();
  };
}

function corona(ctx) {
  ctx.translate(366, 366);
  ctx.globalCompositeOperation = 'lighter';
  for (const [k,color] of ['#ffb246','#ffe5ab','#ff6028'].entries()) {
    ctx.strokeStyle = color;
    for (let i=0; i<48; i++) {
      const u=i/48;
      ctx.beginPath();
      ctx.globalAlpha=.073*(1-u)**2;
      ctx.lineWidth=1.6+u*5;
      for (let j=0; j<=160; j++) {
        const a=j*Math.PI/80;
        const r=191+u*78+Math.sin(7*a+k*2)*7+Math.sin(13*a-k*6)*u*24;
        ctx.lineTo(Math.cos(a)*r,Math.sin(a)*r);
      }
      ctx.stroke();
    }
  }
  for (let i=0; i<185; i++) {
    const angle=random()*Math.PI*2, distance=170+random()*195;
    ctx.globalAlpha=.15+random()*.55;
    ctx.fillStyle=i%2?'#ffe5ab':'#ffb246';
    ctx.beginPath();
    ctx.arc(Math.cos(angle)*distance,Math.sin(angle)*distance,.5+random()*1.4,0,Math.PI*2);
    ctx.fill();
  }
}

// A crest and its envelope travel at different speeds. Even when following
// a crest to the right, its height, width and the spacing of its lines change.
const swells = [
  { fill: '#39261b', level: 134, wavelength: 382, speed: 15, phase: 1.7 },
  { fill: '#201914', level: 193, wavelength: 247, speed: 19, phase: 4.1 },
  { fill: '#0a0a0c', level: 250, wavelength: 316, speed: 23, phase: .3 },
];
const width = 760, height = 370, step = 4;
const crest = new Float32Array(width / step + 1);
const spacing = new Float32Array(crest.length);

function drawWaves(waves, t) {
  waves.clearRect(0, 0, width, height);
  for (const {fill, level, wavelength, speed, phase} of swells) {
    const time = t * speed;
    for (let i = 0; i < crest.length; i++) {
      const x = i * step;
      const angle = (x - time) * 2 * Math.PI / wavelength + phase;
      const pulse = .5 + .5 * Math.sin(x * .021 - time * .054 + phase);
      const ripple = Math.sin(x * .045 - time * .033 - phase);
      const displacement = (9 + 35 * pulse) * Math.sin(angle + .34 * ripple)
        + 10 * ripple + 6 * Math.sin(2.7 * angle - t * .39);
      crest[i] = level - 36 * (x / 380 - 1) ** 2 + displacement;
      spacing[i] = 2.75 - .012 * displacement + .35 * ripple;
    }

    const trace = row => {
      waves.beginPath();
      for (let i = 0; i < crest.length; i++) {
        waves.lineTo(i * step, crest[i] + row * spacing[i]);
      }
    };
    // The body of the swell is closed at the foot of the canvas, and that foot is not drawn.
    waves.fillStyle = fill;
    waves.globalAlpha = 1;
    trace(0);
    waves.lineTo(width, height);
    waves.lineTo(0, height);
    waves.fill();
    for (let row = 0; row < 38; row++) {
      trace(row);
      waves.globalAlpha = row ? .47 * (1 - row / 38) ** 2 : .95;
      waves.lineWidth = row ? .82 : 1.55;
      waves.stroke();
    }
  }
}

// Flatten the feathering into the two bitmaps. Masking the parent would also
// composite the eclipse, the three moving plates and the grain on every frame.
function vignette(lower) {
  return layer(width, lower ? height : height * 2, 1, ctx => {
    // It is gone before the canvas ends, or its edge would be seen.
    const fade = ctx.createRadialGradient(380, lower ? 0 : 370, 214, 380, lower ? 0 : 370, 368);
    fade.addColorStop(0, '#000');
    fade.addColorStop(1, 'transparent');
    ctx.fillStyle = fade;
    ctx.fillRect(0, 0, width, height * 2);
    if (lower) {
      const top = ctx.createLinearGradient(0, 22, 0, 111);
      top.addColorStop(0, 'transparent');
      top.addColorStop(1, '#000');
      ctx.globalCompositeOperation = 'destination-in';
      ctx.fillStyle = top;
      ctx.fillRect(0, 0, width, height);
    }
  });
}

function mask(ctx, image) {
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = 'destination-in';
  ctx.drawImage(image, 0, 0);
  ctx.globalCompositeOperation = 'source-over';
}

export function solar(sky, sea) {
  const weather = sky.getContext('2d');
  const waves = sea.getContext('2d');
  const paintSky = skyLayers();
  const horizon = vignette(false), shore = vignette(true);
  let frame = null, last = null, elapsed = 0, lastSky = 0;
  function tick(now) {
    if (last !== null) elapsed += Math.min(now - last, 100) / 1000;
    last = now;
    // At this size the corona travels less than one pixel per sky update.
    if (elapsed - lastSky >= 1 / 24) {
      paintSky(weather, elapsed);
      mask(weather, horizon);
      lastSky = elapsed;
    }
    drawWaves(waves, elapsed);
    mask(waves, shore);
    frame = requestAnimationFrame(tick);
  }
  return ({pixels, playing}) => {
    if (pixels && pixels !== sea.width) {
      // Supersample the fine wave contours, not the broad glow behind them.
      sky.width = Math.min(pixels, 640);
      sky.height = Math.round(740 * sky.width / width);
      sea.width = pixels;
      sea.height = Math.round(height * pixels / width);
      weather.setTransform(sky.width / width, 0, 0, sky.height / 740, 0, 0);
      waves.setTransform(pixels / width, 0, 0, sea.height / height, 0, 0);
      waves.strokeStyle = '#ffd198';
      paintSky(weather, elapsed);
      mask(weather, horizon);
      drawWaves(waves, elapsed);
      mask(waves, shore);
    }
    if (playing && frame === null) frame = requestAnimationFrame(tick);
    if (!playing && frame !== null) {
      cancelAnimationFrame(frame);
      frame = last = null;
    }
  };
}

if (typeof document === 'undefined') {
  let draw;
  self.onmessage = ({data}) => {
    if (data.layers) draw = solar(...data.layers);
    else draw(data);
  };
  self.postMessage({ready: typeof requestAnimationFrame === 'function' &&
    typeof OffscreenCanvasRenderingContext2D === 'function' && typeof Path2D === 'function'});
}
