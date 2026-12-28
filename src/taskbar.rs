use crate::common::{AppTarget, WheelEvent};
use std::path::PathBuf;
use std::sync::{mpsc, Mutex, Arc, atomic::{AtomicU64, Ordering}};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::{core::{BSTR, VARIANT, GUID, HRESULT, Interface}, Win32::{
    Foundation::{HWND, POINT, RECT, WPARAM, LPARAM, LRESULT, HMODULE, BOOL},
    System::{Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED}, Threading::GetCurrentThreadId},
    UI::{Accessibility::*, WindowsAndMessaging::*, Shell::PropertiesSystem::{IPropertyStore, PROPERTYKEY}},
}};

static SCROLL_TX: Mutex<Option<mpsc::Sender<WheelEvent>>> = Mutex::new(None);
static LAYOUT_GENERATION: AtomicU64 = AtomicU64::new(0);
#[cfg(test)] static PROBE_LOCK:Mutex<()>=Mutex::new(());

fn taskbar_root(point: POINT) -> Option<HWND> {
    // SAFETY: all handles are obtained from the current desktop; no dereference.
    unsafe { taskbar_ancestor(WindowFromPoint(point)) }
}

unsafe fn taskbar_ancestor(hwnd: HWND) -> Option<HWND> {
    let root = GetAncestor(hwnd, GA_ROOT);
    if root.0.is_null() { return None; }
    let mut name = [0u16; 64];
    let len = GetClassNameW(root, &mut name);
    if len <= 0 { return None; }
    let n=&name[..len as usize];
    if n.iter().copied().eq("Shell_TrayWnd".encode_utf16()) ||
       n.iter().copied().eq("Shell_SecondaryTrayWnd".encode_utf16()) { Some(root) } else { None }
}

#[link(name="shell32")]
extern "system" {
    fn SHGetPropertyStoreForWindow(hwnd: HWND, riid: *const GUID, ppv: *mut *mut std::ffi::c_void) -> HRESULT;
}

unsafe fn explicit_window_appid(hwnd: HWND) -> Option<String> {
    let mut raw = std::ptr::null_mut();
    SHGetPropertyStoreForWindow(hwnd, &IPropertyStore::IID, &mut raw).ok().ok()?;
    if raw.is_null(){return None;}
    // SAFETY: successful Shell call returns an owned IPropertyStore reference.
    let store=IPropertyStore::from_raw(raw);
    let key=PROPERTYKEY{fmtid:GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),pid:5};
    let value=store.GetValue(&key).ok()?;
    let id=BSTR::try_from(&value).ok()?.to_string();
    (!id.is_empty()).then_some(id)
}

unsafe extern "system" fn collect_window_ids(hwnd:HWND,l:LPARAM)->BOOL{
    // SAFETY: synchronous EnumWindows callback gets a valid mutable Vec pointer.
    let matches=&mut *(l.0 as *mut Vec<(String,u32)>);
    if !IsWindowVisible(hwnd).as_bool(){return BOOL(1)}
    if let Some(id)=explicit_window_appid(hwnd){
        let mut pid=0;
        GetWindowThreadProcessId(hwnd,Some(&mut pid));
        if pid!=0{matches.push((id,pid))}
    }
    BOOL(1)
}

fn window_appids()->Vec<(String,u32)>{
    let mut ids=Vec::new();
    unsafe{let _=EnumWindows(Some(collect_window_ids),LPARAM(&mut ids as *mut _ as isize));}
    ids
}
unsafe extern "system" fn collect_taskbars(hwnd:HWND,l:LPARAM)->BOOL{
    // SAFETY: EnumWindows runs synchronously with a caller-owned vector.
    if taskbar_ancestor(hwnd)==Some(hwnd){
        let roots=&mut *(l.0 as *mut Vec<HWND>);
        roots.push(hwnd);
    }
    BOOL(1)
}

fn taskbars()->Vec<HWND>{
    let mut roots=Vec::new();
    unsafe{let _=EnumWindows(Some(collect_taskbars),LPARAM(&mut roots as *mut _ as isize));}
    roots
}
fn identity_worker(cache:Arc<Mutex<Option<(Instant,Vec<(String,u32)>)>>>)->mpsc::SyncSender<()> {
    let (tx,rx)=mpsc::sync_channel(1);
    thread::spawn(move || {
        if unsafe{CoInitializeEx(None,COINIT_MULTITHREADED).ok()}.is_err(){return}
        let _com=ComGuard;
        while rx.recv().is_ok(){
            let fresh=cache.lock().map(|g|g.as_ref().map_or(false, |(at,_)|at.elapsed()<Duration::from_millis(1500))).unwrap_or(false);
            if fresh{continue}
            let ids=window_appids();
            if let Ok(mut g)=cache.lock(){*g=Some((Instant::now(),ids))}
        }
    });
    let _=tx.try_send(());
    tx
}
#[derive(Clone)]
struct Button { rect: RECT, target: AppTarget }

