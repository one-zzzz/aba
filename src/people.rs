use crate::{art, net, scan, store::Store, App};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

pub fn names(v: &Value, n: usize) -> Vec<String> {
    let split = |s: &str| s.split(',').map(str::to_string).collect::<Vec<_>>();
    let all = match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Value::String(s) => split(s),
        _ => vec![],
    };
    let mut out: Vec<String> = vec![];
    for x in all {
        let x = x.split_whitespace().collect::<Vec<_>>().join(" ");
        if (2..=60).contains(&x.chars().count()) && !["n/a", "none", "unknown", "various"].contains(&x.to_lowercase().as_str()) && !out.contains(&x) {
            out.push(x)
        }
    }
    out.truncate(n);
    out
}

pub fn facts(x: &Value, t: &mut Value) {
    t["dir"] = json!(names(&x["director"], 4));
    t["cast"] = json!(names(&x["cast"], 6));
    t["ct"] = json!(names(&x["country"], 3));
    t["pp"] = json!(1);
}

pub fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn file(dir: &Path, name: &str) -> PathBuf {
    dir.join("who").join(format!("{}.jpg", hex(name)))
}

pub fn photo(dir: &Path, n: &str) -> Option<Vec<u8>> {
    let n = n.strip_suffix(".jpg")?;
    if n.len() > 240 || !n.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    std::fs::read(dir.join("who").join(format!("{n}.jpg"))).ok()
}

fn owned(s: &Store) -> Vec<Value> {
    let own: HashSet<String> = s.files().into_iter().filter_map(|f| f.id).collect();
    s.titles().into_iter().filter(|t| t["id"].as_str().is_some_and(|i| own.contains(i))).collect()
}

fn quiet(app: &AppHandle) {
    while app.state::<App>().player.on.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_secs(5))
    }
}

fn fill(app: &AppHandle) {
    let st = app.state::<App>();
    let todo: Vec<(String, String)> = owned(&st.store).iter().filter(|t| t["pp"].is_null()).filter_map(|t| Some((t["id"].as_str()?.to_string(), t["k"].as_str()?.to_string()))).collect();
    if todo.is_empty() || !net::online() {
        return;
    }
    scan::pool(&todo, 3, |(id, k)| {
        quiet(app);
        let x = match net::meta(k, id) {
            Ok(x) => x,
            Err(e) if e == "404" || e == "not found" => json!({}),
            Err(_) => return,
        };
        if let Some(mut t) = st.store.title(id) {
            facts(&x, &mut t);
            crate::local::dress(&st.store, id, &mut t);
            crate::fix::dress(&st.store, id, &mut t);
            st.store.put_title(id, &t);
        }
    });
    let _ = app.emit("reload", ());
}

fn photos(app: &AppHandle) -> bool {
    let st = app.state::<App>();
    let mut known: BTreeMap<String, u8> = st.store.kv("faces").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut need: Vec<(String, Vec<String>)> = vec![];
    for t in owned(&st.store) {
        let d: Vec<String> = names(&t["dir"], 4).into_iter().filter(|n| !known.contains_key(n)).collect();
        if let (false, Some(i)) = (d.is_empty(), t["id"].as_str().filter(|i| i.starts_with("tt"))) {
            need.push((i.into(), d))
        }
    }
    need.truncate(150);
    if need.is_empty() || !net::online() {
        return true;
    }
    let Ok(found) = net::directors(&need.iter().map(|x| x.0.clone()).collect::<Vec<_>>()) else { return false };
    let _ = std::fs::create_dir_all(st.art.join("who"));
    let all: HashSet<String> = need.into_iter().flat_map(|x| x.1).collect();
    let mut new = 0;
    for n in all {
        quiet(app);
        let u = found.iter().find(|(l, _)| crate::media::norm(l) == crate::media::norm(&n)).map(|x| x.1.clone()).unwrap_or_default();
        if u.is_empty() {
            known.insert(n, 0);
            continue;
        }
        match net::wiki(&format!("{}?width=500", u.replace("http://", "https://"))) {
            Ok(b) => {
                let ok = image::load_from_memory(&b).is_ok_and(|i| art::jpg(&art::fit(&i, 360, 360, (0.5, 0.15)), &file(&st.art, &n), 88).is_ok());
                known.insert(n, ok as u8);
                new += ok as u32;
            }
            Err(e) if e.parse::<u16>().is_ok_and(|c| c == 404 || c == 400) => {
                known.insert(n, 0);
            }
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(350));
    }
    st.store.kv_set("faces", &json!(known).to_string());
    if new > 0 {
        let _ = app.emit("faces", new);
    }
    true
}

pub fn follow(app: &AppHandle) {
    std::thread::sleep(Duration::from_secs(if std::env::var_os("ABA_TEST").is_some() { 4 } else { 15 }));
    loop {
        quiet(app);
        fill(app);
        let done = photos(app);
        std::thread::sleep(Duration::from_secs(if done { 180 } else { (net::wiki_wait() as u64 + 3).clamp(20, 3600) }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_names() {
        assert_eq!(names(&json!(["Lana Wachowski", " Lilly  Wachowski ", "Lana Wachowski", "N/A", ""]), 4), ["Lana Wachowski", "Lilly Wachowski"]);
        assert_eq!(names(&json!("United Kingdom, United States"), 3), ["United Kingdom", "United States"]);
        assert!(names(&Value::Null, 3).is_empty() && names(&json!(5), 3).is_empty());
        let mut t = json!({"id": "tt1"});
        facts(&json!({"director": ["A B"], "cast": ["C D", "E F"], "country": "France"}), &mut t);
        assert_eq!((t["dir"][0].as_str(), t["cast"][1].as_str(), t["ct"][0].as_str(), t["pp"].as_i64()), (Some("A B"), Some("E F"), Some("France"), Some(1)));
    }
    #[test]
    fn photo_names_are_safe() {
        assert_eq!(hex("Zoë"), "5a6fc3ab");
        assert!(photo(Path::new("."), "../x.jpg").is_none() && photo(Path::new("."), "zz.jpg").is_none());
    }
}
