import './art.js?v=8ddc901eca';
import './copy.js';
const $ = id => document.getElementById(id);
function node(tag,parent,content,cls){
  const n=document.createElement(tag);parent.append(n);
  if(content!=null)n.textContent=content;
  if(cls)n.className=cls;
  return n;
}
const guide=[
 ['Press','Event::Press','A completed tap, click or keyboard activation reaches one action. Toggle a setting, increment a counter or open a panel. Store the result in your model; a press is not a raw pointer down.','button'],
 ['Drag','Event::Drag','Accept Start to capture a drag. Use Move for continuous feedback, End to commit, and Cancel to release any temporary state. A slider maps the captured bounds to a numeric range.','slider'],
 ['Scroll & swipe','Scroll / Swipe { dx }','Register a scroll region with Scene::on_scroll. Feed vertical movement to List::scrolled. An eligible horizontal swipe reports signed displacement: negative to the left, positive to the right. Use it for paging instead of treating a scroll as a click.','list'],
 ['Text','Event::Input','Type means text, selection or composition changed. Submit asks to save; Cancel asks to stop. Next, Previous and Complete are navigation or completion intents. Blur reports focus loss; Dismiss reports a closed platform keyboard. Neither implies submission.','field'],
 ['Custom intent','Action::Rate(value)','An application defines its own Copy + Eq action type. Bind known parameters when painting. For values only known on input, translate the event in a helper such as Slider::changed. No central callback registry is needed.','custom'],
 ['Keys & focus','Render::key / key_up','Use key for shortcuts before editing and navigation. Releases reach key_up without inserting text. Read hover, pressed and focused targets from scene.feedback. Window keyboard focus is reported separately by focus_changed.','tabs']
];
for(const [title,signal,description,id] of guide){
  const d=node('details',$('guide'));const s=node('summary',d,title);node('code',s,signal);node('p',d,description);
  const a=node('a',d,'Try '+title+' ↗');a.href='try#try-'+id;
  d.name='event';d.dataset.kind=title;
}

// The workspace: the published map turns as an instrument and says in words what each crate is for. It is fetched when
// it comes into view; without it the layers and the link to the map remain.
const instrument = document.querySelector('.orbital');
const readout = document.querySelector('.readout');
const map = document.querySelector('.guide .link');
const LAYERS = [...document.querySelectorAll('.layers li')];
const practice = {
  'xen-scene': 'What your interface is made of. A frame is one list of these values, built again from your state each time.',
  'xen-draw': 'For the picture a program needs without showing a window: a report, a thumbnail, a helper process.',
  'xen-ui': 'The crate you depend on, under the name xen. It opens the window, resolves gestures and turns the scene into pixels.',
  'xen-kit': 'Start here for buttons, fields, lists and dialogs. When one does not fit, write yours the same way.',
  'xen-fonts': 'When the text is not yours to predict: names in any script find a face on the machine.',
  'xen-vector': 'For icons and marks: one file, any size, any colour, crisp at every scale.',
  'xen-terminal': 'For a shell or an editor, where text belongs to rows and columns.',
  'xen-meter': 'Put it in a corner while you work and see what the last frames cost.',
  'xen-reach': 'A small, complete example of a motion style written outside the kit.',
  'xen-lend': 'For a view of one application inside another. Nothing is shown before the person said yes in both. On Linux.'
};
const visible = new IntersectionObserver(async ([entry]) => {
  if (!entry.isIntersecting) return;
  visible.disconnect();
  try {
    const [response, {orrery, layerOf}] = await Promise.all([fetch('/architecture/map.json'), import('./orrery.js')]);
    if (!response.ok) return;
    const {packages} = await response.json();
    const chips = new Map();
    const show = (crate, users, person) => {
      const layer = layerOf(crate), peers = packages.filter(p => layerOf(p) === layer);
      const part = name => readout.querySelector(name);
      // Read aloud what a person chose, not every stop of the tour.
      readout.setAttribute('aria-live', person ? 'polite' : 'off');
      part('.layer').textContent = LAYERS[layer].querySelector('h3').textContent + (peers.length > 1 ? ' · ' + (peers.indexOf(crate) + 1) + ' of ' + peers.length : '');
      part('.crate').textContent = crate.name;
      part('.about').textContent = crate.description + '.';
      part('.practice').textContent = practice[crate.name] ?? '';
      const list = part('dl');
      list.replaceChildren();
      const row = (term, names, none, colour) => {
        node('dt', list, term, colour);
        const value = node('dd', list, names.length ? null : none);
        for (const name of names) {
          const b = node('button', value, name);
          if (chips.has(name)) b.onclick = () => machine.select(name); else b.disabled = true;
        }
      };
      row('Builds on', crate.dependencies, 'nothing else here', 'below');
      row('Used by', users.map(p => p.name), 'your application', 'above');
      node('dt', list, 'Rust files'); node('dd', list, String(crate.files.length));
      map.href = '/architecture#crates/' + crate.name;
      map.textContent = 'See ' + crate.name + ' in the map ↗';
      readout.hidden = false;
      for (const [name, chip] of chips) chip.setAttribute('aria-pressed', String(name === crate.name));
      LAYERS.forEach((item, i) => item.classList.toggle('current', i === layer));
      if (!matchMedia('(prefers-reduced-motion: reduce)').matches)
        readout.animate([{opacity:.25, transform:'translateY(6px)'}, {opacity:1, transform:'none'}], {duration:360, easing:'ease-out'});
    };
    LAYERS.forEach((item, i) => {
      const own = packages.filter(p => layerOf(p) === i);
      const bar = node('div', item, null, 'crates');
      for (const p of own) {
        const chip = node('button', bar, p.name);
        chips.set(p.name, chip);
        chip.onclick = () => machine.select(p.name);
      }
    });
    const machine = orrery(instrument, packages, {onselect: show});
    const follow = () => machine.play(instrument.classList.contains('playing'));
    new MutationObserver(follow).observe(instrument, {attributes: true, attributeFilter: ['class']});
    follow();
  } catch {
    // The layers in words and the architecture link work without map data.
  }
}, {rootMargin: '240px'});
visible.observe(instrument);

// The two chapters that need a script are fetched when they are near. Without it the text of each still says what it is.
const near = (place, load, rootMargin = '320px') => {
  const watch = new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) return;
    watch.disconnect();
    load().catch(() => {});
  }, {rootMargin});
  watch.observe(place);
};
near($('recorder'), async () => {
  const {recorder} = await import('./recorder.js?v=e5e3321367');
  const entries = [...$('guide').children];
  let fade;
  const machine = recorder($('recorder'), kind => {
    for (const entry of entries) entry.classList.toggle('heard', entry.dataset.kind === kind);
    clearTimeout(fade);
    fade = setTimeout(() => { for (const entry of entries) entry.classList.remove('heard'); }, 1600);
  });
  for (const entry of entries) entry.addEventListener('toggle', () => {
    const open = entries.find(entry => entry.open);
    machine.point(open?.dataset.kind);
  });
});
const desk = $('desk');
near(desk, async () => {
  const {charts, plate} = await import('./charts.js?v=356d81eaaf');
  plate(desk);
  const run = charts(desk, $('desk-ledger'), $('desk-tools'));
  const seen = new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) return;
    seen.disconnect();
    setTimeout(run.demonstrate, 1100);
  }, {threshold: .7});
  seen.observe(desk);
});
near($('applications'), async () => (await import('./gallery.js?v=6f5348be18')).gallery($('gallery')));
