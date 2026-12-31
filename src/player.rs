//! VLC does all the playing. This file only drives it and gives it a place in our window to draw.
use libloading::{Library, Symbol}; use serde_json::{json, Value}; use std::{ffi::{c_char, c_int, c_void, CStr, CString}, path::{Path, PathBuf}, ptr::null_mut, sync::{atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering}, Mutex}, time::Duration}; use tauri::{AppHandle, Emitter, Manager};
use windows_sys::Win32::{Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM}, Graphics::Gdi::{GetStockObject, BLACK_BRUSH}, System::{LibraryLoader::{GetModuleHandleW, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH}, Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED}}, UI::WindowsAndMessaging::*};
use crate::App;
type P = *mut c_void;
#[repr(C)] struct Track { id: c_int, name: *const c_char, next: *mut Track }
pub struct Vlc { lib: Library, inst: P, mp: P, night: bool } unsafe impl Send for Vlc {}
pub struct Player { pub vlc: Mutex<Option<Vlc>>, hwnd: AtomicIsize, turn: AtomicU64, pub on: AtomicBool, now: Mutex<String> }
impl Default for Player { fn default() -> Self { Self { vlc: Mutex::new(None), hwnd: AtomicIsize::new(0), turn: AtomicU64::new(0), on: AtomicBool::new(false), now: Mutex::new(String::new()) } } }
pub fn folder() -> Option<PathBuf> { ["C:\\Program Files\\VideoLAN\\VLC", "C:\\Program Files (x86)\\VideoLAN\\VLC"].iter().map(PathBuf::from).find(|p| p.join("libvlc.dll").exists()) }
macro_rules! f { ($v:expr, $n:literal, fn($($a:ty),*) $(-> $r:ty)?) => { { let s: Symbol<unsafe extern "C" fn($($a),*) $(-> $r)?> = $v.lib.get(concat!($n, "\0").as_bytes()).map_err(|_| concat!("VLC is missing ", $n))?; s } } }
#[path = "thumbs.rs"] pub mod thumbs;
#[path = "theme.rs"] pub mod theme;
fn wide(p: &Path) -> Vec<u16> { p.to_string_lossy().encode_utf16().chain([0]).collect() }
impl Vlc {
    fn loud(&self) -> Result<(), String> { unsafe { f!(self, "libvlc_audio_set_volume", fn(P, c_int) -> c_int)(self.mp, VOL.load(Ordering::SeqCst) as c_int); } Ok(()) }
    /// night: a compressor evens out loud and quiet sound.
    fn load(night: bool) -> Result<Self, String> {
        let mut a = vec!["--no-video-title-show", "--no-snapshot-preview", "--quiet", "--no-osd", "--no-lua", "--no-sub-autodetect-file"]; let extra = std::env::var("AFTERGLOW_VLC").unwrap_or_default(); if std::env::var_os("AFTERGLOW_TEST").is_some() && !extra.contains("--aout") { a.push("--no-audio") } a.extend(extra.split_whitespace());
        if night { a.extend(["--audio-filter=compressor", "--compressor-rms-peak=0.2", "--compressor-attack=25", "--compressor-release=200", "--compressor-threshold=-28", "--compressor-ratio=6", "--compressor-knee=4", "--compressor-makeup-gain=10"]) }
        let mut v = Self::open(&a)?; v.night = night; Ok(v) }
    fn open(a: &[&str]) -> Result<Self, String> { let d = folder().ok_or("VLC isn't installed on this PC")?; unsafe {
        for n in ["libvlccore.dll", "libvlc.dll"] { LoadLibraryExW(wide(&d.join(n)).as_ptr(), null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH); } let lib = Library::new(d.join("libvlc.dll")).map_err(|e| e.to_string())?; let mut v = Vlc { lib, inst: null_mut(), mp: null_mut(), night: false };
        let a: Vec<CString> = a.iter().map(|s| CString::new(*s).unwrap()).collect(); let p: Vec<*const c_char> = a.iter().map(|s| s.as_ptr()).collect();
        v.inst = f!(v, "libvlc_new", fn(c_int, *const *const c_char) -> P)(p.len() as c_int, p.as_ptr()); if v.inst.is_null() { return Err("VLC could not start".into()) } v.mp = f!(v, "libvlc_media_player_new", fn(P) -> P)(v.inst); f!(v, "libvlc_video_set_mouse_input", fn(P, u32))(v.mp, 0); f!(v, "libvlc_video_set_key_input", fn(P, u32))(v.mp, 0); Ok(v) } }
    fn tracks(&self, k: &str) -> Result<Vec<Value>, String> { unsafe { let h = if k == "a" { f!(self, "libvlc_audio_get_track_description", fn(P) -> *mut Track)(self.mp) } else { f!(self, "libvlc_video_get_spu_description", fn(P) -> *mut Track)(self.mp) }; let (mut o, mut t) = (vec![], h); while !t.is_null() { o.push(json!({"id": (*t).id, "n": CStr::from_ptr((*t).name).to_string_lossy()})); t = (*t).next } if !h.is_null() { f!(self, "libvlc_track_description_list_release", fn(*mut Track))(h) } Ok(o) } }
    fn has_picture(&self) -> Result<bool, String> { unsafe { Ok(f!(self, "libvlc_media_player_has_vout", fn(P) -> u32)(self.mp) > 0) } }
    fn time(&self) -> Result<i64, String> { unsafe { Ok(f!(self, "libvlc_media_player_get_time", fn(P) -> i64)(self.mp)) } }
    fn state(&self) -> Result<Value, String> { unsafe { Ok(json!({"t": f!(self, "libvlc_media_player_get_time", fn(P) -> i64)(self.mp), "len": f!(self, "libvlc_media_player_get_length", fn(P) -> i64)(self.mp), "st": f!(self, "libvlc_media_player_get_state", fn(P) -> c_int)(self.mp), "vol": f!(self, "libvlc_audio_get_volume", fn(P) -> c_int)(self.mp), "rate": f!(self, "libvlc_media_player_get_rate", fn(P) -> f32)(self.mp), "sub": f!(self, "libvlc_video_get_spu", fn(P) -> c_int)(self.mp), "aud": f!(self, "libvlc_audio_get_track", fn(P) -> c_int)(self.mp), "out": f!(self, "libvlc_media_player_has_vout", fn(P) -> u32)(self.mp)})) } }
}
impl Drop for Vlc { fn drop(&mut self) { let _ = (|| -> Result<(), String> { unsafe { if !self.mp.is_null() { f!(self, "libvlc_media_player_stop", fn(P))(self.mp); f!(self, "libvlc_media_player_release", fn(P))(self.mp) } if !self.inst.is_null() { f!(self, "libvlc_release", fn(P))(self.inst) } } Ok(()) })(); } }
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }
fn client(app: &AppHandle) -> Option<(HWND, RECT)> { let h = app.get_webview_window("main")?.hwnd().ok()?.0 as HWND; let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 }; unsafe { GetClientRect(h, &mut r); } Some((h, r)) }
/// The black box VLC draws in. It sits behind the page, and the page is see-through while a movie plays.
fn stage(app: &AppHandle) -> isize { let p = &app.state::<App>().player; if p.hwnd.load(Ordering::SeqCst) != 0 { return p.hwnd.load(Ordering::SeqCst) } let (tx, rx) = std::sync::mpsc::channel(); let a = app.clone();
    let _ = app.run_on_main_thread(move || unsafe { let mut o = 0; if let Some((h, r)) = client(&a) { let c = windows_sys::core::w!("AfterglowStage"); let i = GetModuleHandleW(std::ptr::null()); let mut w: WNDCLASSW = std::mem::zeroed(); w.lpfnWndProc = Some(proc); w.hInstance = i; w.lpszClassName = c; w.hbrBackground = GetStockObject(BLACK_BRUSH) as _; RegisterClassW(&w); let s = CreateWindowExW(0, c, std::ptr::null(), WS_CHILD | WS_CLIPCHILDREN, 0, 0, r.right, r.bottom, h, null_mut(), i, std::ptr::null()); SetWindowPos(s, HWND_BOTTOM, 0, 0, r.right, r.bottom, SWP_NOACTIVATE); o = s as isize } let _ = tx.send(o); }); let h = rx.recv_timeout(Duration::from_secs(5)).unwrap_or(0); p.hwnd.store(h, Ordering::SeqCst); h }
