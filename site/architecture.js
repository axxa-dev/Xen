const el = id => document.getElementById(id);
const chart = el('diagram');
const edges = chart.querySelector('svg');
const details = el('detail');
const crates = {
  'xen-kit': ['Components', 'Controls translate your parameters into primitives, descriptions and hit regions. Your application still owns selection, scroll and editor state.', 'Segments · Slider · Dialog'],
  'xen-terminal': ['Terminal input', 'An optional input surface for character grids. It draws its own draft and drains committed bytes directly. It does not interpret terminal escape codes.', 'Draft · Direct · Placement'],
  'xen-ui': ['Host & drawing', 'The host resolves input against the last scene. It asks the application to compose another frame when needed and prepares shared masks and instances for presentation.', 'Render · Editor · Raster · Headless'],
  'xen-scene': ['Scene core', 'A flat list of clipped primitives, feedback and hit regions. It knows nothing about files, native windows or GPU devices. A scene is rebuilt, not diffed as a widget tree.', 'Scene · Element · Event · Rect'],
  'xen-android-ime': ['Android text', 'Android only. The host builds the requested bridge to XenActivity. It owns the JNI reference and routes edits by session, so an old connection cannot overwrite a new field.', 'AndroidApp · InputConnection']
};
const routes = {
  crates: ['Crate map'],
  input: ['A press',
    ['Pointer up','Host','The host checks where the press started and ended. A release outside the control or a gesture already claimed by a drag is not an activation.','xen-ui · input'],
    ['Target','Scene','The interaction map resolves a target by kind and position, respecting modal shields. An action is a Copy + Eq value defined by the application.','xen-scene · Scene'],
    ['Dispatch','Application','The action arrives with Event::Press. The application decides whether to handle it.','Render::event'],
    ['State','Component','Switch::toggled turns the press and your current value into a new boolean. Store it in the application and return true.','xen-kit · Switch'],
    ['Redraw','Host','The host requests a new frame. The next composition reads the updated value and paints the new switch position.','xen-ui · Render::render']],
  frame: ['A frame',
    ['Compose','Application','The app paints elements into one scene. Controls register only the regions that need input. A frame deadline is optional.','Render::render'],
    ['Commands','Scene','Quad, Text, Image and Goo retain paint order and their clips. The scene clock is shared across the frame.','xen-scene · Primitive'],
    ['Prepare','Raster','Resolve text runs, reuse the glyph atlas, and turn merged shapes into coverage masks. Mark the regions that changed.','xen-ui · Raster::prepare'],
    ['Draw','Renderer','The CPU uses prepared instances directly. OpenGL ES and Vulkan upload changed regions and use the same GPU shader.','Software · OpenGl · Vulkan'],
    ['Present','Surface','Present on the selected surface. Without another deadline or redraw request, the host waits for input.','xen-ui · host']],
  text: ['A text edit',
    ['Focus','Application','A field press activates the editor. Return its ID and mutable reference from the editor hook.','Render::editor'],
    ['Platform','Text input','Desktop receives window events. On Android an application may opt into the packaged native bridge.','Render::native_ime'],
    ['Edit','Editor','Text, composition and selection update before notification. A password field masks its painted text.','xen-ui · Editor'],
    ['Notify','Application','The active target receives Event::Input(Input::Type). Read the current value; do not insert it a second time.','Render::event'],
    ['Respond','Component','A field can show validation on change and save on Submit. Blur and Dismiss are not submissions.','xen-kit · TextField']]
};
let packages, items, links, mode, active;
function button(name, activate) {
  const b=document.createElement('button'); b.textContent=name; b.onclick=activate; return b;
}
function add(tag, text){const n=document.createElement(tag); n.textContent=text;details.append(n);return n;}
function openView(next, id){
  if(location.hash === '#'+next+'/'+id) show();
  else location.hash=next+'/'+id;
}
function show(){
  const [name, id]=location.hash.slice(1).split('/');
  mode=Object.hasOwn(routes,name)?name:'crates';
  const isMap=mode==='crates';
  items=isMap?Object.keys(crates):routes[mode].slice(1).map((_,i)=>String(i+1));
  active=items.includes(id)?id:items[2];
  const index=items.indexOf(active);
  links=isMap?packages.flatMap(p=>p.dependencies.map(d=>[items.indexOf(p.name),items.indexOf(d)])):[[0,1],[1,2],[2,3],[3,4]];
  el('legend').textContent=isMap?'Arrow = depends on · Android edge is conditional':'Arrow = next step · select a step';
  for(const b of el('paths').children)b.setAttribute('aria-pressed',String(b.dataset.mode===mode));
  const focused=el('nodes').contains(document.activeElement);
  el('nodes').replaceChildren();
  const positions=isMap?[[26,16],[74,16],[50,50],[26,84],[74,84]]:[[26,16],[74,16],[74,50],[26,50],[26,84]];
  items.forEach((key,i)=>{
    const [x,y]=positions[i];
    const b=button(isMap?key:routes[mode][i+1][0],()=>openView(mode,key));
    const small=document.createElement('small');small.textContent=isMap?crates[key][0]:'Step 0'+key;
    b.prepend(small);b.style.left=x+'%';b.style.top=y+'%';b.setAttribute('aria-pressed',String(active===key));el('nodes').append(b);
  });
  if(focused)el('nodes').children[index].focus({preventScroll:true});
  details.replaceChildren();
  const [title,subtitle,body,api]=isMap?[active,...crates[active]]:routes[mode][index+1];
  add('p',subtitle).className='kicker'; add('h2',title); add('p',body);add('code',api);
  if(isMap){
    const outgoing=packages.find(p=>p.name===active).dependencies;
    const incoming=packages.filter(p=>p.dependencies.includes(active)).map(p=>p.name);
    for(const [label,list] of [['Uses',outgoing],['Used by',incoming]]){
      add('h3',label);if(!list.length)add('span','No workspace crates');
      for(const key of list)details.append(button(key+' ↗',()=>openView(mode,key)));
    }
  }else{
    const next=items[(index+1)%items.length];details.append(button(index===4?'Start again ↺':'Next step →',()=>openView(mode,next)));
  }
  draw();
}
function draw(){
  if(!items)return;
  edges.innerHTML='<defs><marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5 0 10Z" fill="#edc587"/></marker></defs>';
  const nodes=el('nodes').children;
  for(const [a,b] of links){
    const p=nodes[a],q=nodes[b];const vertical=p.offsetTop!==q.offsetTop;
    const x=p.offsetLeft,y=p.offsetTop,u=q.offsetLeft,v=q.offsetTop;
    const sign=Math.sign(u-x), mid=(y+v)/2;
    const path=document.createElementNS('http://www.w3.org/2000/svg','path');
    path.setAttribute('d',vertical?'M'+x+' '+(y+p.offsetHeight/2)+' C'+x+' '+mid+' '+u+' '+mid+' '+u+' '+(v-q.offsetHeight/2-3):'M'+(x+sign*p.offsetWidth/2)+' '+y+' H'+(u-sign*(q.offsetWidth/2+3)));
    path.setAttribute('marker-end','url(#arrow)');path.setAttribute('class',a===items.indexOf(active)||b===items.indexOf(active)?'lit-edge':'edge');edges.append(path);
  }
}
try{
  const data=await (await fetch('architecture/map.json')).json();packages=data.packages;
  for(const [key,[label]] of Object.entries(routes)){
    const b=button(label,()=>openView(key,key==='crates'?'xen-ui':'1'));b.dataset.mode=key;el('paths').append(b);
  }
  addEventListener('hashchange',show);new ResizeObserver(draw).observe(chart);show();
}catch{details.textContent='The architecture snapshot could not load. Serve the site over HTTP and reload.';}
