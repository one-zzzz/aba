//! One look at the movie folder: what is new, what is gone, and what each new file is.
use serde_json::{json, Value}; use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Mutex}, time::Duration}; use tauri::{AppHandle, Emitter, Manager};
use crate::{art, media, net::{self, Found}, roots, store::{now, FileRow, Store}, App};

/// Titles (as `media::norm` writes them, with the year), files and folders that are never shown. Empty: everything is.
const SKIP_TITLES: &[(&str, i32)] = &[]; const SKIP_FILES: &[&str] = &[]; const SKIP_FOLDERS: &[&str] = &[];
const UNFINISHED: &[&str] = &["part", "!qb", "crdownload", "!ut", "bc!", "tmp"]; const PER_CHECK: usize = 20; const MAX_TRIES: i32 = 3;
pub fn skipped(title: &str, year: Option<i32>) -> bool { SKIP_TITLES.iter().any(|(t, y)| media::norm(title) == *t && year.is_none_or(|x| x == *y)) }

/// Folders and files that come with a film but are not one, by the names every library program uses.
pub const EXTRAS: &[&str] = &["extras", "featurettes", "featurette", "trailers", "deleted scenes", "behind the scenes", "interviews", "sample", "samples", "bonus", "bonus features", "special features"];
pub fn sample(low: &str) -> bool {
    let n = low.rsplit_once('.').map_or(low, |x| x.0);
    n == "sample" || ["sample-", "sample.", "sample_"].iter().any(|x| n.starts_with(x)) || ["-sample", ".sample", "_sample", " sample", "(sample)", "[sample]"].iter().any(|x| n.ends_with(x)) || [".sample.", "-sample-", "-sample.", ".sample-"].iter().any(|x| n.contains(x))
}
fn busy(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|d| d < Duration::from_secs(21_600))))
}
fn extra(low: &str) -> bool { let n = low.rsplit_once('.').map_or(low, |x| x.0); matches!(n, "trailer" | "sample") || n.strip_suffix("trailer").is_some_and(|n| n.ends_with(['-', '.', '_', ' '])) || ["-featurette", "-behindthescenes", "-deleted", "-deletedscene", "-interview", "-sample"].iter().any(|x| n.ends_with(x)) }
fn walk(root: &Path, dir: &Path, depth: u8, x: bool, not: &[String], out: &mut Vec<(String, i64, bool)>, more: &mut Vec<(String, i64, bool)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned(); let low = name.to_lowercase(); let Ok(t) = e.file_type() else { continue };
        if t.is_dir() { if depth < 5 && !matches!(low.as_str(), "$recycle.bin" | "system volume information") && !SKIP_FOLDERS.contains(&low.as_str()) && !(depth > 0 && matches!(low.as_str(), "sample" | "samples")) && (not.is_empty() || !not.contains(&e.path().to_string_lossy().to_lowercase())) { walk(root, &e.path(), depth + 1, x || depth > 0 && EXTRAS.contains(&low.as_str()), not, out, more) } continue }
        let ext = low.rsplit('.').next().unwrap_or(""); if !media::VIDEO.contains(&ext) || SKIP_FILES.contains(&low.as_str()) { continue }
        let Ok(m) = e.metadata() else { continue }; if sample(&low) && m.len() < 120 << 20 { continue } let x = x || depth > 0 && extra(&low); if x && sample(&low) { continue } let small = m.len() < 5 << 20; if small && m.len() > 0 && !media::sparse(&m) { continue }
        if m.len() == 0 && m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(172_800)) && !UNFINISHED.iter().any(|x| e.path().with_file_name(format!("{name}.{x}")).exists()) { continue }
        let fresh = small || m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d < Duration::from_secs(60)) || UNFINISHED.iter().map(|x| e.path().with_file_name(format!("{name}.{x}"))).any(|p| p.exists() && (busy(&p) || busy(&e.path())));
        let rel = e.path().strip_prefix(root).map(|p| p.to_string_lossy().into_owned()).unwrap_or(name); if x { if !small { more.push((rel, m.len() as i64, fresh)) } continue } let n = named(&rel); if skipped(&n.title, n.year) { continue } out.push((rel, m.len() as i64, fresh));
    }
}
/// Where VLC itself says each file was stopped.
pub fn vlc_positions() -> Vec<(String, f64)> {
    let Some(s) = std::env::var_os("APPDATA").and_then(|a| std::fs::read_to_string(PathBuf::from(a).join("vlc").join("vlc-qt-interface.ini")).ok()) else { return vec![] }; let Some(s) = s.split("[RecentsMRL]").nth(1) else { return vec![] };
    let line = |k: &str| s.lines().take_while(|l| !l.starts_with('[')).find_map(|l| l.strip_prefix(k)).unwrap_or("").to_string();
    let l: Vec<String> = line("list=").split(", ").map(|x| pct(x.trim().trim_matches('"'))).collect(); let t: Vec<f64> = line("times=").split(',').map(|x| x.trim().parse().unwrap_or(0.)).collect();
    l.into_iter().zip(t).filter_map(|(p, t)| Some((match p.strip_prefix("file:///") { Some(x) => x.replace('/', "\\"), None => format!("\\\\{}", p.strip_prefix("file://")?.replace('/', "\\")) }, t / 1000.))).collect()
}
pub fn pct(s: &str) -> String { let b = s.as_bytes(); let mut o = vec![]; let mut i = 0; while i < b.len() { if b[i] == b'%' && i + 2 < b.len() { if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) { o.push(x); i += 3; continue } } o.push(b[i]); i += 1 } String::from_utf8_lossy(&o).into_owned() }
fn vlc_import(s: &Store) { let w = s.watch(); for (p, t) in vlc_positions() { let Some(r) = roots::key(s, &p) else { continue }; if t > 30. && !w.contains_key(&r) { if let Some(f) = s.file(&r) { s.set_watch(&r, t, f.secs) } } } }

