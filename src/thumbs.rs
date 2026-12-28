//! Small pictures for the timeline: a second, silent VLC that shows one frame at a time into memory.
//! It only runs while a movie is open and the mouse is on the timeline, and it lets go of the file when the player closes.
use super::*; use std::sync::atomic::AtomicU32;
const W: u32 = 256; const MOST: usize = (W * W * 4) as usize;
static RAW: [std::sync::atomic::AtomicU8; MOST] = [const { std::sync::atomic::AtomicU8::new(0) }; MOST];
static H: AtomicU32 = AtomicU32::new(144); static SHOWN: AtomicU64 = AtomicU64::new(0); static TURN: AtomicU64 = AtomicU64::new(0);
static LAST: Mutex<Vec<u8>> = Mutex::new(vec![]);
struct Small { v: Vlc, rel: String }
/// The picture that was handed out last: VLC sometimes draws the old place once more before the new one arrives.
static OLD: Mutex<Vec<u8>> = Mutex::new(vec![]);
static NOW: Mutex<Option<Small>> = Mutex::new(None);

unsafe extern "C" fn setup(_: *mut P, chroma: *mut c_char, w: *mut u32, h: *mut u32, pitch: *mut u32, lines: *mut u32) -> u32 {
    std::ptr::copy_nonoverlapping(c"RV32".as_ptr(), chroma, 4); let n = (W * (*h).max(1) / (*w).max(1)).clamp(64, W) & !1;
    *w = W; *h = n; *pitch = W * 4; *lines = n; H.store(n, Ordering::SeqCst); 1
}
unsafe extern "C" fn lock(_: P, plane: *mut P) -> P { *plane = RAW.as_ptr() as P; null_mut() }
unsafe extern "C" fn unlock(_: P, _: P, _: *const P) {}
unsafe extern "C" fn display(_: P, _: P) {
    let n = (W * H.load(Ordering::SeqCst) * 4) as usize; let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner()); g.clear(); g.extend(RAW[..n].iter().map(|b| b.load(Ordering::Relaxed))); SHOWN.fetch_add(1, Ordering::SeqCst);
}
fn wait(from: u64, ms: u64) -> bool { let t = std::time::Instant::now(); while SHOWN.load(Ordering::SeqCst) == from { if t.elapsed().as_millis() as u64 > ms { return false } std::thread::sleep(Duration::from_millis(4)) } true }

/// Waits until the new scene is really there: something other than the last picture, and nothing drawn after it for a moment.
fn settle(ms: u64) {
    let t = std::time::Instant::now(); let past = |m: u64| t.elapsed().as_millis() as u64 > m;
    while !past(ms) && *LAST.lock().unwrap_or_else(|e| e.into_inner()) == *OLD.lock().unwrap_or_else(|e| e.into_inner()) { std::thread::sleep(Duration::from_millis(5)) }
    loop { let n = SHOWN.load(Ordering::SeqCst); if !wait(n, 30) || past(ms + 250) { return } }
}

/// The frame nearest to a second, as a small jpeg. A newer question makes every older one give up.
pub fn at(app: &AppHandle, rel: &str, secs: f64) -> Result<Vec<u8>, String> {
    let my = TURN.fetch_add(1, Ordering::SeqCst) + 1; let mut g = NOW.lock().unwrap_or_else(|e| e.into_inner()); let st = app.state::<App>(); if TURN.load(Ordering::SeqCst) != my || !st.player.on.load(Ordering::SeqCst) { return Err("old".into()) }
    let before = SHOWN.load(Ordering::SeqCst);
    if g.as_ref().is_none_or(|s| s.rel != rel) {
        *g = None; let full = PathBuf::from(st.store.kv("folder").unwrap_or_default()).join(rel); let c = CString::new(full.to_string_lossy().as_bytes()).map_err(|_| "Bad file name")?;
        let v = Vlc::open(&["--quiet", "--no-osd", "--no-lua", "--no-audio", "--no-spu", "--no-stats", "--no-sub-autodetect-file", "--no-video-title-show"])?;
        unsafe {
            f!(v, "libvlc_video_set_callbacks", fn(P, unsafe extern "C" fn(P, *mut P) -> P, unsafe extern "C" fn(P, P, *const P), unsafe extern "C" fn(P, P), P))(v.mp, lock, unlock, display, null_mut());
            f!(v, "libvlc_video_set_format_callbacks", fn(P, unsafe extern "C" fn(*mut P, *mut c_char, *mut u32, *mut u32, *mut u32, *mut u32) -> u32, P))(v.mp, setup, null_mut());
            let m = f!(v, "libvlc_media_new_path", fn(P, *const c_char) -> P)(v.inst, c.as_ptr()); if m.is_null() { return Err("VLC could not open that file".into()) } let add = f!(v, "libvlc_media_add_option", fn(P, *const c_char));
            for o in [format!(":start-time={secs:.1}"), ":input-fast-seek".into(), ":avcodec-hw=none".into(), ":avcodec-skiploopfilter=4".into(), ":avcodec-threads=2".into(), ":file-caching=200".into(), ":no-audio".into(), ":no-spu".into()] { let c = CString::new(o).unwrap(); add(m, c.as_ptr()) }
            f!(v, "libvlc_media_player_set_media", fn(P, P))(v.mp, m); f!(v, "libvlc_media_release", fn(P))(m); if f!(v, "libvlc_media_player_play", fn(P) -> c_int)(v.mp) != 0 { return Err("VLC could not play that file".into()) }
        }
        let ok = wait(before, 5000); /* the very first picture can be an empty one */ if ok { let t = std::time::Instant::now(); while SHOWN.load(Ordering::SeqCst) < before + 3 && t.elapsed().as_millis() < 400 { std::thread::sleep(Duration::from_millis(5)) } } unsafe { f!(v, "libvlc_media_player_set_pause", fn(P, c_int))(v.mp, 1) } if !ok { return Err("no picture".into()) } *g = Some(Small { v, rel: rel.into() });
    } else {
        let v = &g.as_ref().unwrap().v; unsafe { f!(v, "libvlc_media_player_set_time", fn(P, i64))(v.mp, (secs * 1000.) as i64) }
        // a paused VLC draws the new place by itself; when it does not, it is let run for one frame
        if !wait(before, 900) { unsafe { f!(v, "libvlc_media_player_set_pause", fn(P, c_int))(v.mp, 0) } let ok = wait(before, 1500); unsafe { f!(v, "libvlc_media_player_set_pause", fn(P, c_int))(v.mp, 1) } if !ok { return Err("no picture".into()) } }
    }
    settle(450); let h = H.load(Ordering::SeqCst); let raw = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone(); *OLD.lock().unwrap_or_else(|e| e.into_inner()) = raw.clone(); if raw.len() < (W * h * 4) as usize { return Err("no picture".into()) }
    let rgb: Vec<u8> = raw.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect(); let mut out = vec![]; image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 78).encode(&rgb, W, h, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())?; Ok(out)
}
/// Lets go of the file.
pub fn done() { TURN.fetch_add(1, Ordering::SeqCst); std::thread::spawn(|| { let s = NOW.lock().unwrap_or_else(|e| e.into_inner()).take(); drop(s) }); }