#[derive(Clone)]
struct Snapshot {
    root: isize,
    rect: RECT,
    captured: Instant,
    generation: u64,
    buttons: Vec<Button>,
}

fn contains(r: RECT, x:i32,y:i32)->bool { x>=r.left && x<r.right && y>=r.top && y<r.bottom }

pub struct TaskbarResolver {
    automation: IUIAutomation,
    snapshots: Vec<Snapshot>,window_ids:Arc<Mutex<Option<(Instant,Vec<(String,u32)>)>>>,identity_tx:mpsc::SyncSender<()>,refresh_tx:mpsc::SyncSender<(isize,RECT)>,refresh_results:Arc<Mutex<Vec<Snapshot>>>,last_hover:Option<POINT>,last_preheat:Option<Instant>,last_refresh_request:Option<(isize,Instant)>,
    _com: ComGuard,
}

struct ComGuard;
impl Drop for ComGuard { fn drop(&mut self) { unsafe { CoUninitialize(); } } }

fn capture_snapshot(automation:&IUIAutomation,root:HWND,rect:RECT,ids:&[(String,u32)])->Result<Snapshot,windows::core::Error>{
        // SAFETY: COM is initialized on this thread, and UIA owns returned interfaces/strings.
        unsafe {
            let generation=LAYOUT_GENERATION.load(Ordering::Acquire);
            let bar=automation.ElementFromHandle(root)?;
            let condition=automation.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(BSTR::from("Taskbar.TaskListButtonAutomationPeer")))?;
            let cache=automation.CreateCacheRequest()?;
            cache.SetTreeScope(TreeScope_Element)?;
            cache.SetAutomationElementMode(AutomationElementMode_None)?;
            for prop in [UIA_AutomationIdPropertyId, UIA_NamePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId] { cache.AddProperty(prop)?; }
            let entries=bar.FindAllBuildCache(TreeScope_Descendants,&condition,&cache)?;
            let mut buttons=Vec::new();
            for index in 0..entries.Length()? {
                let b=entries.GetElement(index)?;
                if b.CachedIsOffscreen()?.as_bool() {continue}
                let id=b.CachedAutomationId()?.to_string();
                let Some(id)=id.strip_prefix("Appid: ") else {continue};
                if id.trim().is_empty(){continue}
                let path=PathBuf::from(id);
                let executable=path.is_absolute().then_some(path);
                let bounds=b.CachedBoundingRectangle()?;
                if bounds.left>=bounds.right || bounds.top>=bounds.bottom{continue}
                let mut pids:Vec<u32>=ids.iter().filter(|(candidate,_)|candidate.eq_ignore_ascii_case(id)).map(|(_,pid)|*pid).collect();pids.sort_unstable();pids.dedup();
                buttons.push(Button {rect:bounds,target: AppTarget {app_id:id.to_string(), executable,pids,display_name:b.CachedName()?.to_string()}});
            }
            Ok(Snapshot{root:root.0 as isize,rect,captured:Instant::now(),generation,buttons})
        }
    }


fn current_window_ids(cache:&Arc<Mutex<Option<(Instant,Vec<(String,u32)>)>>>,tx:&mpsc::SyncSender<()>)->Vec<(String,u32)>{
    // Do not transiently remove PIDs while the asynchronous refresh is in flight.
    // Time bound is short; audio verifies current process identities when resolving sessions.
    let reading=cache.lock().ok().and_then(|g|g.as_ref().map(|(at,ids)|(at.elapsed(),ids.clone())));
    if reading.as_ref().map_or(true,|(age,_)|*age>=Duration::from_millis(1500)){let _=tx.try_send(());}
    reading.filter(|(age,_)|*age<Duration::from_millis(2500)).map_or_else(Vec::new,|(_,ids)|ids)
}

