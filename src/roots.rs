use crate::{scan, store::Store, App};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::RwLock,
};
use tauri::{AppHandle, Manager};

static MORE: RwLock<Vec<String>> = RwLock::new(vec![]);

pub fn load(s: &Store) {
    let v: Vec<String> = s.kv("folders").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    *MORE.write().unwrap_or_else(|e| e.into_inner()) = v;
}

fn more() -> Vec<String> {
    MORE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn put(s: &Store, v: Vec<String>) {
    s.kv_set("folders", &json!(v).to_string());
    *MORE.write().unwrap_or_else(|e| e.into_inner()) = v;
}

fn main(s: &Store) -> String {
    s.kv("folder").unwrap_or_default()
}

fn head(r: &str) -> String {
    format!("{}\\", r.trim_end_matches('\\'))
}

fn full(p: &str) -> bool {
    p.starts_with("\\\\") || p.as_bytes().get(1) == Some(&b':')
}

fn under<'a>(p: &'a str, r: &str) -> Option<&'a str> {
    let h = head(r);
    p.get(..h.len()).filter(|x| **x == h || x.to_lowercase() == h.to_lowercase()).map(|_| &p[h.len()..])
}

fn longest<'a>(p: &str, v: &'a [String]) -> Option<&'a String> {
    v.iter().filter(|r| !r.is_empty() && under(p, r).is_some()).max_by_key(|r| r.len())
}

pub fn all(s: &Store) -> Vec<String> {
    std::iter::once(main(s)).filter(|m| !m.is_empty()).chain(more()).collect()
}

pub fn stamp(s: &Store) -> String {
    all(s).join("|")
}

pub fn inner(p: &str) -> &str {
    if !full(p) {
        return p;
    }
    let g = MORE.read().unwrap_or_else(|e| e.into_inner());
    longest(p, &g).and_then(|r| under(p, r)).unwrap_or_else(|| p.split_once(":\\").map_or(p, |x| x.1))
}

pub fn name(p: &str) -> Option<String> {
    let g = MORE.read().unwrap_or_else(|e| e.into_inner());
    let r = longest(p, &g).filter(|_| full(p))?;
    Path::new(r).file_name().map(|n| n.to_string_lossy().into_owned())
}

pub fn of(s: &Store, p: &str) -> Option<String> {
    if full(p) { longest(p, &more()).cloned() } else { Some(main(s)).filter(|m| !m.is_empty()) }
}

pub fn any(s: &Store) -> bool {
    all(s).iter().any(|r| Path::new(r).is_dir())
}

pub fn prefix(p: &str) -> String {
    p[..p.len() - inner(p).len()].to_string()
}

pub fn key_in(s: &Store, r: &str, rel: &str) -> String {
    if r == main(s) { rel.to_string() } else { format!("{}{rel}", head(r)) }
}

pub fn key(s: &Store, p: &str) -> Option<String> {
    let v = all(s);
    let r = longest(p, &v)?;
    Some(key_in(s, r, under(p, r)?))
}

pub fn edge(v: &[String], d: &Path) -> bool {
    v.iter().any(|r| Path::new(&head(r).to_lowercase()).starts_with(d.to_string_lossy().to_lowercase()))
}

pub fn home(v: &[String], p: &Path) -> Option<PathBuf> {
    longest(&p.to_string_lossy(), v).map(PathBuf::from)
}

pub fn stop(root: &Path, p: &Path) -> bool {
    let x = root.join(p);
    edge(&more(), &x) || !root.as_os_str().is_empty() && edge(&[root.to_string_lossy().into_owned()], &x)
}

pub fn testing_only(s: &Store) -> bool {
    std::env::var_os("ABA_TEST").is_some() && !all(s).iter().all(|r| Path::new(r).starts_with(std::env::temp_dir()))
}

fn neat(p: &str) -> String {
    let t = p.trim().replace('/', "\\");
    let t = t.trim_end_matches('\\');
    if t.len() == 2 && t.ends_with(':') { format!("{t}\\") } else { t.to_string() }
}

