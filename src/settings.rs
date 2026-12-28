use std::{fs, path::PathBuf};
use serde_json::{json,Value};

const STEPS: [u8;7] = [1,2,3,5,10,15,20];
fn folder() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(if cfg!(feature="browser-edition") {"TaskbarVolumeControlBrowser"} else {"TaskbarVolumeControl"})
}
fn read(path:&PathBuf) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}
fn valid(step:u8) -> u8 { if STEPS.contains(&step) {step} else {5} }
pub fn load_step() -> u8 {
    if let Some(value) = read(&folder().join("settings-rust.json"))
        .and_then(|v|v.get("VolumeStepPercent")?.as_u64()) {
        return u8::try_from(value).ok().map(valid).unwrap_or(5);
    }
    read(&folder().join("settings.json"))
        .and_then(|v|v.get("VolumeStep")?.as_f64())
        .filter(|v|v.is_finite() && *v>=0.01 && *v<=0.20)
        .map(|v|valid((v*100.).round() as u8)).unwrap_or(5)
}
pub fn save_step(step:u8) -> Result<(),String> {
    let dir = folder();
    fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
    let temp = dir.join(format!("settings-rust-{}.tmp",std::process::id()));
    let final_path = dir.join("settings-rust.json");
    fs::write(&temp, serde_json::to_vec_pretty(&json!({"VolumeStepPercent":valid(step)})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    fs::rename(temp,final_path).map_err(|e|e.to_string())
}
pub fn log_error(message:&str) {
    use std::{sync::{Mutex,OnceLock},time::{Instant,Duration}};
    static LAST: OnceLock<Mutex<Option<(String,Instant)>>> = OnceLock::new();
    let Ok(mut last) = LAST.get_or_init(||Mutex::new(None)).lock() else { return };
    if last.as_ref().is_some_and(|(previous,at)|previous==message && at.elapsed()<Duration::from_secs(10)) {return}
    *last=Some((message.to_owned(),Instant::now()));
    let dir=folder();
    let _=fs::create_dir_all(&dir);
    let _=fs::write(dir.join("rust-last-error.txt"),message);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn only_supported_menu_steps(){assert_eq!(valid(10),10);assert_eq!(valid(0),5);assert_eq!(valid(7),5)}
}
