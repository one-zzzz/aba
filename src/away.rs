use crate::App;
use serde_json::json;
use std::sync::{atomic::{AtomicBool, Ordering::SeqCst}, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use windows::{
    core::PWSTR,
    Win32::{
        Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE},
        System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED},
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, GetStockObject, MonitorFromWindow, BLACK_BRUSH, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    System::{LibraryLoader::GetModuleHandleW, StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_SWITCHDESKTOP}},
    UI::WindowsAndMessaging::*,
};

static ON: AtomicBool = AtomicBool::new(false);
static WANT: AtomicBool = AtomicBool::new(false);
static OFF: AtomicBool = AtomicBool::new(false);
static DARK: Mutex<Vec<isize>> = Mutex::new(vec![]);

fn locked() -> bool {
    unsafe {
        let d = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if d.is_null() {
            return true;
        }
        CloseDesktop(d);
    }
    false
}

fn speaker(e: &IMMDeviceEnumerator) -> Option<String> {
    unsafe {
        let d = e.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        let p: PWSTR = d.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn alive(e: &IMMDeviceEnumerator, id: &str) -> bool {
    let w: Vec<u16> = id.encode_utf16().chain([0]).collect();
    unsafe { e.GetDevice(windows::core::PCWSTR(w.as_ptr())).and_then(|d| d.GetState()).is_ok_and(|s| s == DEVICE_STATE_ACTIVE) }
}

unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> i32 {
    unsafe { (*(l as *mut Vec<isize>)).push(m as isize) };
    1
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_LBUTTONDOWN || m == WM_RBUTTONDOWN {
        OFF.store(true, SeqCst);
        for x in DARK.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            unsafe { ShowWindow(*x as HWND, SW_HIDE) };
        }
        return 0;
    }
    if m == WM_MOUSEACTIVATE {
        return MA_NOACTIVATE as LRESULT;
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn make(main: HWND) -> Vec<isize> {
    unsafe {
        let c = windows_sys::core::w!("AfterglowDark");
        let i = GetModuleHandleW(std::ptr::null());
        let mut k: WNDCLASSW = std::mem::zeroed();
        k.lpfnWndProc = Some(proc);
        k.hInstance = i;
        k.lpszClassName = c;
        k.hbrBackground = GetStockObject(BLACK_BRUSH) as _;
        k.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        RegisterClassW(&k);
        let mine = MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST);
        let mut all: Vec<isize> = vec![];
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(each), &mut all as *mut _ as LPARAM);
        all.into_iter().filter(|m| *m != mine as isize).map(|m| {
            let mut n: MONITORINFO = std::mem::zeroed();
            n.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(m as HMONITOR, &mut n);
            let r = n.rcMonitor;
            let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED, c, std::ptr::null(), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, std::ptr::null_mut(), std::ptr::null_mut(), i, std::ptr::null());
            SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
            h as isize
        }).collect()
    }
}

fn main_window(app: &AppHandle) -> Option<HWND> {
    Some(app.get_webview_window("main")?.hwnd().ok()?.0 as HWND)
}

fn lights(app: &AppHandle, dark: bool) {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        let mut g = DARK.lock().unwrap_or_else(|e| e.into_inner());
        if dark && g.is_empty() {
            if let Some(h) = main_window(&a) {
                *g = make(h);
            }
        }
        for h in g.iter() {
            unsafe { ShowWindow(*h as HWND, if dark { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        }
        let v = g.clone();
        drop(g);
        if dark {
            std::thread::spawn(move || for i in 1..=15 {
                for h in &v {
                    unsafe { SetLayeredWindowAttributes(*h as HWND, 0, (i * 17) as u8, LWA_ALPHA) };
                }
                std::thread::sleep(Duration::from_millis(28));
            });
        }
    });
}

pub fn dark(app: &AppHandle, want: bool) {
    OFF.store(false, SeqCst);
    WANT.store(want, SeqCst);
    if !want {
        lights(app, false);
        let _ = app.run_on_main_thread(|| for h in DARK.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            unsafe { DestroyWindow(h as HWND) };
        });
    }
}

pub fn watch(app: &AppHandle) {
    if ON.swap(true, SeqCst) {
        return;
    }
    let a = app.clone();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let e: Option<IMMDeviceEnumerator> = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
        let mut was = e.as_ref().and_then(speaker);
        let (mut away, mut shown, mut quiet) = (0, false, 0);
        loop {
            std::thread::sleep(Duration::from_millis(400));
            if !a.state::<App>().player.on.load(SeqCst) {
                quiet += 1;
                if quiet > 3 {
                    break;
                }
                continue;
            }
            quiet = 0;
            away = if locked() { away + 1 } else { 0 };
            if away == 2 {
                let _ = a.emit("away", json!("lock"));
            }
            let now = e.as_ref().and_then(speaker);
            if now != was {
                if let (Some(e), Some(w)) = (&e, &was) {
                    if !alive(e, w) {
                        let _ = a.emit("away", json!("sound"));
                    }
                }
                was = now;
            }
            let front = std::env::var_os("AFTERGLOW_TEST").is_some() || main_window(&a).is_some_and(|h| unsafe { GetForegroundWindow() } == h);
            let want = WANT.load(SeqCst) && !OFF.load(SeqCst) && front;
            if want != shown {
                shown = want;
                lights(&a, want);
            }
        }
        dark(&a, false);
        ON.store(false, SeqCst);
    });
}
