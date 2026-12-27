const byId = id => document.getElementById(id);
const studio = byId('studio');
const launch = byId('launch');
const mini = byId('mini');
const zoom = byId('zoom');
const inspect = byId('inspect');
const editor = byId('editor');
const workspace = byId('workspace');
const setLabel = (el, name) => { el.title = name; el.setAttribute('aria-label', name); };
const background = [...document.querySelectorAll('body > header, body > footer, main > section:not(#try), #try > :not(.desktop), .skip')];
function maximize(full) {
  studio.classList.toggle('expanded', full);
  for(const section of background) section.inert = full;
  document.body.classList.toggle('window-open', full);
  setLabel(zoom,full?'Restore size':'Expand');
}
function minimize(small) {
  if(small) maximize(false);
  workspace.hidden = small;
  inspect.disabled = small;
  setLabel(mini, small?'Restore window':'Minimize');
  mini.textContent=small?'+':'−';
}
export function openStudio() {
  studio.hidden=false;launch.hidden=true;minimize(false);
}
launch.onclick=()=>{openStudio();mini.focus()};
byId('close').onclick=()=>{
  maximize(false);studio.hidden=true;launch.hidden=false;launch.focus();
};
mini.onclick=()=>minimize(!workspace.hidden);
zoom.onclick=()=>{minimize(false);maximize(!studio.classList.contains('expanded'))};
inspect.onclick=()=>{
  editor.hidden=!editor.hidden;
  studio.classList.toggle('preview-only',editor.hidden);
  inspect.setAttribute('aria-pressed',String(!editor.hidden));
  if(!editor.hidden && matchMedia('(max-width: 760px)').matches)editor.scrollIntoView({block:'start'});
};
document.addEventListener('keydown',e=>{
  if(e.key==='Escape' && !e.defaultPrevented && studio.classList.contains('expanded')){
    maximize(false);zoom.focus();
  }
});
// A small oscilloscope for the application state. It is not a GPU benchmark.
const canvas=byId('instrument').querySelector('canvas');
const caption=byId('instrument').querySelector('span');
const ctx=canvas.getContext('2d');
ctx.scale(2,2);
const defaults = {slider:35, custom:2, field:'', list:1};
export function visualize(id,value=defaults[id]??0) {
  const color=getComputedStyle(document.documentElement).getPropertyValue('--gold').trim();
  ctx.clearRect(0,0,360,100);
  ctx.strokeStyle='#ffffff12';ctx.lineWidth=.6;
  for(let i=0;i<360;i+=20){ctx.beginPath();ctx.moveTo(i,0);ctx.lineTo(i,100);ctx.stroke()}
  for(let i=10;i<100;i+=20){ctx.beginPath();ctx.moveTo(0,i);ctx.lineTo(360,i);ctx.stroke()}
  ctx.strokeStyle=color;ctx.fillStyle=color;
  const dot=(x,y,r)=>{ctx.beginPath();ctx.arc(x,y,r,0,Math.PI*2);ctx.fill()};
  const wave=(phase,amp,cycles)=>{
    ctx.beginPath();
    for(let i=0;i<=360;i++)ctx.lineTo(i,43+amp*Math.sin(i/360*Math.PI*cycles+phase)*Math.sin(i/360*Math.PI));
    ctx.stroke();
  };
  switch(id){
    case 'segments':case 'tabs':case 'switch':
      for(let j=0;j<12;j++){
        ctx.globalAlpha=1-j/12;
        wave(.095*j+Number(value),id==='switch'?(value?34:0):28-j*.55,id==='switch'?28:3+value*4);
        ctx.globalAlpha=1;
      }
      caption.textContent=id==='switch'?(value?'Signal on':'Silence'):(id==='tabs'?['Orbit','Surface','Signal']:['Day','Week','Month'])[value]+' / waveform';
      break;
    case 'slider':case 'custom':
      for(let i=0;i<50;i++){
        const h=7+47*(.5+.5*Math.sin(i*.27))*(.8+.2*Math.cos(i*.98));
        ctx.globalAlpha=i<(id==='slider'?value/2:value*10)?1:.15;
        ctx.fillRect(6+7*i,44-h/2,4,h);
      }
      ctx.globalAlpha=1;caption.textContent=id==='slider'?value+'% brightness':value+' / 5';break;
    case 'pull':case 'dialog':
      for(let j=0;j<5;j++){
        ctx.beginPath();ctx.ellipse(180,41,98-j*10,8+j*4,(j-2)*.14,0,Math.PI*2);ctx.stroke();
      }
      dot(value?278:82,41,6);caption.textContent=id==='pull'?(value?'Archive':'Inbox'):(value?'In review':'Standby');break;
    default:{
      let seed=id==='field'?Array.from(value).reduce((a,c)=>a+c.codePointAt(0),11):id==='list'?value:12;
      const rand=()=>{seed=(seed*16807)%2147483647;return seed/2147483647};
      for(let j=0;j<90;j++){ctx.globalAlpha=rand()*.65;dot(rand()*360,rand()*76,rand()*1.3)}
      ctx.globalAlpha=1;const n=id==='button'?Math.min(value,100):7;
      const pts=Array.from({length:n},()=>[rand()*316+22,rand()*54+15]);
      ctx.beginPath();for(const pt of pts)ctx.lineTo(...pt);ctx.stroke();
      for(const pt of pts)dot(...pt,2.4);
      caption.textContent=id==='button'?value+' stars':id==='list'?'Star '+String(value).padStart(4,'0'):value||'Unnamed';
    }
  }
}