/// A title as the screens want it: its details, its files, and where you stopped.
pub fn full(t: &Value, files: &[FileRow], w: &HashMap<String, (f64, f64, i64)>) -> Value {
    let id = t["id"].as_str().unwrap_or(""); let mut o = t.clone(); let mine: Vec<&FileRow> = files.iter().filter(|f| f.id.as_deref() == Some(id) && f.state != crate::extras::STATE).collect(); let row = |f: &FileRow| { let p = w.get(&f.path); let len = if f.secs > 0. { f.secs } else { p.map_or(0., |x| x.1) }; json!({"p": f.path, "z": (f.size as f64 / 1e6).round() / 1e3, "q": f.q, "hdr": f.hdr, "len": len, "s": f.season, "e": f.episode, "pos": p.map(|x| x.0), "at": p.map(|x| x.2)}) }; let ex = crate::extras::list(files, id, row); if !ex.is_empty() { o["ex"] = json!(ex) } if mine.is_empty() && crate::soon::on(&mut o, id) { o["soon"] = json!(1); if t["k"] == "show" { roll(&mut o, t["eps"].as_array().map_or(&[], |v| v)); } o["eps"] = json!([]); return o } if mine.is_empty() { o["live"] = json!(1); if let Some(m) = o.as_object_mut() { m.remove("eps"); } return o }
    if art::no_banner(id) { o["nb"] = json!(1) } if art::from_top(id) { o["up"] = json!(1) } o["own"] = json!(1); crate::soon::on(&mut o, id); o["gb"] = json!((mine.iter().map(|f| f.size).sum::<i64>() as f64 / 1e6).round() / 1e3); o["q"] = json!(["4K", "HD", "SD"].iter().find(|q| mine.iter().any(|f| f.q == **q))); if mine.iter().any(|f| f.hdr) { o["hdr"] = json!(1) }
    let f = row;
    if t["k"] == "show" { let all = t["eps"].as_array().cloned().unwrap_or_default(); let mut eps: Vec<Value> = mine.iter().filter(|x| x.episode.is_some()).map(|x| { let mut e = all.iter().find(|e| e["s"].as_u64() == x.season.map(u64::from) && e["e"].as_u64() == x.episode.map(u64::from)).cloned().unwrap_or(json!({"s": x.season, "e": x.episode, "t": if x.ep_title.is_empty() { format!("Episode {}", x.episode.unwrap_or(0)) } else { x.ep_title.clone() }, "d": ""})); e["f"] = f(x); e }).collect(); for x in &mine { let (Some(s), Some(e)) = (x.season, x.episode) else { continue }; for n in media::with(&x.path, s, e) { if let Some(mut y) = all.iter().find(|a| a["s"] == s && a["e"] == n).cloned() { y["f"] = f(x); eps.push(y) } } } /* the copy you were watching comes before a better one */ eps.sort_by_key(|e| (e["s"].as_u64(), e["e"].as_u64(), if e["f"]["pos"].as_f64().unwrap_or(0.) > 0. { -e["f"]["at"].as_i64().unwrap_or(0) } else { 0 }, match e["f"]["q"].as_str() { Some("4K") => 0, Some("HD") => 1, _ => 2 })); eps.dedup_by(|b, a| { let same = (a["s"].as_u64(), a["e"].as_u64()) == (b["s"].as_u64(), b["e"].as_u64()); if same { let x = b["f"].take(); match a["copies"].as_array_mut() { Some(v) => v.push(x), None => a["copies"] = json!([x]) } } same }); roll(&mut o, &all); o["eps"] = json!(eps) }
    else { let mut v: Vec<Value> = mine.iter().map(|x| f(x)).collect(); v.sort_by_key(|x| match x["q"].as_str() { Some("4K") => 0, Some("HD") => 1, _ => 2 }); let l0 = v[0]["len"].as_f64().unwrap_or(0.); if l0 > 0. { o["m"] = json!(((l0 / 60.).round() as i64).max(1)) } o["files"] = json!(v) } o
}
fn roll(o: &mut Value, all: &[Value]) { o["total"] = json!(all.iter().filter(|e| e["s"] != 0).count()); o["known"] = json!(all.iter().map(|e| json!([e["s"], e["e"], e["t"], e["a"]])).collect::<Vec<_>>()) }
pub fn named(rel: &str) -> media::Named { let r = roots::inner(rel); let mut n = media::parse(r); if n.episode.is_some() && n.title.is_empty() { if let Some(m) = roots::name(rel).map(|d| media::parse(&format!("{d}\\{r}"))).filter(|m| !m.title.is_empty()) { n = m } } n }
pub fn one(s: &Store, id: &str) -> Option<Value> { Some(full(&s.title(id)?, &s.files(), &s.watch())) }
/// Files nobody could name for certain.
pub fn look(s: &Store) -> Vec<Value> { s.files().into_iter().filter(|f| f.state == "look" || f.state == "new").map(|f| json!({"w": (f.state == "new") as u8, "p": f.path, "t": f.title, "y": f.year, "s": f.season, "e": f.episode, "min": (f.secs / 60.).round(), "g": f.guesses})).collect() }

