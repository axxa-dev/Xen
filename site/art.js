const art = document.querySelector('.art');
const instrument = document.querySelector('.orbital');
const button = document.querySelector('#motion');
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
let paused = reduced.matches, inView = false, instrumentVisible = false;
let pixels = 0, render;

function update() {
  const enabled = !paused && !document.hidden;
  const playing = enabled && inView;
  instrument.classList.toggle('playing', enabled && instrumentVisible);
  art.classList.toggle('still', !playing);
  if (render) render({pixels, playing: playing && pixels > 0});
  if (button.getAttribute('aria-pressed') !== String(paused)) {
    button.textContent = paused ? 'Play motion' : 'Pause motion';
    button.setAttribute('aria-pressed', String(paused));
  }
}

// Keep one scene implementation. Transfer canvases only after the worker
// confirms that it can paint; unsupported browsers use the same local renderer.
const source = new URL('./solar.js?v=cf1563ea68', import.meta.url);
const sky = art.querySelector('#weather');
const sea = art.querySelector('#terrain');
async function local() {
  const {solar} = await import(source.href);
  render = solar(art.querySelector('#weather'), art.querySelector('#terrain'));
  update();
}
function start() {
  if (!sky.transferControlToOffscreen || typeof Worker !== 'function') return local();
  let worker;
  try {
    worker = new Worker(source, {type:'module', name:'solar'});
  } catch {
    return local();
  }
  function fallback() {
    worker.terminate();
    render = null;
    // Transferred canvases cannot acquire a main-thread rendering context.
    for (const canvas of [sky, sea]) canvas.replaceWith(canvas.cloneNode(false));
    local();
  }
  worker.addEventListener('error', fallback, {once:true});
  worker.onmessage = ({data}) => {
    if (!data.ready) return fallback();
    try {
      const layers = [sky.transferControlToOffscreen(), sea.transferControlToOffscreen()];
      worker.postMessage({layers}, layers);
    } catch {
      return fallback();
    }
    render = options => worker.postMessage(options);
    update();
  };
}

const visibility = new IntersectionObserver(entries => {
  for (const entry of entries) {
    if (entry.target === art) inView = entry.isIntersecting;
    else instrumentVisible = entry.isIntersecting;
  }
  update();
});
visibility.observe(art);
visibility.observe(instrument);
new ResizeObserver(([entry]) => {
  pixels = Math.min(1520, Math.round(entry.contentRect.width * devicePixelRatio));
  update();
}).observe(art);
button.onclick = () => { paused = !paused; update(); };
reduced.addEventListener('change', () => { paused = reduced.matches; update(); });
document.addEventListener('visibilitychange', update);
update();
start();
