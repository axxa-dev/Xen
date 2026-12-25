import { copy } from './copy.js';
import { openStudio, visualize } from './studio.js';
import { player } from './motion.js';

const $ = id => document.getElementById(id);
const stage = $('stage');
const entries = {
  segments:['Tabs, segmented','Select a period. Change direction while the marker is moving.','Action::Choose(index)','The selected index changes immediately. The marker owns only the moving picture, so reversing a choice does not jump to the beginning.'],
  pull:['Switch, pull motion','Tap the free word or drag it to the right. Wait for it to land before pulling again.','Action::Toggle','SwitchState::handle accepts one transfer at a time. Input during the pull is discarded, never queued or reversed.'],
  button:['Button','Press Add star or focus it and hit Space.','Action::Add','Count a completed press, not a pointer down. A drag off the button should not commit an action.'],
  switch:['Switch','Turn the sound setting on or off.','Action::Toggle','Switch::toggled returns the opposite value only for a press. Store the new boolean in your app.'],
  slider:['Slider','Drag across the track to change the value.','Action::Level','Accept Start to capture the drag. Slider::changed maps the pointer into 0–100, even when it travels outside the track.'],
  tabs:['Tabs','Choose one of the three views.','Action::Choose(index)','Map each tab index to an action at composition time. Use the resulting index to change panels or filter data.'],
  field:['TextField','Type a name, then press Enter to save it.','Action::Title','Activate the editor on Press. The host updates the editor before sending Type; read the value instead of inserting the text again.'],
  list:['List','Scroll through 1,000 stars, then select a row.','Action::Scroll / Choose(index)','Scroll belongs to the list. A press belongs to a row. Keep those IDs separate so scrolling does not select a star.'],
  dialog:['Dialog','Open the panel. Close it or press outside.','Action::Open / Close','The modal shields earlier controls. Route the close button, outside presses and Back to the same Close action.'],
  custom:['Custom element','Choose a rating by pressing a bar.','Action::Rate(value)','Bind the bar number to a press with on_press. This creates a domain event without adding a new variant to XEN.']
};
function node(tag,parent,content,cls){
  const n=document.createElement(tag);parent.append(n);
  if(content!=null)n.textContent=content;
  if(cls)n.className=cls;
  return n;
}
function control(parent,label,fn){const b=node('button',parent,label);b.onclick=fn;return b;}
function pressed(button,on){button.setAttribute('aria-pressed',String(on))}
const buttons={};
for(const [id,[name]] of Object.entries(entries))buttons[id]=control($('choices'),name,()=>{
  if(id===current)return;
  history.replaceState(null,'','#try-'+id);select(id);
});
for(const [i,b] of Object.values(buttons).entries()){const icon=document.createElement('span');icon.setAttribute('aria-hidden','true');icon.textContent=['◉','⇄','▣','◒','⊶','⊟','T','☷','▤','✧'][i];b.prepend(icon)}
let current, part='render', program='', trace=0, motion;
function report(event,state,description=entries[current][3]) {
  if(!matchMedia('(prefers-reduced-motion: reduce)').matches && !event.includes('Move') && !event.includes('Scroll')) {
    $('signal').animate([{opacity:.4,transform:'translateX(-5px)'},{opacity:1,transform:'none'}],{duration:290});
  }
  $('signal').textContent=event;
  $('state').textContent=state;
  $('meaning').textContent=description;
  $('count').textContent=++trace+' received';
}
function toggle(pull){
  let value=false;
  const wrap=node('div',stage,null,pull?'sprite pull':'sound');
  if(pull){
    const canvas=node('canvas',wrap);canvas.width=384;canvas.height=76;
    motion=player(canvas,true);
  }
  function activate(gesture) {
    if(pull && motion.pulling)return;
    value=!value;sync();visualize(current,value);motion?.select(Number(value));
    report('Toggle  ←  '+gesture,'on = '+value+(pull?'   /   '+(value?'Archive':'Inbox'):''));
  }
  const toggleButton=control(wrap,'',e=>{
    // Pointer activation is resolved on release. Keep keyboard/AT clicks.
    if(!pull || e.detail===0)activate('Event::Press');
  });
  if(pull){
    let down;
    toggleButton.onpointerdown=e=>{
      if(!e.isPrimary || e.button!==0 || motion.pulling)return;
      down=e;
      toggleButton.setPointerCapture(e.pointerId);
    };
    toggleButton.onlostpointercapture=()=>{down=null};
    toggleButton.onpointerup=e=>{
      if(!down || e.pointerId!==down.pointerId)return;
      const dx=e.clientX-down.clientX, dy=Math.abs(e.clientY-down.clientY);
      down=null;
      const rect=toggleButton.getBoundingClientRect();
      const tap=Math.max(Math.abs(dx),dy)<24 && e.clientX>=rect.left && e.clientX<rect.right && e.clientY>=rect.top && e.clientY<rect.bottom;
      if(tap || (dx>=24 && dx>dy))activate('DragPhase::End');
    };
  }
  function sync(){
    toggleButton.textContent=pull?(value?'Inbox':'Archive'):'Sound '+(value?'on':'off');
    if(pull)toggleButton.setAttribute('aria-label','Select '+toggleButton.textContent);
    else{toggleButton.setAttribute('role','switch');toggleButton.setAttribute('aria-checked',String(value));}
  }
  sync();
}
function options(id){
  const custom=id==='custom', slime=id==='segments';
  const labels=custom?[1,2,3,4,5]:slime?['Day','Week','Month']:['Orbit','Surface','Signal'];
  const wrap=node('div',stage,null,slime?'sprite segments':custom?'rating':'tabs');
  if(slime){const c=node('canvas',wrap);c.width=384;c.height=76;motion=player(c,false);}
  const items=labels.map((label,i)=>{
    const b=control(wrap,label,()=>{
      set(i);visualize(id,custom?i+1:i);motion?.select(i);
      report((custom?'Rate('+(i+1):'Choose('+i)+')  ←  Event::Press',custom?'rating = '+(i+1):'selected = '+i+'   /   '+label);
    });
    if(custom)b.setAttribute('aria-label','Rate '+label+' of 5');
    return b;
  });
  function set(index){items.forEach((b,i)=>{pressed(b,i===index);if(custom)b.classList.toggle('filled',i<=index)})}
  set(custom?1:0);
}
function slider(){
  const wrap=node('label',stage,null,'slider');
  const value=node('span',wrap,'Brightness   35%');
  const range=node('input',wrap);range.type='range';range.min=0;range.max=100;range.value=35;
  const update=phase=>{
    visualize('slider',Number(range.value));
    value.textContent='Brightness   '+range.value+'%';
    report('Level  ←  DragPhase::'+phase,'level = '+range.value,
      ({Start:'Capture the pointer by accepting Start. Continue tracking even if it leaves the original bounds.',End:'Store the final value here. Use End for work you do not want to repeat on every move.',Cancel:'Cancel releases capture without a new value. The application can restore the old one if needed.'})[phase]);
  };
  range.onpointerdown=e=>{range.setPointerCapture(e.pointerId);update('Start')};
  range.oninput=()=>update('Move');range.onpointerup=()=>update('End');range.onpointercancel=()=>update('Cancel');
}
function field(){
  const wrap=node('div',stage,null,'field');
  const input=node('input',wrap);input.placeholder='Name a constellation';input.setAttribute('aria-label',input.placeholder);input.autocomplete='off';
  const status=node('span',wrap,'Saved: —');let saved='',closing=false;
  input.onfocus=()=>report('Title  ←  Event::Press','editing = true','The active editor supplies the text, caret and selection.');
  input.oninput=()=>{visualize('field',input.value);status.textContent=Array.from(input.value).length+' characters';report('Title  ←  Input::Type',status.textContent)};
  input.onkeydown=e=>{
    if(e.isComposing||!['Enter','Escape'].includes(e.key))return;
    const submit=e.key==='Enter';if(submit)saved=input.value;
    e.preventDefault();closing=true;input.blur();closing=false;
    report('Title  ←  Input::'+(submit?'Submit':'Cancel'),'editing = false',submit?'Commit the current text once. The sample remembers it separately from the editable draft.':'Leave editing without replacing the saved value.');
  };
  input.onblur=()=>{status.textContent='Saved: '+(saved||'—');if(!closing)report('Title  ←  Input::Blur','editing = false','The field lost focus. This is not a request to save.')};
}
function list(){
  const scroll=node('div',stage,null,'bank');scroll.tabIndex=0;scroll.setAttribute('aria-label','Stars');scroll.setAttribute('role','group');
  const track=node('div',scroll);let selected=0,first=-1;
  function paint(){
    const next=Math.max(0,Math.floor(scroll.scrollTop/40)-1);if(next===first)return;first=next;
    track.replaceChildren();
    for(let i=next;i<Math.min(1000,next+7);i++){
      const b=control(track,'Star '+String(i+1).padStart(4,'0'),()=>{
        selected=i;visualize('list',i+1);for(const row of track.children)pressed(row,row===b);
        report('Choose('+i+')  ←  Event::Press','selected = '+i,'The action carries the absolute index, even after scrolling.');
      });
      b.style.top=i*40+'px';pressed(b,i===selected);
    }
  }
  paint();scroll.onscroll=()=>{paint();report('Scroll  ←  Event::Scroll','first visible row = '+Math.floor(scroll.scrollTop/40))};
}
function dialog(){
  const open=control(stage,'Review',()=>{visualize('dialog',true);open.hidden=true;overlay.hidden=false;close.focus({preventScroll:true});report('Open  ←  Event::Press','open = true')});
  const overlay=node('div',stage,null,'overlay');overlay.hidden=true;
  const panel=node('div',overlay);panel.setAttribute('role','dialog');panel.setAttribute('aria-label','Review');node('p',panel,'Ready for launch?');
  function dismiss(){visualize('dialog',false);overlay.hidden=true;open.hidden=false;open.focus({preventScroll:true});report('Close  ←  Event::Press','open = false','The dismissal action updates your state. The next frame omits the panel.');}
  const close=control(panel,'Close',dismiss);overlay.onclick=e=>{if(e.target===overlay)dismiss()};overlay.onkeydown=e=>{if(e.key==='Escape'){e.preventDefault();dismiss()}};
}
function preview(id){
  visualize(id);
  $('filename').textContent=id+'.rs';
  motion?.destroy();motion=null;stage.replaceChildren();
  const [name,hint,action,description]=entries[id];
  $('piece').textContent=name;$('hint').textContent=hint;
  $('meaning').textContent=description;$('signal').textContent=action;
  trace=0;$('count').textContent='Waiting for input';$('state').textContent='';
  const animated=['segments','pull'].includes(id);
  $('timeline').hidden=!animated;
  $('model').textContent=animated?'XEN Headless frames · browser interaction and event illustration':'Interactive browser illustration · not a native input trace';
  if(id==='button'){
    let stars=0;const b=control(stage,'Add star  ·  0',()=>{b.textContent='Add star  ·  '+(++stars);visualize('button',stars);report('Add  ←  Event::Press','count = '+stars)});
  }else if(id==='switch'||id==='pull')toggle(id==='pull');
  else if(['segments','custom','tabs'].includes(id))options(id);
  else ({field,list,dialog,slider})[id]();
}
function showCode(){
  for(const b of $('views').children)pressed(b,b.dataset.part===part);
  const start=program.indexOf('    fn '+part+'(');
  const end=program.indexOf('\n    }',start)+6;
  const content=part==='main'?program:program.slice(start,end).replace(/^    /gm,'');
  const code=$('source');code.replaceChildren();code.parentElement.scrollTop=0;code.parentElement.scrollLeft=0;
  for(const word of content.split(/(\/\/[^\n]*|"[^"\n]*"|\b(?:fn|impl|use|self|let|mut|if|else|match|return|struct|enum|type|true|false)\b|\b[A-Z]\w*|\b(?:0x[0-9a-f]+|[0-9]+)\b)/g)){
    if(!word)continue;
    if(!content)break;
    node('span',code,word,word.startsWith('//')?'comment':/^['"0-9]/.test(word)?'lit':/^[A-Z]/.test(word)?'type':/^[a-z]+$/.test(word)?'kw':'');
  }
}
async function select(id){
  if(!Object.hasOwn(entries,id))id='segments';
  openStudio();current=id;program='';part='render';
  for(const [key,b] of Object.entries(buttons))pressed(b,key===id);
  preview(id);showCode();$('source').textContent='Loading example…';
  const path='examples/'+id+'.rs';$('download').href=path;
  try{
    const response=await fetch(path);if(!response.ok)throw Error();
    const rust=await response.text();if(current!==id)return;
    if(!rust.includes('fn main('))throw Error();
    program=rust;showCode();
  }catch{if(current===id)$('source').textContent='Unable to load Rust source. Open the example with the download link below.';}
}
$('copy').onclick=()=>copy(program&&$('source').textContent);
$('full').onclick=()=>copy(program);
$('reset').onclick=()=>preview(current);
for(const b of $('views').children)b.onclick=()=>{part=b.dataset.part;showCode()};
function route(){
  const id=location.hash.slice(5);
  if(location.hash.startsWith('#try-')&&Object.hasOwn(entries,id)){
    select(id);$('try').scrollIntoView();
  }else if(!current)select('segments');
  else if(location.hash==='#try')openStudio();
}
addEventListener('hashchange',route);route();