pub fn resized(app: &AppHandle) { let p = &app.state::<App>().player; let h = p.hwnd.load(Ordering::SeqCst) as HWND; if !h.is_null() { if let Some((_, r)) = client(app) { unsafe { SetWindowPos(h, HWND_BOTTOM, 0, 0, r.right, r.bottom, SWP_NOACTIVATE); } } } }
/// Where VLC is drawing inside our window (x, y, width, height), so the page can paint everything around it black.
fn picture(stage: HWND) -> Option<[i32; 4]> { unsafe { let a = FindWindowExW(stage, null_mut(), std::ptr::null(), std::ptr::null()); if a.is_null() { return None } let b = FindWindowExW(a, null_mut(), std::ptr::null(), std::ptr::null()); if b.is_null() { return None } let (mut r, mut q) = (std::mem::zeroed::<RECT>(), std::mem::zeroed::<RECT>()); GetWindowRect(b, &mut r); GetWindowRect(stage, &mut q); Some([r.left - q.left, r.top - q.top, r.right - r.left, r.bottom - r.top]) } }
fn vis(app: &AppHandle, on: bool) { let h = app.state::<App>().player.hwnd.load(Ordering::SeqCst); let a = app.clone(); let _ = app.run_on_main_thread(move || { unsafe { ShowWindow(h as HWND, if on { SW_SHOWNA } else { SW_HIDE }); } resized(&a) }); }

