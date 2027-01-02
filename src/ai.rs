//! "Check with AI": asks for the exact title of one file. Free routes only, nothing here can cost money.
//! 1. Gemini, with your own free key.
//! 2. The Claude app or website with the question already written; the answer is picked up when it is copied.
use serde_json::{json, Value}; use std::{os::windows::process::CommandExt, process::Command, sync::atomic::{AtomicU64, Ordering}, time::{Duration, Instant}}; use tauri::{AppHandle, Emitter, Manager};
use crate::{media::{alike, Named}, net::{self, Found}, scan, store::FileRow, App};
static TURN: AtomicU64 = AtomicU64::new(0); const HIDE: u32 = 0x0800_0000;

fn question(f: &FileRow, copy: bool) -> String {
    let name = f.path.rsplit('\\').next().unwrap_or(&f.path); let min = (f.secs / 60.).round();
    format!("Which {} is this video file?\n\nFile name: {name}\nLength: {min} minutes{}\n\nThe name may be misspelled, shortened or in another language. {}Answer with only this JSON, nothing before or after it:\n{{\"title\": \"official English title\", \"year\": 2000, \"kind\": \"movie or show\", \"imdb_id\": \"tt0000000\", \"description\": \"two plain sentences, no spoilers\", \"sure\": true}}",
        if f.episode.is_some() { "TV show" } else { "movie" }, f.year.map(|y| format!("\nYear in the name: {y}")).unwrap_or_default(), if copy { "Search the web if you need to. Put the answer in a code block. " } else { "" })
}
fn answer(s: &str) -> Option<Value> { let a = s.find('{')?; let b = s.rfind('}')?; let v: Value = serde_json::from_str(s.get(a..=b)?).ok()?; (v["title"].is_string() && v["imdb_id"].is_string()).then_some(v) }

