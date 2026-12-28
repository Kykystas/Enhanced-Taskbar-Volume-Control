use crate::common::{UiCommand, UiMessage, VolumeState};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{
    mpsc::{Receiver, Sender, TryRecvError},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WAKE: u32 = WM_APP + 1;
const TRAY: u32 = WM_APP + 2;
const BAR_TIMER: usize = 1;
const HIDE_TIMER: usize = 2;
const WIDTH: i32 = 320;
const HEIGHT: i32 = 96;
const BAR_TIME: Duration = Duration::from_millis(40);
const STEPS: [u8; 7] = [1, 2, 3, 5, 10, 15, 20];
const EXIT: usize = 100;

#[derive(Clone, Debug)]
struct Meter {
    state: VolumeState,
    from: f32,
    start: Instant,
}
impl Meter {
    fn new(state: VolumeState, now: Instant) -> Self {
        Self {
            from: state.volume.clamp(0.0, 1.0),
            state,
            start: now,
        }
    }
    fn value(&self, now: Instant) -> f32 {
        if self.state.muted {
            return 0.0;
        }
        let t = (now.saturating_duration_since(self.start).as_secs_f32() / BAR_TIME.as_secs_f32())
            .clamp(0.0, 1.0);
        let target = self.state.volume.clamp(0.0, 1.0);
        self.from + (target - self.from) * t
    }
    fn update(&mut self, state: VolumeState, now: Instant) {
        let same = self.state.name == state.name && !self.state.muted && !state.muted;
        self.from = if same {
            self.value(now)
        } else {
            state.volume.clamp(0.0, 1.0)
        };
        self.start = now;
        self.state = state;
    }
}
struct State {
    step: u8,
    meter: Option<Meter>,
    commands: Sender<UiCommand>,
    visible: bool,
    queue: Arc<Mutex<VecDeque<UiMessage>>>,
    taskbar_created: u32,
}
thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}
fn state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|slot| slot.borrow_mut().as_mut().map(f))
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | g << 8 | b << 16)
}

