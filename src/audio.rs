use crate::common::{AppTarget, VolumeState};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::sync::{Arc, Mutex, Condvar, atomic::{AtomicU64, Ordering}};
use std::hash::{Hash, Hasher};
use std::thread;
use windows::core::{Interface, PWSTR, GUID, HSTRING};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE, eRender, eMultimedia, eCommunications};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

const CACHE_TTL: Duration = Duration::from_millis(650);
const EMPTY_CACHE_TTL: Duration = Duration::from_millis(200);
const ENDPOINT_TTL: Duration = Duration::from_secs(2);

#[link(name = "kernel32")]
extern "system" {
    fn GetApplicationUserModelId(process: HANDLE, length: *mut u32, id: PWSTR) -> u32;
}

struct ComApartment;
impl ComApartment {
    fn new() -> Result<Self,String> {
        // SAFETY: this thread owns the COM apartment; Drop balances successful initialization.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(|e| e.to_string())?; }
        Ok(Self)
    }
}
impl Drop for ComApartment { fn drop(&mut self) { unsafe { CoUninitialize() } } }
struct ProcessHandle(HANDLE);
impl Drop for ProcessHandle { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }

#[derive(Clone, Debug)]
struct ProcessIdentity {
    path: String,
    aumid: Option<String>,
}

fn normalized(path: &Path) -> String {
    let path = path.to_string_lossy().replace('/', "\\");
    path.strip_prefix("\\\\?\\").unwrap_or(&path).to_lowercase()
}
fn process_identity(pid: u32) -> Option<ProcessIdentity> {
    // SAFETY: only query limited process metadata, then close the handle.
    unsafe {
        let handle = ProcessHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        QueryFullProcessImageNameW(handle.0, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len).ok()?;
        let path = normalized(&PathBuf::from(String::from_utf16_lossy(&path[..len as usize])));
        let mut id = vec![0u16; 512];
        let mut len = id.len() as u32;
        let result = GetApplicationUserModelId(handle.0, &mut len, PWSTR(id.as_mut_ptr()));
        let aumid = if result == 0 && len > 0 && len as usize <= id.len() {
            Some(String::from_utf16_lossy(&id[..(len as usize - 1)]).to_lowercase())
        } else { None };
        Some(ProcessIdentity { path, aumid })
    }
}

fn app_id(target: &AppTarget) -> String {
    let id = target.app_id.trim();
    id.strip_prefix("Appid: ").unwrap_or(id).to_lowercase()
}

fn directory(path: &str) -> &str {
    path.rsplit_once('\\').map(|(dir,_)| dir).unwrap_or("")
}
fn filename(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}
fn beneath(path: &str, root: &str) -> bool {
    !root.is_empty() && path.strip_prefix(root).is_some_and(|tail| tail.starts_with('\\'))
}
fn rooted_at(path: &str, component: &str) -> bool {
    path.contains(component)
}

// Recognized aliases use full executable paths and validated installation families, not loose filenames.
fn family_match(id: &str, path: &str, anchors: &[String]) -> bool {
    let name = filename(path);
    let same_install = |anchor_name: &str| anchors.iter().any(|a| filename(a) == anchor_name && beneath(path,directory(a)));
    match id {
        "valve.steam.client" => {
            (name == "steam.exe" || name == "steamwebhelper.exe")
                && (same_install("steam.exe") || rooted_at(path, "\\steam\\"))
        }
        "com.squirrel.discord.discord" => name == "discord.exe" && (rooted_at(path, "\\discord\\app-") || anchors.iter().any(|a| a == path)),
        "com.squirrel.discordptb.discordptb" => name == "discordptb.exe" && (rooted_at(path, "\\discordptb\\app-") || anchors.iter().any(|a| a == path)),
        "com.squirrel.discordcanary.discordcanary" => name == "discordcanary.exe" && (rooted_at(path, "\\discordcanary\\app-") || anchors.iter().any(|a| a == path)),
        "chrome" => name == "chrome.exe" && rooted_at(path, "\\google\\chrome\\application\\"),
        "chrome.beta" | "chromebeta" | "chrome beta" => name == "chrome.exe" && rooted_at(path, "\\google\\chrome beta\\application\\"),
        "telegram.telegramdesktop" => name == "telegram.exe" && (rooted_at(path, "\\telegram desktop\\") || anchors.iter().any(|a| a == path)),
        "yandex" => name == "browser.exe" && rooted_at(path, "\\yandex\\yandexbrowser\\application\\"),
        _ if id.ends_with("\\rustdesk\\rustdesk.exe") => name == "rustdesk.exe" && rooted_at(path, "\\rustdesk\\"),
        _ => false,
    }
}

