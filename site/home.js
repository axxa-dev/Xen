import './art.js?v=8d6b1e028e';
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
}