fn gemini(key: &str, q: &str) -> Result<Value, String> {
    let mut last = String::new(); for m in ["gemini-3.8-flash", "gemini-3.6-flash", "gemini-3.5-flash-lite"] {
        match net::post(&format!("https://generativelanguage.googleapis.com/v1beta/models/{m}:generateContent"), &[("x-goog-api-key", key)], &json!({"contents": [{"parts": [{"text": q}]}], "generationConfig": {"responseMimeType": "application/json"}})) {
            Ok(v) => { let t: String = v["candidates"][0]["content"]["parts"].as_array().map(|p| p.iter().filter_map(|x| x["text"].as_str()).collect()).unwrap_or_default(); return answer(&t).ok_or("The answer could not be read".into()) }
            Err(e) if e.starts_with("404") || e.starts_with("429") || e.starts_with("503") => last = e, Err(e) => return Err(if e.contains("API key") || e.starts_with("401") || e.starts_with("403") { "That Gemini key was not accepted".into() } else { e }) } }
    Err(if last.starts_with("429") { "Today's free Gemini requests are used up".into() } else { "Gemini did not answer".into() })
}
/// Opens Google's key page and waits: when a key is copied there, it is checked and saved, so nothing has to be pasted.
pub fn get_key(app: AppHandle) {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1; open("https://aistudio.google.com/apikey");
    std::thread::spawn(move || { let (t0, mut seq) = (Instant::now(), clip_seq()); while TURN.load(Ordering::SeqCst) == turn && t0.elapsed() < Duration::from_secs(900) { std::thread::sleep(Duration::from_millis(400)); let n = clip_seq(); if n == seq { continue } let Some(t) = get_clip() else { continue }; seq = n; let t = t.trim(); if !looks_like_key(t) { continue } let r = try_key(t); if r.is_ok() { app.state::<App>().store.kv_set("gemini", t) } let _ = app.emit("key", json!({"ok": r.is_ok(), "msg": r.err(), "end": crate::key_end(t)})); break } });
}
fn looks_like_key(t: &str) -> bool { (30..=200).contains(&t.len()) && (t.starts_with("AIza") || t.starts_with("AQ.")) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) }
/// Asks Google for its list of models, which costs nothing, to see whether the key works.
pub fn try_key(k: &str) -> Result<(), String> { net::get_with("https://generativelanguage.googleapis.com/v1beta/models?pageSize=1", "x-goog-api-key", k).map(|_| ()).map_err(|e| if e.starts_with('4') { "Google did not accept that key".into() } else { "No answer from Google. Check the internet".into() }) }
/// Which route the button will use, for the wording on screen.
pub fn route(app: &AppHandle) -> &'static str { if app.state::<App>().store.kv("gemini").is_some_and(|k| !k.is_empty()) { "gemini" } else { "browser" } }
pub fn stop() { TURN.fetch_add(1, Ordering::SeqCst); }
pub fn ask(app: AppHandle, path: String) {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1; std::thread::spawn(move || {
        let st = app.state::<App>(); let tell = |v: Value| { if TURN.load(Ordering::SeqCst) == turn { let mut v = v; v["p"] = json!(path); let _ = app.emit("ai", v); } }; let Some(f) = st.store.file(&path) else { return };
        if net::off() { return tell(json!({"s": "fail", "msg": "The internet is turned off in Settings"})) } if !net::online() { return tell(json!({"s": "fail", "msg": "No answer. Check the internet, then try again"})) }
        // Gemini first when there is a key. If it is used up or not answering, the browser takes over; a wrong key is reported instead.
        let first = (route(&app) == "gemini").then(|| { tell(json!({"s": "wait", "by": "Gemini"})); gemini(&st.store.kv("gemini").unwrap_or_default(), &question(&f, false)) });
        let spent = match &first { Some(Err(e)) => e.contains("used up") || e.contains("did not answer"), _ => false };
        let r = match first {
            Some(r) if !spent => r,
            _ => { let q = question(&f, true); set_clip(&q); let app_link = Command::new(crate::open::tool("reg.exe")).creation_flags(HIDE).args(["query", "HKCR\\claude\\shell\\open\\command"]).output().is_ok_and(|o| o.status.success()); open(&format!("{}{}", if app_link { "claude://claude.ai/new?q=" } else { "https://claude.ai/new?q=" }, net::enc(&q)));
                tell(json!({"s": "copy", "by": "Claude", "spent": spent})); let (t0, mut seq) = (Instant::now(), clip_seq()); loop { if TURN.load(Ordering::SeqCst) != turn { return } if t0.elapsed() > Duration::from_secs(600) { break Err("No answer was copied".to_string()) } std::thread::sleep(Duration::from_millis(400)); let n = clip_seq(); if n != seq { let Some(text) = get_clip() else { continue }; seq = n; if let Some(v) = answer(&text).filter(|v| v["imdb_id"] != "tt0000000") { break Ok(v) } } } }
        };
        match r { Err(e) => tell(json!({"s": "fail", "msg": e})), Ok(v) => { tell(json!({"s": "read"})); match use_answer(&app, &path, &v) { Ok(m) => tell(m), Err(e) => tell(json!({"s": "fail", "msg": e})) } } }
    });
}
/// An AI answer is a suggestion. It is only used by itself when the title, year and length also agree with the real listing.
pub fn use_answer(app: &AppHandle, path: &str, v: &Value) -> Result<Value, String> {
    let st = app.state::<App>(); let mut f = st.store.file(path).ok_or("That file is gone")?; let title = v["title"].as_str().unwrap_or("").to_string(); let y = v["year"].as_i64().or(v["year"].as_str().and_then(|s| s.parse().ok())).map(|y| y as i32); let kind = if f.episode.is_some() { "show" } else { "movie" }; let mut pick = None; let mut guess = None;
    if let Some(m) = v["imdb_id"].as_str().filter(|i| i.starts_with("tt") && i[2..].bytes().all(|b| b.is_ascii_digit())).and_then(|i| net::meta(kind, i).ok()) { let near = net::minutes(&m).is_none_or(|n| f.secs < 60. || (n as f64 - f.secs / 60.).abs() <= 15.); let same = alike(&title, m["name"].as_str().unwrap_or("")) > 0.8 && y.is_none_or(|y| (y - net::year(&m)).abs() <= 1); if same && (near || kind == "show") { pick = Some(m) } else if same { guess = Some(m) } }
    if pick.is_none() { if let Ok(Found::Sure(m)) = net::identify(&Named { title: title.clone(), year: y, season: f.season, episode: f.episode, ..Default::default() }, f.secs) { pick = Some(m) } }
    match (pick, guess) { (Some(m), _) => { let (old, year, prev) = (f.title.clone(), f.year, f.id.clone()); let all: Vec<FileRow> = st.store.files().into_iter().filter(|x| x.path == path || kind == "show" && !old.is_empty() && x.title == old && (x.year == year || x.year.is_none() || year.is_none()) && x.state != "skip" && (x.id.is_none() || x.id == prev)).collect(); for mut x in all { scan::attach(app, &mut x, kind, &m) } if let Some(t) = prev.filter(|p| m["id"].as_str() != Some(p.as_str())).and_then(|p| scan::one(&st.store, &p)) { let _ = app.emit("title", t); } Ok(json!({"s": "done", "t": m["name"], "id": m["id"]})) }
        (None, Some(m)) => { let c = net::card(kind, &m); f.guesses = json!([{"id": c["id"], "t": c["t"], "y": c["y"], "m": c["m"]}]); st.store.put_file(&f); Ok(json!({"s": "maybe", "t": c["t"]})) } _ => Err(format!("AI thinks it is {title}, but no matching listing was found")) }
}
pub fn open(u: &str) { if std::env::var_os("ABA_TEST").is_some() { let _ = std::fs::write(crate::data_dir().join("opened.txt"), u); return } use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}; if !(u.starts_with("https://") || u.starts_with("claude://claude.ai/")) { return } let w: Vec<u16> = u.encode_utf16().chain([0]).collect(); unsafe { ShellExecuteW(std::ptr::null_mut(), windows_sys::core::w!("open"), w.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL); } }
fn clip_seq() -> u32 { unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() } }
fn get_clip() -> Option<String> { use windows_sys::Win32::System::{DataExchange::*, Memory::*}; unsafe { if OpenClipboard(std::ptr::null_mut()) == 0 { return None } let h = GetClipboardData(13); let mut o = None; if !h.is_null() { let p = GlobalLock(h) as *const u16; if !p.is_null() { let max = GlobalSize(h) / 2; let n = (0..max).take_while(|&i| *p.add(i) != 0).count(); o = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n))); GlobalUnlock(h); } } CloseClipboard(); o } }
pub fn set_clip(s: &str) { use windows_sys::Win32::System::{DataExchange::*, Memory::*}; let w: Vec<u16> = s.encode_utf16().chain([0]).collect(); unsafe { if OpenClipboard(std::ptr::null_mut()) == 0 { return } EmptyClipboard(); let h = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2); if !h.is_null() { std::ptr::copy_nonoverlapping(w.as_ptr(), GlobalLock(h) as *mut u16, w.len()); GlobalUnlock(h); SetClipboardData(13, h); } CloseClipboard(); } }
#[cfg(test)] mod tests { use super::*; #[test] fn reads_answers() { assert_eq!(answer("Here:\n```json\n{\"title\":\"The Matrix\",\"year\":1999,\"imdb_id\":\"tt0133093\"}\n```").unwrap()["title"], "The Matrix"); assert!(answer("hello {x}").is_none()); }
    #[test] fn knows_a_key() { assert!(looks_like_key(&format!("AIza{}", "x".repeat(35)))); assert!(!looks_like_key("hello world, this is not a key at all")); } }