fn matches(target:&AppTarget, pid:u32, ident:&ProcessIdentity, anchors:&[String]) -> bool {
    let id=app_id(target);
    if ident.aumid.as_ref().is_some_and(|aumid| !id.is_empty() && aumid == &id) { return true; }
    // Shared Windows hosts are not an application identity; their sessions can represent unrelated apps.
    if matches!(filename(&ident.path), "applicationframehost.exe" | "runtimebroker.exe" | "dllhost.exe" | "svchost.exe" | "rundll32.exe") { return false; }
    if ident.aumid.as_ref().is_some_and(|aumid| id.contains('!') && aumid != &id) { return false; }
    if target.pids.contains(&pid) { return true; }
    if anchors.iter().any(|a| a == &ident.path) { return true; }
    // A fully qualified taskbar AppID is an executable identity, independent of session display names.
    if Path::new(&id).is_absolute() && normalized(Path::new(&id)) == ident.path { return true; }
    family_match(&id, &ident.path, anchors)
}

#[derive(Clone, Debug, Hash, Eq, PartialEq)]
struct SessionKey {
    endpoint: String,
    instance: String,
    pid: u32,
}
struct Session {
    key: SessionKey,
    volume: f32,
    muted: bool,
    active: bool,
    read_at: Instant,
}
const WRITERS:usize=6;
const MAX_PENDING_SESSIONS:usize=256;

