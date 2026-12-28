use crate::browser_bridge as bridge;
use crate::common::{UiMessage,VolumeState};
use serde_json::{json,Value};
use std::{collections::HashMap,fs,io::BufReader,net::{Ipv4Addr,TcpListener,TcpStream},sync::{Arc,Mutex,OnceLock,mpsc,atomic::{AtomicU8,AtomicBool,AtomicU64,Ordering}},thread,time::{Instant,Duration}};
use windows::{core::{VARIANT,PWSTR},Win32::{
 Foundation::{HWND,POINT,RECT,BOOL,LPARAM,CloseHandle},
 Security::Cryptography::{BCryptGenRandom,BCRYPT_USE_SYSTEM_PREFERRED_RNG},
 System::{Com::{CoCreateInstance,CoInitializeEx,CoUninitialize,CLSCTX_INPROC_SERVER,COINIT_MULTITHREADED},Threading::{OpenProcess,QueryFullProcessImageNameW,PROCESS_NAME_WIN32,PROCESS_QUERY_LIMITED_INFORMATION}},
 UI::{Accessibility::*,WindowsAndMessaging::*,HiDpi::GetDpiForWindow}
}};
#[derive(Clone,Debug)]
struct Tab {id:i64,index:i64,nav:u64,title:String,active:bool,allowed:bool,gain:u8}
#[derive(Clone,Debug)]
struct Window {id:i64,bounds:RECT,tabs:Vec<Tab>}
#[derive(Clone)]
struct Client {serial:u64,pid:u32,seq:u64,at:Instant,windows:Vec<Window>,tx:mpsc::SyncSender<Value>}
#[derive(Clone,Debug,PartialEq,Eq)]
struct Key {serial:u64,window:i64,id:i64,index:i64,nav:u64,title:String}
#[derive(Clone)]
struct Hover {key:Key,root:isize,pid:u32,native_bounds:RECT,api_bounds:RECT,input_generation:u64,rect:RECT,cursor:POINT,at:Instant,capability_at:Instant,gain:u8,tx:mpsc::SyncSender<Value>}
#[derive(Clone)]
struct Pending {key:Key,kind:&'static str,at:Instant,root:isize,rect:RECT,input_generation:u64}
#[derive(Default)]
struct State {clients:Vec<Client>,hover:Option<Hover>,candidate:Option<Hover>,pending:HashMap<u64,Pending>,remainder:i32,last_step:Option<Instant>}
struct Shared {state:Mutex<State>,step:Arc<AtomicU8>,ui:mpsc::Sender<UiMessage>,closed:Arc<AtomicBool>,next:AtomicU64}
static SERVICE:OnceLock<Arc<Shared>>=OnceLock::new();
static INPUT_GENERATION:AtomicU64=AtomicU64::new(0);
pub fn invalidate_hover(){INPUT_GENERATION.fetch_add(1,Ordering::Release);}
fn trace(line:&str){
 static ENABLED:OnceLock<bool>=OnceLock::new();
 if !*ENABLED.get_or_init(||std::env::args().any(|a|a=="--browser-diagnostics")){return}
 use std::io::Write;
 if let Ok(mut f)=fs::OpenOptions::new().append(true).create(true).open(bridge::folder().join("browser-diagnostics.log")){
   let millis=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
   let _=writeln!(f,"{millis} {line}");
 }
}
fn contains(r:RECT,p:POINT)->bool{p.x>=r.left&&p.x<r.right&&p.y>=r.top&&p.y<r.bottom}
fn parse_windows(v:&Value)->Option<Vec<Window>>{
 let list=v.as_array()?;if list.len()>128{return None}
 list.iter().map(|w|{
  let x=i32::try_from(w["x"].as_i64()?).ok()?;let y=i32::try_from(w["y"].as_i64()?).ok()?;
  let width=i32::try_from(w["width"].as_i64()?).ok()?;let height=i32::try_from(w["height"].as_i64()?).ok()?;
  if width<1||height<1{return None}
  let tabs=w["tabs"].as_array()?;if tabs.len()>1024{return None}
  let tabs=tabs.iter().map(|t|Some(Tab{id:t["id"].as_i64()?,index:t["index"].as_i64()?,nav:t["nav"].as_u64()?,title:t["title"].as_str()?.to_owned(),active:t["active"].as_bool()?,allowed:t["allowed"].as_bool()?,gain:u8::try_from(t["gain"].as_u64()?).ok()?})).collect::<Option<Vec<_>>>()?;
  if tabs.iter().enumerate().any(|(i,t)|t.index!=i as i64||t.gain>100){return None}
  Some(Window{id:w["id"].as_i64()?,bounds:RECT{left:x,top:y,right:x.checked_add(width)?,bottom:y.checked_add(height)?},tabs})
 }).collect()
}
fn wrapped_tab_name(name:&str)->Option<&str>{
 // Chromium memory-saver labels expose a localized wrapper around the actual tab name.
 // Only accept exact grammatical wrappers with a valid numeric memory quantity.
 let wrappers=[("Вкладка \"","\" использует "," памяти"),("Tab \"","\" is using "," of memory"),("Tab \"","\" uses "," of memory"),("Tab \"","\" is using "," memory")];
 for (prefix,separator,suffix) in wrappers{
  let Some(remainder)=name.strip_prefix(prefix)else{continue};
  let Some((label,memory))=remainder.rsplit_once(separator)else{continue};
  let Some(memory)=memory.strip_suffix(suffix)else{continue};
  let Some((number,unit))=memory.trim().rsplit_once(char::is_whitespace)else{continue};
  if number.chars().any(|c|c.is_ascii_digit())&&number.chars().all(|c|c.is_ascii_digit()||c=='.'||c==','||c.is_whitespace())
    && ["Б","КБ","МБ","ГБ","ТБ","B","KB","MB","GB","TB"].contains(&unit.trim()){return Some(label)}
 }
 None
}
fn edge_memory_label(name:&str)->Option<&str>{
 // Actual Edge UIA label: title<NBSP><EN DASH> Memory usage<NBSP><EN DASH> quantity.
 let (label,memory)=name.rsplit_once("\u{00a0}\u{2013} Использование памяти\u{00a0}\u{2013} ")?;
 let (number,unit)=memory.rsplit_once(' ')?;
 if !number.is_empty()&&number.chars().any(|c|c.is_ascii_digit())&&number.chars().all(|c|c.is_ascii_digit()||c==','||c=='.')&&["Б","КБ","МБ","ГБ","ТБ"].contains(&unit){Some(label)}else{None}
}
fn suffix_title(name:&str,title:&str)->bool{
 if title.is_empty(){return false}
 if name==title{return true}
 let name=wrapped_tab_name(name).or_else(||edge_memory_label(name)).unwrap_or(name);
 if name==title{return true}
 let Some(s)=name.strip_prefix(title) else{return false};
 [" - Audio playing"," - Playing audio"," - Audio muted"," - Muted"," - Tab",": Audio playing",": audio playing",": Playing audio",": playing audio",": Audio muted",": audio muted",": Muted",": muted",
  " - Воспроизводится аудио"," - Воспроизводится звук"," - Звук отключен",": воспроизводится аудио",": воспроизводится звук",": звук отключен",": звук отключён",": аудио отключено"]
  .contains(&s)
}

fn rect_distance(a:RECT,b:RECT,scale:f64)->f64{
 let x=(b.left as f64*scale-a.left as f64).abs();
 let y=(b.top as f64*scale-a.top as f64).abs();
 let width=((b.right-b.left) as f64*scale-(a.right-a.left) as f64).abs();
 let height=((b.bottom-b.top) as f64*scale-(a.bottom-a.top) as f64).abs();
 x.max(y).max(width).max(height)
}
fn window_matches(native:RECT,api:RECT,dpi:u32)->bool{
 // Physical / Chromium DIP rectangles. Uncertain mixed-DPI monitor origins fail closed.
 rect_distance(native,api,1.0)<=20.0||rect_distance(native,api,dpi.max(96) as f64/96.0)<=20.0
}
fn active_name_matches(name:&str,title:&str)->bool{
 if suffix_title(name,title){return true}
 if title.is_empty(){return false}
 let Some(suffix)=name.strip_prefix(title)else{return false};
 if [" - "," – "," — "].iter().any(|part|suffix.starts_with(part)){return true}
 // Edge's native Window title sometimes says 'and N more pages' before its profile/browser suffix.
 // Require Microsoft Edge's actual suffix plus a numeric, localized page count.
 let Some((count,chrome_suffix))=suffix.split_once(" — ").or_else(||suffix.split_once(" - "))else{return false};
 if !chrome_suffix.ends_with("Microsoft® Edge")&&!chrome_suffix.ends_with("Microsoft Edge"){return false}
 for prefix in [" и еще "," и ещё "," and "]{
   if let Some(c)=count.strip_prefix(prefix){
     let mut parts=c.splitn(2,char::is_whitespace);
     if parts.next().is_some_and(|n|!n.is_empty()&&n.chars().all(|c|c.is_ascii_digit()))&&parts.next().is_some_and(|tail|["страница","страницы","страниц","more page","more pages"].contains(&tail.trim())){return true}
   }
 }
 false
}
unsafe fn selected_tab_name(automation:&IUIAutomation,strip:&IUIAutomationElement)->Option<String>{
 if let Ok(p)=strip.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId){
   if let Ok(items)=p.GetCurrentSelection(){
    if items.Length().ok()==Some(1){
      let e=items.GetElement(0).ok()?;
      if e.CurrentControlType().ok()==Some(UIA_TabItemControlTypeId){return Some(e.CurrentName().ok()?.to_string())}
    }
   }
 }
 let condition=automation.CreatePropertyCondition(UIA_SelectionItemIsSelectedPropertyId,&VARIANT::from(true)).ok()?;
 let selected=strip.FindAll(TreeScope_Descendants,&condition).ok()?;
 let mut name=None;
 for i in 0..selected.Length().ok()?{
  let e=selected.GetElement(i).ok()?;
  if e.CurrentControlType().ok()==Some(UIA_TabItemControlTypeId){
   if name.is_some(){return None}
   name=Some(e.CurrentName().ok()?.to_string());
  }
 }
 name
}
fn match_candidate(clients:&[Client],pid:u32,root:isize,window_rect:RECT,dpi:u32,name:&str,active_title:Option<&str>,rect:RECT,cursor:POINT)->Option<Hover>{
 // The native window geometry and browser-process ancestry must agree. Titles alone are never enough.
 let mut candidates=Vec::new();
 for c in clients.iter().filter(|c|c.pid==pid&&c.at.elapsed()<Duration::from_secs(3)){
  for w in c.windows.iter().filter(|w|window_matches(window_rect,w.bounds,dpi)){
   if let Some(active_title)=active_title {
    let Some(active)=w.tabs.iter().find(|t|t.active) else{continue};
    if !active_name_matches(active_title,&active.title){continue}
   }
   for t in w.tabs.iter().filter(|t|suffix_title(name,&t.title)) {
    // All matching tabs must be counted, including unsupported tabs. Ambiguity is a pass-through.
    candidates.push((c,w,t));
   }
  }
 }
 if candidates.len()!=1{return None}
 let (c,w,t)=candidates.pop()?;
 if !t.allowed{return None}
 Some(Hover{key:Key{serial:c.serial,window:w.id,id:t.id,index:t.index,nav:t.nav,title:t.title.clone()},root,pid,native_bounds:window_rect,api_bounds:w.bounds,input_generation:INPUT_GENERATION.load(Ordering::Acquire),rect,cursor,at:Instant::now(),capability_at:Instant::now()-Duration::from_secs(60),gain:t.gain,tx:c.tx.clone()})
}
fn msg(kind:&str,key:&Key,request:u64,delta:i32)->Value{
 let expires=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64+850; json!({"kind":kind,"request":request,"tab":key.id,"window":key.window,"index":key.index,"nav":key.nav,"title":key.title,"delta":delta,"expires":expires})
}
fn reply(shared:&Shared,serial:u64,v:&Value){
 let Some(id)=v["request"].as_u64() else{return};
 let Ok(mut s)=shared.state.lock() else{return};
 if !s.pending.get(&id).is_some_and(|p|p.key.serial==serial){return} let Some(p)=s.pending.remove(&id)else{return};
 if p.key.serial!=serial||p.at.elapsed()>Duration::from_secs(3){return}
 let ok=v["ok"].as_bool()==Some(true);
 let gain=v["gain"].as_u64().filter(|n|*n<=100).map(|n|n as u8);
 trace(&format!("reply {} request={} ok={} gain={:?}",p.kind,id,ok,gain)); if p.kind=="probe"{
   if s.candidate.as_ref().is_some_and(|h|h.key==p.key&&h.root==p.root&&h.rect==p.rect&&h.input_generation==p.input_generation) {
    if ok{if let Some(mut h)=s.candidate.clone(){h.capability_at=Instant::now();if let Some(g)=gain{h.gain=g;}s.hover=Some(h);}}
    else{s.hover=None;s.remainder=0}
   }
 }else if ok {
  if let Some(gain)=gain {
    if let Some(h)=s.hover.as_mut().filter(|h|h.key==p.key){h.gain=gain;}
    if s.candidate.as_ref().is_some_and(|h|h.key==p.key){let _=shared.ui.send(UiMessage::Volume(VolumeState{name:p.key.title,volume:gain as f32/100.0,muted:gain==0}));}
  }
 }else if s.hover.as_ref().is_some_and(|h|h.key==p.key){s.hover=None;s.remainder=0;}
}
fn serve(shared:Arc<Shared>,token:String,mut conn:TcpStream){
 if let Err(e)=conn.set_nonblocking(false){trace(&format!("accepted socket blocking setup failed: {:?}",e.kind()));return}
 let _=conn.set_nodelay(true);
 let _=conn.set_read_timeout(Some(Duration::from_secs(5)));
 let mut reader=match conn.try_clone(){Ok(s)=>BufReader::new(s),Err(_)=>return};
 let Ok(Some(v))=bridge::read_line(&mut reader)else{return};
 if v["kind"]!="hello"||v["protocol"].as_u64()!=Some(1)||v["token"].as_str()!=Some(token.as_str()){return}
 let Some(pid)=v["pid"].as_u64().and_then(|p|u32::try_from(p).ok()).filter(|p|*p>0)else{return};
 let serial=shared.next.fetch_add(1,Ordering::Relaxed); trace(&format!("client connected serial={serial} pid={pid}"));
 let (tx,rx)=mpsc::sync_channel::<Value>(256);
 let writer=thread::spawn(move||{let _=conn.set_write_timeout(Some(Duration::from_secs(2)));while let Ok(v)=rx.recv(){if bridge::write_line(&mut conn,&v).is_err(){let _=conn.shutdown(std::net::Shutdown::Both);break}}});
 let _=tx.try_send(json!({"kind":"ready"})); if let Ok(mut s)=shared.state.lock(){s.clients.push(Client{serial,pid,seq:0,at:Instant::now(),windows:Vec::new(),tx});}
 while !shared.closed.load(Ordering::Acquire){
  match bridge::read_line(&mut reader) {
   Ok(Some(v)) if v["kind"]=="snapshot"=>{
    if let (Some(windows),Some(seq))=(parse_windows(&v["windows"]),v["seq"].as_u64()){
     if let Ok(mut s)=shared.state.lock(){
      if let Some(c)=s.clients.iter_mut().find(|c|c.serial==serial){if seq>c.seq{if c.seq==0 {trace(&format!("snapshot serial={serial} windows={} tabs={}",windows.len(),windows.iter().map(|w|w.tabs.len()).sum::<usize>()));} c.seq=seq;c.at=Instant::now();c.windows=windows;}}
     }
    }
   },
   Ok(Some(v)) if v["kind"]=="reply"=>reply(&shared,serial,&v),
   Ok(Some(_))=>{},
   Ok(None)=>{trace(&format!("client {serial} EOF"));break},
   Err(e)=>{trace(&format!("client {serial} read failure {:?} / {:?}",e.kind(),e.raw_os_error()));break}
  }
 }
 if let Ok(mut s)=shared.state.lock(){
  s.clients.retain(|c|c.serial!=serial);s.pending.retain(|_,p|p.key.serial!=serial);
  if s.hover.as_ref().is_some_and(|h|h.key.serial==serial){s.hover=None}
  if s.candidate.as_ref().is_some_and(|h|h.key.serial==serial){s.candidate=None}
 }
 drop(writer);
}
struct WindowCheck{root:HWND,pid:u32,api_bounds:RECT,ambiguous:bool}
unsafe extern "system" fn other_window(hwnd:HWND,param:LPARAM)->BOOL{
 let ctx=&mut *(param.0 as *mut WindowCheck);
 if hwnd==ctx.root||!IsWindowVisible(hwnd).as_bool(){return BOOL(1)}
 let mut pid=0;GetWindowThreadProcessId(hwnd,Some(&mut pid));
 if pid!=ctx.pid{return BOOL(1)}
 let mut bounds=RECT::default();
 if GetWindowRect(hwnd,&mut bounds).is_ok()&&window_matches(bounds,ctx.api_bounds,GetDpiForWindow(hwnd)){
   ctx.ambiguous=true;return BOOL(0)
 }
 BOOL(1)
}
fn process_image_path(pid:u32)->Option<String>{
 unsafe{
  let handle=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,false,pid).ok()?;
  let mut path=vec![0u16;32768];let mut len=path.len() as u32;
  let result=QueryFullProcessImageNameW(handle,PROCESS_NAME_WIN32,PWSTR(path.as_mut_ptr()),&mut len);
  let _=CloseHandle(handle);
  result.ok().map(|_|String::from_utf16_lossy(&path[..len as usize]))
 }
}
fn chromium_root(root:HWND)->bool{
 let mut class=[0u16;64];
 if unsafe{GetClassNameW(root,&mut class)}<=0{return false}
 String::from_utf16_lossy(&class[..class.iter().position(|v|*v==0).unwrap_or(class.len())]).starts_with("Chrome_WidgetWin_")
}
fn yandex_root_class(class:&str)->bool{class=="Chrome_Yandex_WidgetWin_1"}
fn yandex_tab_classes(tab:&str,toolbar:&str)->bool{tab=="CustoThemedTab"&&toolbar=="TabsAccessiblePaneView"}
fn yandex_root(root:HWND)->bool{
 let mut class=[0u16;64];
 let len=unsafe{GetClassNameW(root,&mut class)};
 if len<=0{return false}
 yandex_root_class(&String::from_utf16_lossy(&class[..len as usize]))
}
fn yandex_identity(path:&str,title:&str)->bool{
 let path=std::path::Path::new(path);
 path.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case("browser.exe"))
 &&path.components().any(|part|part.as_os_str().to_str().is_some_and(|n|n.eq_ignore_ascii_case("Yandex")||n.eq_ignore_ascii_case("YandexBrowser")))
 &&["Яндекс Браузер","Яндекс\u{00a0}Браузер","Yandex Browser"].iter().any(|suffix|title.ends_with(suffix))
}
fn yandex_window(pid:u32,root:HWND,title:&str)->bool{
 if !["Яндекс Браузер","Яндекс\u{00a0}Браузер","Yandex Browser"].iter().any(|s|title.ends_with(s))||!yandex_root(root){return false}
 process_image_path(pid).is_some_and(|p|yandex_identity(&p,title))
}
fn vivaldi_identity(path:&str,title:&str)->bool{
 let path=std::path::Path::new(path);
 path.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case("vivaldi.exe"))
 &&path.components().any(|part|part.as_os_str().to_str().is_some_and(|n|n.eq_ignore_ascii_case("Vivaldi")))
 &&title.ends_with(" - Vivaldi")
}
fn vivaldi_window(pid:u32,root:HWND,title:&str)->bool{
 title.ends_with(" - Vivaldi")&&chromium_root(root)&&process_image_path(pid).is_some_and(|p|vivaldi_identity(&p,title))
}
fn vivaldi_tab_id(class:&str,auto_id:&str)->Option<i64>{
 if !class.split_ascii_whitespace().any(|x|x=="tab-wrapper"){return None}
 let id=auto_id.strip_prefix("tab-")?;
 if id.is_empty()||!id.chars().all(|c|c.is_ascii_digit()){return None}
 id.parse::<i64>().ok().filter(|n|*n>0)
}
unsafe fn selected_vivaldi(automation:&IUIAutomation,strip:&IUIAutomationElement)->Option<(i64,String)>{
 let condition=automation.CreatePropertyCondition(UIA_ControlTypePropertyId,&VARIANT::from(UIA_TabItemControlTypeId.0)).ok()?;
 let items=strip.FindAll(TreeScope_Descendants,&condition).ok()?;
 let mut selection=None;
 for i in 0..items.Length().ok()?{
  let element=items.GetElement(i).ok()?;
  let class=element.CurrentClassName().ok()?.to_string();
  if !class.split_ascii_whitespace().any(|x|x=="active"){continue}
  let id=vivaldi_tab_id(&class,&element.CurrentAutomationId().ok()?.to_string())?;
  if selection.is_some(){return None}
  selection=Some((id,element.CurrentName().ok()?.to_string()));
 }
 selection
}
fn root_at(point:POINT)->Option<HWND>{
 let root=unsafe{GetAncestor(WindowFromPoint(point),GA_ROOT)};
 if root.0.is_null(){return None}
 Some(root)
}
static RESOLVE_FAILURES:[AtomicU64;8]=[const{AtomicU64::new(0)};8];
fn unresolved(i:usize)->Option<Hover>{RESOLVE_FAILURES[i].fetch_add(1,Ordering::Relaxed);None}
fn resolve(automation:&IUIAutomation,clients:&[Client],point:POINT)->Option<Hover>{
 unsafe{
  let initial_generation=INPUT_GENERATION.load(Ordering::Acquire);let root=root_at(point)?;
  let mut pid=0;GetWindowThreadProcessId(root,Some(&mut pid));
  if !clients.iter().any(|c|c.pid==pid&&c.at.elapsed()<Duration::from_secs(3)){return None}
  let mut bounds=RECT::default();GetWindowRect(root,&mut bounds).ok()?;
  let len=GetWindowTextLengthW(root);
  let mut title=vec![0u16;(len.max(0)+1) as usize];let read=GetWindowTextW(root,&mut title);
  let title=String::from_utf16_lossy(&title[..read.max(0) as usize]);
  let mut element=automation.ElementFromPoint(point).ok()?;
  let walker=automation.ControlViewWalker().ok()?;
  for _ in 0..8{
   let typ=element.CurrentControlType().ok()?;
   if typ==UIA_DocumentControlTypeId{return None}
   if typ==UIA_TabItemControlTypeId{
    let rect=element.CurrentBoundingRectangle().ok()?;
    if !contains(rect,point)||element.CurrentIsOffscreen().ok()?.as_bool(){return None}
    // Vivaldi exposes its own browser chrome as a Document. Validate its exact native tab ID and
    // chrome-specific ancestor chain; ordinary web Documents are never valid targets.
    let vivaldi=vivaldi_window(pid,root,&title);
    let native_id=if vivaldi{Some(vivaldi_tab_id(&element.CurrentClassName().ok()?.to_string(),&element.CurrentAutomationId().ok()?.to_string())?)}else{None};
    let mut parent=element.clone();let mut inside_tab=false;let mut reached_root=false;
    let mut strip=None;let mut toolbar=false;let mut v_stage=0u8;
    for _ in 0..24{
     let Ok(next)=walker.GetParentElement(&parent) else{break};
     let Ok(typ)=next.CurrentControlType()else{return None};
     if vivaldi{
      let auto_id=next.CurrentAutomationId().ok()?.to_string();
      if auto_id=="webview-container"{return None}
      if typ==UIA_TabControlTypeId&&!inside_tab&&v_stage==0 && next.CurrentClassName().ok()?.to_string()=="tab-strip"{
       inside_tab=true;strip=Some(next.clone());v_stage=1;
      }else if typ==UIA_ToolBarControlTypeId&&v_stage==1&&auto_id=="tabs-container"{v_stage=2;}
      else if typ==UIA_GroupControlTypeId&&v_stage==2&&auto_id=="app"{v_stage=3;}
      else if typ==UIA_DocumentControlTypeId{
       if v_stage!=3||auto_id!="RootWebArea"{return None}
       v_stage=4;
      }
     }else{
      if typ==UIA_DocumentControlTypeId{return None}
      if typ==UIA_TabControlTypeId&&!inside_tab{inside_tab=true;strip=Some(next.clone());}
      else if typ==UIA_ToolBarControlTypeId&&!inside_tab&&yandex_window(pid,root,&title)&&yandex_tab_classes(&element.CurrentClassName().ok()?.to_string(),&next.CurrentClassName().ok()?.to_string()){inside_tab=true;toolbar=true;strip=Some(next.clone());}
     }
     let h=next.CurrentNativeWindowHandle().unwrap_or_default();
     if h==root&&typ==UIA_WindowControlTypeId{reached_root=true;break}
     parent=next;
    }
    if !inside_tab{return unresolved(0)} if !reached_root{return unresolved(1)} if vivaldi&&v_stage!=4{return unresolved(2)}
    let name=element.CurrentName().ok()?.to_string();
    let (active_id,selected_name)=if vivaldi{
     let (id,selected)=selected_vivaldi(automation,&strip?)?;
     (Some(id),Some(selected))
    }else{
     (None,strip.and_then(|s|selected_tab_name(automation,&s)))
    };
    if toolbar&&selected_name.is_none(){return unresolved(3)}
    let Some(resolved)=match_candidate(clients,pid,root.0 as isize,bounds,GetDpiForWindow(root),&name,Some(selected_name.as_deref().unwrap_or(&title)),rect,point)else{return unresolved(4)};
    if let Some(id)=native_id{
     if id!=resolved.key.id{return unresolved(5)}
     if !clients.iter().any(|c|c.serial==resolved.key.serial&&c.windows.iter().any(|w|w.id==resolved.key.window&&w.tabs.iter().any(|t|t.active&&Some(t.id)==active_id))){return unresolved(6)}
    }
    let mut check=WindowCheck{root,pid,api_bounds:resolved.api_bounds,ambiguous:false};
    let _=EnumWindows(Some(other_window),LPARAM(&mut check as *mut _ as isize));
    if check.ambiguous||INPUT_GENERATION.load(Ordering::Acquire)!=initial_generation||resolved.input_generation!=initial_generation{return unresolved(7)}
    return Some(resolved)
   }
   element=walker.GetParentElement(&element).ok()?;
  }
  None
 }
}

