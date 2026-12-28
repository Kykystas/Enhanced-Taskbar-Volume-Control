use crate::common::LatencyTrace;
use std::collections::VecDeque;
use std::sync::{OnceLock,mpsc::{self,SyncSender}};
use std::time::Duration;

static TX: OnceLock<SyncSender<String>>=OnceLock::new();
pub fn start(){
    let (tx,rx)=mpsc::sync_channel::<String>(64);
    if TX.set(tx).is_err(){return}
    let _=std::thread::Builder::new().name("latency-diagnostics".into()).spawn(move||{
        let path=std::env::var_os("APPDATA").map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir).join(if cfg!(feature="browser-edition"){"TaskbarVolumeControlBrowser"}else{"TaskbarVolumeControl"}).join("rust-latency.log");
        let mut lines=VecDeque::with_capacity(64);
        let mut changed=false;
        let mut last_write=std::time::Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(line)=>{
                    if lines.len()==64{lines.pop_front();}
                    lines.push_back(line);changed=true;
                    while let Ok(line)=rx.try_recv(){if lines.len()==64{lines.pop_front();}lines.push_back(line);}
                }
                Err(mpsc::RecvTimeoutError::Disconnected)=>break,
                Err(mpsc::RecvTimeoutError::Timeout)=>{}
            }
            if changed && last_write.elapsed()>=Duration::from_millis(500) {
                let text=lines.iter().cloned().collect::<Vec<_>>().join("\n");
                let _=std::fs::write(&path,text);
                changed=false; last_write=std::time::Instant::now();
            }
        }
    });
}
pub fn record(trace:LatencyTrace,paint_us:u128,outcome:&str){
    if let Some(tx)=TX.get(){
        let category=trace.category;
        let queue=trace.queue_us;
        let lookup=trace.lookup_us;
        let audio=trace.audio_us;
        let ui=trace.ui_sent_at.elapsed().as_micros().saturating_sub(paint_us);
        let total=trace.enqueued_at.elapsed().as_micros();
        let _=tx.try_send(format!("{category} {outcome} queue={queue}us lookup={lookup}us audio_submit={audio}us ui_wait={ui}us paint={paint_us}us total={total}us"));
    }
}
pub fn category(app_id:&str)->&'static str{
    let id=app_id.to_ascii_lowercase();
    if id.contains("discord"){"discord"}else if id=="valve.steam.client"||id.ends_with("\\steam.exe")||id.ends_with("\\steamwebhelper.exe"){"steam"}
    else if id.contains("spotify"){"spotify"}else if id.contains("chrome")||id.contains("yandex")||id.contains("firefox")||id.contains("edge"){"browser"}else{"other"}
}


pub fn record_writes(count:u64,total_us:u64,max_us:u64,failures:u64){
    if let Some(tx)=TX.get(){
        let _=tx.try_send(format!("windows_audio_writes count={count} total={total_us}us max={max_us}us failures={failures}"));
    }
}