fn snapshot_worker(results:Arc<Mutex<Vec<Snapshot>>>,ids:Arc<Mutex<Option<(Instant,Vec<(String,u32)>)>>>,identity_tx:mpsc::SyncSender<()>)->mpsc::SyncSender<(isize,RECT)>{
    let (tx,rx)=mpsc::sync_channel::<(isize,RECT)>(1);
    thread::spawn(move || {
        if unsafe{CoInitializeEx(None,COINIT_MULTITHREADED).ok()}.is_err(){return}
        let _com=ComGuard;
        let Ok(automation):Result<IUIAutomation,_>=(unsafe{CoCreateInstance(&CUIAutomation,None,CLSCTX_INPROC_SERVER)}) else{return};
        while let Ok((root,rect))=rx.recv(){
            let ids=current_window_ids(&ids,&identity_tx);
            let start=Instant::now();
            let Ok(snapshot)=capture_snapshot(&automation,HWND(root as *mut _),rect,&ids) else{continue};
            if start.elapsed()>Duration::from_secs(1){continue}
            if let Ok(mut cache)=results.lock(){
                cache.retain(|s|s.root!=root);cache.push(snapshot);
            }
        }
    });
    tx
}
impl TaskbarResolver {
    pub fn new()->Result<Self,String> {
        unsafe { CoInitializeEx(None,COINIT_MULTITHREADED).ok().map_err(|e|e.to_string())?; }
        let guard=ComGuard;
        let automation=unsafe { CoCreateInstance(&CUIAutomation,None,CLSCTX_INPROC_SERVER) }.map_err(|e|e.to_string())?;
        let window_ids=Arc::new(Mutex::new(None));
        let identity_tx=identity_worker(Arc::clone(&window_ids));
        let refresh_results=Arc::new(Mutex::new(Vec::new()));
        let refresh_tx=snapshot_worker(Arc::clone(&refresh_results),Arc::clone(&window_ids),identity_tx.clone());
        let mut resolver=Self{automation,snapshots:Vec::new(),window_ids,identity_tx,refresh_tx,refresh_results,last_hover:None,last_preheat:None,last_refresh_request:None,_com:guard};
        for root in taskbars(){ let _=resolver.refresh(root); }
        Ok(resolver)
    }
    fn capture(&mut self, root:HWND, rect:RECT)->Result<Snapshot,windows::core::Error>{
        let ids=current_window_ids(&self.window_ids,&self.identity_tx);
        capture_snapshot(&self.automation,root,rect,&ids)
    }
    fn refresh(&mut self,root:HWND)->Option<()> {
        let mut rect=RECT::default();
        unsafe { GetWindowRect(root,&mut rect).ok()?; }
        let root_id=root.0 as isize;
        let generation=LAYOUT_GENERATION.load(Ordering::Acquire);
        if let Ok(mut cache)=self.refresh_results.try_lock(){
            if let Some(pos)=cache.iter().position(|s|s.root==root_id){
                let candidate=cache.swap_remove(pos);
                if candidate.rect==rect && candidate.generation==generation && candidate.captured.elapsed()<Duration::from_millis(650)
                    && self.snapshots.iter().find(|s|s.root==root_id).map_or(true,|s|candidate.captured>s.captured){
                    self.snapshots.retain(|s|s.root!=root_id);
                    self.snapshots.push(candidate);
                }
            }
        }
        let current=self.snapshots.iter().find(|s|s.root==root_id && s.rect==rect && s.generation==generation && s.captured.elapsed()<Duration::from_millis(650));
        if let Some(snapshot)=current{
            if snapshot.captured.elapsed()>Duration::from_millis(400) && self.last_refresh_request.map_or(true,|(id,at)|id!=root_id||at.elapsed()>Duration::from_millis(180)){ if self.refresh_tx.try_send((root_id,rect)).is_ok(){self.last_refresh_request=Some((root_id,Instant::now()));}
            }
        } else {
            // Geometry/invalidation is a correctness barrier; never use stale coordinates.
            let snapshot=self.capture(root,rect).ok()?;
            self.snapshots.retain(|s|s.root!=root_id);
            self.snapshots.push(snapshot);
        }
        Some(())
    }
    fn lookup(&mut self,point:POINT)->Option<AppTarget> {
        let root=taskbar_root(point)?;
        self.refresh(root)?;
        let generation=LAYOUT_GENERATION.load(Ordering::Acquire);
        let snapshot=self.snapshots.iter().find(|s|s.root==root.0 as isize && s.generation==generation)?;
        let mut matching=snapshot.buttons.iter().filter(|b|contains(b.rect,point.x,point.y));
        let target=matching.next()?.target.clone();
        if matching.next().is_some(){None}else{Some(target)}
    }
    pub fn resolve(&mut self,x:i32,y:i32)->Option<AppTarget> { self.lookup(POINT{x,y}) }
    pub fn warm_under_cursor(&mut self)->Option<AppTarget>{
        let mut point=POINT::default();
        unsafe { GetCursorPos(&mut point).ok()?; }
        let moving=self.last_hover!=Some(point);self.last_hover=Some(point);
        if taskbar_root(point).is_some(){return self.lookup(point)}
        if moving && self.last_preheat.map_or(true,|t|t.elapsed()>Duration::from_millis(300)){
            let near=self.snapshots.iter().find(|s|contains(RECT{left:s.rect.left-65,top:s.rect.top-65,right:s.rect.right+65,bottom:s.rect.bottom+65},point.x,point.y)).map(|s|s.root);
            if let Some(root)=near{self.last_preheat=Some(Instant::now());let _=self.refresh(HWND(root as *mut _));}
        }
        None
    }
}