/// VLC and its window are made ready before the first film, so the first press on Play is as fast as every other one.
pub fn warm(app: &AppHandle) {
    let st = app.state::<App>(); if folder().is_none() || st.player.on.load(Ordering::SeqCst) || st.store.setting("player") == "vlc" { return } let h = stage(app); let mut g = st.player.vlc.lock().unwrap_or_else(|e| e.into_inner()); if g.is_some() { return } *g = Vlc::load(st.store.setting("night") == 1).ok();
    if let Some(v) = g.as_ref() {
        let _ = wake(v, h, &st.player.turn);
    }
}
fn wake(v: &Vlc, h: isize, turn: &AtomicU64) -> Result<(), String> {
    let p = std::env::temp_dir().join("afterglow-wake.mkv");
    std::fs::write(&p, include_bytes!("wake.mkv")).map_err(|e| e.to_string())?;
    let c = CString::new(p.to_string_lossy().as_bytes()).map_err(|_| "name")?;
    let (was, t0) = (turn.load(Ordering::SeqCst), std::time::Instant::now());
    unsafe {
        let m = f!(v, "libvlc_media_new_path", fn(P, *const c_char) -> P)(v.inst, c.as_ptr());
        if m.is_null() {
            return Ok(());
        }
        f!(v, "libvlc_media_add_option", fn(P, *const c_char))(m, c":no-audio".as_ptr());
        f!(v, "libvlc_media_player_set_media", fn(P, P))(v.mp, m);
        f!(v, "libvlc_media_release", fn(P))(m);
        f!(v, "libvlc_media_player_set_hwnd", fn(P, P))(v.mp, h as P);
        f!(v, "libvlc_media_player_play", fn(P) -> c_int)(v.mp);
        while t0.elapsed().as_millis() < 1500 && turn.load(Ordering::SeqCst) == was && !v.has_picture()? {
            std::thread::sleep(Duration::from_millis(5));
        }
        f!(v, "libvlc_media_player_stop", fn(P))(v.mp);
    }
    Ok(())
}
static VOL: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(100);
pub fn play(app: &AppHandle, rel: &str, from: f64, opts: &Value) -> Result<(), String> {
    let st = app.state::<App>(); let full = PathBuf::from(st.store.kv("folder").unwrap_or_default()).join(rel); let p = &st.player; let turn = p.turn.fetch_add(1, Ordering::SeqCst) + 1; theme::cut(); if !full.is_file() { return Err("That file isn't there. Is the drive connected?".into()) } let h = stage(app);
    { let mut g = p.vlc.lock().unwrap_or_else(|e| e.into_inner()); /* closed again while the drive was waking up */ if p.turn.load(Ordering::SeqCst) != turn { return Ok(()) } let night = opts["night"] == 1; if g.as_ref().is_none_or(|v| v.night != night) { *g = None; *g = Some(Vlc::load(night)?) } let v = g.as_ref().unwrap(); let c = CString::new(full.to_string_lossy().as_bytes()).map_err(|_| "Bad file name")?;
      unsafe { f!(v, "libvlc_media_player_stop", fn(P))(v.mp); let m = f!(v, "libvlc_media_new_path", fn(P, *const c_char) -> P)(v.inst, c.as_ptr()); if m.is_null() { return Err("VLC could not open that file".into()) } let add = f!(v, "libvlc_media_add_option", fn(P, *const c_char)); let mut o = vec![format!(":start-time={from:.1}"), ":file-caching=600".into()]; if opts["gpu"] == 0 { o.push(":avcodec-hw=none".into()) } if let Some(l) = opts["sub"].as_str().filter(|l| !l.is_empty()) { o.push(format!(":sub-language={l}")) } if let Some(l) = opts["aud"].as_str().filter(|l| !l.is_empty()) { o.push(format!(":audio-language={l}")) }
        for x in o { let c = CString::new(x).unwrap(); add(m, c.as_ptr()) } f!(v, "libvlc_media_player_set_media", fn(P, P))(v.mp, m); f!(v, "libvlc_media_release", fn(P))(m); f!(v, "libvlc_media_player_set_hwnd", fn(P, P))(v.mp, h as P); if f!(v, "libvlc_media_player_play", fn(P) -> c_int)(v.mp) != 0 { return Err("VLC could not play that file".into()) } VOL.store(opts["vol"].as_i64().unwrap_or(100), Ordering::SeqCst); f!(v, "libvlc_audio_set_volume", fn(P, c_int) -> c_int)(v.mp, VOL.load(Ordering::SeqCst) as c_int); f!(v, "libvlc_media_player_set_rate", fn(P, f32) -> c_int)(v.mp, opts["rate"].as_f64().unwrap_or(1.) as f32); } }
    *p.now.lock().unwrap() = rel.to_string(); p.on.store(true, Ordering::SeqCst); vis(app, true); crate::away::watch(app); let a = app.clone(); let rel = rel.to_string();
    std::thread::spawn(move || { let st = a.state::<App>(); let (mut last, mut at) = (0f64, (0f64, 0f64)); let mut clk = -1i64; let (mut drawn, mut k, mut told, t0) = (false, 0u32, std::time::Instant::now(), std::time::Instant::now()); loop { let mut just = false;
        // until VLC has its picture ready it is asked every few milliseconds, so the page can step aside right then
        if !drawn { std::thread::sleep(Duration::from_millis(5)); if st.player.turn.load(Ordering::SeqCst) != turn { break } drawn = st.player.vlc.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|v| v.has_picture().ok()).unwrap_or(false) || t0.elapsed().as_secs() > 3; just = drawn; if !drawn && told.elapsed().as_millis() < 250 { continue } told = std::time::Instant::now() }
        // the exact time several times a second, so subtitles drawn by the page appear on the right word
        for _ in 0..if just { 0 } else if drawn { 5 } else { 1 } { std::thread::sleep(Duration::from_millis(if drawn { 50 } else { 1 })); if st.player.turn.load(Ordering::SeqCst) != turn { break } let t = st.player.vlc.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|v| v.time().ok()).unwrap_or(-1); if t > 0 && t != clk { clk = t; let _ = a.emit("clock", (t, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0), &rel)); } }
        if st.player.turn.load(Ordering::SeqCst) != turn { break }
        let s = st.player.vlc.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|v| { let mut s = v.state().ok()?; if drawn { k += 1; if k < 14 { v.loud().ok()?; } } if k == 2 || k % 8 == 4 { s["subs"] = json!(v.tracks("s").ok()?); s["auds"] = json!(v.tracks("a").ok()?) } Some(s) }); let Some(mut s) = s else { break }; s["box"] = json!(picture(st.player.hwnd.load(Ordering::SeqCst) as HWND)); unsafe { SetThreadExecutionState(if s["st"] == 3 { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS }); } let (t, len, code) = (s["t"].as_f64().unwrap_or(0.) / 1000., s["len"].as_f64().unwrap_or(0.) / 1000., s["st"].as_i64().unwrap_or(0));
        s["p"] = json!(rel); if t > 0. { at = (t, len) } if t > 0. && (t - last).abs() >= 5. { last = t; save(&a, &rel, t, len) } let _ = a.emit("play", &s); if code == 6 || code == 7 { /* ended without ever having played: VLC can't read the file */ let fin = code == 6 && at.0 > 0. && if at.1 > 0. { at.1 - at.0 < (at.1 * 0.1).max(30.) } else { PathBuf::from(st.store.kv("folder").unwrap_or_default()).join(&rel).is_file() }; if fin { st.store.set_watch(&rel, 0., 0.) } let _ = a.emit(if fin { "ended" } else { "failed" }, &rel); break } } unsafe { SetThreadExecutionState(ES_CONTINUOUS); } }); Ok(())
}
/// Under half a minute is not worth remembering, and near the end counts as finished.
fn save(app: &AppHandle, rel: &str, t: f64, len: f64) { app.state::<App>().store.set_watch(rel, if t < 30. || finished(app, t, len) { 0. } else { t }, len) }
pub fn stop(app: &AppHandle) -> Value { let st = app.state::<App>(); let p = &st.player; p.turn.fetch_add(1, Ordering::SeqCst); p.on.store(false, Ordering::SeqCst); let rel = p.now.lock().unwrap().clone(); let mut o = json!({"p": rel}); if let Some(v) = p.vlc.lock().unwrap_or_else(|e| e.into_inner()).as_ref() { if let Ok(s) = v.state() { let (t, l) = (s["t"].as_f64().unwrap_or(0.) / 1000., s["len"].as_f64().unwrap_or(0.) / 1000.); if t > 0. && s["st"].as_i64().is_some_and(|c| c == 3 || c == 4) { save(app, &rel, t, l); if l > 0. { o["t"] = json!(t); o["len"] = json!(l) } } } let _ = (|| -> Result<(), String> { unsafe { f!(v, "libvlc_media_player_stop", fn(P))(v.mp) } Ok(()) })(); } thumbs::done(); vis(app, false); o }
/// Closing the window during the credits: the page is already leaving, so the watched tick is written here.
pub fn closing(app: &AppHandle) {
    let o = stop(app); let s = &app.state::<App>().store; let (Some(t), Some(l), Some(r)) = (o["t"].as_f64(), o["len"].as_f64(), o["p"].as_str()) else { return };
    let credits = s.marks(r).and_then(|(v, _)| v["credits"][0].as_f64()).is_some_and(|c| c > l * 0.5 && t >= c); if !credits && !finished(app, t, l) { return } s.set_watch(r, 0., l); let Some(f) = s.file(r) else { return }; if f.state == crate::extras::STATE { return } let Some(id) = f.id else { return };
    let keys: Vec<String> = match (f.season, f.episode) { (Some(a), Some(b)) => std::iter::once(b).chain(crate::media::with(r, a, b)).map(|e| format!("{id}:{a}:{e}")).collect(), _ => vec![id.clone()] }; let mut seen: Vec<String> = s.kv("ag3.seen").and_then(|x| serde_json::from_str(&x).ok()).unwrap_or_default();
    for key in keys { if !seen.contains(&key) { seen.push(key) } } s.kv_set("ag3.seen", &json!(seen).to_string());
    // the same as closing the player with Escape: the day, and out of the lists when that was chosen
    let mut w: Value = s.kv("ag3.when").and_then(|x| serde_json::from_str(&x).ok()).filter(Value::is_object).unwrap_or(json!({})); w[&id] = json!(crate::store::now()); s.kv_set("ag3.when", &w.to_string());
    if s.setting("undone") == 1 && (f.episode.is_none() || s.files().iter().filter(|x| x.id.as_deref() == Some(id.as_str()) && x.state != crate::extras::STATE).filter_map(|x| Some(format!("{id}:{}:{}", x.season?, x.episode?))).all(|k| seen.contains(&k))) { if let Some(mut l) = s.kv("ag3.lists").and_then(|x| serde_json::from_str::<Value>(&x).ok()) { for x in l.as_array_mut().into_iter().flatten() { if let Some(i) = x["i"].as_array_mut() { i.retain(|v| v != &json!(id)) } if let Some(a) = x["a"].as_object_mut() { a.remove(&id); } } s.kv_set("ag3.lists", &l.to_string()) } }
    if let (Some(a), Some(b)) = (f.season, f.episode) { let mut m: Value = s.kv("ag3.last").and_then(|x| serde_json::from_str(&x).ok()).unwrap_or(json!({})); let b = crate::media::with(r, a, b).last().copied().unwrap_or(b); if a > 0 || m[&id]["s"].as_i64().unwrap_or(0) == 0 { m[&id] = json!({"s": a, "e": b, "at": crate::store::now()}) } s.kv_set("ag3.last", &m.to_string()) }
}
/// Past the chosen point. At 90 and 95 percent also with less than eight minutes left.
fn finished(app: &AppHandle, t: f64, len: f64) -> bool { let d = app.state::<App>().store.setting("done").as_f64().unwrap_or(90.) / 100.; len > 0. && t > len * d.max(0.5) && (d < 0.9 || len - t < 480.) }
pub fn cmd(app: &AppHandle, k: &str, x: f64, s: &str) -> Result<(), String> { let st = app.state::<App>(); let g = st.player.vlc.lock().unwrap_or_else(|e| e.into_inner()); let Some(v) = g.as_ref() else { return Ok(()) }; let text = CString::new(s).unwrap_or_default(); unsafe { match k {
    "pause" => f!(v, "libvlc_media_player_set_pause", fn(P, c_int))(v.mp, x as c_int), "seek" => f!(v, "libvlc_media_player_set_time", fn(P, i64))(v.mp, x as i64), "vol" => { VOL.store(x as i64, Ordering::SeqCst); f!(v, "libvlc_audio_set_volume", fn(P, c_int) -> c_int)(v.mp, x as c_int); } "rate" => { f!(v, "libvlc_media_player_set_rate", fn(P, f32) -> c_int)(v.mp, x as f32); }
    "sub" => { f!(v, "libvlc_video_set_spu", fn(P, c_int) -> c_int)(v.mp, x as c_int); } "aud" => { f!(v, "libvlc_audio_set_track", fn(P, c_int) -> c_int)(v.mp, x as c_int); } "delay" => { f!(v, "libvlc_video_set_spu_delay", fn(P, i64) -> c_int)(v.mp, (x * 1000.) as i64); }
    /* 0 normal, 1 brighter, 2 brightest: dark parts are lifted most */
    "lit" => { let i = f!(v, "libvlc_video_set_adjust_int", fn(P, u32, c_int)); let q = f!(v, "libvlc_video_set_adjust_float", fn(P, u32, f32)); let (c, b, g, sat) = match x as i32 { 1 => (1., 1., 1.35, 1.08), 2 => (1., 1., 1.8, 1.15), _ => (1., 1., 1., 1.) }; if x as i32 != 0 { i(v.mp, 0, 1) } q(v.mp, 1, c); q(v.mp, 2, b); q(v.mp, 5, g); q(v.mp, 4, sat); if x as i32 == 0 { i(v.mp, 0, 0) } }
    "snap" if std::env::var_os("AFTERGLOW_TEST").is_some() => { let c = CString::new(s).unwrap(); let r = f!(v, "libvlc_video_take_snapshot", fn(P, u32, *const c_char, u32, u32) -> c_int)(v.mp, 0, c.as_ptr(), 960, 0); return Err(format!("snap {r}")) }
    "crop" => f!(v, "libvlc_video_set_crop_geometry", fn(P, *const c_char))(v.mp, if s.is_empty() { std::ptr::null() } else { text.as_ptr() }), "aspect" => f!(v, "libvlc_video_set_aspect_ratio", fn(P, *const c_char))(v.mp, if s.is_empty() { std::ptr::null() } else { text.as_ptr() }),
    "subfile" => { let u = CString::new(format!("file:///{}", s.replace('\\', "/").split('/').map(|p| if p.ends_with(':') { p.into() } else { crate::net::enc(p) }).collect::<Vec<_>>().join("/"))).unwrap(); f!(v, "libvlc_media_player_add_slave", fn(P, c_int, *const c_char, bool) -> c_int)(v.mp, 0, u.as_ptr(), true); } _ => {} } } Ok(()) }
