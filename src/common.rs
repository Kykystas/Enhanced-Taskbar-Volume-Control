use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppTarget {
    pub app_id: String,
    pub executable: Option<PathBuf>,
    pub pids: Vec<u32>,
    pub display_name: String,
}

#[derive(Clone, Debug)]
pub struct VolumeState {
    pub name: String,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct WheelEvent {
    pub x: i32,
    pub y: i32,
    pub delta: i32,
    pub enqueued_at: std::time::Instant,
}

#[derive(Clone, Debug)]
pub enum UiMessage {
    Volume(VolumeState),
    TracedVolume(VolumeState, LatencyTrace),
    SetStep(u8),
    Shutdown,
}

#[derive(Clone, Copy, Debug)]
pub enum UiCommand {
    SetStep(u8),
    Exit,
}

#[derive(Clone, Debug)]
pub struct LatencyTrace {
    pub category: &'static str,
    pub enqueued_at: std::time::Instant,
    pub queue_us: u128,
    pub lookup_us: u128,
    pub audio_us: u128,
    pub ui_sent_at: std::time::Instant,
}