pub fn entitle(app: &AppHandle, kind: &str, meta: &Value, rel: &str) -> Option<Value> {
    let st = app.state::<App>(); let s = &st.store; let mut t = net::card(kind, meta); let id = t["id"].as_str().unwrap_or("").to_string(); if id.is_empty() { return None }
    crate::local::dress(s, &id, &mut t); crate::fix::dress(s, &id, &mut t); let old = s.title(&id); if let Some(c) = old.as_ref().and_then(|o| o.get("c")).filter(|c| !c.is_null()) { t["c"] = c.clone(); t["cn"] = old.as_ref().unwrap()["cn"].clone() }
    t["art"] = match old.as_ref().map(|o| o["art"].clone()).filter(|a| !a.is_null() && art::path(&st.art, &id, "poster").exists()) { Some(a) => a, None => { let a = art::make(&st.art, &id); art::picked(&st.art, &id); a } };
    let p = PathBuf::from(s.kv("folder").unwrap_or_default()).join(rel); let made = std::fs::metadata(p).and_then(|m| m.created()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or_else(now); t["add"] = json!(made.max(old.as_ref().and_then(|o| o["add"].as_i64()).unwrap_or(0))); s.put_title(&id, &t); Some(t)
}
pub fn attach(app: &AppHandle, f: &mut FileRow, kind: &str, meta: &Value) {
    let Some(t) = entitle(app, kind, meta, &f.path) else { return }; let st = app.state::<App>(); let s = &st.store; let id = t["id"].as_str().unwrap_or("").to_string();
    if f.id.as_ref() != Some(&id) { s.drop_marks(&f.path) } f.id = Some(id.clone()); f.state = "ok".into(); f.guesses = json!([]); if kind == "show" { if let Some(y) = f.season.filter(|y| *y >= 1900) { /* a daily show is named by day: "2024.03.15" */ let day = format!("{y}-{:02}-{:02}", f.episode.unwrap_or(0) / 100, f.episode.unwrap_or(0) % 100); if let Some(e) = t["eps"].as_array().and_then(|a| a.iter().find(|e| e["a"].as_str().is_some_and(|a| a.starts_with(&day)))) { f.season = e["s"].as_u64().map(|n| n as u32); f.episode = e["e"].as_u64().map(|n| n as u32) } } } s.put_file(f);
    { let k = left_key(&id, f); if let Some(w) = s.kv(&k).and_then(|v| serde_json::from_str::<(f64, f64, i64)>(&v).ok()) { hand_over(s, f, w); s.kv_set(&k, "null") } }
    if kind == "show" { ep_later(app, &id, f.season.unwrap_or(0) as u64, f.episode.unwrap_or(0) as u64); } if let Some(x) = one(s, &id) { let _ = app.emit("title", x); }
}
/// Episode pictures are fetched one by one in the background, so they are there without internet too and nothing waits for them.
fn ep_later(app: &AppHandle, id: &str, s: u64, e: u64) {
    static LINE: Mutex<Vec<(String, u64, u64)>> = Mutex::new(vec![]); static BUSY: AtomicBool = AtomicBool::new(false); LINE.lock().unwrap_or_else(|e| e.into_inner()).push((id.into(), s, e)); if BUSY.swap(true, Ordering::SeqCst) { return }
    let a = app.clone(); std::thread::spawn(move || { loop { let n = { let mut l = LINE.lock().unwrap_or_else(|e| e.into_inner()); if l.is_empty() { BUSY.store(false, Ordering::SeqCst); break } l.remove(0) }; let st = a.state::<App>(); let _ = ep_art(&st.store, &st.art, &n.0, n.1, n.2); } });
}
pub fn ep_art(s: &Store, dir: &Path, id: &str, se: u64, e: u64) -> Option<Vec<u8>> { let p = dir.join(format!("{id}-{se}x{e}.jpg")); if let Ok(b) = std::fs::read(&p) { return Some(b) } if crate::local::still(dir, id, se, e) { return std::fs::read(&p).ok() } let t = s.title(id)?; let u = t["eps"].as_array()?.iter().find(|x| x["s"] == se && x["e"] == e)?["th"].as_str()?.to_string(); if !net::ordinary(&u) { return None } let i = image::load_from_memory(&net::bytes(&u).ok()?).ok()?; let _one = crate::local::STILL.lock().unwrap_or_else(|e| e.into_inner()); if !crate::local::still(dir, id, se, e) { art::jpg(&art::fit(&i, 640, 360, (0.5, 0.4)), &p, 90).ok()?; } std::fs::read(&p).ok() }

pub fn heal(app: &AppHandle, id: &str, k: &str) {
    static LINE: Mutex<Vec<String>> = Mutex::new(vec![]);
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    static BUSY: AtomicBool = AtomicBool::new(false);
    let st = app.state::<App>();
    let flag = if matches!(k, "card" | "amb") { "bg" } else { k };
    if st.store.title(id).is_none_or(|t| t["art"][flag] != 1) || !SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(id.into()) {
        return;
    }
    LINE.lock().unwrap_or_else(|e| e.into_inner()).push(id.into());
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let a = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let st = a.state::<App>();
        loop {
            let v = std::mem::take(&mut *LINE.lock().unwrap_or_else(|e| e.into_inner()));
            if v.is_empty() {
                break;
            }
            pool(&v, 4, |id| {
                let n = art::make(&st.art, id);
                if n["poster"] != 1 {
                    return;
                }
                if let Some(mut t) = st.store.title(id) {
                    t["art"] = n;
                    st.store.put_title(id, &t);
                    if let Some(x) = one(&st.store, id) {
                        let _ = a.emit("title", x);
                    }
                }
            });
        }
        BUSY.store(false, Ordering::SeqCst);
    });
}