/// Opens the same file in normal VLC at the same second, and brings the new position back when VLC closes.
pub fn in_vlc(app: &AppHandle, rel: &str, from: f64) -> Result<(), String> { let st = app.state::<App>(); let full = PathBuf::from(st.store.kv("folder").unwrap_or_default()).join(rel); let e = folder().ok_or("VLC isn't installed on this PC")?.join("vlc.exe"); // its own window every time: joining a VLC that is already open would look like it closed at once
    let test = std::env::var_os("AFTERGLOW_TEST").is_some(); let c = if test { None } else { Some(std::process::Command::new(e).arg("--no-one-instance").arg(format!("--start-time={from:.0}")).arg(&full).spawn().map_err(|e| e.to_string())?) }; let (a, rel, t0) = (app.clone(), rel.to_string(), std::time::Instant::now());
    std::thread::spawn(move || { match c { Some(mut c) => { let _ = c.wait(); } None => std::thread::sleep(Duration::from_secs(2)) } let mut done = false; let st = a.state::<App>(); let me = full.to_string_lossy().to_lowercase(); if let Some((_, t)) = if test { Some((String::new(), from + 60.)) } else { crate::scan::vlc_positions().into_iter().find(|(p, _)| p.to_lowercase() == me) } { { let len = st.store.file(&rel).map(|f| f.secs).filter(|l| *l > 0.).or_else(|| st.store.watch().get(&rel).map(|x| x.1)).unwrap_or(0.); if len > 0. { let t = if t > 0. { t } else if from + t0.elapsed().as_secs_f64() > len * 0.5 { len } else { 0. }; /* VLC keeps a place only between 5% and 95%, so the time that passed tells which end it was */ done = finished(&a, t, len); save(&a, &rel, t, len) } } } let _ = a.emit("vlc-closed", json!({"p": rel, "done": done})); }); Ok(()) }