fn taken(v: &[String], p: &str) -> Option<String> {
    let h = head(p);
    v.iter().filter(|r| under(&h, r).is_some()).map(|r| if head(r).to_lowercase() == h.to_lowercase() { format!("{p} is already in the list") } else { format!("{p} is inside {r}, so it is already included") }).next()
}

fn ask(title: &str, many: bool) -> Vec<String> {
    let d = rfd::FileDialog::new().set_title(title);
    let v = if many { d.pick_folders().unwrap_or_default() } else { d.pick_folder().into_iter().collect() };
    v.into_iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

#[tauri::command(async)]
pub fn folders(app: AppHandle) -> Value {
    let st = app.state::<App>();
    let s = &st.store;
    let f = s.files();
    let v = all(s);
    let on: Vec<bool> = std::thread::scope(|t| {
        let h: Vec<_> = v.iter().map(|r| t.spawn(move || Path::new(r).is_dir())).collect();
        h.into_iter().map(|h| h.join().unwrap_or(false)).collect()
    });
    json!(v.iter().zip(on).map(|(r, on)| {
        let n = f.iter().filter(|f| f.state != "skip" && f.state != crate::extras::STATE && of(s, &f.path).as_ref() == Some(r)).count();
        json!({"p": r, "n": n, "on": on})
    }).collect::<Vec<_>>())
}

#[tauri::command(async)]
pub fn folder_add(app: AppHandle, paths: Option<Vec<String>>) -> Result<Value, String> {
    let st = app.state::<App>();
    let s = &st.store;
    let picked = paths.unwrap_or_else(|| ask("Choose one or more folders with movies or shows", true));
    if picked.is_empty() {
        return Ok(Value::Null);
    }
    let (mut new, mut no) = (vec![], None);
    for p in picked.iter().map(|p| neat(p)) {
        if !Path::new(&p).is_dir() {
            no = Some(format!("{p} isn't there"));
        } else if let Some(e) = taken(&all(s), &p) {
            no = Some(e);
        } else {
            if all(s).is_empty() {
                s.kv_set("folder", &p);
            } else {
                let mut v = more();
                v.push(p.clone());
                put(s, v);
            }
            new.push(p);
        }
    }
    if new.is_empty() {
        return Err(no.unwrap_or_default());
    }
    scan::check(&app, true);
    Ok(json!({"new": new, "all": all(s)}))
}

fn keep(s: &Store, r: &str) {
    if r != main(s) {
        return;
    }
    for f in s.files().iter().filter(|f| !full(&f.path) && matches!(f.state.as_str(), "ok" | "skip")) {
        s.kv_set(&format!("was:{}{}", head(r), f.path), &json!({"size": f.size, "state": f.state, "id": f.id}).to_string());
    }
}

#[tauri::command(async)]
pub fn folder_drop(app: AppHandle, path: String) -> Result<Value, String> {
    let st = app.state::<App>();
    let s = &st.store;
    let v = all(s);
    if !v.contains(&path) {
        return Err("That folder isn't in the list any more".into());
    }
    if v.len() < 2 {
        return Err("This is your only folder. Add another one first".into());
    }
    if st.player.on.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Close the player first".into());
    }
    keep(s, &path);
    if path == main(s) {
        s.kv_set("folder", "");
    } else {
        put(s, more().into_iter().filter(|r| *r != path).collect());
    }
    scan::check(&app, true);
    Ok(json!({"all": all(s)}))
}

#[tauri::command(async)]
pub fn pick_folder(app: AppHandle, path: Option<String>) -> Option<Value> {
    let p = neat(&path.or_else(|| ask("Choose your movie folder", false).pop())?);
    let st = app.state::<App>();
    let s = &st.store;
    let v = all(s);
    if v.len() > 1 {
        return folder_add(app.clone(), Some(vec![p])).ok();
    }
    if v.first() != Some(&p) {
        s.kv_set("folder", &p);
        put(s, vec![]);
    }
    scan::check(&app, true);
    Some(json!({"all": all(s)}))
}

