'use strict';
// Isolated JS regression suite: never starts a browser, edits profiles, or connects to a native host.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const srcPath = process.argv[2] || path.join(__dirname, '../browser-extension/background.js');
const source = fs.readFileSync(srcPath, 'utf8');
const flush = async (count=5) => { for(let i=0;i<count;i++) await new Promise(resolve=>setImmediate(resolve)); };
function makeMediaFixture(initial, conflict=false) {
  const events=[], callbacks=[]; let writes=0;
  class Observer { constructor(cb){ callbacks.push(cb); } observe(){} disconnect(){} }
  class Media {
    constructor(v){this.val=v;this.isConnected=true;this.paused=false;this.ended=false;this.currentSrc='fixture';this.ev=new Map();}
    get volume(){return this.val;}
    set volume(v){this.val=v;writes++;events.push(()=>{this.ev.get('volumechange')?.();if(conflict&&this.val!==1)this.volume=1;});}
    addEventListener(k,v){this.ev.set(k,v);} removeEventListener(k){this.ev.delete(k);}
  }
  const media=new Media(initial),nodes=[media];
  const context=vm.createContext({document:{querySelectorAll:()=>nodes},MutationObserver:Observer,Date:{now:()=>1}});
  const fn=source.substring(source.indexOf('function mediaControl('),source.indexOf('async function probeTab('));
  vm.runInContext(fn,context);
  const set=n=>vm.runInContext(`mediaControl(${n})`,context);
  function drain(){let processed=0;while(events.length&&processed<500){events.shift()();processed++;}assert.equal(events.length,0,'volumechange loop must terminate');return processed;}
  return {media,nodes,callbacks,set,drain,writes:()=>writes};
}
async function makeBridgeFixture(scenario, options={}) {
  let gain=100, now=1234, calls=[], handlers={}, injectCount=0;
  const event=name=>({addListener(fn){handlers[name]=fn;}});
  let release, enter;const gate=new Promise(r=>release=r), entered=new Promise(r=>enter=r);
  const port={postMessage(v){calls.push(v)},onMessage:event('nativeMessage'),onDisconnect:event('nativeDisconnect'),disconnect(){}};
  const chrome={runtime:{connectNative:()=>port,onMessage:event('message')},
    storage:{local:{get:async()=>({}),set:async()=>{}},session:{get:async()=>({}),set:async()=>{}}},
    tabs:{get:async()=>({id:42,index:0,windowId:7,title:'test',url:'https://test.local'}),onCreated:event('created'),onMoved:event('moved'),onAttached:event('attached'),onDetached:event('detached'),onActivated:event('active'),onRemoved:event('gone'),onUpdated:event('updated')},
    windows:{getAll:async()=>[],onCreated:event('winCreate'),onRemoved:event('winGone'),onFocusChanged:event('winFocus'),onBoundsChanged:event('bounds')},
    scripting:{executeScript:async(req)=>{
      const val=req.args[0]; calls.push({inject:val,documentIds:req.target.documentIds||null});
      if(val===null)return[{documentId:options.missingDocumentId?undefined:'test-doc-1',result:{count:1,blocked:0}}];
      gain=val; injectCount++;
      if(val===95){if(scenario==='partial') throw Error('simulated partial injection');enter();await gate;}
      return[{documentId:'test-doc-1',result:1}];
    }},action:{setBadgeText:async()=>{}}};
  const newCalls=[];const replacementPort={postMessage(v){newCalls.push(v);},disconnect(){}};
  const context=vm.createContext({chrome,console,replacementPort,Date:{now:()=>now},setTimeout:()=>0,clearTimeout:()=>{},setInterval:()=>0});
  vm.runInContext(source,context);await flush();
  const base={tab:42,window:7,index:0,nav:0,expires:now+850,title:'test'};
  if(!options.noProbe){handlers.nativeMessage({...base,kind:'probe',request:100,delta:0});await flush();}
  return {gain:()=>gain,calls,handlers,state:()=>JSON.parse(vm.runInContext('JSON.stringify({enabled,levels:[...levels],adjusted:[...adjusted]})',context)),
    adjust:request=>handlers.nativeMessage({...base,kind:'adjust',request,delta:-5}),release,entered,expire:()=>{now+=3000},injectCount:()=>injectCount,newCalls,
    replacePort:()=>vm.runInContext('revision++; port=replacementPort;',context),
    sampleWindows:async(windows)=>{chrome.windows.getAll=async()=>windows;await vm.runInContext('snapshot()', context);await flush();}};
}
function cleared(f){assert.equal(f.gain(),100);assert.deepEqual(f.state().levels,[]);assert.deepEqual(f.state().adjusted,[]);}
async function withBridge(scenario){
  const f=await makeBridgeFixture(scenario);assert.equal(f.calls.find(c=>c.request===100).ok,true,'prior document probe must succeed');f.adjust(1);
  if(scenario==='disable'){await f.entered;const disabled=new Promise(resolve=>f.handlers.message({action:'toggle',enabled:false},{},resolve));await flush();f.release();await disabled;assert.equal(f.state().enabled,false);}
  else if(scenario==='expiry'){await f.entered;f.adjust(2);f.expire();f.release();}
  else if(scenario==='navigation'){await f.entered;f.handlers.updated(42,{status:'loading'},{id:42,url:'https://other.local'});f.release();}
  await flush();cleared(f);
  assert.deepEqual(f.calls.find(c=>c.inject===95).documentIds,['test-doc-1'],'volume changes must target the probed document ID');
  assert.equal(f.calls.filter(c=>c.inject===95).length,1,'no stale second injection');
  if(scenario!=='disable')assert.equal(f.calls.find(c=>c.request===1).ok,false,'failed/expired/in-flight navigated request must not be reported success');
}
const cases=[
  ['disable during in-flight adjust restores volume',()=>withBridge('disable')],
  ['partial injection failure rolls back old volume',()=>withBridge('partial')],
  ['expired queued wheel request does not execute',()=>withBridge('expiry')],
  ['navigation during injection rolls back old state',()=>withBridge('navigation')],
  ['detach/reinsert retains original player baseline',()=>{const f=makeMediaFixture(.8);f.set(50);f.drain();assert.equal(f.media.volume,.4);f.media.isConnected=false;f.nodes.pop();f.callbacks[0]();f.drain();f.media.isConnected=true;f.nodes.push(f.media);f.callbacks[0]();f.drain();assert.equal(f.media.volume,.4);f.set(100);f.drain();assert.equal(f.media.volume,.8);} ],
  ['conflicting page cannot spin and probe declines it',()=>{const f=makeMediaFixture(1,true);f.set(50);f.drain();assert.equal(f.media.volume,1);assert.ok(f.writes()<=20);assert.deepEqual(JSON.parse(JSON.stringify(f.set(null))),{count:0,blocked:1});assert.equal(f.set(40),0);} ],
  ['adjust without prior document probe is rejected',async()=>{const f=await makeBridgeFixture('noProbe',{noProbe:true});f.adjust(1);await flush();assert.equal(f.injectCount(),0);assert.equal(f.calls.find(c=>c.request===1).ok,false);} ],
  ['old browser without document identity fails closed',async()=>{const f=await makeBridgeFixture('missing',{missingDocumentId:true});assert.equal(f.calls.find(c=>c.request===100).ok,false);f.adjust(1);await flush();assert.equal(f.injectCount(),0);assert.equal(f.calls.find(c=>c.request===1).ok,false);} ],
  ['old connection cannot reply into newly connected host',async()=>{const f=await makeBridgeFixture('reconnect');f.adjust(1);await f.entered;f.replacePort();f.release();await flush();cleared(f);assert.equal(f.newCalls.length,0);assert.equal(f.calls.filter(c=>c.request===1).length,0);} ],
  ['private windows are never sent to companion',async()=>{const f=await makeBridgeFixture('private');await f.sampleWindows([{id:1,incognito:true,tabs:[{id:7,title:'private fixture'}]},{id:2,incognito:false,tabs:[{id:8,index:0,title:'normal fixture',url:'https://test.local'}]}]);const snapshot=f.calls.filter(c=>c.kind==='snapshot').at(-1);assert.equal(snapshot.windows.length,1);assert.equal(snapshot.windows[0].id,2);assert.ok(!JSON.stringify(snapshot).includes('private fixture'));} ],
];
(async()=>{for(const[name,run]of cases){await run();console.log('PASS',name);}console.log(`${cases.length}/${cases.length} passed (mocked, no browser/desktop interaction)`);})().catch(err=>{console.error(err);process.exitCode=1;});
