// The engraved sky is static geometry. The three waves change shape each frame.
const art = document.querySelector('.art');
const sky = art.querySelector('#stars');
const waves = art.querySelector('#terrain').getContext('2d');
let seed = 25;
function random() {
  seed = (1664525 * seed + 1013904223) >>> 0;
  return seed / 4294967296;
}
function svg(parent, name, attrs = {}) {
  const node = document.createElementNS('http://www.w3.org/2000/svg', name);
  for (const [k,v] of Object.entries(attrs)) node.setAttribute(k, v);
  parent.append(node);
  return node;
}
for (let i=0; i<480; i++) {
  const x = 760*random(), y = 680*random();
  const size = i%29 ? random()*1.25 : 3 + random()*5;
  if (size>2) svg(sky, 'path', {d:'M0 -1Q.05 -.05 .72 0Q.05 .05 0 1Q-.05 .05 -.72 0Q-.05 -.05 0 -1', transform:'translate('+x+' '+y+') scale('+size+')', class:'spark'});
  else svg(sky, 'circle', {cx:x,cy:y,r:size,opacity:random()*.8});
}
const orbit = svg(sky,'g',{class:'orbit'});
for (const radius of [241,246,295]) {
  svg(orbit,'circle',{r:radius,cx:380,cy:310,fill:'none',stroke:'#ffcf90','stroke-opacity':radius===246?.34:.17,'stroke-width':.85});
}
for (let i=0;i<120;i++) {
  svg(orbit,'path',{d:'M380 58v'+(i%5?3:10),stroke:'#d6af7c',opacity:i%5?.28:.68,transform:'rotate('+(3*i)+' 380 310)'});
}
for (const angle of [43,177,278,325]) svg(orbit,'circle',{r:angle===43?7:3,cx:380,cy:64,transform:'rotate('+angle+' 380 310)'});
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

function drawWaves(t) {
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

    waves.fillStyle = fill;
    for (let row = 0; row < 38; row++) {
      waves.beginPath();
      for (let i = 0; i < crest.length; i++) {
        waves.lineTo(i * step, crest[i] + row * spacing[i]);
      }
      if (row === 0) {
        waves.lineTo(width, height);
        waves.lineTo(0, height);
        waves.globalAlpha = 1;
        waves.fill();
      }
      waves.globalAlpha = row ? .47 * (1 - row / 38) ** 2 : .95;
      waves.lineWidth = row ? .82 : 1.55;
      waves.stroke();
    }
  }
}

let elapsed = 0, lastFrame = null, frame = null;
function animateHero(now) {
  const dt = lastFrame === null ? 0 : Math.min(now - lastFrame, 100) / 1000;
  elapsed += dt;
  lastFrame = now;
  drawWaves(elapsed);
  frame = requestAnimationFrame(animateHero);
}
// Match the backing store to the pixels actually displayed. A small screen
// should not repaint a fixed 1520 × 740 bitmap for every pointer frame.
new ResizeObserver(([entry]) => {
  const scale = Math.min(2, entry.contentRect.width * devicePixelRatio / width);
  if (!scale) return;
  waves.canvas.width = Math.round(width * scale);
  waves.canvas.height = Math.round(height * scale);
  waves.setTransform(waves.canvas.width / width, 0, 0, waves.canvas.height / height, 0, 0);
  waves.strokeStyle = '#ffd198';
  drawWaves(elapsed);
}).observe(waves.canvas);

const button=document.querySelector('#motion');
const reduced=matchMedia('(prefers-reduced-motion: reduce)');
const instrument=document.querySelector('.orbital');
let paused=reduced.matches, inView=true, instrumentVisible=false;
new IntersectionObserver(([entry])=>{instrumentVisible=entry.isIntersecting;update()}).observe(instrument);
function update(){
  instrument.classList.toggle('playing',instrumentVisible&&!paused&&!document.hidden);
  const still = paused || !inView || document.hidden;
  art.classList.toggle('still', still);
  if (still && frame !== null) {
    cancelAnimationFrame(frame);
    frame = lastFrame = null;
  } else if (!still && frame === null) {
    frame = requestAnimationFrame(animateHero);
  }
  button.textContent=paused?'Play motion':'Pause motion';
  button.setAttribute('aria-pressed',String(paused));
}
// Paint one transparent corona texture. Only its transform changes thereafter.
function corona() {
  const ctx = document.querySelector('#weather').getContext('2d');
  ctx.scale(1.25, 1.25);
  ctx.translate(380,310);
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
corona();
button.onclick=()=>{paused=!paused;update()};
reduced.addEventListener('change',()=>{paused=reduced.matches;update()});
document.addEventListener('visibilitychange',update);
new IntersectionObserver(([entry])=>{inView=entry.isIntersecting;update()}).observe(art);
update();
