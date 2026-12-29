// tools/site-preview.rs renders each directed pair on a separate row.
// Time remains continuous on reversal. A third choice waits for the current leg.
export function player(canvas, pull) {
  const count = pull ? 2 : 3;
  const duration = pull ? 1700 : 1150;
  const image = new Image();
  const context = canvas.getContext('2d');
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  let requested = 0, from = 0, to = 1, position = 0, last = 0, frame = 0, running = false;
  let visible = true, replaying = false;
  const scrub = document.getElementById('scrub');
  const instant = document.getElementById('instant');
  const replay = document.getElementById('replay');
  function draw() {
    // Do not display the landing frame while activation is still locked.
    const index = pull && running ? Math.floor(40 * position) : Math.round(40 * position);
    scrub.value = index;
    instant.textContent = Math.round(index * duration / 40) + ' ms';
    scrub.setAttribute('aria-valuetext',instant.textContent);
    if (!image.naturalWidth) return;
    const row = from * (count - 1) + to - Number(to > from);
    context.drawImage(image, 384 * index, row * 76, 384, 76, 0, 0, 384, 76);
  }
  function tick(now) {
    cancelAnimationFrame(frame);
    if (reduced.matches && running && !replaying) {
      from = requested; to = (from+1)%count; position = 0; running = false;
    }
    if (running) {
      const dt = Math.max(0, now - last) / duration;
      last = now;
      position += requested === from ? -dt : dt;
      if (position <= 0 && requested === from) {
        position = 0; running = false;
      } else if (position >= 1) {
        if (requested === to) {position = 1; running = false;}
        else {from = to; to = requested; position = Math.min(1, position - 1); running = position < 1;}
      }
    }
    draw();
    if (running && visible && !document.hidden) frame = requestAnimationFrame(tick);
  }
  scrub.oninput = () => {
    cancelAnimationFrame(frame);
    running = false;
    position = Number(scrub.value) / 40;
    draw();
  };
  replay.onclick = () => {
    if (requested === from) [from,to] = [to,from];
    replaying = true;
    position = 0;
    last = performance.now();
    running = true;
    tick(last);
  };
  const resume = () => tick(performance.now());
  const observer = new IntersectionObserver(([entry]) => {visible = entry.isIntersecting;resume()});
  observer.observe(canvas);
  document.addEventListener('visibilitychange', resume);
  reduced.addEventListener('change',resume);
  image.onload = draw;
  image.onerror = () => {canvas.hidden=true;canvas.parentNode?.classList.add('no-sprite')};
  image.src = 'assets/'+(pull?'pull':'segments')+'.webp';
  return {
    get pulling() { return pull && running; },
    select(index) {
      if (pull) {
        // Unlike a marker, the fixed seat never plays its transfer backwards.
        if (running || index === requested) return;
        from = requested;
        requested = to = index;
        position = 0;
        last = performance.now();
        replaying = false;
        running = true;
        tick(last);
        return;
      }
      const settled = position === 0 || position === 1;
      const seat = position === 0 ? from : to;
      if (requested === index && (running || (settled && seat === index))) return;
      const now = performance.now();
      tick(now);
      if (!running) {
        // A scrub pauses the inspected leg, not the queued destination.
        // Resume from the inspected picture, including a stop at either end.
        if (position === 0 || position === 1) {
          const start = position === 0 ? from : to;
          if (start === index) { requested = index; return; }
          from = start;
          to = index;
          position = 0;
        }
        last = now;
        running = true;
      }
      replaying = false;
      requested = index;
      tick(now);
    },
    destroy() {
      replay.onclick=null; scrub.oninput=null;
      running=false;cancelAnimationFrame(frame);observer.disconnect();
      document.removeEventListener('visibilitychange',resume);
      reduced.removeEventListener('change',resume);
    }
  };
}