fn hover_worker(shared:Arc<Shared>){
 if unsafe{CoInitializeEx(None,COINIT_MULTITHREADED).ok()}.is_err(){return}
 let automation:Result<IUIAutomation,_>=unsafe{CoCreateInstance(&CUIAutomation,None,CLSCTX_INPROC_SERVER)};
 if let Ok(automation)=automation{
 let mut previous_point=None;let mut previous_resolve=Instant::now()-Duration::from_secs(1);let mut last_candidate=None;let mut last_diag=Instant::now();
 while !shared.closed.load(Ordering::Acquire){
  if last_diag.elapsed()>=Duration::from_millis(500){last_diag=Instant::now();dump_wheel_diagnostics();}
  let mut point=POINT::default();
  if unsafe{GetCursorPos(&mut point)}.is_err(){thread::sleep(Duration::from_millis(50));continue}
  if previous_point!=Some(point)||previous_resolve.elapsed()>=Duration::from_millis(100){
   previous_resolve=Instant::now();previous_point=Some(point);
   let clients=shared.state.lock().map(|s|s.clients.clone()).unwrap_or_default();
   let h=resolve(&automation,&clients,point);
   if let Ok(mut s)=shared.state.lock(){
    s.pending.retain(|_,p|p.at.elapsed()<Duration::from_secs(3));
    let same=s.hover.as_ref().zip(h.as_ref()).is_some_and(|(a,b)|a.key==b.key&&a.root==b.root&&a.rect==b.rect&&a.input_generation==b.input_generation&&a.native_bounds==b.native_bounds);
    if !same{s.hover=None;s.remainder=0}
    if let Some(h)=&h{
      if same {if let Some(old)=s.hover.as_mut(){old.cursor=point;old.at=h.at;}}
      let fresh=s.hover.as_ref().is_some_and(|old|old.capability_at.elapsed()<Duration::from_millis(900));
      let inflight=s.pending.values().any(|p|p.kind=="probe"&&p.key==h.key&&p.root==h.root&&p.rect==h.rect&&p.input_generation==h.input_generation);
      if !fresh&&!inflight{
       let id=shared.next.fetch_add(1,Ordering::Relaxed);
       if h.tx.try_send(msg("probe",&h.key,id,0)).is_ok(){trace(&format!("probe request={id} index={}",h.key.index));s.pending.insert(id,Pending{key:h.key.clone(),kind:"probe",at:Instant::now(),root:h.root,rect:h.rect,input_generation:h.input_generation});}
      }
    }
    if h.as_ref().map(|h|h.key.clone())!=last_candidate{s.remainder=0}
    last_candidate=h.as_ref().map(|h|h.key.clone());s.candidate=h;
   }
  }
  thread::sleep(Duration::from_millis(35));
 }
 }
 unsafe{CoUninitialize()}
}
static WHEEL_COUNTS:[AtomicU64;14]=[const{AtomicU64::new(0)};14];
static CURSOR_DELTA:AtomicU64=AtomicU64::new(0);
static BOUNDS_DELTA:AtomicU64=AtomicU64::new(0);
fn count(i:usize){WHEEL_COUNTS[i].fetch_add(1,Ordering::Relaxed);}
fn reject(s:&mut State,i:usize)->bool{s.remainder=0;count(i);false}
fn dump_wheel_diagnostics(){
 let labels=["seen","lock","nohover","input","stale","capability","rect","root","cursor","bounds","client","queue","partial","accepted"];
 let parts=labels.iter().zip(WHEEL_COUNTS.iter()).filter_map(|(name,c)|{let n=c.swap(0,Ordering::Relaxed);(n>0).then(||format!("{name}={n}"))}).collect::<Vec<_>>();
 let resolve_names=["strip","root","vivaldi_chain","toolbar_selected","match","native_id","active_id","ambiguous_or_input"]; let resolve_parts=resolve_names.iter().zip(RESOLVE_FAILURES.iter()).filter_map(|(name,c)|{let n=c.swap(0,Ordering::Relaxed);(n>0).then(||format!("{name}={n}"))}).collect::<Vec<_>>(); if !resolve_parts.is_empty(){trace(&format!("resolve {}",resolve_parts.join(" ")));}
 if !parts.is_empty(){trace(&format!("wheel {} cursor_delta={} bounds_delta={}",parts.join(" "),CURSOR_DELTA.swap(0,Ordering::Relaxed),BOUNDS_DELTA.swap(0,Ordering::Relaxed)));}
}
pub fn handle_wheel(point:POINT,delta:i32)->bool{
 let Some(shared)=SERVICE.get()else{return false};
 count(0);
 let Ok(mut s)=shared.state.try_lock()else{count(1);return false};
 let Some(h)=s.hover.clone() else{return reject(&mut s,2)};
 // Never run UIA, native messaging, logging or browser APIs synchronously in the global hook.
 if h.input_generation!=INPUT_GENERATION.load(Ordering::Acquire){return reject(&mut s,3)}
 if h.at.elapsed()>Duration::from_millis(250){return reject(&mut s,4)}
 if h.capability_at.elapsed()>Duration::from_millis(1700){return reject(&mut s,5)}
 if !contains(h.rect,point){return reject(&mut s,6)}
 if root_at(point).map(|w|w.0 as isize)!=Some(h.root){return reject(&mut s,7)}
 if point!=h.cursor{
  CURSOR_DELTA.fetch_max((point.x.abs_diff(h.cursor.x)+point.y.abs_diff(h.cursor.y)) as u64,Ordering::Relaxed);
  return reject(&mut s,8)
 }
 let root=HWND(h.root as *mut _);let mut bounds=RECT::default();let mut pid=0;
 unsafe{GetWindowThreadProcessId(root,Some(&mut pid));if GetWindowRect(root,&mut bounds).is_err(){return reject(&mut s,9)}}
 if pid!=h.pid||bounds!=h.native_bounds{
   let delta=bounds.left.abs_diff(h.native_bounds.left).max(bounds.top.abs_diff(h.native_bounds.top)).max(bounds.right.abs_diff(h.native_bounds.right)).max(bounds.bottom.abs_diff(h.native_bounds.bottom));
   BOUNDS_DELTA.fetch_max(delta as u64,Ordering::Relaxed);
   return reject(&mut s,9)
 }
 if !s.clients.iter().any(|c|c.serial==h.key.serial&&c.at.elapsed()<Duration::from_secs(3)&&c.windows.iter().any(|w|w.id==h.key.window&&w.tabs.iter().any(|t|t.id==h.key.id&&t.index==h.key.index&&t.title==h.key.title&&t.nav==h.key.nav&&t.allowed))){return reject(&mut s,10)}
 if s.last_step.is_none_or(|t|t.elapsed()>Duration::from_millis(650)){s.remainder=0}
 s.last_step=Some(Instant::now());
 s.remainder=s.remainder.saturating_add(delta);let notch=s.remainder/120;
 if notch==0{count(12);return true}
 let id=shared.next.fetch_add(1,Ordering::Relaxed);
 let amount=notch.saturating_mul(shared.step.load(Ordering::Relaxed) as i32);
 if h.tx.try_send(msg("adjust",&h.key,id,amount)).is_err(){return reject(&mut s,11)}
 s.remainder%=120;s.pending.insert(id,Pending{key:h.key,kind:"adjust",at:Instant::now(),root:h.root,rect:h.rect,input_generation:h.input_generation});
 count(13);true
}

