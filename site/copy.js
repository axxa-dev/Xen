let timer;
export async function copy(value){
  if(!value)return;
  const box=document.getElementById('notice');clearTimeout(timer);
  try{await navigator.clipboard.writeText(value);box.textContent='Copied to clipboard';}
  catch{
    const area=document.createElement('textarea');box.replaceChildren(area);area.value=value;area.readOnly=true;area.select();
    try{if(!document.execCommand('copy'))throw Error();box.textContent='Copied to clipboard';}
    catch{box.prepend('Copy the selected text manually. ');const close=document.createElement('button');close.textContent='Close';close.onclick=()=>box.replaceChildren();box.append(close);return;}
  }
  timer=setTimeout(()=>box.replaceChildren(),1900);
}
const manifest=document.getElementById('deps'), extras=document.getElementById('extras');
document.getElementById('copydeps').onclick=()=>copy(manifest.textContent);

// The page holds a complete manifest; what is ticked is added to it in the same words and at the same version.
const whole=manifest.textContent, version=/"(=[^"]+)"/.exec(whole)[1];
function compose(){
  const on=[...extras.querySelectorAll('input:checked')], own=on.some(i=>i.value==='own-font');
  let text=whole;
  if(own)text=text
    .replace(/^xen = .*$/m,`# Without the bundled Noto Sans: the application registers faces of its own.\nxen = { package = "xen-ui", version = "${version}", default-features = false }`)
    .replace(/^xen-kit = .*$/m,`xen-kit = { version = "${version}", default-features = false }`);
  const more=on.filter(i=>i.dataset.note).map(i=>`# ${i.dataset.note}\n${i.value} = ${own&&i.value==='xen-draw'?`{ version = "${version}", default-features = false }`:`"${version}"`}\n`).join('');
  manifest.replaceChildren();
  for(const line of text.replace(/\n\n# The software/,`\n${more}\n# The software`).split(/(?<=\n)/)){
    const part=document.createElement('span');
    part.textContent=line;
    part.className=line.startsWith('#')?'comment':line.startsWith('[')?'kw':'';
    manifest.append(part);
  }
}
extras.hidden=false;extras.onchange=compose;compose();