#[derive(Clone)]
struct Job { key: SessionKey, revision:u64, wanted:f32 }
struct Slot {
    wanted:f32,
    confirmed:f32,
    revision:u64,
    started:u64,
    done:u64,
    updated:Instant,
    ack_at:Option<Instant>,
    failed:bool,
}
impl Slot {
    fn new(observed:f32)->Self {
        Self{wanted:observed,confirmed:observed,revision:0,started:0,done:0,updated:Instant::now(),ack_at:None,failed:false}
    }
    fn pending(&self)->bool { self.done<self.revision }
    fn adjust(&mut self,observed:f32,read_at:Instant,delta:f32)->f32 {
        if !self.pending() {
            if self.ack_at.map_or(true,|ack| read_at>=ack) {self.wanted=observed;self.confirmed=observed;}
            else if self.failed {self.wanted=self.confirmed;}
        }
        let desired=(self.wanted+delta).clamp(0.0,1.0);
        if (desired-self.wanted).abs()>1e-6 {
            self.wanted=desired;
            self.revision+=1;
            self.updated=Instant::now();
        }
        desired
    }
    fn finish(&mut self,job:&Job,result:Result<f32,Option<f32>>) {
        self.done=job.revision;
        self.ack_at=Some(Instant::now());
        match result {
            Ok(actual)=>{self.confirmed=actual;self.failed=false; if self.done==self.revision{self.wanted=actual;}},
            Err(observed)=>{self.failed=true;if let Some(actual)=observed{self.confirmed=actual;}if self.done==self.revision{self.wanted=self.confirmed;}}
        }
    }
}
#[derive(Default)]
struct QueueState { slots: HashMap<SessionKey,Slot>, stopping:bool, completed:u64, total_us:u64, max_us:u64 }
struct SharedWriter {state:Mutex<QueueState>,wake:Condvar,failures:AtomicU64}
fn shard(key:&SessionKey)->usize {
    let mut hash=std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hash);(hash.finish() as usize)%WRITERS
}
impl SharedWriter {
    fn new()->Self{Self{state:Mutex::new(QueueState::default()),wake:Condvar::new(),failures:AtomicU64::new(0)}}
    fn pending(&self, key:&SessionKey)->bool {
        self.state.lock().expect("volume queue").slots.get(key).is_some_and(Slot::pending)
    }
    fn failed(&self,key:&SessionKey)->bool {
        self.state.lock().expect("volume queue").slots.get(key).is_some_and(|s|s.failed&&!s.pending())
    }
    fn reconcile_observed(&self,key:&SessionKey,observed:f32,read_at:Instant) {
        if let Some(slot)=self.state.lock().expect("volume queue").slots.get_mut(key) {
            if !slot.pending() && slot.ack_at.map_or(true,|ack|read_at>=ack) {
                slot.wanted=observed;slot.confirmed=observed;slot.failed=false;
            }
        }
    }
    fn take_timing(&self)->(u64,u64,u64) {
        let mut state=self.state.lock().expect("volume queue");
        let metrics=(state.completed,state.total_us,state.max_us);
        state.completed=0;state.total_us=0;state.max_us=0;
        metrics
    }
    fn queued_or_observed(&self,key:&SessionKey)->Option<f32> {
        self.state.lock().expect("volume queue").slots.get(key).filter(|s|s.pending()).map(|s|s.wanted)
    }
    fn desire(&self,session:&Session,delta:f32)->Option<(f32,bool)> {
        let mut state=self.state.lock().expect("volume queue");
        if !state.slots.contains_key(&session.key) {
            state.slots.retain(|_,s|s.pending()||s.updated.elapsed()<Duration::from_secs(8));
            if state.slots.len()>=MAX_PENDING_SESSIONS{self.failures.fetch_add(1,Ordering::Relaxed);return None;}
        }
        let slot=state.slots.entry(session.key.clone()).or_insert_with(||Slot::new(session.volume));
        let before=slot.revision;
        let wanted=slot.adjust(session.volume,session.read_at,delta);
        let changed=slot.revision!=before;
        drop(state);
        if changed{self.wake.notify_all();}
        Some((wanted,changed))
    }
    fn next(&self,index:usize)->Option<Job> {
        let mut state=self.state.lock().expect("volume queue");
        loop {
            let key=state.slots.iter().filter(|(k,s)|shard(k)==index&&s.started<s.revision).min_by_key(|(_,s)|s.updated).map(|(key,_)|key.clone());
            if let Some(key)=key {
                let slot=state.slots.get_mut(&key).expect("selected slot");
                slot.started=slot.revision;
                return Some(Job{key,revision:slot.revision,wanted:slot.wanted});
            }
            if state.stopping{return None;}
            state=self.wake.wait(state).expect("volume queue");
        }
    }
    #[cfg(test)]
    fn finish(&self,job:&Job,result:Result<f32,Option<f32>>) {self.finish_timed(job,result,Duration::ZERO);}
    fn finish_timed(&self,job:&Job,result:Result<f32,Option<f32>>,elapsed:Duration) {
        if result.is_err(){self.failures.fetch_add(1,Ordering::Relaxed);}
        let mut state=self.state.lock().expect("volume queue");
        if let Some(slot)=state.slots.get_mut(&job.key){slot.finish(job,result);}
        let us=elapsed.as_micros().min(u128::from(u64::MAX)) as u64;
        state.completed=state.completed.saturating_add(1);
        state.total_us=state.total_us.saturating_add(us);
        state.max_us=state.max_us.max(us);
        drop(state);
        self.wake.notify_all();
    }
    fn stop(&self){self.state.lock().expect("volume queue").stopping=true;self.wake.notify_all();}
}