unsafe extern "system" fn wheel_callback(code:i32,w:WPARAM,l:LPARAM)->LRESULT {
    #[cfg(feature="browser-edition")]
    if code>=0 && [WM_LBUTTONDOWN,WM_LBUTTONUP,WM_RBUTTONDOWN,WM_RBUTTONUP,WM_MBUTTONDOWN,WM_MBUTTONUP].contains(&(w.0 as u32)){crate::browser::invalidate_hover();}
    // SAFETY: WH_MOUSE_LL guarantees MSLLHOOKSTRUCT pointer while callback runs.
    if code>=0 && w.0==WM_MOUSEWHEEL as usize && l.0!=0 {
        let e=&*(l.0 as *const MSLLHOOKSTRUCT);
        #[cfg(feature="browser-edition")]
        if crate::browser::handle_wheel(e.pt,((e.mouseData>>16) as u16 as i16) as i32){return LRESULT(1)}
        if taskbar_root(e.pt).is_some(){
            let delta=((e.mouseData>>16) as u16 as i16) as i32;
            if let Ok(tx)=SCROLL_TX.try_lock(){
                if let Some(tx)=tx.as_ref(){ let _=tx.send(WheelEvent{x:e.pt.x,y:e.pt.y,delta,enqueued_at:Instant::now()}); }
            }
        }
    }
    CallNextHookEx(HHOOK::default(),code,w,l)
}

unsafe extern "system" fn layout_callback(_:HWINEVENTHOOK,_:u32,hwnd:HWND,_:i32,_:i32,_:u32,_:u32){
    if taskbar_ancestor(hwnd).is_some(){ LAYOUT_GENERATION.fetch_add(1,Ordering::Release); }
}

