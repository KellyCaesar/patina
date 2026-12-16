//! Raw Input sampling for keyboard and mouse statistics.
//!
//! A dedicated thread owns a hidden top-level window, receives `WM_INPUT`
//! with `RIDEV_INPUTSINK`, and forwards normalized samples into
//! [`patina_activity_model::input_usage::InputSession`]. Only counts and
//! aggregated rows leave this module; no text, key order or pointer path is
//! stored. The sink callback decides whether counting is currently allowed.

use patina_activity_model::input_usage::{InputFlush, InputSession, MouseButton};
use patina_activity_model::settings::InputCollectionFlags;
use std::{
    cell::RefCell,
    ffi::c_void,
    mem::size_of,
    sync::{mpsc, Arc},
    thread::{self, JoinHandle},
};
use windows::{
    core::{w, Error},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        System::{
            LibraryLoader::GetModuleHandleW,
            RemoteDesktop::{
                WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
                NOTIFY_FOR_THIS_SESSION,
            },
            Threading::GetCurrentThreadId,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::{
                GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
                RAWINPUTHEADER, RIDEV_INPUTSINK, RID_INPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
                GetMessageW, KillTimer, PostQuitMessage, PostThreadMessageW, RegisterClassW,
                SetTimer, TranslateMessage, UnregisterClassW, MSG, WM_DESTROY, WM_DISPLAYCHANGE,
                WM_INPUT, WM_POWERBROADCAST, WM_QUIT, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW,
                WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    },
};

const CLASS_NAME: windows::core::PCWSTR = w!("PatinaRawInputSink");
const WINDOW_TITLE: windows::core::PCWSTR = w!("Patina input statistics");
const FLUSH_TIMER_ID: usize = 1;
const FLUSH_INTERVAL_MS: u32 = 60_000;

const RI_MOUSE_LEFT_BUTTON_DOWN: u32 = 0x0001;
const RI_MOUSE_RIGHT_BUTTON_DOWN: u32 = 0x0004;
const RI_MOUSE_MIDDLE_BUTTON_DOWN: u32 = 0x0010;
const RI_MOUSE_WHEEL: u32 = 0x0400;
const RI_MOUSE_HWHEEL: u32 = 0x0800;
const MOUSE_MOVE_ABSOLUTE_FLAG: u16 = 0x0001;

const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
const PBT_APMSUSPEND: usize = 0x0004;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const WM_DPICHANGED: u32 = 0x02E0;

/// Current counting permission resolved by the host for one sample instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputTarget {
    pub exe_name: String,
    pub day_key: String,
    pub flags: InputCollectionFlags,
}

/// Host callbacks invoked from the sampler thread. `deliver` must not block.
pub trait InputSink: Send + Sync + 'static {
    /// `None` suppresses counting while paused, locked, asleep, anonymized
    /// or when the foreground application is excluded or untracked.
    fn target(&self, now_ms: i64) -> Option<InputTarget>;
    fn deliver(&self, batch: InputFlush);
}

struct SamplerState {
    sink: Arc<dyn InputSink>,
    session: InputSession,
    pending: InputFlush,
    active: bool,
    monitor: Option<(RECT, f64)>,
}

impl SamplerState {
    fn new(sink: Arc<dyn InputSink>) -> Self {
        Self {
            sink,
            session: InputSession::new(),
            pending: InputFlush::default(),
            active: false,
            monitor: None,
        }
    }

    fn flush_now(&mut self) {
        self.session.flush(&mut self.pending);
        if self.pending.usage.is_empty()
            && self.pending.keys.is_empty()
            && self.pending.shortcuts.is_empty()
        {
            return;
        }
        let batch = std::mem::take(&mut self.pending);
        self.sink.deliver(batch);
    }

    fn drop_activity(&mut self) {
        if self.active || !self.pending.usage.is_empty() {
            self.flush_now();
            self.session.reset();
            self.active = false;
        }
    }