struct WorkerSession { control:IAudioSessionControl2, volume:ISimpleAudioVolume, resolved_at:Instant }
struct WriterContext {
    sessions:HashMap<SessionKey,WorkerSession>,
    enumerator:IMMDeviceEnumerator,
    _apartment:ComApartment,
}
fn instance_id(control:&IAudioSessionControl2)->Option<String> {
    // SAFETY: returned CoTaskMem buffer is copied to an owned String, then freed.
    unsafe { let id=control.GetSessionInstanceIdentifier().ok()?;let value=id.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(id.0.cast()));value }
}
impl WriterContext {
    fn new()->Result<Self,String> {
        let apartment=ComApartment::new()?;
        // SAFETY: this worker owns its COM interfaces exclusively.
        let enumerator=unsafe{CoCreateInstance(&MMDeviceEnumerator,None,CLSCTX_ALL)}.map_err(|e|e.to_string())?;
        Ok(Self{sessions:HashMap::new(),enumerator,_apartment:apartment})
    }
    fn resolve(&mut self,key:&SessionKey)->Option<&WorkerSession> {
        let valid=self.sessions.get(key).is_some_and(|s|s.resolved_at.elapsed()<Duration::from_secs(8));
        if !valid {
            self.sessions.retain(|_,s|s.resolved_at.elapsed()<Duration::from_secs(8));
            if self.sessions.len()>=24{self.sessions.clear();}
            // SAFETY: reopen exact endpoint and require the exact verified session instance ID and PID.
            // No COM interfaces are moved between threads; no process/app-name fallback is used here.
            unsafe {
                let device=self.enumerator.GetDevice(&HSTRING::from(&key.endpoint)).ok()?;
                let manager:IAudioSessionManager2=device.Activate(CLSCTX_ALL,None).ok()?;
                let list=manager.GetSessionEnumerator().ok()?;
                for i in 0..list.GetCount().ok()? {
                    let Ok(base)=list.GetSession(i) else{continue};
                    let Ok(control)=base.cast::<IAudioSessionControl2>() else{continue};
                    if control.GetState().ok()==Some(AudioSessionStateExpired) || control.GetProcessId().ok()!=Some(key.pid) || instance_id(&control).as_ref()!=Some(&key.instance){continue;}
                    let Ok(volume)=base.cast::<ISimpleAudioVolume>() else{continue};
                    self.sessions.insert(key.clone(),WorkerSession{control,volume,resolved_at:Instant::now()});
                    break;
                }
            }
        }
        self.sessions.get(key)
    }
    fn write(&mut self,job:&Job)->Result<f32,Option<f32>> {
        let session=self.resolve(&job.key).ok_or(None)?;
        // SAFETY: the exact session instance was independently verified before caching.
        // SetMasterVolume is the only potentially blocking mutating RPC; it runs on this worker.
        let result=unsafe {
            if session.control.GetState().ok()==Some(AudioSessionStateExpired)||session.control.GetProcessId().ok()!=Some(job.key.pid) {
                Err(None)
            } else {
                let old=session.volume.GetMasterVolume().ok();
                if old.is_some_and(|old|(old-job.wanted).abs()<=1e-6) {Ok(job.wanted)}
                else if session.volume.SetMasterVolume(job.wanted,&GUID::from_u128(0x9dca4b51c1e8442e9c2ee188e5142843)).is_ok() {Ok(job.wanted)}
                else {Err(session.volume.GetMasterVolume().ok().or(old))}
            }
        };
        if result.is_err(){self.sessions.remove(&job.key);}
        result
    }
}
struct WriterPool {queue:Arc<SharedWriter>,threads:Vec<thread::JoinHandle<()>>}
impl WriterPool {
    fn new()->Result<Self,String> {
        let queue=Arc::new(SharedWriter::new());
        let mut pool=Self{queue,threads:Vec::new()};
        for index in 0..WRITERS {
            let shared=pool.queue.clone();
            let (ready_tx,ready_rx)=std::sync::mpsc::sync_channel(1);
            let worker=thread::Builder::new().name(format!("audio-write-{index}")).spawn(move || {
                let mut context=match WriterContext::new(){Ok(context)=>{let _=ready_tx.send(Ok(()));context},Err(e)=>{let _=ready_tx.send(Err(e));return;}};
                while let Some(job)=shared.next(index){let start=Instant::now();let result=context.write(&job);shared.finish_timed(&job,result,start.elapsed());}
            }).map_err(|e|e.to_string())?;
            pool.threads.push(worker);
            ready_rx.recv_timeout(Duration::from_secs(3)).map_err(|e|e.to_string())??;
        }
        Ok(pool)
    }
}
impl Drop for WriterPool {
    fn drop(&mut self) {
        self.queue.stop();
        let deadline=Instant::now()+Duration::from_secs(1);
        while self.threads.iter().any(|t|!t.is_finished()) && Instant::now()<deadline {thread::sleep(Duration::from_millis(5));}
        for worker in self.threads.drain(..){if worker.is_finished(){let _=worker.join();}}
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
struct TargetKey {
    id: String,
    executable: Option<String>,
    pids: Vec<u32>,
}
impl TargetKey {
    fn new(target:&AppTarget)->Self {
        let mut pids=target.pids.clone();
        pids.sort_unstable();
        pids.dedup();
        Self{id:app_id(target),executable:target.executable.as_deref().map(normalized),pids}
    }
}
struct CachedTarget {
    time: Instant,
    sessions: Vec<Session>,
}
fn osd_name(target:&AppTarget)->String {
    match app_id(target).as_str() {
        "valve.steam.client" => "Steam".into(),
        "com.squirrel.discord.discord" => "Discord".into(),
        "com.squirrel.discordptb.discordptb" => "Discord PTB".into(),
        "com.squirrel.discordcanary.discordcanary" => "Discord Canary".into(),
        _ if target.display_name.is_empty()=>target.app_id.clone(),
        _=>target.display_name.clone(),
    }
}

pub struct AudioEngine {
    // Keep interfaces alive for the lifetime of the worker; field drop order releases them before COM.
    cache: HashMap<TargetKey,CachedTarget>,
    last_key: Option<TargetKey>,
    endpoints: Vec<(String,IAudioSessionManager2)>,
    writer: WriterPool,
    endpoints_at: Option<Instant>,
    enumerator: IMMDeviceEnumerator,
    _apartment: ComApartment,
}

impl AudioEngine {
    pub fn new() -> Result<Self,String> {
        let apartment = ComApartment::new()?;
        // SAFETY: initialized COM, CLSID is the system audio endpoint enumerator.
        let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator,None,CLSCTX_ALL) }.map_err(|e| e.to_string())?;
        Ok(Self{cache:HashMap::new(),last_key:None,endpoints:Vec::new(),writer:WriterPool::new()?,endpoints_at:None,enumerator,_apartment:apartment})
    }

