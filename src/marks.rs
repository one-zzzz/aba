//! Where the theme song and the ending are. First from chapter names inside the file, then from two free databases
//! (TheIntroDB and IntroDB). Times are saved, so they also work without internet. Nothing is ever guessed.
use serde_json::{json, Value}; use std::{fs::File, io::Read, path::Path, sync::atomic::{AtomicBool, Ordering}, time::Duration}; use tauri::{AppHandle, Manager};
use crate::{media::vint, net, store::{now, FileRow}, App};

/// Chapter starts and names of an mkv file, in seconds. The file is only read.
fn chapters(p: &Path) -> Vec<(f64, String)> {
    let mut b = vec![]; let Ok(f) = File::open(p) else { return vec![] }; if f.take(8 << 20).read_to_end(&mut b).is_err() || b.get(..4) != Some(&[0x1A, 0x45, 0xDF, 0xA3]) { return vec![] }
    let (mut at, mut out) = (None, vec![]); walk(&b, &mut at, &mut out); out
}
fn walk(b: &[u8], at: &mut Option<f64>, out: &mut Vec<(f64, String)>) {
    let mut o = 0;
    while o < b.len() {
        let Some((id, a)) = vint(&b[o..], true) else { return }; let Some((z, c)) = vint(&b[o + a..], false) else { return };
        let s = o + a + c; let e = s.saturating_add(z.min(1 << 40) as usize).min(b.len()); if s > b.len() { return } let d = &b[s..e];
        match id {
            0x18538067 | 0x1043A770 | 0x45B9 | 0xB6 | 0x80 => walk(d, at, out),
            0x91 => *at = Some(d.iter().fold(0u64, |a, x| a << 8 | *x as u64) as f64 / 1e9),
            0x85 => if let Some(t) = at.take() { out.push((t, String::from_utf8_lossy(d).trim().to_string())) },
            0x1F43B675 => return, // the film itself starts here
            _ => {}
        }
        if e <= o { return } o = e;
    }
}
fn from_file(c: &[(f64, String)], len: f64) -> Value {
    let is = |n: &str, w: &[&str]| { let l = n.to_lowercase(); /* "ED 2" and "Opening 1" count, "Ed finds the map" and "Opening the vault" are scenes */ w.iter().any(|x| l.strip_prefix(*x).is_some_and(|r| r.chars().all(|c| !c.is_alphabetic()))) }; let mut o = json!({});
    let end = |i: usize| c.get(i + 1).map(|x| x.0).unwrap_or(len);
    if let Some(i) = c.iter().position(|x| is(&x.1, &["intro", "opening", "op", "theme", "title sequence", "main title", "main titles", "opening credits", "opening titles"])) { let e = end(i); if e - c[i].0 >= 5. && e - c[i].0 <= 240. { o["intro"] = json!([c[i].0, e]) } }
    if let Some(i) = c.iter().rposition(|x| is(&x.1, &["credits", "end credits", "ending", "outro", "ed", "end titles", "closing credits"])) { if len <= 0. || c[i].0 > len * 0.5 { o["credits"] = json!([c[i].0, end(i)]) } } o
}
fn online(id: &str, f: &FileRow) -> Result<Value, String> {
    let ep = match (f.season, f.episode) { (Some(s), Some(e)) => format!("&season={s}&episode={e}"), _ => String::new() }; let mut o = json!({}); let mut answered = false;
    let ok = |a: f64, b: f64| b > a && (f.secs <= 0. || b <= f.secs + 30.);
    match net::get(&format!("https://api.theintrodb.org/v4/media?imdb_id={id}{ep}{}", if f.secs > 0. { format!("&duration_ms={}", (f.secs * 1000.) as i64) } else { String::new() })) {
        Ok(v) => { answered = true; let g = |k: &str| { let x = &v[k][0]; if x.is_null() { return None } Some((x["start_ms"].as_f64().unwrap_or(0.) / 1000., x["end_ms"].as_f64().map(|n| n / 1000.))) };
            if let Some((a, Some(b))) = g("intro") { if ok(a, b) && b - a <= 240. { o["intro"] = json!([a, b]) } } if let Some((a, b)) = g("credits") { let b = b.unwrap_or(f.secs.max(a + 1.)); if a > f.secs * 0.5 && (f.secs <= 0. || a < f.secs - 3.) { o["credits"] = json!([a, b]) } } }
        Err(e) if e == "404" => answered = true, Err(_) => {}
    }
    if !ep.is_empty() && (o["intro"].is_null() || o["credits"].is_null()) { match net::get(&format!("https://api.introdb.app/segments?imdb_id={id}{ep}")) {
        Ok(v) => { answered = true; let g = |k: &str| Some((v[k]["start_sec"].as_f64()?, v[k]["end_sec"].as_f64()?)); if o["intro"].is_null() { if let Some((a, b)) = g("intro") { if ok(a, b) && b - a <= 240. { o["intro"] = json!([a, b]) } } } if o["credits"].is_null() { if let Some((a, b)) = g("outro") { if a > f.secs * 0.5 && (f.secs <= 0. || a < f.secs - 3.) { o["credits"] = json!([a, b.min(f.secs.max(a + 1.))]) } } } }
        Err(e) if e == "404" => answered = true, Err(_) => {} } }
    if answered { Ok(o) } else { Err("no answer".into()) }
}
fn real(mut v: Value) -> Value {
    if v["intro"][0].as_f64().zip(v["intro"][1].as_f64()).is_some_and(|(a, b)| a < 1. && b < 20.) {
        v["intro"] = Value::Null;
    }
    v
}
/// The times for one file. Saved ones are used; an empty answer is asked again after a week.
pub fn get(app: &AppHandle, rel: &str) -> Value {
    real(all(app, rel))
}
fn all(app: &AppHandle, rel: &str) -> Value {
    let st = app.state::<App>(); let s = &st.store;
    if let Some((v, at)) = s.marks(rel) { if v["intro"].is_array() || v["credits"].is_array() || now() - at < 7 * 86400 { return v } }
    let Some(f) = s.file(rel) else { return json!({}) }; let p = Path::new(&s.kv("folder").unwrap_or_default()).join(rel); let mut o = from_file(&chapters(&p), f.secs);
    if o["intro"].is_null() || o["credits"].is_null() { if let Some(id) = &f.id { match online(id, &f) { Ok(v) => for k in ["intro", "credits"] { if o[k].is_null() && v[k].is_array() { o[k] = v[k].clone() } }, /* half an answer is not written down, so it is asked again */ Err(_) => return o } } }
    s.set_marks(rel, &o); o
}
/// Fetches the times of everything new ahead of playing, shows first, slowly and once.
pub fn soon(app: &AppHandle) {
    static ON: AtomicBool = AtomicBool::new(false); if ON.swap(true, Ordering::SeqCst) { return } let a = app.clone();
    std::thread::spawn(move || { let st = a.state::<App>(); let mut v: Vec<FileRow> = st.store.files().into_iter().filter(|f| f.id.is_some() && f.state != crate::extras::STATE && st.store.marks(&f.path).is_none()).collect(); v.sort_by_key(|f| f.episode.is_none());
        if !v.is_empty() && net::online() { let mut empty = 0; for f in v { let had = st.store.marks(&f.path).is_some(); get(&a, &f.path); if !had && st.store.marks(&f.path).is_none() { empty += 1; if empty > 5 { break } } else { empty = 0 } std::thread::sleep(Duration::from_millis(700)); } } ON.store(false, Ordering::SeqCst); crate::player::theme::keep(&a) });
}
#[cfg(test)] mod tests { use super::*;
    #[test] fn chapter_names() { let c = |v: &[(f64, &str)]| v.iter().map(|x| (x.0, x.1.to_string())).collect::<Vec<_>>();
        let o = from_file(&c(&[(0., "Scene 0"), (102., "Intro"), (138., "Scene 1"), (1351., "Credits")]), 1386.); assert_eq!(o, json!({"intro": [102., 138.], "credits": [1351., 1386.]}));
        assert_eq!(from_file(&c(&[(540., "Chapter 1"), (1080., "Chapter 2")]), 3689.), json!({})); assert_eq!(from_file(&c(&[(2400., "Opening the Vault"), (2560., "x"), (3000., "Ed Finds the Map")]), 5400.), json!({})); }
}