pub fn pool<T: Sync>(v: &[T], n: usize, f: impl Fn(&T) + Sync) { let i = AtomicUsize::new(0); std::thread::scope(|s| for _ in 0..n.min(v.len()) { s.spawn(|| while let Some(x) = v.get(i.fetch_add(1, Ordering::Relaxed)) { f(x) }); }) }
/// Before a file's row goes: where it was stopped, for the copy that takes its place, and what was decided about it, for when it comes back.
pub fn remember(s: &Store, f: &FileRow) {
    s.kv_set(&format!("was:{}", f.path), &json!({"size": f.size, "state": f.state, "id": f.id}).to_string()); let Some(id) = &f.id else { return }; let Some(w) = s.watch().get(&f.path).copied().filter(|w| w.0 > 0.) else { return };
    match s.files().iter().find(|x| x.path != f.path && x.id.as_ref() == Some(id) && x.season == f.season && x.episode == f.episode) { Some(x) => hand_over(s, x, w), None => s.kv_set(&left_key(id, f), &json!(w).to_string()) }
}
fn left_key(id: &str, f: &FileRow) -> String { format!("left:{id}:{}:{}", f.season.unwrap_or(0), f.episode.unwrap_or(0)) }
fn hand_over(s: &Store, f: &FileRow, w: (f64, f64, i64)) { if s.watch().get(&f.path).is_none_or(|x| x.0 <= 0.) { s.set_watch_at(&f.path, (if f.secs > 0. { w.0.min(f.secs) } else { w.0 }, if f.secs > 0. { f.secs } else { w.1 }, w.2)) } }
/// The row of a file that has a new name now.
fn renamed(s: &Store, f: &mut FileRow, new: &str, moved: &mut HashSet<String>) {
    let old = std::mem::replace(&mut f.path, new.into()); let (a, b) = (named(&old), named(new));
    if (&a.title, a.year, a.season, a.episode, &a.ep_title) != (&b.title, b.year, b.season, b.episode, &b.ep_title) {
        // renamed to correct it: the new name is clearly another title
        let t = f.id.as_ref().and_then(|i| s.title(i)); let (t, y) = (t.as_ref().and_then(|t| t["t"].as_str()).unwrap_or("").to_string(), t.as_ref().and_then(|t| t["y"].as_i64()).unwrap_or(0));
        let other = !t.is_empty() && (b.year.is_some_and(|n| y > 0 && (n as i64 - y).abs() > 1) && media::alike(&b.title, &t) < 0.9 || b.episode.is_some() && b.title.len() > 3 && media::alike(&b.title, &t) < 0.5 && media::alike(&b.title, &a.title) < 0.5);
        if a.episode.is_some() != b.episode.is_some() || other { if let Some(i) = f.id.take() { moved.insert(i); } if f.state == "ok" { f.state = "new".into() } }
        (f.title, f.year, f.season, f.episode, f.ep_title) = (b.title, b.year, b.season, b.episode, b.ep_title); if f.state == "look" { f.state = "new".into() } if f.state == "new" { f.tries = 0 } s.put_file(f)
    } if let Some(i) = &f.id { moved.insert(i.clone()); }
}
pub struct Hold;
impl Drop for Hold { fn drop(&mut self) { BUSY.store(false, Ordering::SeqCst); } }
pub fn hold() -> Option<Hold> { for _ in 0..300 { if !BUSY.swap(true, Ordering::SeqCst) { return Some(Hold) } std::thread::sleep(Duration::from_millis(100)) } None }
static BUSY: AtomicBool = AtomicBool::new(false); static AGAIN: AtomicBool = AtomicBool::new(false); static WAIT: Mutex<Option<Vec<String>>> = Mutex::new(None); static MORE: Mutex<Option<Vec<(String, i64, bool)>>> = Mutex::new(None);
/// `asked`: the person pressed the button, so files that failed before get another try.
pub fn check(app: &AppHandle, asked: bool) { if BUSY.swap(true, Ordering::SeqCst) { if asked { AGAIN.store(true, Ordering::SeqCst) } return } let a = app.clone(); std::thread::spawn(move || { let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { redo_art(&a, "2"); redo_some(&a, "1"); retone(&a); picked(&a); let r = run(&a, asked); if let Some(w) = WAIT.lock().unwrap_or_else(|e| e.into_inner()).take() { crate::soon::update(&a, w, asked); if let Some(m) = MORE.lock().unwrap_or_else(|e| e.into_inner()).take() { crate::extras::update(&a, m) } } r })); BUSY.store(false, Ordering::SeqCst); let st = a.state::<App>(); let _ = a.emit("scan", json!({"on": false, "msg": match r { Ok(Ok(m)) => m, Ok(Err(e)) => e, Err(_) => "The check stopped early".into() }, "look": look(&st.store)})); if AGAIN.swap(false, Ordering::SeqCst) { check(&a, true) } else { fresh_shows(&a); crate::marks::soon(&a) } }); }
fn run(app: &AppHandle, asked: bool) -> Result<String, String> {
    let mut off = vec![];
    let r = turn(app, asked, &mut off);
    { let st = app.state::<App>(); crate::local::sync(app, &|p| roots::of(&st.store, p).is_some_and(|r| off.contains(&r))); }
    if !asked || off.is_empty() {
        return r;
    }
    let one = off.len() == 1;
    r.map(|m| format!("{m}. {} {} there right now, so nothing in {} changed", off.join(" and "), if one { "isn't" } else { "aren't" }, if one { "it" } else { "them" }))
}
type Seen = Vec<(String, i64, bool)>;
fn visit(s: &Store, all: &[String], off: &mut Vec<String>) -> (Seen, Seen) {
    let found: Vec<Option<(Seen, Seen)>> = std::thread::scope(|t| {
        let h: Vec<_> = all.iter().map(|r| t.spawn(move || {
            let p = Path::new(r);
            std::fs::read_dir(p).ok()?;
            let not: Vec<String> = all.iter().filter(|x| *x != r).map(|x| x.trim_end_matches('\\').to_lowercase()).collect();
            let (mut a, mut b) = (vec![], vec![]);
            walk(p, p, 0, false, &not, &mut a, &mut b);
            Some((a, b))
        })).collect();
        h.into_iter().map(|h| h.join().ok().flatten()).collect()
    });
    let (mut disk, mut more) = (vec![], vec![]);
    for (r, f) in all.iter().zip(found) {
        let Some((a, b)) = f else {
            more.extend(s.files().into_iter().filter(|f| f.state == crate::extras::STATE && roots::of(s, &f.path).as_ref() == Some(r)).map(|f| (f.path, f.size, false)));
            off.push(r.clone());
            continue;
        };
        let key = |x: (String, i64, bool)| (roots::key_in(s, r, &x.0), x.1, x.2);
        disk.extend(a.into_iter().map(key));
        more.extend(b.into_iter().map(key));
    }
    (disk, more)
}
fn turn(app: &AppHandle, asked: bool, off: &mut Vec<String>) -> Result<String, String> {
    let st = app.state::<App>(); let s = &st.store; let root = PathBuf::from(s.kv("folder").unwrap_or_default()); let all = roots::all(s); if all.is_empty() { return Err(String::new()) } let say = |m: &str, d: usize, n: usize| { let _ = app.emit("scan", json!({"on": true, "msg": m, "done": d, "all": n})); };
    let (mut disk, more) = visit(s, &all, off); if off.len() == all.len() { return Err(if all.len() == 1 { "The movie folder isn't there right now. Nothing was removed." } else { "None of your folders are there right now. Nothing was removed." }.into()) } let away = |p: &str| roots::of(s, p).is_some_and(|r| off.contains(&r));
    *MORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(more); let mut known: HashMap<String, FileRow> = s.files().into_iter().filter(|f| f.state != crate::extras::STATE && !away(&f.path)).map(|f| (f.path.clone(), f)).collect(); let mut moved = HashSet::new();
    for d in disk.iter().filter(|d| d.2) { if known.get(&d.0).is_some_and(|k| k.size != d.1) { if let Some(k) = known.remove(&d.0) { remember(s, &k); s.drop_file(&k.path); if let Some(i) = k.id { moved.insert(i); } } } }
    // names that were passed on ("E06" is "E07" now, and "E04" is "E06"): each file is known by its size and takes everything with it
    { let size: HashMap<String, i64> = disk.iter().map(|d| (d.0.clone(), d.1)).collect(); let free = |f: &FileRow| size.get(&f.path) != Some(&f.size);
      let pairs: Vec<(String, String)> = disk.iter().filter(|d| known.get(&d.0).is_none_or(|k| k.size != d.1) && disk.iter().filter(|x| x.1 == d.1).count() == 1).filter_map(|d| { let m: Vec<&FileRow> = known.values().filter(|f| f.size == d.1 && free(f)).collect(); let [f] = m[..] else { return None }; (known.contains_key(&d.0) || size.contains_key(&f.path)).then(|| (f.path.clone(), d.0.clone())) }).collect();
      let mut rows = vec![]; for (i, (old, new)) in pairs.iter().enumerate() { if let Some(f) = known.remove(old) { s.move_file(old, &format!("?{i}")); rows.push((i, old.clone(), new.clone(), f)) } }
      for (_, _, new, _) in &rows { if let Some(k) = known.remove(new) { remember(s, &k); s.drop_file(&k.path); if let Some(i) = k.id { moved.insert(i); } } }
      for (i, old, new, mut f) in rows { s.move_file(&format!("?{i}"), &new); let _ = app.emit("moved", (&old, &new)); renamed(s, &mut f, &new, &mut moved); known.insert(new, f); } }
    { let on: HashSet<&String> = disk.iter().map(|d| &d.0).collect(); for d in &disk { if known.contains_key(&d.0) { continue } let m: Vec<String> = known.values().filter(|f| f.size == d.1 && !on.contains(&f.path)).map(|f| f.path.clone()).collect(); let near = |x: &str| { let (a, b) = (Path::new(x), Path::new(&d.0)); (a.components().rev().zip(b.components().rev()).take_while(|(a, b)| a == b).count(), a.components().count() == b.components().count()) }; let top = m.iter().map(|x| near(x)).max().unwrap_or_default(); let m: Vec<String> = if m.len() > 1 { m.into_iter().filter(|x| top.0 > 0 && near(x) == top).collect() } else { m }; if let [old] = m.as_slice() { s.move_file(old, &d.0); let _ = app.emit("moved", (old, &d.0)); let mut f = known.remove(old).unwrap(); renamed(s, &mut f, &d.0, &mut moved); known.insert(d.0.clone(), f); } } }
    if disk.is_empty() && known.keys().any(|p| roots::of(s, p).is_some()) { return Err("The movie folder looks empty, so nothing was removed.".into()) }
    // files that are still being filled in by a download program do not belong in the library yet
    let all = s.kv("whole").as_deref() != Some("1"); let mut gone: HashSet<String> = HashSet::new();
    { let look_at: Vec<usize> = (0..disk.len()).filter(|&i| !disk[i].2 && (all || known.get(&disk[i].0).is_none_or(|k| k.size != disk[i].1))).collect(); let bad = Mutex::new(vec![]); pool(&look_at, 4, |&i| if !media::whole(&root.join(&disk[i].0)) { bad.lock().unwrap().push(i) }); for i in bad.into_inner().unwrap() { disk[i].2 = true; if let Some(k) = known.remove(&disk[i].0) { remember(s, &k); s.drop_file(&k.path); if let Some(id) = k.id { gone.insert(id); } } } s.kv_set("whole", "1") }
    let wait: Vec<String> = disk.iter().filter(|d| d.2 && !known.contains_key(&d.0)).map(|d| d.0.clone()).collect(); let copying = if asked { wait.len() } else { 0 }; *WAIT.lock().unwrap_or_else(|e| e.into_inner()) = Some(wait); let here: HashSet<&String> = disk.iter().map(|d| &d.0).collect(); let lost = known.keys().filter(|p| !here.contains(p)).count(); for f in known.values().filter(|f| !here.contains(&f.path)) { remember(s, f); s.drop_file(&f.path); if let Some(i) = &f.id { gone.insert(i.clone()); } }
    gone.extend(moved); if !gone.is_empty() { let fs = s.files(); let w = s.watch(); for i in &gone { if let Some(t) = s.title(i) { let _ = app.emit("title", full(&t, &fs, &w)); } } }
    let fresh: Vec<&(String, i64, bool)> = disk.iter().filter(|d| !d.2 && known.get(&d.0).is_none_or(|k| k.size != d.1)).collect(); let done = AtomicUsize::new(0); let n = fresh.len();
    pool(&fresh, 4, |d| { let p = media::probe(&root.join(&d.0)); let x = named(&d.0);
        let mut f = known.get(&d.0).cloned().unwrap_or_else(|| { /* it was here before: hidden stays hidden, and the same title is used again */ let mut f = FileRow::default(); let k = format!("was:{}", d.0); if let Some(v) = s.kv(&k).and_then(|v| serde_json::from_str::<Value>(&v).ok()).filter(|v| v["size"] == d.1) { f.id = v["id"].as_str().filter(|i| s.title(i).is_some()).map(String::from); f.state = match v["state"].as_str() { Some("skip") => "skip".into(), Some("ok") if f.id.is_some() => "ok".into(), _ => String::new() }; s.kv_set(&k, "null") } f }); let same = f.id.is_some(); s.drop_marks(&d.0); f.path = d.0.clone(); f.size = d.1; f.secs = p.secs; if p.secs > 0. && s.watch().get(&d.0).is_some_and(|w| w.0 >= p.secs) { s.set_watch(&d.0, 0., p.secs) } f.title = x.title; f.year = x.year; f.season = x.season; f.episode = x.episode; f.ep_title = x.ep_title; f.hdr = x.hdr; f.q = match p.width { 3000.. => "4K".into(), 1100..=2999 => "HD".into(), 1..=1099 => "SD".into(), _ => x.quality }; if !same && f.state != "skip" { f.state = "new".into(); f.tries = 0 } s.put_file(&f); if let Some(x) = f.id.as_ref().and_then(|i| one(s, i)) { let _ = app.emit("title", x); }
        let i = done.fetch_add(1, Ordering::Relaxed) + 1; if i % 10 == 0 || i == n { say("Reading new files", i, n) } });
    vlc_import(s); crate::local::again(s);
    let mut todo: Vec<FileRow> = s.files().into_iter().filter(|f| f.id.is_none() && (f.state == "new" || asked && f.state == "look") && (asked || f.tries < MAX_TRIES)).collect(); let key = roots::stamp(s); let bulk = asked || s.kv("filled").as_deref() != Some(key.as_str());
    if !bulk { let mut t = HashSet::new(); todo.retain(|f| { let k = if f.episode.is_some() { media::norm(&f.title) } else { f.path.clone() }; t.contains(&k) || t.len() < PER_CHECK && t.insert(k) }) }
    // pictures that could not be fetched before get another chance
    let owned: HashSet<String> = s.files().into_iter().filter_map(|f| f.id).collect(); let bare: Vec<String> = s.titles().iter().filter(|t| t["art"]["poster"].is_null() || t["art"]["again"] == 1).filter_map(|t| t["id"].as_str().map(str::to_string)).filter(|i| owned.contains(i)).collect();
    if !bare.is_empty() && net::online() { pool(&bare, 4, |i| { let a = art::make(&st.art, i); if a["poster"] == 1 { if let Some(mut t) = s.title(i) { t["art"] = a; s.put_title(i, &t); if let Some(x) = one(s, i) { let _ = app.emit("title", x); } } } }) }
    if todo.is_empty() { s.kv_set("filled", &key); kin_soon(app); return Ok(if copying > 0 { wait_note(copying) } else if lost == 0 { "Everything is up to date".into() } else { format!("{lost} {} no longer in the folder", if lost == 1 { "file is" } else { "files are" }) }) }
    let waiting = s.files().iter().filter(|f| f.state == "new").count(); if !net::online() { if waiting == 0 { return Ok("Nothing new. The files that need a look can be tried again when the internet is back.".into()) } if net::off() { return Ok(format!("{waiting} new. The internet is turned off in Settings, so {} can't be named yet", if waiting == 1 { "it" } else { "they" })) } return Ok(format!("{waiting} new. Names and pictures will come when the internet is back.")) }
    // one lookup per show, however many episodes there are
    let mut shows: HashMap<String, Vec<FileRow>> = HashMap::new(); let mut jobs: Vec<Mutex<Vec<FileRow>>> = vec![]; for f in todo { if f.episode.is_some() { shows.entry(format!("{}{}", media::norm(&f.title), f.year.unwrap_or(0))).or_default().push(f) } else { jobs.push(Mutex::new(vec![f])) } } jobs.extend(shows.into_values().map(Mutex::new));
    let near = (s.setting("near") != json!(0)).then(|| crate::local::Look::new(s, &s.files()));
    let added: Mutex<Vec<(String, String, usize)>> = Mutex::new(vec![]); let (done, ok, total) = (AtomicUsize::new(0), AtomicUsize::new(0), jobs.len()); say("Finding names and pictures", 0, total);
    pool(&jobs, 6, |j| { if roots::stamp(s) != key { return } let mut v = j.lock().unwrap(); let kind = if v[0].episode.is_some() { "show" } else { "movie" }; let nm = |f: &FileRow| media::Named { title: f.title.clone(), year: f.year, season: f.season, episode: f.episode, ep_title: f.ep_title.clone(), ..Default::default() };
        v.sort_by_key(|f| (f.season == Some(0) || f.episode == Some(0), f.season, f.episode)); /* a new episode joins the show its other episodes belong to, also when that was chosen by hand */ let kin = if kind == "show" { s.files().into_iter().find(|x| x.episode.is_some() && x.id.is_some() && media::norm(&x.title) == media::norm(&v[0].title) && (x.year == v[0].year || x.year.is_none() || v[0].year.is_none())).and_then(|x| x.id) } else { None }; let hint = near.as_ref().filter(|_| kin.is_none()).and_then(|l| crate::local::hint(l, &v, kind)); let mut r = match kin { Some(i) => net::meta(kind, &i).map(Found::Sure), None => match hint.as_ref().and_then(|h| h.find(kind)) { Some(m) => Ok(Found::Sure(m)), None => net::identify(&hint.filter(|h| !h.title.is_empty()).map_or_else(|| nm(&v[0]), |h| media::Named { title: h.title, year: h.year.or(v[0].year), ..nm(&v[0]) }), v[0].secs) } }; if let Ok(Found::Maybe(_)) = r { let own = named(&v[0].path); if kind == "movie" && media::norm(&own.title) != media::norm(&v[0].title) { if let Ok(Found::Sure(m)) = net::identify(&own, v[0].secs) { r = Ok(Found::Sure(m)) } } }
        v.retain(|f| s.file(&f.path).is_some_and(|x| x.id.is_none() && x.state == f.state)); if v.is_empty() { say("Finding names and pictures", done.fetch_add(1, Ordering::Relaxed) + 1, total); return }
        match r {
            Ok(Found::Sure(m)) => { ok.fetch_add(1, Ordering::Relaxed); for f in v.iter_mut() { attach(app, f, kind, &m) } let n = v.len(); let t = m["name"].as_str().unwrap_or("").to_string(); added.lock().unwrap().push((m["id"].as_str().or(m["imdb_id"].as_str()).unwrap_or("").to_string(), t, if kind == "show" { n } else { 0 })) }
            Ok(Found::Maybe(g)) => { let g: Vec<Value> = g.iter().take(5).map(|m| { let c = net::card(kind, m); json!({"id": c["id"], "t": c["t"], "y": c["y"], "m": c["m"]}) }).collect(); for f in v.iter_mut() { f.tries += 1; f.state = "look".into(); f.guesses = json!(g); s.put_file(f) } }
            Err(_) => { let there = net::online(); /* an internet that is gone is not the file's fault */ for f in v.iter_mut() { if there { f.tries += 1 } if f.tries >= MAX_TRIES { f.state = "look".into() } s.put_file(f) } }
        } say("Finding names and pictures", done.fetch_add(1, Ordering::Relaxed) + 1, total) });
    // a second copy with an odd name joins the title it matches
    let has: HashSet<String> = s.files().into_iter().filter_map(|f| f.id).collect(); let nums = |x: &str| media::norm(x).chars().filter(|c| c.is_ascii_digit()).collect::<String>(); let own: Vec<Value> = s.titles().into_iter().filter(|t| t["k"] == "movie" && has.contains(t["id"].as_str().unwrap_or(""))).collect(); for mut f in s.files().into_iter().filter(|f| f.state == "look" && f.episode.is_none()) { if let Some(t) = own.iter().find(|t| media::alike(&f.title, t["t"].as_str().unwrap_or("")) > 0.9 && nums(&f.title) == nums(t["t"].as_str().unwrap_or("")) && f.year.is_none_or(|y| t["y"].as_i64().is_none_or(|x| (x - y as i64).abs() <= 1)) && t["m"].as_f64().is_some_and(|m| (m - f.secs / 60.).abs() < 12.)) { let i = t["id"].as_str().unwrap().to_string(); f.id = Some(i.clone()); f.state = "ok".into(); f.guesses = json!([]); s.put_file(&f); if let Some(x) = one(s, &i) { let _ = app.emit("title", x); } } }
    if !s.files().iter().any(|f| f.state == "new") { s.kv_set("filled", &key) } vlc_import(s); kin_soon(app); let l = s.files().iter().filter(|f| f.state == "look").count();
    let mut a: Vec<(String, String, usize)> = vec![]; /* files of one show with two kinds of names were looked up separately */ for x in added.into_inner().unwrap() { match a.iter_mut().find(|y| y.0 == x.0) { Some(y) => y.2 += x.2, None => a.push(x) } } let a: Vec<(String, String)> = a.into_iter().map(|(i, t, n)| (i, match n { 0 => t, 1 => format!("1 episode of {t}"), n => format!("{n} episodes of {t}") })).collect(); if let [(id, _)] = &a[..] { let _ = app.emit("added", id); }
    let left = s.files().iter().filter(|f| f.state == "new").count(); if left > 0 && !net::online() { return Ok(if net::off() { format!("{left} new. The internet is turned off in Settings, so {} can't be named yet", if left == 1 { "it" } else { "they" }) } else { format!("{left} new. Names and pictures will come when the internet is back.") }) }
    let mut m = match a.len() { 0 if lost > 0 => format!("{lost} {} no longer in the folder", if lost == 1 { "file is" } else { "files are" }), 0 => "Nothing new was added".to_string(), 1..=2 => format!("Added {}", a.iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join(" and ")), n => format!("Added {n} titles") };
    if l > 0 { m += &format!(". {l} {} a look", if l == 1 { "file needs" } else { "files need" }) } if copying > 0 { m += ". "; m += &wait_note(copying) } Ok(m)
}
fn wait_note(n: usize) -> String { if n == 1 { "1 file is still downloading. It can be played when it is finished".into() } else { format!("{n} files are still downloading. They can be played when they are finished") } }
/// Collections are looked up by themselves, so nothing waits for them. When the source is busy this waits as long
/// as it was told to, then tries again.
fn kin_soon(app: &AppHandle) {
    static KIN: AtomicBool = AtomicBool::new(false);
    if KIN.swap(true, Ordering::SeqCst) { return }
    let a = app.clone();
    std::thread::spawn(move || {
        for _ in 0..4 {
            let w = net::wiki_wait();
            if w > 0 { std::thread::sleep(Duration::from_secs(w as u64 + 1)); }
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| kin(&a)));
            a.state::<App>().store.kv_set("wiki_after", &net::WIKI_AFTER.load(Ordering::SeqCst).to_string());
            if matches!(r, Ok(Ok(true))) { break }
        }
        KIN.store(false, Ordering::SeqCst);
    });
}
/// Collections, and the films in them you do not have yet. Asked once per new title.
fn kin(app: &AppHandle) -> Result<bool, String> {
    let st = app.state::<App>(); let s = &st.store; let owned: HashSet<String> = s.files().into_iter().filter_map(|f| f.id).collect(); let ts = s.titles(); let ask: Vec<String> = ts.iter().filter(|t| t["k"] == "movie" && t.get("c").is_none() && owned.contains(t["id"].as_str().unwrap_or(""))).filter_map(|t| t["id"].as_str().map(str::to_string)).collect(); if ask.is_empty() { return Ok(true) }
    let Ok((c, m)) = net::collections(&ask) else { return Ok(false) }; let mut names: HashMap<String, String> = HashMap::new(); let mut found: Vec<(String, Value)> = vec![]; let failed = AtomicBool::new(false); for i in &ask { if let Some(mut t) = s.title(i) { match c.get(i) { Some((a, b)) => { names.insert(a.clone(), b.clone()); t["c"] = json!(a); t["cn"] = json!(b) } None => t["c"] = Value::Null } if t["c"].is_null() { s.put_title(i, &t) } else { found.push((i.clone(), t)) } } }
    let have: HashSet<String> = ts.iter().filter_map(|t| t["id"].as_str().map(str::to_string)).collect(); let need: Vec<(String, String)> = m.into_iter().filter(|x| !have.contains(&x.1)).collect(); let n = AtomicUsize::new(0);
    pool(&need, 6, |(c, i)| { let x = net::meta("movie", i); if x.as_ref().is_err_and(|e| e != "404" && e != "not found") { failed.store(true, Ordering::SeqCst) } if let Ok(x) = x { let mut t = net::card("movie", &x); if t["y"].as_i64().unwrap_or(0) > 0 && t["m"].as_i64().unwrap_or(99) >= 55 && !skipped(t["t"].as_str().unwrap_or(""), None) && art::live(&st.art, i, "poster").is_some() { t["c"] = json!(c); t["cn"] = json!(names.get(c)); if !art::reviewed(i) { t["art"] = json!({"new": 1}) } match s.title(i) { None => s.put_title(i, &t), Some(mut o) => { o["c"] = t["c"].clone(); o["cn"] = t["cn"].clone(); s.put_title(i, &o) } } } } if n.fetch_add(1, Ordering::Relaxed) % 25 == 24 { let _ = app.emit("reload", ()); } });
    let bad = failed.load(Ordering::SeqCst) && !net::online(); if !bad { for (i, t) in &found { s.put_title(i, t) } } let _ = app.emit("reload", ()); Ok(!bad)
}