    fn refresh_endpoints(&mut self) -> Result<(),String> {
        if self.endpoints_at.is_some_and(|at| at.elapsed()<ENDPOINT_TTL) { return Ok(()); }
        let mut managers=Vec::new();
        // SAFETY: enumerate only active render devices; activate the per-session manager, not endpoint-volume control.
        unsafe {
            let mut ids=HashSet::new();
            let device_id=|device:&windows::Win32::Media::Audio::IMMDevice| {
                let id=device.GetId().ok()?;
                let value=id.to_string().ok();
                windows::Win32::System::Com::CoTaskMemFree(Some(id.0.cast()));
                value
            };
            // First consider Windows default media and communications routes before inactive secondary routes.
            for role in [eMultimedia,eCommunications] {
                if let Ok(device)=self.enumerator.GetDefaultAudioEndpoint(eRender,role) {
                    if let Some(id)=device_id(&device) {
                        if ids.insert(id.clone()) {
                            if let Ok(manager)=device.Activate::<IAudioSessionManager2>(CLSCTX_ALL,None) {managers.push((id,manager));}
                        }
                    }
                }
            }
            let devices=self.enumerator.EnumAudioEndpoints(eRender,DEVICE_STATE_ACTIVE).map_err(|e| e.to_string())?;
            for i in 0..devices.GetCount().map_err(|e| e.to_string())? {
                if let Ok(device)=devices.Item(i) {
                    let Some(id)=device_id(&device) else{continue};
                    if !ids.insert(id.clone()){continue;}
                    if let Ok(manager)=device.Activate::<IAudioSessionManager2>(CLSCTX_ALL,None) { managers.push((id,manager)); }
                }
            }
        }
        self.endpoints=managers;
        self.endpoints_at=Some(Instant::now());
        Ok(())
    }