pub struct MouseHook { thread_id:u32, thread:Option<JoinHandle<()>> }
impl MouseHook {
    pub fn start(tx:mpsc::Sender<WheelEvent>)->Result<Self,String> {
        {
            let mut lock=SCROLL_TX.lock().map_err(|e|e.to_string())?;
            if lock.is_some(){ return Err("Mouse hook already running".into()); }
            *lock=Some(tx);
        }
        let (ready_tx,ready_rx)=mpsc::sync_channel::<Result<u32,String>>(1);
        let thread=thread::spawn(move || {
            // SAFETY: hooks are installed and removed on the same thread; message queue created first.
            unsafe {
                let mut msg=MSG::default();
                let _=PeekMessageW(&mut msg,HWND::default(),0,0,PM_NOREMOVE);
                let hook=match SetWindowsHookExW(WH_MOUSE_LL,Some(wheel_callback),HMODULE::default(),0){
                    Ok(h)=>h,
                    Err(e)=>{let _=ready_tx.send(Err(e.to_string()));return}
                };
                let mut explorer_pid=0;
                if let Some(root)=taskbars().first(){GetWindowThreadProcessId(*root,Some(&mut explorer_pid));}
                let layout=SetWinEventHook(EVENT_OBJECT_REORDER,EVENT_OBJECT_LOCATIONCHANGE,HMODULE::default(),Some(layout_callback),explorer_pid,0,WINEVENT_OUTOFCONTEXT|WINEVENT_SKIPOWNPROCESS);
                let _=ready_tx.send(Ok(GetCurrentThreadId()));
                while GetMessageW(&mut msg,HWND::default(),0,0).0>0 {
                    let _=TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if !layout.0.is_null(){let _=UnhookWinEvent(layout);}
                let _=UnhookWindowsHookEx(hook);
            }
        });
        match ready_rx.recv(){
            Ok(Ok(thread_id))=>Ok(Self{thread_id,thread:Some(thread)}),
            other=>{
                if let Ok(mut l)=SCROLL_TX.lock(){*l=None}
                let _=thread.join();
                Err(format!("Hook startup failed: {other:?}"))
            }
        }
    }
}
impl Drop for MouseHook{
    fn drop(&mut self){
        unsafe{let _=PostThreadMessageW(self.thread_id,WM_QUIT,WPARAM(0),LPARAM(0));}
        if let Some(t)=self.thread.take(){let _=t.join();}
        if let Ok(mut lock)=SCROLL_TX.lock(){*lock=None}
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn actual_taskbar_benchmark(){
        let _lock=PROBE_LOCK.lock().unwrap();
        let mut res=TaskbarResolver::new().expect("UIA");
        let roots=taskbars();
        assert!(!roots.is_empty());
        println!("Detected {} physical taskbar windows",roots.len());
        let mut checked=0;
        let mut times=vec![];
        let mut known=std::collections::BTreeSet::new();
        for root in roots {
            let mut rect=RECT::default();
            unsafe{GetWindowRect(root,&mut rect).unwrap();}
            let start=Instant::now();
            let snap=res.capture(root,rect).unwrap();
            println!("Cold snapshot: {:?}, {} buttons",start.elapsed(),snap.buttons.len());
            let points:Vec<(i32,i32,String)>=snap.buttons.iter().map(|b|((b.rect.left+b.rect.right)/2,(b.rect.top+b.rect.bottom)/2,b.target.app_id.clone())).collect();
            res.snapshots.retain(|s|s.root!=root.0 as isize);
            res.snapshots.push(snap);
            for (x,y,id) in points {
                if taskbar_root(POINT{x,y})!=Some(root){continue}
                for _ in 0..10{
                    let now=Instant::now();
                    let got=res.resolve(x,y).expect("known button resolution");
                    times.push(now.elapsed().as_micros());
                    assert_eq!(got.app_id,id);
                    checked+=1;
                }
                if id.eq_ignore_ascii_case("Valve.Steam.Client") || id.eq_ignore_ascii_case("com.squirrel.Discord.Discord") || id.eq_ignore_ascii_case("Chrome"){known.insert(id);}
            }
        }
        assert!(checked>0,"No accessible known buttons");
        times.sort_unstable();
        println!("{} reads, warm p50={} us, p90={} us",checked,times[times.len()/2],times[(times.len()*9)/10]);
        println!("Known identities verified: {:?}",known);
        let (tx,_rx)=mpsc::channel();
        let hook=MouseHook::start(tx).unwrap();
        drop(hook);
        println!("Hook installed and removed; no synthetic input");
    }
}




#[cfg(test)]
mod latency_probe{
 use super::*;
 #[test]
 fn app_identity_stability(){
   let _lock=PROBE_LOCK.lock().unwrap();
   let mut r=TaskbarResolver::new().unwrap();
   let (tx,_rx)=mpsc::channel();
   let hook=MouseHook::start(tx).unwrap();
   let mut points=vec![];
   for s in &r.snapshots{
     for b in &s.buttons{
       let id=b.target.app_id.to_lowercase();
       if id.contains("discord")||id.contains("steam")||id.contains("spotify")||id.contains("chrome"){
         let x=(b.rect.left+b.rect.right)/2;let y=(b.rect.top+b.rect.bottom)/2;
         if taskbar_root(POINT{x,y})==Some(HWND(s.root as *mut _)){points.push((id,x,y));}
       }
     }
   }
   for (id,x,y) in points{
     let mut last:Option<AppTarget>=None;
     let mut slow=0;let mut max=0;let mut name_changes=0;let mut pid_changes=0;let mut missing=0;let mut sum=0;
     let before=LAYOUT_GENERATION.load(Ordering::Acquire);
     for _ in 0..50{
       let t=Instant::now();let target=r.resolve(x,y);let elapsed=t.elapsed().as_micros();sum+=elapsed;max=max.max(elapsed);if elapsed>5000{slow+=1;}
       if let Some(target)=target{
         if let Some(prev)=&last{
           if target.display_name!=prev.display_name{name_changes+=1;}
           if target.pids!=prev.pids{pid_changes+=1;}
         }
         last=Some(target);
       }else{missing+=1}
       thread::sleep(Duration::from_millis(45));
     }
     let after=LAYOUT_GENERATION.load(Ordering::Acquire);
     println!("{id}: mean={}us max={max}us slow>5ms={slow}/50 name_changes={name_changes} pid_changes={pid_changes} missing={missing} layout_events={} pid_count={}",sum/50,after-before,last.map_or(0,|t|t.pids.len()));
   }
   drop(hook);
 }
}