pub fn start(step:Arc<AtomicU8>,ui:mpsc::Sender<UiMessage>,closed:Arc<AtomicBool>)->Result<(),String>{
 let listener=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).map_err(|e|e.to_string())?;
 listener.set_nonblocking(true).map_err(|e|e.to_string())?;
 let mut random=[0u8;32];
 unsafe{BCryptGenRandom(None,&mut random,BCRYPT_USE_SYSTEM_PREFERRED_RNG)}.ok().map_err(|e|e.to_string())?;
 let token=random.iter().map(|b|format!("{b:02x}")).collect::<String>();
 fs::create_dir_all(bridge::folder()).map_err(|e|e.to_string())?;
 fs::write(bridge::endpoint(),serde_json::to_vec(&json!({"token":token,"port":listener.local_addr().map_err(|e|e.to_string())?.port(),"diagnostics":std::env::args().any(|a|a=="--browser-diagnostics")})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
 let shared=Arc::new(Shared{state:Mutex::new(State::default()),step,ui,closed,next:AtomicU64::new(1)});
 SERVICE.set(shared.clone()).map_err(|_|"Browser service already started")?;
 let worker=shared.clone();
 thread::spawn(move||{
 while !worker.closed.load(Ordering::Acquire){
  match listener.accept(){
   Ok((conn,addr)) if addr.ip().is_loopback()=>{let s=worker.clone();let t=token.clone();thread::spawn(move||serve(s,t,conn));},
   Ok(_)=>{},Err(_)=>thread::sleep(Duration::from_millis(45))
  }
 }
 let _=fs::remove_file(bridge::endpoint());
 });
 thread::spawn(move||hover_worker(shared));
 Ok(())
}
#[cfg(test)]
mod tests{
 use super::*;
 fn t(id:i64,index:i64,title:&str)->Tab{Tab{id,index,nav:0,title:title.into(),active:index==0,allowed:true,gain:100}}
 fn c(tabs:Vec<Tab>)->Client{let(tx,_)=mpsc::sync_channel(3);Client{serial:1,pid:3,seq:1,at:Instant::now(),windows:vec![Window{id:8,bounds:RECT{left:10,top:10,right:600,bottom:400},tabs}],tx}}
 fn run(clients:&[Client],title:&str)->Option<Hover>{match_candidate(clients,3,7,RECT{left:10,top:10,right:600,bottom:400},96,title,Some("Alpha - Chrome"),RECT{left:10,top:10,right:100,bottom:30},POINT{x:12,y:12})}
 #[test]fn target_exact_unique(){let h=run(&[c(vec![t(1,0,"Alpha"),t(2,1,"Beta")])],"Beta").unwrap();assert_eq!(h.key.id,2)}
 #[test]fn duplicate_title_is_rejected(){assert!(run(&[c(vec![t(1,0,"Alpha"),t(2,1,"Alpha")])],"Alpha").is_none())}
 #[test]fn same_caption_wrong_profile_rejected(){let a=c(vec![t(1,0,"Alpha")]);let b=c(vec![t(2,0,"Alpha")]);assert!(run(&[a,b],"Alpha").is_none())}
 #[test]fn matching_suffix_is_bounded(){assert!(suffix_title("Beta - Audio playing","Beta"));assert!(!suffix_title("Betamax","Beta"))}
 #[test]fn distant_bounds_rejected(){assert!(!window_matches(RECT{left:400,top:100,right:900,bottom:500},RECT{left:10,top:10,right:500,bottom:400},96))}

 #[test]fn russian_chrome_memory_wrapper(){assert!(suffix_title("Вкладка \"QA Alpha: воспроизводится аудио\" использует 24,5 МБ памяти","QA Alpha"));assert!(!suffix_title("Вкладка \"QA Alpha: воспроизводится аудио\" использует bogus МБ памяти","QA Alpha"));}
 #[test]fn english_chrome_memory_wrapper(){assert!(suffix_title("Tab \"QA Beta: Audio playing\" is using 25.6 MB of memory","QA Beta"));assert!(!suffix_title("Tab \"QA Beta: Audio playing\" is using 25.6 MB of memory","QA Bet"));}


 #[test]fn silent_playing_candidate_can_be_probed(){
   let b=t(2,1,"Beta");
   let h=run(&[c(vec![t(1,0,"Alpha"),b])],"Beta").unwrap();
   assert_eq!(h.key.id,2);
 }
 #[test]fn windows_accepted_socket_restored_to_blocking(){
   let listener=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();
   listener.set_nonblocking(true).unwrap();let address=listener.local_addr().unwrap();
   let client=thread::spawn(move||{
    let mut socket=TcpStream::connect(address).unwrap();
    bridge::write_line(&mut socket,&json!({"seq":1})).unwrap();
    thread::sleep(Duration::from_millis(80));
    bridge::write_line(&mut socket,&json!({"seq":2})).unwrap();
   });
   let socket=loop{match listener.accept(){Ok((s,_))=>break s,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(5)),Err(e)=>panic!("{e}")}};
   socket.set_nonblocking(false).unwrap();
   socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
   let mut reader=BufReader::new(socket);
   assert_eq!(bridge::read_line(&mut reader).unwrap().unwrap()["seq"],1);
   assert_eq!(bridge::read_line(&mut reader).unwrap().unwrap()["seq"],2);
   client.join().unwrap();
 }


 #[test]fn selected_native_tab_name_is_accepted(){assert!(active_name_matches("QA Alpha","QA Alpha"));assert!(active_name_matches("Вкладка \"QA Alpha\" использует 22,3 МБ памяти","QA Alpha"));}
 #[test]fn edge_memory_usage_label(){
  assert!(suffix_title("QA Beta\u{00a0}\u{2013} Использование памяти\u{00a0}\u{2013} 24,3 МБ","QA Beta"));
  assert!(!suffix_title("QA Beta\u{00a0}\u{2013} Использование памяти\u{00a0}\u{2013} bad МБ","QA Beta"));
  assert!(!suffix_title("QA Beta other\u{00a0}\u{2013} Использование памяти\u{00a0}\u{2013} 24,3 МБ","QA Beta"));
 }
 #[test]fn edge_localized_active_window_title_matches_count(){assert!(active_name_matches("QA Alpha и еще 1 страница — Профиль 1: Microsoft® Edge","QA Alpha"));assert!(active_name_matches("QA Alpha and 2 more pages - Profile 1: Microsoft Edge","QA Alpha"));assert!(!active_name_matches("QA Alpha и еще many страница — Профиль 1: Microsoft® Edge","QA Alpha"));assert!(!active_name_matches("QA Alpha и еще 1 страница — Other App","QA Alpha"));}


 #[test]fn yandex_exact_accessibility_classes(){
  assert!(yandex_root_class("Chrome_Yandex_WidgetWin_1"));
  assert!(!yandex_root_class("Chrome_WidgetWin_1"));
  assert!(yandex_tab_classes("CustoThemedTab","TabsAccessiblePaneView"));
  assert!(!yandex_tab_classes("CustoThemedTab","OtherToolbar"));
  assert!(!yandex_tab_classes("WebTab","TabsAccessiblePaneView"));
 }
 #[test]fn yandex_toolbar_requires_vendor_process_and_title(){
   assert!(yandex_identity(r"C:\Program Files\Yandex\YandexBrowser\Application\browser.exe","QA Alpha — Яндекс\u{00a0}Браузер"));
   assert!(!yandex_identity(r"C:\Other\browser.exe","QA Alpha — Яндекс Браузер"));
   assert!(!yandex_identity(r"C:\QAApps\Yandex\chrome.exe","QA Alpha — Яндекс Браузер"));
 }
 #[test]fn vivaldi_uses_exact_numeric_native_tab_id(){
   assert!(vivaldi_identity(r"C:\QARun\Vivaldi\Application\vivaldi.exe","QA Alpha - Vivaldi"));
   assert!(!vivaldi_identity(r"C:\Other\vivaldi.exe","QA Alpha - Vivaldi"));
   assert_eq!(vivaldi_tab_id("tab-wrapper active uifocusstop extended","tab-1053640383"),Some(1053640383));
   assert_eq!(vivaldi_tab_id("tab-wrapper extended","tab-1053640384"),Some(1053640384));
   assert_eq!(vivaldi_tab_id("website-tab","tab-1053640384"),None);
   assert_eq!(vivaldi_tab_id("tab-wrapper","tab-1053640384x"),None);
 }

}