    fn reset_pointer(&mut self) {
        self.monitor = None;
        self.session.reset_cursor();
    }

    fn process_raw_input(&mut self, lparam: LPARAM) {
        let now_ms = crate::clock::unix_timestamp_millis_i64();
        let Some(target) = self.sink.target(now_ms) else {
            self.drop_activity();
            return;
        };
        self.active = true;
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let copied = unsafe {
            GetRawInputData(
                HRAWINPUT(lparam.0 as *mut c_void),
                RID_INPUT,
                Some((&mut raw as *mut RAWINPUT).cast()),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if copied == 0 || copied == u32::MAX {
            return;
        }
        let exe = Some(target.exe_name.as_str());
        if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
            let keyboard = unsafe { raw.data.keyboard };
            self.session.handle_key_raw(
                now_ms,
                exe,
                &target.day_key,
                target.flags,
                keyboard.VKey,
                keyboard.MakeCode,
                keyboard.Flags,
                &mut self.pending,
            );
        } else if raw.header.dwType == RIM_TYPEMOUSE.0 {
            self.process_mouse(&raw, now_ms, &target);
        }
    }

    fn process_mouse(&mut self, raw: &RAWINPUT, now_ms: i64, target: &InputTarget) {
        let mouse = unsafe { raw.data.mouse };
        let (button_flags, button_data) = unsafe {
            let buttons = mouse.Anonymous.Anonymous;
            (
                u32::from(buttons.usButtonFlags),
                i32::from(buttons.usButtonData as i16),
            )
        };
        let exe = Some(target.exe_name.as_str());
        let flags = target.flags;
        if button_flags & RI_MOUSE_LEFT_BUTTON_DOWN != 0 {
            self.session
                .handle_button(now_ms, exe, MouseButton::Left, flags, &mut self.pending);
        }
        if button_flags & RI_MOUSE_RIGHT_BUTTON_DOWN != 0 {
            self.session
                .handle_button(now_ms, exe, MouseButton::Right, flags, &mut self.pending);
        }
        if button_flags & RI_MOUSE_MIDDLE_BUTTON_DOWN != 0 {
            self.session
                .handle_button(now_ms, exe, MouseButton::Middle, flags, &mut self.pending);
        }
        if button_flags & (RI_MOUSE_WHEEL | RI_MOUSE_HWHEEL) != 0 {
            self.session
                .handle_wheel(now_ms, exe, button_data, flags, &mut self.pending);
        }
        let absolute = mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE_FLAG != 0;
        if mouse.lLastX != 0 || mouse.lLastY != 0 || absolute {
            let mut point = POINT::default();
            if unsafe { GetCursorPos(&mut point) }.is_ok() {
                let dpi = self.dpi_at(point);
                self.session.handle_pointer(
                    now_ms,
                    exe,
                    point.x,
                    point.y,
                    dpi,
                    flags,
                    &mut self.pending,
                );
            } else {
                self.reset_pointer();
            }
        }
    }

    fn dpi_at(&mut self, point: POINT) -> f64 {
        if let Some((rect, dpi)) = self.monitor {
            if point.x >= rect.left
                && point.x < rect.right
                && point.y >= rect.top
                && point.y < rect.bottom
            {
                return dpi;
            }
        }
        unsafe {
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (mut x, mut y) = (96u32, 96u32);
            let dpi =
                if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok() && x > 0 {
                    f64::from(x)
                } else {
                    96.0
                };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                self.monitor = Some((info.rcMonitor, dpi));
            }
            dpi
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<SamplerState>> = const { RefCell::new(None) };
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_INPUT => {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    state.process_raw_input(lparam);
                }
            });
            let _ = DefWindowProcW(hwnd, message, wparam, lparam);
            LRESULT(0)
        }
        WM_TIMER => {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    state.flush_now();
                }
            });
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    if wparam.0 == WTS_SESSION_LOCK {
                        state.flush_now();
                        state.session.reset();
                        state.active = false;
                    } else if wparam.0 == WTS_SESSION_UNLOCK {
                        state.session.reset();
                    }
                }
            });
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    match wparam.0 {
                        PBT_APMSUSPEND => {
                            state.flush_now();
                            state.session.reset();
                            state.active = false;
                        }
                        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => state.session.reset(),
                        _ => {}
                    }
                }
            });
            LRESULT(1)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    state.reset_pointer();
                }
            });
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_DESTROY => {
            STATE.with(|state| {
                if let Some(mut state) = state.borrow_mut().take() {
                    state.flush_now();
                }
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

/// Running sampler thread. Dropping it flushes pending counts, posts quit and
/// joins the thread.
pub struct InputSampler {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl InputSampler {
    pub fn start(sink: Arc<dyn InputSink>) -> Result<Self, String> {
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, String>>(0);
        let join = thread::Builder::new()
            .name("patina-raw-input".into())
            .spawn(move || {
                if let Err(error) = unsafe { run_thread(sink, &ready_tx) } {
                    eprintln!("raw input sampler: {error}");
                }
            })
            .map_err(|error| format!("start raw input sampler thread: {error}"))?;
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                join: Some(join),
            }),
            Ok(Err(error)) => {
                let _ = join.join();
                Err(error)
            }
            Err(_) => {
                let _ = join.join();
                Err("raw input sampler stopped before reporting readiness".into())
            }
        }
    }
}

impl Drop for InputSampler {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

unsafe fn run_thread(
    sink: Arc<dyn InputSink>,
    ready: &mpsc::SyncSender<Result<u32, String>>,
) -> Result<(), String> {
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .map_err(|error| format!("query process module handle: {error}"))?
        .into();
    let class = WNDCLASSW {
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        lpfnWndProc: Some(wnd_proc),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        let message = format!("register raw input window class: {}", Error::from_thread());
        let _ = ready.send(Err(message.clone()));
        return Err(message);
    }
    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            WINDOW_TITLE,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(error) => {
            let _ = unsafe { UnregisterClassW(CLASS_NAME, Some(instance)) };
            let message = format!("create raw input window: {error}");
            let _ = ready.send(Err(message.clone()));
            return Err(message);
        }
    };
    let session_notifications =
        unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok();
    if !session_notifications {
        eprintln!(
            "raw input: session notifications unavailable; lock state still stops counting through the host snapshot"
        );
    }
    let devices = [
        RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x06,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        },
        RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x02,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        },
    ];
    if let Err(error) =
        unsafe { RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32) }
    {
        cleanup_window(hwnd, instance, session_notifications);
        let message = format!("register raw input devices: {error}");
        let _ = ready.send(Err(message.clone()));
        return Err(message);
    }
    STATE.with(|state| {
        *state.borrow_mut() = Some(SamplerState::new(sink));
    });
    unsafe {
        SetTimer(Some(hwnd), FLUSH_TIMER_ID, FLUSH_INTERVAL_MS, None);
    }
    if ready.send(Ok(unsafe { GetCurrentThreadId() })).is_err() {
        STATE.with(|state| {
            state.borrow_mut().take();
        });
        cleanup_window(hwnd, instance, session_notifications);
        return Ok(());
    }

    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&message) };
        unsafe { DispatchMessageW(&message) };
    }
    STATE.with(|state| {
        if let Some(mut state) = state.borrow_mut().take() {
            state.flush_now();
        }
    });
    cleanup_window(hwnd, instance, session_notifications);
    Ok(())
}

unsafe fn cleanup_window(hwnd: HWND, instance: HINSTANCE, session_notifications: bool) {
    unsafe {
        let _ = KillTimer(Some(hwnd), FLUSH_TIMER_ID);
        if session_notifications {
            let _ = WTSUnRegisterSessionNotification(hwnd);
        }
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(CLASS_NAME, Some(instance));
    }
}
