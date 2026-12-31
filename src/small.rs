use crate::App;
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::{AppHandle, LogicalSize, Manager, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::{
        Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_CLOAK},
        Gdi::{GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL},
    },
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

struct Big {
    place: WINDOWPLACEMENT,
    full: bool,
    rect: Option<RECT>,
}

unsafe impl Send for Big {}

static BIG: Mutex<Option<Big>> = Mutex::new(None);

pub fn on() -> bool {
    BIG.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn place() -> Option<Value> {
    let g = BIG.lock().unwrap_or_else(|e| e.into_inner());
    let b = g.as_ref()?;
    let p = &b.place;
    let r = b.rect.unwrap_or(p.rcNormalPosition);
    let max = p.showCmd == SW_SHOWMAXIMIZED as u32;
    Some(json!({"x": r.left, "y": r.top, "w": r.right - r.left, "h": r.bottom - r.top, "max": max}))
}

fn cloak(h: HWND, on: bool) {
    let v = on as i32;
    unsafe { DwmSetWindowAttribute(h, DWMWA_CLOAK as u32, &v as *const i32 as _, 4) };
}

fn work(m: HMONITOR) -> RECT {
    let mut i: MONITORINFO = unsafe { std::mem::zeroed() };
    i.cbSize = size_of::<MONITORINFO>() as u32;
    unsafe { GetMonitorInfoW(m, &mut i) };
    i.rcWork
}

fn edge(h: HWND) -> (i32, i32) {
    let (mut a, mut b): (RECT, RECT) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    unsafe { (GetWindowRect(h, &mut a), GetClientRect(h, &mut b)) };
    ((a.right - a.left - b.right).clamp(0, 40), (a.bottom - a.top - b.bottom).clamp(0, 40))
}

fn spot(app: &AppHandle, h: HWND, ratio: f64) -> RECT {
    let (dx, dy) = edge(h);
    let k = unsafe { GetDpiForWindow(h) }.max(96) as f64 / 96.;
    let saved = app.state::<App>().store.kv("small").and_then(|v| serde_json::from_str::<Value>(&v).ok());
    let w = saved.as_ref().and_then(|v| v["w"].as_f64()).unwrap_or(520. * k).clamp(280. * k, 1600. * k);
    let (w, t) = (w.round() as i32 + dx, (w / ratio).round() as i32 + dy);
    if std::env::var_os("AFTERGLOW_TEST").is_some() {
        return RECT { left: 1600, top: 6700, right: 1600 + w, bottom: 6700 + t };
    }
    let at = |x: i32, y: i32| RECT { left: x, top: y, right: x + w, bottom: y + t };
    if let Some((x, y)) = saved.as_ref().and_then(|v| Some((v["x"].as_i64()? as i32, v["y"].as_i64()? as i32))) {
        let r = at(x, y);
        let m = unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONULL) };
        if !m.is_null() {
            let a = work(m);
            return at(x.clamp(a.left, (a.right - w).max(a.left)), y.clamp(a.top, (a.bottom - t).max(a.top)));
        }
    }
    let a = work(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) });
    let gap = (24. * k) as i32;
    at(a.right - w - gap, a.bottom - t - gap)
}

fn keep(app: &AppHandle, h: HWND) {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    if unsafe { IsIconic(h) } == 0 && unsafe { GetWindowRect(h, &mut r) } != 0 {
        app.state::<App>().store.kv_set("small", &json!({"x": r.left, "y": r.top, "w": r.right - r.left - edge(h).0}).to_string());
    }
}

fn shrink(app: &AppHandle, w: &WebviewWindow, h: HWND, ratio: f64) {
    if on() {
        return;
    }
    let full = w.is_fullscreen().unwrap_or(false);
    cloak(h, true);
    if full {
        let _ = w.set_fullscreen(false);
    }
    let mut p: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
    p.length = size_of::<WINDOWPLACEMENT>() as u32;
    unsafe { GetWindowPlacement(h, &mut p) };
    let _ = w.set_min_size(Some(LogicalSize::new(280., 150.)));
    let mut rect = None;
    if p.showCmd == SW_SHOWMAXIMIZED as u32 {
        let _ = w.unmaximize();
    } else {
        let mut r: RECT = unsafe { std::mem::zeroed() };
        rect = (unsafe { GetWindowRect(h, &mut r) } != 0).then_some(r);
    }
    *BIG.lock().unwrap_or_else(|e| e.into_inner()) = Some(Big { place: p, full, rect });
    let _ = w.set_always_on_top(true);
    let r = spot(app, h, ratio);
    unsafe { SetWindowPos(h, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_FRAMECHANGED) };
}

fn grow(app: &AppHandle, w: &WebviewWindow, h: HWND, away: bool) -> bool {
    let Some(mut b) = BIG.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
    keep(app, h);
    cloak(h, true);
    let _ = w.set_always_on_top(false);
    let _ = w.set_min_size(Some(LogicalSize::new(900., 600.)));
    if away {
        if b.place.showCmd == SW_SHOWMAXIMIZED as u32 {
            b.place.flags |= WPF_RESTORETOMAXIMIZED;
        }
        b.place.showCmd = SW_SHOWMINNOACTIVE as u32;
    }
    unsafe { SetWindowPlacement(h, &b.place) };
    if let Some(r) = b.rect.filter(|_| !away) {
        unsafe { SetWindowPos(h, HWND_NOTOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE) };
    }
    if b.full && !away {
        let _ = w.set_fullscreen(true);
    }
    b.full && !away
}

pub fn set(app: &AppHandle, small: bool, ratio: f64, away: bool) -> Result<Value, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let a = app.clone();
    app.run_on_main_thread(move || {
        let full = a.get_webview_window("main").and_then(|w| Some((w.hwnd().ok()?.0 as HWND, w))).map(|(h, w)| {
            if small {
                shrink(&a, &w, h, if ratio.is_finite() { ratio.clamp(1.2, 2.6) } else { 16. / 9. });
                false
            } else {
                grow(&a, &w, h, away)
            }
        });
        let _ = tx.send(full);
    }).map_err(|e| e.to_string())?;
    let full = rx.recv_timeout(std::time::Duration::from_secs(4)).map_err(|e| e.to_string())?.ok_or("The window isn't there")?;
    std::thread::sleep(std::time::Duration::from_millis(60));
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        crate::player::resized(&a);
        if let Some(h) = a.get_webview_window("main").and_then(|w| w.hwnd().ok()) {
            unsafe { DwmFlush() };
            cloak(h.0 as HWND, false);
        }
    });
    Ok(json!({"small": small, "full": full}))
}