    pub fn warm(&mut self,target:&AppTarget)->Result<(),String> {
        let key=TargetKey::new(target);
        self.last_key=Some(key.clone());
        if let Some(cache)=self.cache.get(&key) {
            let ttl=if cache.sessions.is_empty(){EMPTY_CACHE_TTL}else{CACHE_TTL};
            if cache.sessions.iter().any(|session|self.writer.queue.pending(&session.key)) || (cache.time.elapsed()<ttl && !cache.sessions.iter().any(|session|self.writer.queue.failed(&session.key))) { return Ok(()); }
        }
        // Keep only recent identity evidence; switching apps during a short burst needs no new COM lookup.
        self.cache.retain(|_,entry|entry.time.elapsed()<CACHE_TTL || entry.sessions.iter().any(|session|self.writer.queue.pending(&session.key)));
        if self.cache.len()>=12 {self.cache.clear();}
        self.refresh_endpoints()?;
        let mut identities: HashMap<u32,Option<ProcessIdentity>>=HashMap::new();
        let mut paths=Vec::new();
        if let Some(path)=&target.executable { if path.is_absolute(){ paths.push(normalized(path)); } }
        for &pid in &target.pids {
            if let Some(ident)=identities.entry(pid).or_insert_with(|| process_identity(pid)).as_ref() {
                if !paths.contains(&ident.path) {paths.push(ident.path.clone());}
            }
        }
        let mut sessions=Vec::new();
        let mut seen: HashSet<SessionKey>=HashSet::new();
        // SAFETY: Core Audio objects are used on this same COM worker; no volume changes during warm().
        unsafe {
            for (endpoint_id,manager) in &self.endpoints {
                let Ok(list)=manager.GetSessionEnumerator() else {continue};
                let Ok(count)=list.GetCount() else {continue};
                for i in 0..count {
                    let Ok(base)=list.GetSession(i) else{continue};
                    let Ok(control)=base.cast::<IAudioSessionControl2>() else{continue};
                    if control.GetState().ok()==Some(AudioSessionStateExpired) {continue;}
                    // IsSystemSoundsSession reports S_OK for system sounds, S_FALSE for others.
                    if control.IsSystemSoundsSession().0 == 0 {continue;}
                    let Ok(pid)=control.GetProcessId() else{continue};
                    if pid==0 {continue;}
                    let identity=identities.entry(pid).or_insert_with(||process_identity(pid));
                    let Some(identity)=identity.as_ref() else{continue};
                    if !matches(target,pid,identity,&paths){continue;}
                    let Some(instance)=instance_id(&control) else{continue};
                    let key=SessionKey{endpoint:endpoint_id.clone(),instance,pid};
                    if !seen.insert(key.clone()){continue;}
                    let Ok(volume)=base.cast::<ISimpleAudioVolume>() else{continue};
                    let read_at=Instant::now();
                    let pending=self.writer.queue.queued_or_observed(&key);
                    let observed=pending.or_else(||volume.GetMasterVolume().ok());
                    let Some(observed)=observed else{continue};
                    if pending.is_none(){self.writer.queue.reconcile_observed(&key,observed,read_at);}
                    let Ok(muted)=volume.GetMute() else{continue};
                    let active=control.GetState().ok()==Some(AudioSessionStateActive);
                    sessions.push(Session{key,volume:observed,muted:muted.as_bool(),active,read_at});
                }
            }
        }
        self.cache.insert(key,CachedTarget{time:Instant::now(),sessions});
        Ok(())
    }

