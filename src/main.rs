#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod ai; mod art; mod marks; mod update; mod people; mod fix; mod media; mod net; mod player; mod scan; mod store; mod subs; mod zip; mod letterboxd; mod copies; mod soon; mod remove; mod extras; mod small; mod about; mod away; mod open; mod tidy; mod free; mod moved; mod roots; mod local;
use serde_json::{json, Value}; use std::path::PathBuf; use tauri::{http::Response, AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
pub struct App { pub store: store::Store, pub art: PathBuf, pub player: player::Player }
type St<'a> = State<'a, App>;

/// Beside the program when a file called portable.txt is there, otherwise the usual Windows place.
fn data_dir() -> PathBuf { if let Some(d) = std::env::var_os("ABA_DATA") { return d.into() } let e = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default(); if e.join("portable.txt").exists() { e.join("data") } else { static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new(); DIR.get_or_init(|| moved::folder(&PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()))).clone() } }

#[tauri::command(async)] fn boot(s: St) -> Value { let (f, w) = (s.store.files(), s.store.watch()); let kv = s.store.kv_all(); json!({"titles": s.store.titles().iter().filter(|t| t["id"].is_string()).map(|t| scan::full(t, &f, &w)).collect::<Vec<_>>(), "kv": kv.iter().filter(|(k, _)| k.starts_with("ag3.")).collect::<std::collections::HashMap<_, _>>(), "folder": roots::all(&s.store).first(), "folders": roots::all(&s.store), "gemini": kv.get("gemini").is_some_and(|k| !k.is_empty()), "gemini_end": kv.get("gemini").map(|k| key_end(k)), "look": scan::look(&s.store), "version": env!("CARGO_PKG_VERSION"), "vlc": player::folder().is_some(), "test": std::env::var_os("ABA_TEST").is_some()}) }
#[tauri::command(async)] fn kv_set(s: St, k: String, v: String) { if k.starts_with("ag3.") { s.store.kv_set(&k, &v); if k == "ag3.set" { read_off(&s.store) } } }
fn read_off(s: &store::Store) { net::OFF.store(s.setting("net") == json!("off"), std::sync::atomic::Ordering::SeqCst) }
#[tauri::command(async)] fn title(s: St, id: String) -> Option<Value> { scan::one(&s.store, &id) }
#[tauri::command(async)] fn look(s: St) -> Vec<Value> { scan::look(&s.store) }
#[tauri::command(async)] fn check(app: AppHandle, asked: bool) { scan::check(&app, asked) }
#[tauri::command(async)] fn identify(app: AppHandle, path: String, id: String) -> Result<Value, String> { let st = app.state::<App>(); let mut f = st.store.file(&path).ok_or("That file is gone")?; if id == "skip" { f.state = "skip".into(); f.id = None; st.store.put_file(&f); return Ok(Value::Null) } let kind = if f.episode.is_some() { "show" } else { "movie" }; let m = net::meta(kind, &id).map_err(|e| if e.starts_with("The internet") { e } else { "No answer. Check the internet, then try again".to_string() })?; let (old, year, prev) = (f.title.clone(), f.year, f.id.clone()); let all: Vec<_> = st.store.files().into_iter().filter(|x| x.path == path || kind == "movie" && x.episode.is_none() && prev.is_some() && x.id == prev && media::norm(&x.title) == media::norm(&old) && (x.year == year || x.year.is_none() || year.is_none()) || kind == "show" && !old.is_empty() && media::norm(&x.title) == media::norm(&old) && (x.year == year || x.year.is_none() || year.is_none()) && x.state != "skip" && (x.id.is_none() || x.id == prev)).collect(); for mut x in all { let was = x.clone(); scan::attach(&app, &mut x, kind, &m); subs::retag(&was, &x) } local::by_hand(&app, &id); if let Some(t) = prev.filter(|p| *p != id).and_then(|p| scan::one(&st.store, &p)) { use tauri::Emitter; let _ = app.emit("title", t); } scan::one(&st.store, &id).ok_or("not found".into()) }
#[tauri::command(async)] fn ai_route(app: AppHandle) -> &'static str { ai::route(&app) }
#[tauri::command(async)] fn ai_ask(app: AppHandle, path: String) { ai::ask(app, path) }
#[tauri::command(async)] fn ai_stop() { ai::stop() }
#[tauri::command(async)] fn ai_key(s: St, key: String) -> Result<Value, String> { let k = key.trim(); let was = s.store.kv("gemini").unwrap_or_default(); if !k.is_empty() { ai::try_key(k)?; } s.store.kv_set("gemini", k); Ok(json!({"end": key_end(k), "had": !was.is_empty(), "same": was == k})) }
/// The last four letters, enough to tell which key it is without showing it.
fn key_end(k: &str) -> String { let n = k.chars().count(); if n < 20 { String::new() } else { k.chars().skip(n - 4).collect() } }
#[tauri::command(async)] fn ai_getkey(app: AppHandle) { ai::get_key(app) }
#[tauri::command(async)] fn open_link(u: String) { ai::open(&u) }
#[tauri::command(async)] fn from_tmdb(kind: String, ids: Vec<String>) -> std::collections::HashMap<String, String> { net::from_tmdb(&kind, &ids) }
#[tauri::command(async)] fn save_file(name: String, text: String) -> Result<bool, String> { if std::env::var_os("ABA_TEST").is_some() { return std::fs::write(data_dir().join("export.json"), text).map(|_| true).map_err(|e| e.to_string()) } match rfd::FileDialog::new().set_file_name(name).add_filter("JSON", &["json"]).save_file() { Some(p) => std::fs::write(p, text).map(|_| true).map_err(|_| "That file couldn't be saved. Close it if it is open, or pick another folder".to_string()), None => Ok(false) } }
#[tauri::command(async)] fn play(app: AppHandle, path: String, from: f64, opts: Value) -> Result<(), String> { player::play(&app, &path, from, &opts) }
#[tauri::command(async)] fn play_cmd(app: AppHandle, k: String, x: f64, s: Option<String>) -> Result<(), String> { player::cmd(&app, &k, x, s.as_deref().unwrap_or("")) }
#[tauri::command(async)] fn play_stop(app: AppHandle) -> Value { player::stop(&app) }
#[tauri::command(async)] fn in_vlc(app: AppHandle, path: String, from: f64) -> Result<(), String> { player::in_vlc(&app, &path, from) }
#[tauri::command(async)] fn sub_file(app: AppHandle, path: String) -> Result<Option<String>, String> { match rfd::FileDialog::new().add_filter("Subtitles", &["srt", "ass", "ssa", "vtt", "zip"]).pick_file() { Some(p) => { let b = std::fs::read(&p).map_err(|e| e.to_string())?; subs::add(&app, &path, &p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), &b).map(Some) } None => Ok(None) } }
#[tauri::command(async)] fn lb_feed(user: String) -> Result<Vec<Value>, String> { letterboxd::feed(&user) }
#[tauri::command(async)] fn lb_data(name: String, data: Vec<u8>) -> Result<Vec<Value>, String> { letterboxd::history(&name, &data) }
#[tauri::command(async)] fn lb_file() -> Result<Option<Vec<Value>>, String> { match rfd::FileDialog::new().add_filter("Letterboxd export", &["zip", "csv"]).pick_file() { Some(p) => { let b = std::fs::read(&p).map_err(|e| e.to_string())?; letterboxd::history(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), &b).map(Some) } None => Ok(None) } }
#[tauri::command(async)] fn lb_send(csv: String) -> Result<(), String> { letterboxd::send(&csv) }
#[tauri::command(async)] fn sub_drop(app: AppHandle, path: String, name: String, data: Vec<u8>) -> Result<String, String> { subs::add(&app, &path, &name, &data) }
#[tauri::command(async)] fn sub_online(app: AppHandle, path: String, lang: String, skip: Vec<String>) -> Result<Value, String> { subs::online(&app, &path, &lang, &skip) }
#[tauri::command(async)] fn copy_text(text: String) { let t: String = text.chars().take(5000).collect(); if std::env::var_os("ABA_TEST").is_some() { let _ = std::fs::write(data_dir().join("clip.txt"), t); } else { ai::set_clip(&t) } }
/// Opens Windows Explorer with the file selected. The file itself is not touched.
#[tauri::command(async)] fn reveal(s: St, path: String) -> Result<(), String> { use std::os::windows::process::CommandExt; let p = PathBuf::from(s.store.kv("folder").unwrap_or_default()).join(path); if !p.is_file() { return Err("That file isn't there. Is the drive connected?".into()) } if std::env::var_os("ABA_TEST").is_none() { let _ = std::process::Command::new(crate::open::tool("explorer.exe")).raw_arg(format!("/select,\"{}\"", p.display())).spawn(); } Ok(()) }
#[tauri::command(async)] fn small(app: AppHandle, on: bool, ratio: f64, away: bool) -> Result<Value, String> { small::set(&app, on, ratio, away) }
#[tauri::command(async)] fn tidy_plan(app: AppHandle) -> Result<Value, String> { tidy::plan(&app) }
#[tauri::command(async)] fn tidy_go(app: AppHandle, ids: Vec<String>) -> Result<Value, String> { tidy::go(&app, &ids) }
#[tauri::command(async)] fn tidy_undo(app: AppHandle) -> Result<Value, String> { tidy::undo(&app) }
#[tauri::command(async)] fn disk_space(s: St) -> Option<Value> { roots::space(&s.store) }
#[tauri::command(async)] fn discord(id: String, what: Value) -> Result<(), String> { open::discord(&id, &what) }
#[tauri::command(async)] fn open_with(on: bool) -> Result<(), String> { if std::env::var_os("ABA_TEST").is_some() { return Ok(()) } open::register(on) }
#[tauri::command(async)] fn first_file(app: AppHandle) -> Option<String> { let p = open::FIRST.lock().unwrap_or_else(|e| e.into_inner()).take()?; Some(open::inside(&app, &p)) }
fn bg_name(n: &str) -> bool { n.starts_with("my") && n.len() < 40 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') }
#[tauri::command(async)] fn bg_save(s: St, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let n = request.headers().get("name").and_then(|h| h.to_str().ok()).filter(|n| bg_name(n)).ok_or("That picture couldn't be saved")?; let tauri::ipc::InvokeBody::Raw(b) = request.body() else { return Err("That picture couldn't be saved".into()) };
    if !b.starts_with(&[0xFF, 0xD8]) || b.len() > 20 << 20 { return Err("That picture couldn't be saved".into()) } let d = s.art.join("bg"); std::fs::create_dir_all(&d).and_then(|_| std::fs::write(d.join(format!("{n}.jpg")), b)).map_err(|e| e.to_string())
}
#[tauri::command(async)] fn bg_drop(s: St, id: String) { if bg_name(&id) { for n in [format!("{id}.jpg"), format!("{id}-src.jpg")] { let _ = std::fs::remove_file(s.art.join("bg").join(n)); } } }
#[tauri::command(async)] fn dark_screens(app: AppHandle, on: bool) { away::dark(&app, on) }
#[tauri::command(async)] fn theme_play(app: AppHandle, id: String, loud: f64) -> Option<f64> { player::theme::ready(); player::theme::play(&app, &id, loud) }
#[tauri::command(async)] fn songs(app: AppHandle) -> Value { player::theme::kept(&app) }
#[tauri::command(async)] fn theme_stop() { player::theme::stop() }
#[tauri::command(async)] fn about_file(s: St, path: String) -> Result<Value, String> { about::file(&s.store, &path) }
#[tauri::command(async)] fn locate(s: St, id: String) -> Result<String, String> { remove::locate(&s.store, &id) }
#[tauri::command(async)] fn remove_files(app: AppHandle, id: String, paths: Vec<String>, go: bool, since: Option<f64>) -> Result<Value, String> { remove::files(&app, &id, &paths, go, since) }
#[tauri::command(async)] fn hidden(s: St) -> Vec<String> { s.store.files().into_iter().filter(|f| f.state == "skip").map(|f| f.path).collect() }
#[tauri::command(async)] fn unhide(app: AppHandle, path: String) { app.state::<App>().store.state_of(&path, "new"); scan::check(&app, true) }
#[tauri::command(async)] fn places(s: St) -> std::collections::HashMap<String, (f64, f64, i64)> { s.store.watch() }
#[tauri::command(async)] fn set_places(s: St, all: std::collections::HashMap<String, (f64, f64, i64)>) { for (p, w) in all { s.store.set_watch_at(&p, w) } }
#[tauri::command(async)] fn forget_all(s: St) { s.store.forget_all() }
#[tauri::command(async)] fn subs_of(app: AppHandle, path: String) -> Value { subs::list(&app, &path) }
#[tauri::command(async)] fn sub_text(app: AppHandle, path: String, key: String) -> Result<Vec<(f64, f64, String)>, String> { subs::text(&app, &path, &key) }
#[tauri::command(async)] fn marks_of(app: AppHandle, path: String) -> Value { marks::get(&app, &path) }
#[tauri::command(async)] fn forget(s: St, path: String) { s.store.set_watch(&path, 0., 0.) }