/// The built-in posters, for the titles you have.
fn picked(app: &AppHandle) {
    let st = app.state::<App>(); let s = &st.store;
    for t in s.titles() { let Some(id) = t["id"].as_str() else { continue }; if !art::picked(&st.art, id) { continue } let mut t = t.clone(); t["art"]["poster"] = json!(1); t["art"]["v"] = json!(now()); s.put_title(id, &t); if let Some(x) = one(s, id) { let _ = app.emit("title", x); } }
}
/// Coming episodes and their dates change, so each show you have is looked up again once a day.
fn fresh_shows(app: &AppHandle) {
    let st = app.state::<App>(); let s = &st.store; let day = (now() / 86400).to_string(); let ids: HashSet<String> = s.files().into_iter().filter(|f| f.episode.is_some()).filter_map(|f| f.id).collect();
    for id in ids {
        let k = format!("show:{id}"); if s.kv(&k).as_deref() == Some(day.as_str()) { continue } let Ok(m) = net::meta("show", &id) else { continue }; let mut c = net::card("show", &m); crate::local::dress(s, &id, &mut c); s.kv_set(&k, &day);
        if c["eps"].as_array().is_none_or(|e| e.is_empty()) { continue } if let Some(mut t) = s.title(&id) { if t["eps"] != c["eps"] { t["eps"] = c["eps"].clone(); t["seasons"] = c["seasons"].clone(); s.put_title(&id, &t); if let Some(x) = one(s, &id) { let _ = app.emit("title", x); } } }
    }
}
/// Looks at every saved title picture once more with the newer rule for dark letters. Needs no internet.
fn retone(app: &AppHandle) {
    let st = app.state::<App>(); let s = &st.store; if s.kv("tone").as_deref() == Some("2") { return }
    for t in s.titles() {
        let Some(id) = t["id"].as_str() else { continue }; if t["art"]["logo"] != 1 { continue } let Some(n) = art::tone_of(&st.art, id) else { continue };
        let was = if t["art"]["dark"] == 1 { 1 } else if t["art"]["dim"] == 1 { 2 } else { 0 }; if was == n { continue }
        let mut t = t.clone(); if let Some(a) = t["art"].as_object_mut() { a.remove("dark"); a.remove("dim"); if n > 0 { a.insert(if n == 1 { "dark" } else { "dim" }.into(), json!(1)); } }
        s.put_title(id, &t); if let Some(x) = one(s, id) { let _ = app.emit("title", x); }
    }
    s.kv_set("tone", "2");
}
/// New backgrounds for the titles that got a better one. Without internet it waits for the next check.
fn redo_some(app: &AppHandle, version: &str) {
    let st = app.state::<App>(); let s = &st.store; if s.kv("bg_round").as_deref() == Some(version) { return }
    let own: HashSet<String> = s.files().into_iter().filter_map(|f| f.id).collect(); let ids: Vec<String> = art::redone().into_iter().filter(|i| own.contains(i) || s.title(i).is_some_and(|t| t["art"]["bg"] == 1)).collect(); let left = AtomicUsize::new(ids.len());
    if !ids.is_empty() && !net::online() { return }
    pool(&ids, 6, |id| { let a = art::make(&st.art, id); if a["poster"] != 1 || a["bg"] != 1 { return } let Some(mut t) = s.title(id) else { return }; t["art"] = a; s.put_title(id, &t); left.fetch_sub(1, Ordering::Relaxed); if let Some(x) = one(s, id) { let _ = app.emit("title", x); } });
    if left.load(Ordering::Relaxed) == 0 { s.kv_set("bg_round", version) }
}
/// Makes every owned title's pictures again. Used once after an update that improves them.
pub fn redo_art(app: &AppHandle, version: &str) {
    let st = app.state::<App>(); let s = &st.store; if s.kv("art_version").as_deref() == Some(version) { return }
    let own: HashSet<String> = s.files().into_iter().filter_map(|f| f.id).collect(); let ids: Vec<String> = own.into_iter().collect(); if ids.is_empty() { s.kv_set("art_version", version); return }
    if !net::online() { return } let n = AtomicUsize::new(0);
    pool(&ids, 6, |id| { let a = art::make(&st.art, id); if a["poster"] == 1 { if let Some(mut t) = s.title(id) { t["art"] = a; s.put_title(id, &t); } } let d = n.fetch_add(1, Ordering::Relaxed) + 1; if d % 5 == 0 || d == ids.len() { let _ = app.emit("scan", json!({"on": d < ids.len(), "msg": "Improving pictures", "done": d, "all": ids.len()})); } });
    s.kv_set("art_version", version); let _ = app.emit("reload", ());
}

#[cfg(test)]
mod tests {
    use super::sample;

    #[test]
    fn knows_a_sample() {
        for x in ["sample.mkv", "sample-heat.1995.mkv", "heat.1995.1080p-sample.mkv", "heat.1995.sample.mkv", "heat.sample.1080p.mkv", "heat (1995) sample.mp4", "heat [sample].mkv"] {
            assert!(sample(x), "{x}");
        }
        for x in ["sampler (2014).mkv", "sample ride (2019).mkv", "the free sample (2012).mkv", "samples of life.mkv", "heat (1995).mkv"] {
            assert!(!sample(x), "{x}");
        }
    }
}