    pub fn adjust(&mut self,target:&AppTarget,notches:i32,step_pct:u8)->Result<Option<VolumeState>,String> {
        if notches==0 || step_pct==0 {return Ok(None);}
        self.warm(target)?;
        let mut state=None;
        let mut active_state=None;
        let mut changed_state=None;
        let mut changed_active=None;
        let name=osd_name(target);
        let delta=notches as f32 * f32::from(step_pct.min(20)) / 100.0;
        if let Some(cache)=self.cache.get(&TargetKey::new(target)) {
            for session in &cache.sessions {
                let Some((wanted,changed))=self.writer.queue.desire(session,delta) else{continue};
                let value=VolumeState{name:name.clone(),volume:wanted,muted:session.muted};
                if state.is_none(){state=Some(value.clone());}
                if changed && changed_state.is_none(){changed_state=Some(value.clone());}
                if session.active {
                    if active_state.is_none(){active_state=Some(value.clone());}
                    if changed && changed_active.is_none(){changed_active=Some(value);}
                }
            }
        }
        Ok(changed_active.or(active_state).or(changed_state).or(state))
    }

    pub fn matched_sessions(&self)->usize { self.last_key.as_ref().and_then(|key|self.cache.get(key)).map_or(0, |cache|cache.sessions.len()) }
    pub fn take_write_stats(&self)->(u64,u64,u64){self.writer.queue.take_timing()}
    pub fn take_write_failures(&self)->u64 {self.writer.queue.failures.swap(0,Ordering::Relaxed)}
    pub fn clear_target_cache(&mut self) {self.cache.retain(|_,cache|cache.sessions.iter().any(|session|self.writer.queue.pending(&session.key)));self.last_key=None;}
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target(id:&str)->AppTarget {AppTarget{app_id:id.to_string(),..Default::default()}}
    fn identity(path:&str)->ProcessIdentity {ProcessIdentity{path:path.to_lowercase(),aumid:None}}
    #[test] fn distinct_identities(){
        assert!(matches(&target("com.squirrel.Discord.Discord"),1,&identity(r"C:\Users\x\AppData\Local\Discord\app-1\Discord.exe"),&[]));
        assert!(!matches(&target("com.squirrel.Discord.Discord"),1,&identity(r"C:\Steam\steamwebhelper.exe"),&[]));
        assert!(matches(&target("Valve.Steam.Client"),1,&identity(r"D:\Apps\Steam\bin\steamwebhelper.exe"),&[]));
        assert!(!matches(&target("Valve.Steam.Client"),1,&identity(r"C:\SomeApp\steamwebhelper.exe"),&[]));
        assert!(!matches(&target("Unknown"),1,&identity(r"C:\Steam\steamwebhelper.exe"),&[]));
        assert!(matches(&target("Yandex"),1,&identity(r"C:\Users\x\Yandex\YandexBrowser\Application\browser.exe"),&[]));
        assert!(!matches(&target("Yandex"),1,&identity(r"C:\Wrong\browser.exe"),&[]));
        assert!(!matches(&target("Chrome"),1,&identity(r"C:\Program Files\Google\Chrome Beta\Application\chrome.exe"),&[]));
    }
    #[test] fn stable_audio_key_and_static_labels(){
        let mut a=target("Valve.Steam.Client");
        a.display_name="Window 1".into();a.pids=vec![7,2,7];
        let mut b=a.clone();b.display_name="Window 2".into();b.pids=vec![2,7];
        assert_eq!(TargetKey::new(&a),TargetKey::new(&b));
        assert_eq!(osd_name(&a),"Steam");assert_eq!(osd_name(&b),"Steam");
        b.pids.push(9);assert_ne!(TargetKey::new(&a),TargetKey::new(&b));
        b=target("com.squirrel.Discord.Discord");b.display_name="channel name".into();
        assert_eq!(osd_name(&b),"Discord");
    }
    #[test]
    fn slow_rpc_coalesces_without_blocking_wheel() {
        let q=Arc::new(SharedWriter::new());
        let target=SessionKey{endpoint:"test-device".into(),instance:"test-instance".into(),pid:1};
        let session=Session{key:target.clone(),volume:0.5,muted:false,active:true,read_at:Instant::now()};
        let (entered_tx,entered_rx)=std::sync::mpsc::sync_channel(1);
        let (finished_tx,finished_rx)=std::sync::mpsc::sync_channel(1);
        let q2=q.clone();
        let k2=target.clone();
        let worker=thread::spawn(move || {
            let first=q2.next(shard(&k2)).expect("first write");
            entered_tx.send(first.wanted).unwrap();
            thread::sleep(Duration::from_millis(750));
            q2.finish(&first,Ok(first.wanted));
            let final_job=q2.next(shard(&k2)).expect("coalesced write");
            q2.finish(&final_job,Ok(final_job.wanted));
            finished_tx.send((first.wanted,final_job.wanted,final_job.revision)).unwrap();
        });
        let (wanted,_)=q.desire(&session,0.05).unwrap();
        assert!((wanted-0.55).abs()<0.001);
        assert!(entered_rx.recv_timeout(Duration::from_secs(2)).is_ok());
        let started=Instant::now();
        for _ in 0..15 {q.desire(&session,0.05).unwrap();}
        for _ in 0..6 {q.desire(&session,-0.05).unwrap();}
        let duration=started.elapsed();
        assert!(duration<Duration::from_millis(30),"wheel thread blocked: {duration:?}");
        // 0.55 + 15 steps clamps 1.0; reversing six steps must reach 0.70, not 1.0.
        assert!((q.queued_or_observed(&target).unwrap()-0.7).abs()<0.001);
        let (first,final_value,revision)=finished_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!((first-0.55).abs()<0.001 && (final_value-0.7).abs()<0.001 && revision>2);
        assert!(!q.pending(&target));
        worker.join().unwrap();
        q.stop();
    }

    #[test]
    fn external_idle_read_and_failed_write_reconcile() {
        let mut slot=Slot::new(0.5);
        let first=Instant::now();
        assert!((slot.adjust(0.5,first,0.05)-0.55).abs()<0.001);
        let key=SessionKey{endpoint:"test".into(),instance:"test".into(),pid:1};
        let job=Job{key,revision:1,wanted:0.55};
        slot.finish(&job,Ok(0.55));
        assert!((slot.adjust(0.5,first,0.05)-0.6).abs()<0.001);
        let job=Job{revision:2,wanted:0.6,..job};
        slot.finish(&job,Err(Some(0.55)));
        assert!((slot.adjust(0.5,first,-0.05)-0.5).abs()<0.001);
        let job=Job{revision:3,wanted:0.5,..job};
        slot.finish(&job,Ok(0.5));
        assert!((slot.adjust(0.2,Instant::now(),0.05)-0.25).abs()<0.001);
    }
    #[test] fn exact_and_package(){
        let mut t=target("vendor.foo");
        let p=identity(r"C:\One\foo.exe");
        assert!(!matches(&t,8,&p,&[]));
        assert!(matches(&t,8,&p,&[p.path.clone()]));
        assert!(!matches(&t,8,&identity(r"C:\Two\foo.exe"),&[p.path.clone()]));
        t.pids=vec![8];
        assert!(matches(&t,8,&p,&[]));
        let p=ProcessIdentity{path:"c:\\app.exe".into(),aumid:Some("vendor.foo".into())};
        assert!(matches(&t,9,&p,&[]));
        assert!(!matches(&t,8,&identity(r"C:\Windows\System32\RuntimeBroker.exe"),&[]));
    }
}