/// The small picture shown over the timeline. An empty answer means a newer question came, or there is none.
#[tauri::command(async)] fn thumb(app: AppHandle, path: String, t: f64) -> tauri::ipc::Response { tauri::ipc::Response::new(player::thumbs::at(&app, &path, t).unwrap_or_else(|e| { if std::env::var_os("ABA_TEST").is_some() { eprintln!("thumb {t}: {e}") } vec![] })) }
#[tauri::command(async)] fn copies() -> Vec<Value> { copies::list(&data_dir().join("copies")) }
#[tauri::command(async)] fn copy_take(s: St, day: String) -> Result<Value, String> { copies::take(&s.store, &data_dir().join("copies"), &day).ok_or_else(|| "That copy could not be read".into()) }
/// Pictures for the page: /ID-poster.jpg for your titles, /live/ID-poster.jpg for others, /ep/ID/season/episode for episodes.
fn picture(app: &AppHandle, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let st = app.state::<App>(); let p = path.trim_start_matches('/'); if !p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b)) || p.contains("..") { return None }
    if let Some(r) = p.strip_prefix("ep/") { let v: Vec<&str> = r.split('/').collect(); return scan::ep_art(&st.store, &st.art, v.first()?, v.get(1)?.parse().ok()?, v.get(2)?.parse().ok()?).map(|b| (b, "image/jpeg")) }
    if let Some((id, n)) = p.strip_prefix("tp/").and_then(|r| r.split_once('/')) { return art::listed(&st.art, id, n).map(|b| (b, "image/jpeg")) }
    if let Some(n) = p.strip_prefix("song/") { return player::theme::read(n).map(|b| (b, "audio/ogg")) }
    if let Some(n) = p.strip_prefix("who/") { return people::photo(&st.art, n).map(|b| (b, "image/jpeg")) }
    if let Some(n) = p.strip_prefix("fixnew/") { return fix::seen(&st.art, n).map(|b| (b, if n.ends_with(".png") { "image/png" } else { "image/jpeg" })) }
    if let Some(n) = p.strip_prefix("bg/") { return std::fs::read(st.art.join("bg").join(n)).ok().map(|b| (b, "image/jpeg")) }
    if let Some(id) = p.strip_prefix("wall/").and_then(|r| r.strip_suffix(".jpg")) { return art::wall(&st.art, id).map(|b| (b, "image/jpeg")) }
    let live = p.strip_prefix("live/"); let (id, k) = live.unwrap_or(p).rsplit_once('.')?.0.rsplit_once('-')?; let kind = if k == "logo" { "image/png" } else { "image/jpeg" };
    if live.is_some() { art::live(&st.art, id, k) } else { std::fs::read(art::path(&st.art, id, k)).ok().or_else(|| { scan::heal(app, id, k); None }) }.map(|b| (b, kind))
}
/// The window and taskbar icon in the colors of the theme, drawn for exactly the size Windows shows instead of stretched.
fn theme_icon(w: &tauri::WebviewWindow, theme: &str) {
    use windows_sys::Win32::{Foundation::HWND, UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*}};
    let ico: &[u8] = match theme { "sunset" => include_bytes!("../icons/sunset.ico"), "forest" => include_bytes!("../icons/forest.ico"), "silver" => include_bytes!("../icons/silver.ico"), _ => include_bytes!("../icons/icon.ico") };
    let Ok(h) = w.hwnd() else { return };
    let num = |o: usize| u32::from_le_bytes([ico[o], ico[o + 1], ico[o + 2], ico[o + 3]]) as usize;
    unsafe {
        let h = h.0 as HWND;
        let scale = GetDpiForWindow(h).max(96) as i32;
        for (kind, px) in [(ICON_BIG, 32), (ICON_SMALL, 16)] {
            let n = px * scale / 96;
            // the smallest drawing that is large enough; 0 stands for 256
            let Some(e) = (0..ico[4] as usize).map(|i| 6 + 16 * i).filter(|&e| (ico[e] as i32 + 255) % 256 + 1 >= n).min_by_key(|&e| (ico[e] as i32 + 255) % 256) else { continue };
            let img = &ico[num(e + 12)..num(e + 12) + num(e + 8)];
            // each drawing is made once and kept: Windows may still be using an old one when a new one is set
            static MADE: std::sync::Mutex<Vec<(usize, i32, isize)>> = std::sync::Mutex::new(vec![]); let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner()); let key = ico.as_ptr() as usize;
            let i = match made.iter().find(|m| m.0 == key && m.1 == n) { Some(m) => m.2, None => { let i = CreateIconFromResourceEx(img.as_ptr(), img.len() as u32, 1, 0x0003_0000, n, n, LR_DEFAULTCOLOR) as isize; if i != 0 { made.push((key, n, i)) } i } };
            // also on the window's class: that is where Windows looks when the app is too busy to answer, otherwise it shows the file's own icon
            if i != 0 { SetClassLongPtrW(h, if kind == ICON_BIG { GCLP_HICON } else { GCLP_HICONSM }, i); SendMessageW(h, WM_SETICON, kind as usize, i); }
        }
    }
}
#[tauri::command] fn set_icon(app: AppHandle, theme: String, base: String) { if let Some(w) = app.get_webview_window("main") { theme_icon(&w, &theme); dark(&w, &theme, &base) } icon_again(&app) }
/// The taskbar sometimes asks for the icon while the app is still loading and then keeps the wrong one, so it is told again a little later.
fn icon_again(app: &AppHandle) { let a = app.clone(); std::thread::spawn(move || for ms in [350, 1200, 3000] { std::thread::sleep(std::time::Duration::from_millis(ms)); let b = a.clone(); let _ = a.run_on_main_thread(move || if let Some(w) = b.get_webview_window("main") { theme_icon(&w, &look_of(&b.state::<App>().store).0) }); }); }
/// An empty window is white in Windows. This one is filled with the theme's own dark color until the page has drawn.
fn look_of(s: &store::Store) -> (String, String) { let g = |k: &str| s.setting(k).as_str().unwrap_or("").to_string(); let (t, i) = (g("theme"), g("icon")); (if t.starts_with("my") && !i.is_empty() { i } else { t }, if g("theme").starts_with("my") { g("cbase") } else { String::new() }) }
fn dark(w: &tauri::WebviewWindow, theme: &str, base: &str) { let own = |i: usize| base.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()); let (r, g, b) = if let (Some(r), Some(g), Some(b)) = (own(1), own(3), own(5)) { (r, g, b) } else { match theme { "sunset" | "silver" => (5, 5, 5), "forest" => (6, 6, 6), _ => (8, 28, 36) } }; let _ = w.as_ref().window().set_background_color(Some(tauri::window::Color(r, g, b, 255))); }
/// Shows the window, once.
fn show_once(app: &AppHandle) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false); if DONE.swap(true, std::sync::atomic::Ordering::SeqCst) { return }
    if let Some(w) = app.get_webview_window("main") { let _ = w.show(); icon_again(app); if std::env::var_os("ABA_TEST").is_none() { let _ = w.set_focus(); } }
}
#[tauri::command] fn shown(app: AppHandle) { show_once(&app) }
fn main() {
    unsafe { use windows_sys::Win32::System::LibraryLoader::{SetDefaultDllDirectories, SetDllDirectoryW, LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS}; SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS); SetDllDirectoryW(windows_sys::core::w!("")); }
    update::settle();
    *open::FIRST.lock().unwrap() = open::wanted(&std::env::args().collect::<Vec<_>>());
    let dir = data_dir(); let _ = std::fs::create_dir_all(dir.join("art").join("live")); let store = match store::Store::open(&moved::file(&dir)) { Ok(s) => s, Err(e) => { rfd::MessageDialog::new().set_title("ABA").set_level(rfd::MessageLevel::Error).set_description(format!("ABA can't open its own data in\n{}\n\n{e}\n\nYour movies are not affected.", dir.display())).show(); return } }; if store.kv("folder").is_none() { if let Ok(f) = std::env::var("ABA_FOLDER") { store.kv_set("folder", &f) } }
    moved::links(); roots::load(&store); local::load(&store); read_off(&store); if let Some(w) = store.kv("wiki_after").and_then(|v| v.parse().ok()) { net::WIKI_AFTER.store(w, std::sync::atomic::Ordering::SeqCst) } let web = dir.join("webview"); let art = dir.join("art");
    // a test copy may run beside the real one, away from the screen
    let test = std::env::var_os("ABA_TEST").is_some(); let side = std::env::var_os("ABA_SIDE").is_some(); let mut b = tauri::Builder::default(); if !test && !side { /* ABA_SIDE: a second copy beside the open one, for comparing versions */ b = b.plugin(tauri_plugin_single_instance::init(|a, args, _| { open::send(a, &args); if let Some(w) = a.get_webview_window("main") { let _ = w.unminimize(); let _ = w.set_focus(); } })) }
    b
        .manage(App { store, art, player: Default::default() })
        .register_asynchronous_uri_scheme_protocol("art", |c, r, out| { let (a, p) = (c.app_handle().clone(), r.uri().path().to_string()); std::thread::spawn(move || { let b = picture(&a, &p); let o = Response::builder().header("Access-Control-Allow-Origin", "*"); out.respond(match b { Some((b, k)) => o.header("Content-Type", k).header("Cache-Control", "max-age=31536000, immutable").body(b), None => o.status(404).body(vec![]) }.unwrap()) }); })
        .setup(move |app| {
            soon::load(&app.state::<App>().store); { let a = app.handle().clone(); std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(5)); soon::follow(&a) }); } { let a = app.handle().clone(); std::thread::spawn(move || people::follow(&a)); }
            let w = WebviewWindowBuilder::new(app, "main", WebviewUrl::default()).disable_drag_drop_handler().title("ABA").browser_accelerator_keys(false).inner_size(1600., 900.).min_inner_size(900., 600.).center().decorations(false).shadow(true).visible(false).focused(!test).skip_taskbar(test).background_color(tauri::window::Color(0, 0, 0, 0)).data_directory(web).build()?;
            let s = app.state::<App>(); if s.store.setting("pos") != json!(0) { if let Some(v) = s.store.kv("window").and_then(|v| serde_json::from_str::<Value>(&v).ok()) { if let (Some(x), Some(y), Some(a), Some(b)) = (v["x"].as_i64(), v["y"].as_i64(), v["w"].as_u64(), v["h"].as_u64()) { if w.available_monitors().is_ok_and(|m| m.iter().any(|m| { let (p, z) = (m.position(), m.size()); x + 200 > p.x as i64 && x < p.x as i64 + z.width as i64 && y >= p.y as i64 - 20 && y < p.y as i64 + z.height as i64 - 100 })) { let _ = w.set_position(tauri::PhysicalPosition::new(x as i32, y as i32)); let _ = w.set_size(tauri::PhysicalSize::new(a as u32, b as u32)); } } if v["max"] == true { let _ = w.maximize(); } } else if s.store.setting("max") != json!(0) { let _ = w.maximize(); } } else if s.store.setting("max") != json!(0) { let _ = w.maximize(); } if test { let _ = w.unmaximize(); let _ = w.set_size(tauri::PhysicalSize::new(1920, 1032)); let _ = w.set_position(tauri::PhysicalPosition::new(200, 6000)); } { let (t, b) = look_of(&app.state::<App>().store); theme_icon(&w, &t); dark(&w, &t, &b) }
            // the page asks for the window when its first screen is drawn; a slow start shows the dark window with the logo instead
            let a = app.handle().clone(); std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(1200)); show_once(&a) }); let a = app.handle().clone(); std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(1500)); player::warm(&a); player::theme::keep(&a) }); let a = app.handle().clone(); std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(12)); loop { copies::daily(&a.state::<App>().store, &data_dir().join("copies")); std::thread::sleep(std::time::Duration::from_secs(1800)) } }); Ok(()) })
        .on_window_event(|w, e| {
            let a = w.app_handle();
            match e {
                WindowEvent::Resized(_) => player::resized(a),
                WindowEvent::CloseRequested { api, .. } => {
                    let st = a.state::<App>();
                    // a minimized or full-screen window has no size worth remembering
                    if let Some(v) = small::place() { st.store.kv_set("window", &v.to_string()) } else if let (Ok(m), Ok(p), Ok(z), false, false) = (w.is_maximized(), w.outer_position(), w.inner_size(), w.is_minimized().unwrap_or(false), w.is_fullscreen().unwrap_or(false)) {
                        let old = st.store.kv("window").and_then(|v| serde_json::from_str::<Value>(&v).ok()).unwrap_or(json!({}));
                        let v = if m { /* maximized on another screen than last time: it comes back there */ let here = w.current_monitor().ok().flatten().is_none_or(|c| old["x"].as_i64().zip(old["y"].as_i64()).is_some_and(|(x, y)| x + 200 > c.position().x as i64 && x + 200 < c.position().x as i64 + c.size().width as i64 && y + 100 > c.position().y as i64 && y < c.position().y as i64 + c.size().height as i64)); let (x, y) = if here { (old["x"].clone(), old["y"].clone()) } else { (json!(p.x + 60), json!(p.y + 60)) }; json!({"x": x, "y": y, "w": old["w"].as_u64().unwrap_or(1200), "h": old["h"].as_u64().unwrap_or(700), "max": true}) } else { json!({"x": p.x, "y": p.y, "w": z.width, "h": z.height, "max": false}) };
                        st.store.kv_set("window", &v.to_string())
                    }
                    // VLC is stopped on another thread, because it draws in this window and could wait for it
                    if st.player.on.load(std::sync::atomic::Ordering::SeqCst) {
                        api.prevent_close(); let _ = w.hide(); let (a, w) = (a.clone(), w.clone());
                        std::thread::spawn(move || { player::closing(&a); let _ = w.destroy(); });
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![update::update_check, update::update_now, fix::fix_file, fix::fix_drop, fix::fix_text, fix::fix_copy, fix::fix_files, fix::fix_use, fix::fix_undo, fix::fix_list, songs, free::free_get, free::free_stop, free::region, boot, kv_set, title, look, check, roots::pick_folder, roots::folders, roots::folder_add, roots::folder_drop, identify, ai_route, ai_ask, ai_stop, ai_key, ai_getkey, open_link, from_tmdb, save_file, play, play_cmd, play_stop, in_vlc, sub_file, forget, marks_of, reveal, about_file, tidy_plan, tidy_go, tidy_undo, disk_space, discord, open_with, first_file, bg_save, bg_drop, dark_screens, theme_play, theme_stop, locate, remove_files, small, hidden, unhide, places, set_places, forget_all, subs_of, sub_text, sub_drop, sub_online, copy_text, lb_feed, lb_data, lb_file, lb_send, set_icon, shown, thumb, copies, copy_take])
        .run(tauri::generate_context!()).expect("ABA could not start");
}
