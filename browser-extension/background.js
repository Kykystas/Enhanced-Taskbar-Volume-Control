'use strict';
const hostName = 'com.kykystas.etvc.browser';
let port, reconnect, enabled=true, status='Connecting…', revision=0, seq=0, sampling=false, dirty=false, recovering=false, retryAfter=0; let toggleChain=Promise.resolve();
const levels = new Map(), pending = new Map(), navigation = new Map(), adjusted=new Set(), probed=new Map(), unsupported=new Map();
const chromeApi=chrome;
const urlAllowed = t=> /^https?:\/\//i.test(t?.url || '');
function send(v) { try {port?.postMessage(v);} catch {} }
async function snapshot() {
 if(sampling){dirty=true;return;}
 sampling=true;
 try {
  do{
   dirty=false;
   const source=port;
   const wins=await chromeApi.windows.getAll({populate:true,windowTypes:['normal']});
   if(!source || source!==port || !enabled)continue;
   send({kind:'snapshot',seq:++seq,windows:wins.filter(w=>!w.incognito).map(w=>({id:w.id,x:w.left,y:w.top,width:w.width,height:w.height,
    tabs:(w.tabs||[]).map(t=>({id:t.id,index:t.index,nav:navigation.get(t.id)||0,title:t.title||'',active:t.active,
     allowed:urlAllowed(t)&&!t.incognito,gain:levels.get(t.id)??100})).sort((a,b)=>a.index-b.index)}))});
  }while(dirty);
 }catch{}finally{sampling=false;}
}
async function recover() {
 const tabs=new Set([...adjusted,...levels.keys(),...pending.keys()]);
 await Promise.all([...tabs].map(id=>new Promise(resolve=>{
  enqueue(id,async()=>{
   try{await applyToTab(id,100);levels.delete(id);adjusted.delete(id);await badge(id,100);}catch{}
   resolve();
  });
 })));
 await save();
}
async function connect() {
 if(!enabled || port || recovering || Date.now()<retryAfter)return;
 try {
  const local=chromeApi.runtime.connectNative(hostName);
  port=local; status='Connecting to Windows companion…';
  local.onMessage.addListener(m=>{if(port===local)handle(m);});
  local.onDisconnect.addListener(async()=>{
   const error=chromeApi.runtime.lastError;
   if(port!==local)return;
   port=null;revision++;retryAfter=Date.now()+2500;status=error?.message||'Companion disconnected';
   recovering=true;await recover();recovering=false;clearTimeout(reconnect);
   if(enabled)reconnect=setTimeout(connect,2500);
  });
  await snapshot();
 }catch(e){port=null;retryAfter=Date.now()+2500;status=e.message;if(enabled)reconnect=setTimeout(connect,2500);}
}
function validMessage(m,epoch) {
 return enabled&&revision===epoch&&port&&Number.isInteger(m.tab)&&Number.isInteger(m.window)&&Number.isInteger(m.index)&&
  Number.isInteger(m.nav)&&Number.isInteger(m.request)&&Number.isInteger(m.delta)&&Math.abs(m.delta)<=1000&&Number.isInteger(m.expires)&&Date.now()<=m.expires&&m.nav===(navigation.get(m.tab)||0);
}
async function validate(m,epoch) {
 if(!validMessage(m,epoch))return;
 try {
  const t=await chromeApi.tabs.get(m.tab);
  if(validMessage(m,epoch)&&t.windowId===m.window&&t.index===m.index&&t.title===m.title&&urlAllowed(t)&&!t.incognito)return t;
 }catch{}
}
function mediaControl(percent) {
 // This function only runs in the isolated world on the explicitly selected tab.
 const tag='__etvcBrowserMediaState';
 if(percent===null){
  const media=Array.from(document.querySelectorAll('audio,video')).filter(e=>!e.paused&&!e.ended&&(e.currentSrc||e.srcObject));
  const blocked=media.filter(e=>globalThis[tag]?.entries?.get(e)?.blocked).length;
  return {count:media.length-blocked,blocked};
 }
 let state=globalThis[tag];
 if(!state){
  if(percent===100)return Array.from(document.querySelectorAll('audio,video')).filter(e=>!e.paused&&!e.ended&&(e.currentSrc||e.srcObject)).length;
  const entries=new Map();
  state={gain:1,entries};
  state.apply=(e,entry)=>{
   const target=Math.min(1,Math.max(0,entry.base*state.gain));
   if(entry.blocked&&state.gain!==1)return;
   entry.expected=target;
   if(Math.abs(e.volume-target)>0.00001)e.volume=target;
  };
  state.scan=()=>{
   for (const e of document.querySelectorAll('audio,video')){
    if(entries.has(e))continue;
    const entry={base:e.volume,expected:e.volume,conflicts:[],blocked:false};
    entry.change=()=>{
     if(Math.abs(e.volume-entry.expected)<0.00001)return;
     const now=Date.now();entry.conflicts=entry.conflicts.filter(t=>now-t<1000);entry.conflicts.push(now);
     if(entry.conflicts.length>8){entry.blocked=true;entry.base=e.volume;return;}
     if(entry.blocked){entry.base=e.volume;return;}
     // Keep the player's new volume as its baseline rather than fight its controls.
     entry.base=e.volume;
     state.apply(e,entry);
    };
    entries.set(e,entry);e.addEventListener('volumechange',entry.change);state.apply(e,entry);
   }
   for (const [e,entry] of entries) if(!e.isConnected){e.removeEventListener('volumechange',entry.change);e.volume=entry.base;entries.delete(e);}
  };
  state.observer=new MutationObserver(state.scan);
  state.observer.observe(document,{subtree:true,childList:true});
  globalThis[tag]=state;
 }
 state.gain=percent/100;state.scan();
 for(const [e,entry] of state.entries)state.apply(e,entry);
 const count=Array.from(state.entries).filter(([e,en])=>!en.blocked&&!e.paused&&!e.ended&&(e.currentSrc||e.srcObject)).length;
 if(percent===100){for(const [e,entry] of state.entries)e.removeEventListener('volumechange',entry.change);state.observer.disconnect();delete globalThis[tag];}
 return count;
}
async function probeTab(tab){
 const result=await chromeApi.scripting.executeScript({target:{tabId:tab,allFrames:true},func:mediaControl,args:[null]});
 const docs=result.map(r=>r.documentId);
 if(!docs.length||docs.some(id=>typeof id!=='string'||!id))return {count:0,blocked:0,docs:[]};
 return {count:result.reduce((sum,r)=>sum+(Number(r.result?.count)||0),0),blocked:result.reduce((sum,r)=>sum+(Number(r.result?.blocked)||0),0),docs};
}
async function applyToTab(tab, percent, documents=null) {
 const target=documents?{tabId:tab,documentIds:documents}:{tabId:tab,allFrames:true};
 const result=await chromeApi.scripting.executeScript({target,func:mediaControl,args:[percent]});
 return result.reduce((sum,r)=>sum+(Number(r.result)||0),0);
}
async function badge(tab,gain){try{await chromeApi.action.setBadgeText({tabId:tab,text:gain===100?'':String(gain)});}catch{}}
function enqueue(tab, task) {
 const before=pending.get(tab)||Promise.resolve();
 const next=before.catch(()=>{}).then(task);
 pending.set(tab,next);
 next.finally(()=>{if(pending.get(tab)===next)pending.delete(tab);}).catch(()=>{});
}
function handle(m) {
 if(m.kind==='ready'){status='Connected to Windows companion';snapshot();return;}
 if(m.kind!=='probe' && m.kind!=='adjust')return;
 const epoch=revision,source=port;
 const respond=v=>{if(source===port)try{source?.postMessage(v);}catch{}};
 if(!validMessage(m,epoch)){respond({kind:'reply',request:m.request,ok:false,reason:'stale or unsupported tab'});return;}
 enqueue(m.tab,async()=>{
  let t, attempted=false,old=100,docs=null;
  const reject=reason=>respond({kind:'reply',request:m.request,ok:false,reason});
  try{
   t=await validate(m,epoch);
   if(!t){reject('stale or unsupported tab');return;}
   if(m.kind==='probe'){
    if(unsupported.get(t.id)===m.nav){reject('player conflicts with volume control');return;}
    const {count,blocked,docs}=await probeTab(t.id);
    if(!validMessage(m,epoch)){reject('stale probe');return;}
    if(blocked>0){unsupported.set(t.id,m.nav);probed.delete(t.id);try{await applyToTab(t.id,100,docs);levels.delete(t.id);adjusted.delete(t.id);await badge(t.id,100);await save();}catch{} reject('player conflicts with volume control');return;}
    if(count>0)probed.set(t.id,{docs,nav:m.nav,at:Date.now()});else probed.delete(t.id);
    respond({kind:'reply',request:m.request,ok:count>0,count,gain:levels.get(t.id)??100});
    return;
   }
   const probe=probed.get(t.id);
   if(!probe||probe.nav!==m.nav||Date.now()-probe.at>1800){reject('document probe expired');return;}
   docs=probe.docs;old=levels.get(t.id)??100;
   const gain=Math.min(100,Math.max(0,old+Math.trunc(m.delta)));
   attempted=true;adjusted.add(t.id);
   // Persist possible partial adjustments before script injection.
   await save();
   if(!validMessage(m,epoch)){if(old===100)adjusted.delete(t.id);await save();reject('expired request');return;}
   const count=await applyToTab(t.id,gain,docs);
   // Disable/disconnect drains this queue. Never let a late request recommit gain.
   if(!validMessage(m,epoch)||count<1){
    const target=enabled&&port&&revision===epoch?old:100;
    try{await applyToTab(t.id,target,docs);if(target===100){levels.delete(t.id);adjusted.delete(t.id);}}catch{}
    await save();reject(count<1?'no playing HTML media':'expired request');return;
   }
   if(gain===100){levels.delete(t.id);adjusted.delete(t.id);}else levels.set(t.id,gain);
   await save(); await badge(t.id,gain);
   respond({kind:'reply',request:m.request,ok:true,count,gain});
  }catch{
   if(attempted&&t){
    try{const target=enabled&&port&&revision===epoch?old:100;await applyToTab(t.id,target,docs);if(target===100){levels.delete(t.id);adjusted.delete(t.id);}}catch{}
    await save();
   }
   reject('injection unavailable');
  }
 });
}
async function start(){
 const p=await chromeApi.storage.local.get('enabled'); enabled=p.enabled!==false;
 const s=await chromeApi.storage.session.get(['levels','adjusted']);
 for(const [k,v] of Object.entries(s.levels||{})) levels.set(Number(k),v);
 for(const id of s.adjusted||[])adjusted.add(Number(id));
 // A service-worker restart must not strand media reductions.
 if(levels.size||adjusted.size)await recover();
 if(enabled)connect(); else status='Disabled';
}
async function save() {try{await chromeApi.storage.session.set({levels:Object.fromEntries(levels),adjusted:[...adjusted]});}catch{}}
for(const ev of [chromeApi.tabs.onCreated,chromeApi.tabs.onMoved,chromeApi.tabs.onAttached,chromeApi.tabs.onDetached,chromeApi.tabs.onActivated,chromeApi.windows.onCreated,chromeApi.windows.onRemoved,chromeApi.windows.onFocusChanged]){
 ev?.addListener(()=>snapshot());
}
chromeApi.windows.onBoundsChanged?.addListener(()=>snapshot());
chromeApi.tabs.onRemoved.addListener(id=>{levels.delete(id);adjusted.delete(id);navigation.delete(id);probed.delete(id);unsupported.delete(id);save();snapshot();});
chromeApi.tabs.onUpdated.addListener((id,changed,tab)=>{
 if(changed.url!==undefined||changed.status==='loading'){navigation.set(id,(navigation.get(id)||0)+1);probed.delete(id);unsupported.delete(id);}
 if(changed.title!==undefined||changed.url!==undefined||changed.status!==undefined) snapshot();
 if(changed.status==='complete'&&levels.has(id)&&enabled&&urlAllowed(tab)){
  const epoch=revision,nav=navigation.get(id)||0;
  enqueue(id,async()=>{if(!enabled||revision!==epoch||nav!==(navigation.get(id)||0))return;try{await applyToTab(id,levels.get(id));}catch{}});
 }
});
chromeApi.runtime.onMessage.addListener((m,_sender,reply)=>{
 if(m.action==='state'){reply({enabled,status,levels:Object.fromEntries(levels)});return;}
 if(m.action==='toggle'){
  toggleChain=toggleChain.catch(()=>{}).then(async()=>{
   enabled=!!m.enabled;revision++;await chromeApi.storage.local.set({enabled});
   if(!enabled){clearTimeout(reconnect);const oldPort=port;port=null;oldPort?.disconnect();await recover();status=adjusted.size?'Disabled — reload affected tabs to restore volume':'Disabled';}
   else{retryAfter=0;connect();}
   reply({enabled,status});
  });return true;
 }
});
setInterval(()=>{if(enabled){connect();snapshot();}},1000);
start();
