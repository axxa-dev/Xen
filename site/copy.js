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
document.getElementById('copydeps').onclick=()=>copy(document.getElementById('deps').textContent);
