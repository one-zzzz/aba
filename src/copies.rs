//! A safety copy of everything Afterglow knows (lists, ticks, places, settings), made once a day. The last seven are kept.
use rusqlite::{Connection, OpenFlags}; use serde_json::{json, Value}; use std::path::{Path, PathBuf}; use windows_sys::Win32::System::SystemInformation::GetLocalTime;
const KEEP: usize = 7; const BEFORE: &str = "before going back";
fn today() -> String { let t = unsafe { let mut t = std::mem::zeroed(); GetLocalTime(&mut t); t }; format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay) }
fn is_day(n: &str) -> bool { n.len() == 10 && n.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() }) }
/// The days there is a copy of, newest first.
fn days(dir: &Path) -> Vec<String> { let mut v: Vec<String> = std::fs::read_dir(dir).map(|r| r.flatten().filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".db")).filter(|n| is_day(n)).map(String::from)).collect()).unwrap_or_default(); v.sort(); v.reverse(); v }
pub fn daily(s: &crate::store::Store, dir: &Path) { make(s, dir, &today(), false) }
fn make(s: &crate::store::Store, dir: &Path, name: &str, again: bool) {
    let to = dir.join(format!("{name}.db")); if to.exists() && !again || s.files().is_empty() { return } let _ = std::fs::create_dir_all(dir); let part = dir.join("part.tmp"); let _ = std::fs::remove_file(&part);
    if s.copy_to(&part).is_ok() && std::fs::rename(&part, &to).is_ok() { for d in days(dir).into_iter().skip(KEEP) { let _ = std::fs::remove_file(dir.join(format!("{d}.db"))); } } else { let _ = std::fs::remove_file(&part); }
}
fn read(p: PathBuf) -> Option<(serde_json::Map<String, Value>, Value)> {
    let c = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?; let mut q = c.prepare("SELECT k,v FROM kv WHERE k LIKE 'ag3.%'").ok()?; let kv = q.query_map([], |r| Ok((r.get::<_, String>(0)?, json!(r.get::<_, String>(1)?)))).ok()?.flatten().collect();
    let mut q = c.prepare("SELECT path,secs,total,at FROM watch").ok()?; let w: serde_json::Map<String, Value> = q.query_map([], |r| Ok((r.get::<_, String>(0)?, json!([r.get::<_, f64>(1)?, r.get::<_, f64>(2)?, r.get::<_, i64>(3)?])))).ok()?.flatten().collect(); Some((kv, json!(w)))
}
/// Each copy with how many titles were watched and how many lists there were, to tell them apart.
pub fn list(dir: &Path) -> Vec<Value> { let n = |kv: &serde_json::Map<String, Value>, k: &str| kv.get(k).and_then(|v| v.as_str()).and_then(|v| serde_json::from_str::<Value>(v).ok()).and_then(|v| v.as_array().map(Vec::len)).unwrap_or(0); std::iter::once(BEFORE.to_string()).filter(|b| dir.join(format!("{b}.db")).exists()).chain(days(dir)).filter_map(|d| { let (kv, _) = read(dir.join(format!("{d}.db")))?; Some(json!({"d": d, "seen": n(&kv, "ag3.seen"), "lists": n(&kv, "ag3.lists")})) }).collect() }
/// What a copy holds, in the same shape as the file "Save a copy" makes. Today's state is kept first, so going back can be undone.
pub fn take(s: &crate::store::Store, dir: &Path, day: &str) -> Option<Value> { if !is_day(day) && day != BEFORE { return None } let (kv, w) = read(dir.join(format!("{day}.db")))?;
    // trying one copy after another keeps the state from before the first one
    let trying = std::fs::metadata(dir.join(format!("{BEFORE}.db"))).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_secs() < 3600); make(s, dir, BEFORE, !trying); Some(json!({"format": "afterglow.backup", "kv": kv, "places": w})) }
#[cfg(test)] mod tests {
    #[test] fn only_days() { assert!(super::is_day("2026-12-28")); assert!(!super::is_day("part")); assert!(!super::is_day("../../../x")); assert!(super::is_day(&super::today())); }
    #[test] fn keeps_seven() {
        let d = std::env::temp_dir().join(format!("ag-copies-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); let s = crate::store::Store::open(&d.join("x.db")).unwrap();
        s.kv_set("ag3.seen", "[\"a\",\"b\"]"); super::daily(&s, &d.join("c")); assert!(super::days(&d.join("c")).is_empty(), "nothing to keep without a library");
        s.put_file(&crate::store::FileRow { path: "a.mp4".into(), ..Default::default() }); for n in 1..=9 { super::make(&s, &d.join("c"), &format!("2026-01-0{n}"), false) } let l = super::list(&d.join("c")); assert_eq!(l.len(), 7); assert_eq!(l[0]["d"], "2026-01-09"); assert_eq!(l[0]["seen"], 2);
        let t = super::take(&s, &d.join("c"), "2026-01-05").unwrap(); assert_eq!(t["kv"]["ag3.seen"], "[\"a\",\"b\"]"); assert!(super::take(&s, &d.join("c"), "..").is_none()); assert_eq!(super::list(&d.join("c"))[0]["d"], super::BEFORE); drop(s); let _ = std::fs::remove_dir_all(&d);
    }
}
