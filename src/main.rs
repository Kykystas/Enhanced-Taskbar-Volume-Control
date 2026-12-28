#![cfg_attr(not(debug_assertions), windows_subsystem="windows")]
mod common;
mod pipeline;
mod settings;
mod taskbar;
mod audio;
mod ui;
mod diagnostics;
#[cfg(feature="browser-edition")] mod browser;
#[cfg(feature="browser-edition")] mod browser_bridge;

use std::sync::{Arc,atomic::{AtomicBool,AtomicU8,Ordering},mpsc};
use std::time::{Duration,Instant};
use std::thread;
use common::{UiMessage,UiCommand,WheelEvent};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle,GetLastError,ERROR_ALREADY_EXISTS,HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext,DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

struct Instance(HANDLE);
impl Drop for Instance {
    fn drop(&mut self) { unsafe { let _=CloseHandle(self.0); } }
}
fn run()->Result<(),String> {
    // SAFETY: this is called before any window is created; a named local mutex guards only our executable.
    let mutex=unsafe {
        let _=SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let h=CreateMutexW(None,false,w!("Local\\TaskbarVolumeRust")).map_err(|e|e.to_string())?;
        if GetLastError()==ERROR_ALREADY_EXISTS {let _=CloseHandle(h);return Ok(());}
        Instance(h)
    };
    let _instance=mutex;
    if std::env::args().any(|arg| arg == "--diagnostics") { diagnostics::start(); }
    let initial=settings::load_step();
    let step=Arc::new(AtomicU8::new(initial));
    let stopped=Arc::new(AtomicBool::new(false));
    let (wheel_tx,wheel_rx)=mpsc::channel::<WheelEvent>();
    let (ui_tx,ui_rx)=mpsc::channel::<UiMessage>();
    let (cmd_tx,cmd_rx)=mpsc::channel::<UiCommand>();
    let (ready_tx,ready_rx)=mpsc::sync_channel::<Result<(),String>>(1);
    let worker_stop=stopped.clone();
    let worker_step=step.clone();
    let worker_ui=ui_tx.clone();
    let worker=thread::Builder::new().name("volume-worker".into()).spawn(move || {
        let init=(|| Ok::<_,String>((taskbar::TaskbarResolver::new()?,audio::AudioEngine::new()?)))();
        let (mut resolver,mut engine)=match init {
            Ok(pair)=>{let _=ready_tx.send(Ok(()));pair}
            Err(e)=>{let _=ready_tx.send(Err(e));return}
        };
        let mut batch=pipeline::ScrollBatch::default();
        let mut events=Vec::with_capacity(64);
        let mut last_hover: Option<Instant> = None;
        let mut last_stats=Instant::now();
        while !worker_stop.load(Ordering::Acquire) {
            match wheel_rx.recv_timeout(Duration::from_millis(35)) {
                Ok(event)=>{
                    events.clear();events.push(event);
                    while events.len()<256 {
                        match wheel_rx.try_recv(){Ok(e)=>events.push(e),Err(_)=>break}
                    }
                    let oldest=events[0].enqueued_at;
                    let queued_us=oldest.elapsed().as_micros();
                    let lookup_us=std::cell::Cell::new(0u128);
                    batch.process(&events,|x,y|{
                        let start=Instant::now();
                        let result=resolver.resolve(x,y);
                        lookup_us.set(lookup_us.get()+start.elapsed().as_micros());
                        result
                    },|target,steps|{
                        if worker_stop.load(Ordering::Acquire){return}
                        let start=Instant::now();
                        let result=engine.adjust(target,steps,worker_step.load(Ordering::Relaxed));
                        let trace=common::LatencyTrace{
                            category:diagnostics::category(&target.app_id), enqueued_at:oldest, queue_us:queued_us,
                            lookup_us:lookup_us.replace(0), audio_us:start.elapsed().as_micros(), ui_sent_at:Instant::now()
                        };
                        match result {
                            Ok(Some(s))=>{let _=worker_ui.send(UiMessage::TracedVolume(s,trace));}
                            Ok(None)=>diagnostics::record(trace,0,"no-session"),
                            Err(e)=>{diagnostics::record(trace,0,"error");settings::log_error(&e)}
                        }
                    });
                }
                Err(mpsc::RecvTimeoutError::Timeout)=>{
                    if let Some(target)=resolver.warm_under_cursor() {
                        last_hover=Some(Instant::now());
                        if let Err(e)=engine.warm(&target){settings::log_error(&e)}
                    } else if last_hover.is_some_and(|at|at.elapsed()>Duration::from_millis(650)) {
                        engine.clear_target_cache();last_hover=None;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected)=>break,
            }
            if last_stats.elapsed()>=Duration::from_millis(250) {
                last_stats=Instant::now();
                let (count,total,max)=engine.take_write_stats();
                let failures=engine.take_write_failures();
                if count>0 || failures>0 {
                    diagnostics::record_writes(count,total,max,failures);
                    if failures>0{settings::log_error("An asynchronous audio write failed; it will be rechecked before the next adjustment.");}
                }
            }
        }
    }).map_err(|e|e.to_string())?;
    let ready=ready_rx.recv_timeout(Duration::from_secs(8)).map_err(|e|e.to_string()).and_then(|x|x);
    #[cfg(not(feature="browser-edition"))] ready?;
    #[cfg(feature="browser-edition")] if let Err(e)=ready {settings::log_error(&format!("Taskbar audio unavailable; browser mode continues: {e}"));}

    #[cfg(feature="browser-edition")]
    browser::start(step.clone(),ui_tx.clone(),stopped.clone())?;
    let hook=taskbar::MouseHook::start(wheel_tx)?;
    let command_stop=stopped.clone();
    let command_step=step.clone();
    let command_ui=ui_tx.clone();
    let commands=thread::Builder::new().name("tray-settings".into()).spawn(move ||{
        while !command_stop.load(Ordering::Acquire) {
            match cmd_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(UiCommand::SetStep(value)) if [1,2,3,5,10,15,20].contains(&value)=>{
                    command_step.store(value,Ordering::Release);
                    if let Err(e)=settings::save_step(value){settings::log_error(&e);}
                    let _=command_ui.send(UiMessage::SetStep(value));
                },
                Ok(UiCommand::Exit)=>{command_stop.store(true,Ordering::Release);let _=command_ui.send(UiMessage::Shutdown);break},
                Ok(_)|Err(mpsc::RecvTimeoutError::Timeout)=>{},
                Err(mpsc::RecvTimeoutError::Disconnected)=>break,
            }

        }
    }).map_err(|e|e.to_string())?;
    let result=ui::run_ui(ui_rx,cmd_tx,initial);
    stopped.store(true,Ordering::Release);
    drop(hook);
    let _=commands.join();
    let deadline=Instant::now()+Duration::from_secs(2);
    while !worker.is_finished() && Instant::now()<deadline {thread::sleep(Duration::from_millis(10));}
    if worker.is_finished(){let _=worker.join();}
    result
}
fn main() {
    if let Err(error)=run(){settings::log_error(&error);std::process::exit(1);}
}