pub fn space(s: &Store) -> Option<Value> {
    let mut seen: Vec<(String, Value)> = vec![];
    for r in all(s) {
        let d = match r.strip_prefix("\\\\") {
            Some(x) => x.split('\\').take(2).collect::<Vec<_>>().join("\\"),
            None => r.get(..2)?.to_uppercase(),
        };
        if seen.iter().all(|x| x.0 != d) {
            if let Some(v) = crate::open::disk(&r) {
                seen.push((d, v));
            }
        }
    }
    let sum = |k: &str| seen.iter().filter_map(|x| x.1[k].as_f64()).sum::<f64>();
    (!seen.is_empty()).then(|| json!({"free": sum("free"), "all": sum("all"), "on": seen.iter().map(|x| json!([x.0, x.1["free"]])).collect::<Vec<_>>()}))
}

pub fn for_movies(s: &Store) -> PathBuf {
    let f = s.files();
    let n = |r: &String| f.iter().filter(|f| f.state == "ok" && f.episode.is_none() && of(s, &f.path).as_ref() == Some(r)).count();
    let v: Vec<String> = all(s).into_iter().filter(|r| Path::new(r).is_dir()).collect();
    v.iter().rev().max_by_key(|r| n(r)).map(PathBuf::from).unwrap_or_default()
}

#[cfg(test)]
pub fn lock() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(n: &str) -> (Store, PathBuf) {
        let d = std::env::temp_dir().join(format!("aba-roots-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        (Store::open(&d.join("x.db")).unwrap(), d)
    }

    #[test]
    fn finds_the_folder_of_a_file() {
        let _l = lock();
        let (s, d) = store("find");
        s.kv_set("folder", r"M:\films");
        put(&s, vec![r"D:\".into(), r"D:\TV Shows".into(), r"\\nas\films".into()]);
        assert_eq!(of(&s, r"Heat (1995)\Heat.mkv").as_deref(), Some(r"M:\films"));
        assert_eq!(of(&s, r"D:\TV Shows\Dark\S01E01.mkv").as_deref(), Some(r"D:\TV Shows"));
        assert_eq!(of(&s, r"D:\Loose.mkv").as_deref(), Some(r"D:\"));
        assert_eq!(of(&s, r"F:\Loose.mkv"), None);
        assert_eq!(inner(r"D:\TV Shows\Dark\S01E01.mkv"), r"Dark\S01E01.mkv");
        assert_eq!(inner(r"\\nas\films\A\b.mkv"), r"A\b.mkv");
        assert_eq!(inner(r"D:\Loose.mkv"), "Loose.mkv");
        assert_eq!(inner(r"Heat (1995)\Heat.mkv"), r"Heat (1995)\Heat.mkv");
        assert_eq!(prefix(r"D:\TV Shows\Dark\S01E01.mkv"), r"D:\TV Shows\");
        assert_eq!(prefix(r"Dark\S01E01.mkv"), "");
        assert_eq!(key(&s, r"m:\FILMS\A\b.mkv").as_deref(), Some(r"A\b.mkv"));
        assert_eq!(key(&s, r"d:\tv shows\A\b.mkv").as_deref(), Some(r"D:\TV Shows\A\b.mkv"));
        assert_eq!(key(&s, r"M:\films2\b.mkv"), None);
        assert_eq!(name(r"D:\TV Shows\S01E01.mkv").as_deref(), Some("TV Shows"));
        let v = all(&s);
        assert!(edge(&v, Path::new(r"D:\")) && edge(&v, Path::new(r"d:\tv shows")) && edge(&v, Path::new(r"M:\")) && !edge(&v, Path::new(r"D:\TV Shows\Dark")));
        put(&s, vec![]);
        drop(s);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn refuses_the_same_folder_twice() {
        let v = vec![r"M:\films".to_string()];
        assert!(taken(&v, r"m:\Films").unwrap().contains("already in the list"));
        assert!(taken(&v, r"M:\films\Kids").unwrap().contains("already included"));
        assert!(taken(&v, r"M:\films2").is_none() && taken(&v, r"M:\").is_none());
        assert_eq!((neat(r"D:\"), neat(r"D:\TV\"), neat("D:/TV/Mine")), (r"D:\".into(), r"D:\TV".into(), r"D:\TV\Mine".into()));
    }
}