pub fn run_ui(
    rx: Receiver<UiMessage>,
    commands: Sender<UiCommand>,
    initial_step: u8,
) -> Result<(), String> {
    let queue = Arc::new(Mutex::new(VecDeque::new()));
    // SAFETY: class, window, timers and UI state are owned exclusively by this message-loop thread.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: w!("TaskbarVolumeRustMeter"),
            hIcon: app_icon(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("RegisterClassW failed".into());
        }
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_LAYERED,
            wc.lpszClassName,
            w!("Application volume"),
            WS_POPUP,
            -32000,
            -32000,
            WIDTH,
            HEIGHT,
            None,
            None,
            instance,
            None,
        )
        .map_err(|e| e.to_string())?;
        if let Err(e) = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) {
            let _ = DestroyWindow(hwnd);
            return Err(e.to_string());
        }
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        STATE.with(|slot| {
            *slot.borrow_mut() = Some(State {
                step: initial_step,
                meter: None,
                commands,
                visible: false,
                queue: Arc::clone(&queue),
                taskbar_created,
            })
        });
        if !add_tray(hwnd) {
            let _ = DestroyWindow(hwnd);
            STATE.with(|s| *s.borrow_mut() = None);
            return Err("Unable to create volume tray icon".into());
        }
        let raw_hwnd = hwnd.0 as usize;
        std::thread::Builder::new()
            .name("volume-ui-bridge".into())
            .spawn(move || {
                // The HWND is only used as a message destination; this worker never calls UI functions synchronously.
                let hwnd = HWND(raw_hwnd as *mut _);
                loop {
                    let Ok(first) = rx.recv() else {
                        if let Ok(mut q) = queue.lock() {
                            q.push_back(UiMessage::Shutdown);
                        }
                        let _ = PostMessageW(hwnd, WAKE, WPARAM(0), LPARAM(0));
                        break;
                    };
                    let Ok(mut q) = queue.lock() else {
                        break;
                    };
                    let notify = q.is_empty();
                    let mut next = Some(first);
                    let mut stop = false;
                    while let Some(item) = next {
                        if matches!(item, UiMessage::Shutdown) {
                            stop = true;
                        }
                        if matches!(item, UiMessage::Volume(_) | UiMessage::TracedVolume(_, _))
                            && matches!(q.back(), Some(UiMessage::Volume(_) | UiMessage::TracedVolume(_, _)))
                        {
                            q.pop_back();
                        }
                        q.push_back(item);
                        if stop {
                            break;
                        }
                        next = match rx.try_recv() {
                            Ok(m) => Some(m),
                            Err(TryRecvError::Disconnected) | Err(TryRecvError::Empty) => None,
                        };
                    }
                    drop(q);
                    if notify && PostMessageW(hwnd, WAKE, WPARAM(0), LPARAM(0)).is_err() {
                        break;
                    }
                    if stop {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let mut msg = MSG::default();
        loop {
            let ret = GetMessageW(&mut msg, None, 0, 0).0;
            if ret == -1 {
                let _ = DestroyWindow(hwnd);
                STATE.with(|s| *s.borrow_mut() = None);
                return Err("GetMessageW failed".into());
            }
            if ret == 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        STATE.with(|s| *s.borrow_mut() = None);
        Ok(())
    }
}
unsafe fn app_icon() -> HICON {
    if let Ok(module)=GetModuleHandleW(None) {
        let instance: HINSTANCE=module.into();
        if let Ok(icon)=LoadIconW(instance,PCWSTR(1usize as *const u16)){return icon;}
    }
    LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
}
unsafe fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY,
        ..Default::default()
    };
    d.hIcon = app_icon();
    let tip = wide(if cfg!(feature="browser-edition") {"ETVC Browser Edition"}else{"Enhanced Taskbar Volume Control"});
    d.szTip[..tip.len()].copy_from_slice(&tip);
    d
}
unsafe fn add_tray(hwnd: HWND) -> bool {
    Shell_NotifyIconW(NIM_ADD, &tray_data(hwnd)).as_bool()
}
unsafe fn remove_tray(hwnd: HWND) {
    let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
}
unsafe fn show_menu(hwnd: HWND) {
    let step = state(|s| s.step).unwrap_or(5);
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let label = wide("Volume step");
    let _ = AppendMenuW(menu, MF_DISABLED | MF_GRAYED, 0, PCWSTR(label.as_ptr()));
    for pct in STEPS {
        let text = wide(&format!("{pct}%"));
        let selected = if pct == step {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let _ = AppendMenuW(
            menu,
            MF_STRING | selected,
            pct as usize,
            PCWSTR(text.as_ptr()),
        );
    }
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, EXIT, w!("Exit"));
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    // The tray menu is user-invoked; the meter itself is never focused on a volume event.
    let _ = SetForegroundWindow(hwnd);
    let selected = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
        p.x,
        p.y,
        0,
        hwnd,
        None,
    )
    .0 as usize;
    let _ = DestroyMenu(menu);
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    if selected == EXIT {
        let _ = state(|s| s.commands.send(UiCommand::Exit));
        let _ = DestroyWindow(hwnd);
    } else if STEPS.contains(&(selected as u8)) {
        let _ = state(|s| {
            s.step = selected as u8;
            s.commands.send(UiCommand::SetStep(s.step))
        });
    }
}
unsafe fn show_meter(hwnd: HWND, volume: VolumeState) {
    let now = Instant::now();
    let Some(was_visible) = state(|s| {
        let old = s.visible;
        if old {
            if let Some(m) = s.meter.as_mut() {
                m.update(volume, now);
            } else {
                s.meter = Some(Meter::new(volume, now));
            }
        } else {
            s.meter = Some(Meter::new(volume, now));
        }
        s.visible = true;
        old
    }) else {
        return;
    };
    if !was_visible {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let w = info.rcWork;
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                w.right - WIDTH - 20,
                w.bottom - HEIGHT - 20,
                WIDTH,
                HEIGHT,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        } else {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    let _ = KillTimer(hwnd, HIDE_TIMER);
    SetTimer(hwnd, HIDE_TIMER, 1500, None);
    SetTimer(hwnd, BAR_TIMER, 10, None);
    let _ = InvalidateRect(hwnd, None, FALSE);
    // The numeric value is painted on this dispatch, not at the next animation frame.
    let _ = UpdateWindow(hwnd);
}
unsafe fn process_queue(hwnd: HWND) {
    let Some(q) = state(|s| s.queue.clone()) else {
        return;
    };
    let items = match q.lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => return,
    };
    for item in items {
        match item {
            UiMessage::Volume(v) => show_meter(hwnd, v),
            UiMessage::TracedVolume(v, trace) => {
                let start=Instant::now(); show_meter(hwnd,v);
                crate::diagnostics::record(trace,start.elapsed().as_micros(),"shown");
            },
            UiMessage::SetStep(p) => {
                let _ = state(|s| s.step = p);
            }
            UiMessage::Shutdown => {
                let _ = DestroyWindow(hwnd);
                break;
            }
        }
    }
}
unsafe fn fill(dc: HDC, r: RECT, c: COLORREF) {
    let brush = CreateSolidBrush(c);
    FillRect(dc, &r, brush);
    let _ = DeleteObject(brush);
}
unsafe fn text(dc: HDC, s: &str, mut r: RECT, px: i32, color: COLORREF, align: DRAW_TEXT_FORMAT) {
    let font = CreateFontW(
        -px,
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        DEFAULT_PITCH.0 as u32,
        w!("Segoe UI"),
    );
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, color);
    let mut chars: Vec<u16> = s.encode_utf16().collect();
    DrawTextW(
        dc,
        &mut chars,
        &mut r,
        align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    SelectObject(dc, old);
    let _ = DeleteObject(font);
}
unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let meter = state(|s| s.meter.clone()).flatten();
    let mem = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, WIDTH, HEIGHT);
    let old = SelectObject(mem, bitmap);
    fill(
        mem,
        RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: HEIGHT,
        },
        rgb(30, 30, 30),
    );
    fill(
        mem,
        RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: 1,
        },
        rgb(84, 84, 84),
    );
    if let Some(meter) = meter {
        text(
            mem,
            &meter.state.name,
            RECT {
                left: 17,
                top: 14,
                right: 218,
                bottom: 48,
            },
            18,
            rgb(245, 245, 245),
            DT_LEFT,
        );
        let label = if meter.state.muted {
            "Muted".to_string()
        } else {
            format!("{:.0}%", meter.state.volume.clamp(0.0, 1.0) * 100.0)
        };
        text(
            mem,
            &label,
            RECT {
                left: 218,
                top: 14,
                right: 303,
                bottom: 48,
            },
            17,
            rgb(211, 211, 211),
            DT_RIGHT,
        );
        fill(
            mem,
            RECT {
                left: 18,
                top: 64,
                right: 302,
                bottom: 70,
            },
            rgb(66, 66, 66),
        );
        let width = (284.0 * meter.value(Instant::now())).round() as i32;
        if width > 0 {
            fill(
                mem,
                RECT {
                    left: 18,
                    top: 64,
                    right: 18 + width,
                    bottom: 70,
                },
                rgb(67, 167, 229),
            );
        }
    }
    let _ = BitBlt(dc, 0, 0, WIDTH, HEIGHT, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteObject(bitmap);
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WAKE => {
            process_queue(hwnd);
            LRESULT(0)
        }
        TRAY => {
            if matches!(lp.0 as u32, WM_RBUTTONUP | WM_CONTEXTMENU) {
                show_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == HIDE_TIMER => {
            let _ = KillTimer(hwnd, HIDE_TIMER);
            let _ = KillTimer(hwnd, BAR_TIMER);
            let _ = state(|s| s.visible = false);
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == BAR_TIMER => {
            let finished = state(|s| {
                s.meter
                    .as_ref()
                    .map(|m| m.start.elapsed() >= BAR_TIME)
                    .unwrap_or(true)
            })
            .unwrap_or(true);
            if finished {
                let _ = KillTimer(hwnd, BAR_TIMER);
            }
            let bar = RECT {
                left: 0,
                top: 54,
                right: WIDTH,
                bottom: HEIGHT,
            };
            let _ = InvalidateRect(hwnd, Some(&bar), FALSE);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = state(|s| s.commands.send(UiCommand::Exit));
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => {
            if state(|s| s.taskbar_created == msg && msg != 0).unwrap_or(false) {
                let _ = add_tray(hwnd);
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn v(volume: f32) -> VolumeState {
        VolumeState {
            name: "Test".into(),
            volume,
            muted: false,
        }
    }
    #[test]
    fn numeric_immediate_animation_bounded() {
        let t = Instant::now();
        let mut meter = Meter::new(v(0.5), t);
        meter.update(v(0.75), t);
        assert_eq!(meter.state.volume, 0.75);
        assert!((meter.value(t + Duration::from_millis(20)) - 0.625).abs() < 0.0001);
        assert_eq!(meter.value(t + Duration::from_millis(45)), 0.75);
    }
    #[test]
    fn rapid_retarget_continuous() {
        let t = Instant::now();
        let mut m = Meter::new(v(0.5), t);
        m.update(v(0.75), t);
        let mid = t + Duration::from_millis(12);
        let previous = m.value(mid);
        m.update(v(0.9), mid);
        assert_eq!(m.value(mid), previous);
        assert_eq!(m.state.volume, 0.9);
        assert_eq!(m.value(mid + Duration::from_millis(45)), 0.9);
    }
    #[test]
    fn offscreen_window_keeps_handle_and_foreground() {
        // SAFETY: synthetic popup is created and destroyed only on this test thread.
        unsafe {
            let foreground = GetForegroundWindow();
            let inst: HINSTANCE = GetModuleHandleW(None).expect("module").into();
            let class = w!("TaskbarVolumeRustMeterTest");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: inst,
                lpszClassName: class,
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            let flags = WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST
                | WS_EX_TRANSPARENT
                | WS_EX_LAYERED;
            let hwnd = CreateWindowExW(
                flags,
                class,
                w!("Synthetic offscreen volume test"),
                WS_POPUP,
                -20000,
                -20000,
                WIDTH,
                HEIGHT,
                None,
                None,
                inst,
                None,
            )
            .expect("window");
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA).expect("layered");
            let (commands, _) = std::sync::mpsc::channel();
            STATE.with(|slot| {
                *slot.borrow_mut() = Some(State {
                    step: 5,
                    meter: Some(Meter::new(v(0.5), Instant::now())),
                    commands,
                    visible: true,
                    queue: Arc::new(Mutex::new(VecDeque::new())),
                    taskbar_created: 0,
                })
            });
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let start = Instant::now();
            show_meter(hwnd, v(0.75));
            show_meter(hwnd, v(0.95));
            let elapsed = start.elapsed();
            let exact = state(|s| s.meter.as_ref().map(|m| m.state.volume)).flatten();
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let handle_valid = IsWindow(hwnd).as_bool();
            let end_foreground = GetForegroundWindow();
            let _ = DestroyWindow(hwnd);
            STATE.with(|s| *s.borrow_mut() = None);
            assert_eq!(exact, Some(0.95));
            assert!(handle_valid);
            assert_eq!((style as u32) & flags.0, flags.0);
            assert_eq!(foreground, end_foreground, "offscreen meter changed focus");
            eprintln!("synthetic two OSD updates including immediate paint: {elapsed:?}");
        }
    }
    #[test]
    fn switched_app_no_old_volume_flash() {
        let t = Instant::now();
        let mut m = Meter::new(v(0.5), t);
        m.update(
            VolumeState {
                name: "Different".into(),
                volume: 0.1,
                muted: false,
            },
            t,
        );
        assert_eq!(m.value(t), 0.1);
    }
}
