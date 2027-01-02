use crate::{art, media::norm, net, people::names, scan, store::Store, zip, App};
use image::{DynamicImage, ImageReader, Limits};
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        LazyLock, Mutex,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

const KEY: &str = "fixinfo";
const KINDS: [&str; 3] = ["poster", "banner", "logo"];
const MADE: [&str; 5] = ["poster", "bg", "card", "amb", "logo"];
static READ: Mutex<Vec<(String, Value)>> = Mutex::new(vec![]);
static WEB: LazyLock<ureq::Agent> = LazyLock::new(|| ureq::Agent::config_builder().https_only(true).max_redirects(5).timeout_global(Some(Duration::from_secs(60))).user_agent("ABA/0.1 (movie library)").build().into());

fn kept(s: &Store) -> BTreeMap<String, Value> {
    s.kv(KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

pub fn dress(s: &Store, id: &str, t: &mut Value) {
    if let Some(x) = kept(s).get(id).and_then(|x| x["set"].as_object()) {
        for (k, v) in x {
            t[k] = v.clone()
        }
    }
}

fn ext(k: &str) -> &'static str {
    if k == "logo" {
        "png"
    } else {
        "jpg"
    }
}
fn mine(dir: &Path, id: &str, k: &str) -> PathBuf {
    dir.join("own").join(format!("{id}-{k}.{}", ext(k)))
}
fn fresh(dir: &Path, id: &str, k: &str) -> PathBuf {
    dir.join("own").join("new").join(format!("{id}-{k}.{}", ext(k)))
}
fn before(dir: &Path, id: &str, k: &str) -> PathBuf {
    dir.join("own").join("old").join(format!("{id}-{k}.{}", ext(k)))
}
pub fn own(dir: &Path, id: &str, k: &str) -> Option<Vec<u8>> {
    std::fs::read(mine(dir, id, if k == "bg" { "banner" } else { k })).ok()
}
pub fn seen(dir: &Path, n: &str) -> Option<Vec<u8>> {
    let ok = n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') && !n.contains("..");
    ok.then(|| std::fs::read(dir.join("own").join("new").join(n)).ok()).flatten()
}

pub fn file_no(path: &str) -> String {
    let h = path.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("file-{:08x}", h as u32)
}

fn values(s: &str) -> Vec<Value> {
    let (mut out, mut i) = (vec![], 0);
    while let Some(n) = s.get(i..).and_then(|r| r.find(['{', '['])) {
        i += n;
        let mut it = serde_json::Deserializer::from_str(&s[i..]).into_iter::<Value>();
        match it.next() {
            Some(Ok(v)) => {
                i += it.byte_offset();
                out.push(v)
            }
            _ => i += 1,
        }
    }
    out
}
fn titles(v: Vec<Value>) -> Vec<Value> {
    let mut out = vec![];
    for x in v {
        match x {
            Value::Array(a) => out.extend(titles(a)),
            Value::Object(ref o) if o.get("titles").is_some_and(Value::is_array) => out.extend(titles(x["titles"].as_array().cloned().unwrap_or_default())),
            Value::Object(ref o) if o.contains_key("id") || o.contains_key("imdb_id") || o.contains_key("title") => out.push(x),
            _ => {}
        }
    }
    out.truncate(500);
    out
}

fn imdb(v: &Value) -> Option<&str> {
    v.as_str().filter(|i| i.len() > 6 && i.len() < 14 && i.starts_with("tt") && i[2..].bytes().all(|b| b.is_ascii_digit()))
}
fn first<'a>(x: &'a Value, k: &[&str]) -> &'a Value {
    k.iter().map(|k| &x[*k]).find(|v| !v.is_null()).unwrap_or(&Value::Null)
}
fn facts(x: &Value, kind: &str) -> Map<String, Value> {
    let mut o = Map::new();
    if let Some(d) = first(x, &["plot", "description", "overview"]).as_str().map(|d| d.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|d| (20..=1500).contains(&d.chars().count()) && !d.contains(['<', '>']) && !d.contains("://")) {
        o.insert("d".into(), json!(d));
    }
    for (k, from, n) in [("dir", &["directors", "director"][..], 4), ("cast", &["actors", "cast", "stars"][..], 6), ("ct", &["countries", "country"][..], 3), ("g", &["genres", "genre"][..], 3)] {
        let a: Vec<String> = names(first(x, from), n).into_iter().filter(|s| !s.contains(['<', '>', '/', '{'])).collect();
        if !a.is_empty() {
            o.insert(k.into(), json!(a));
        }
    }
    if kind == "show" {
        o.remove("dir");
    }
    let num = |k: &[&str]| first(x, k).as_u64().or_else(|| first(x, k).as_str().and_then(|s| s.trim().split(' ').next()?.parse().ok()));
    if let Some(y) = num(&["year"]).filter(|y| (1888..2100).contains(y)) {
        o.insert("y".into(), json!(y));
    }
    o
}

fn safe(u: &str) -> bool {
    let Some(r) = u.strip_prefix("https://") else { return false };
    let host = r.split(['/', '?', '#']).next().unwrap_or("").to_lowercase();
    let last = host.rsplit('.').next().unwrap_or("");
    host.contains('.') && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') && last.len() > 1 && last.bytes().all(|b| b.is_ascii_alphabetic()) && !["local", "localhost", "lan", "internal", "home", "corp", "arpa"].contains(&last)
}
fn load(u: &str) -> Result<Vec<u8>, String> {
    if net::off() {
        return Err("the internet is turned off in Settings".into());
    }
    if let Some(d) = std::env::var_os("ABA_TEST").and(std::env::var_os("ABA_WEB")) {
        return std::fs::read(Path::new(&d).join(u.rsplit('/').next().unwrap_or(""))).map_err(|_| "its address doesn't work".into());
    }
    let mut r = WEB.get(u).call().map_err(|e| match e {
        ureq::Error::StatusCode(404 | 410) => "its address doesn't work".to_string(),
        ureq::Error::StatusCode(c) => format!("the website refused it ({c})"),
        _ => "the website did not answer".into(),
    })?;
    if r.headers().get("content-type").and_then(|h| h.to_str().ok()).is_some_and(|t| t.contains("text/html")) {
        return Err("its address is a web page, not a picture".into());
    }
    let mut b = vec![];
    r.body_mut().as_reader().take((40 << 20) + 1).read_to_end(&mut b).map_err(|_| "it arrived damaged".to_string())?;
    if b.len() > 40 << 20 {
        return Err("it is bigger than 40 MB".into());
    }
    Ok(b)
}
fn open(b: &[u8]) -> Result<DynamicImage, String> {
    let mut r = ImageReader::new(Cursor::new(b)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut l = Limits::default();
    l.max_image_width = Some(14000);
    l.max_image_height = Some(14000);
    l.max_alloc = Some(900 << 20);
    r.limits(l);
    r.decode().map_err(|_| "it isn't a picture that can be opened (JPG, PNG or WebP)".into())
}
fn by_ai(b: &[u8]) -> bool {
    ["trainedAlgorithmicMedia", "Midjourney", "Stable Diffusion", "DALL-E", "DALL\u{b7}E", "Adobe Firefly", "ComfyUI", "sd-metadata", "gpt-image"].iter().any(|w| b.windows(w.len()).any(|x| x == w.as_bytes()))
}
fn busy(i: &DynamicImage) -> f64 {
    let g = art::fit(i, 160, 90, (0.5, 0.3)).to_luma8();
    let (mut s, mut n) = (0u32, 0u32);
    for y in 24..84 {
        for x in 4..70 {
            let p = g.get_pixel(x, y)[0];
            s += p.abs_diff(g.get_pixel(x + 1, y)[0]) as u32 + p.abs_diff(g.get_pixel(x, y + 1)[0]) as u32;
            n += 1;
        }
    }
    s as f64 / n as f64
}
fn check(k: &str, b: &[u8]) -> Result<(DynamicImage, Option<&'static str>), String> {
    if by_ai(b) {
        return Err("the file says an AI made it".into());
    }
    let i = open(b)?;
    let (w, h) = (i.width(), i.height());
    let r = w as f64 / h.max(1) as f64;
    match k {
        "poster" if !(0.58..=0.78).contains(&r) => Err(format!("it is {w} x {h}, and a poster is 2 wide and 3 high")),
        "poster" if w < 500 || h < 740 => Err(format!("it is only {w} x {h}, too small to be sharp")),
        "banner" if !(1.45..=2.45).contains(&r) => Err(format!("it is {w} x {h}, and a banner is 16 wide and 9 high")),
        "banner" if w < 1280 => Err(format!("it is only {w} x {h}, too small to be sharp")),
        "logo" if w < 250 => Err(format!("it is only {w} x {h}, too small to be sharp")),
        "logo" => {
            let p = i.to_rgba8();
            let clear = p.pixels().filter(|p| p[3] < 40).count() as f64 / (w as f64 * h as f64);
            if clear < 0.2 {
                return Err("its background isn't see-through".into());
            }
            Ok((i, None))
        }
        "banner" if busy(&i) > 36. => Ok((i, Some("A lot is going on at the left, so the text may be hard to read."))),
        _ => Ok((i, None)),
    }
}
fn stage(dir: &Path, id: &str, k: &str, i: &DynamicImage) -> Result<(), String> {
    let p = fresh(dir, id, k);
    let (w, h) = match k {
        "poster" => (1000, 1700),
        "banner" => (2560, 1800),
        _ => (1000, 1000),
    };
    let i = if i.width() > w || i.height() > h { i.resize(w, h, image::imageops::FilterType::Lanczos3) } else { i.clone() };
    if k == "logo" {
        i.to_rgba8().save(&p).map_err(|e| e.to_string())
    } else {
        art::jpg(&i, &p, 93)
    }
}

fn base(n: &str) -> String {
    n.rsplit(['/', '\\']).next().unwrap_or(n).to_lowercase()
}
fn read(app: &AppHandle, name: &str, b: &[u8]) -> Result<Value, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let packed = b.starts_with(b"PK");
    let found = if packed {
        let mut t = zip::read(b, |n| [".json", ".txt", ".md"].iter().any(|e| n.to_lowercase().ends_with(e)) && !n.contains("__MACOSX"));
        t.sort_by_key(|x| !x.0.to_lowercase().ends_with(".json"));
        t.iter().map(|x| titles(values(&String::from_utf8_lossy(&x.1)))).find(|t| !t.is_empty()).unwrap_or_default()
    } else {
        titles(values(&String::from_utf8_lossy(b)))
    };
    if found.is_empty() {
        return Err(if packed {
            "There is no aba.json with titles in that file. Ask the AI to put it in".into()
        } else if name.is_empty() {
            "There is no answer in that text. Copy the whole code block the AI wrote".into()
        } else {
            "That isn't an answer ABA can read. It should be aba.zip or aba.json".to_string()
        });
    }
    let st = app.state::<App>();
    let (s, dir) = (&st.store, &st.art);
    for d in ["own/new", "own/old"] {
        std::fs::create_dir_all(dir.join(d)).map_err(|e| e.to_string())?;
    }
    let files = s.files();
    let have: Vec<Value> = s.titles().into_iter().filter(|t| files.iter().any(|f| f.id.as_deref() == t["id"].as_str() && f.id.is_some())).collect();
    let mut jobs: Vec<(String, Value, Value, Option<String>)> = vec![];
    let mut lost = 0;
    for x in found {
        let id = first(&x, &["id", "imdb_id"]).as_str().unwrap_or("").to_string();
        if let Some(f) = files.iter().find(|f| f.state != "ok" && file_no(&f.path) == id) {
            match imdb(&x["imdb_id"]) {
                Some(i) => jobs.push((i.into(), x.clone(), json!({"id": i, "t": first(&x, &["title", "name"]), "y": x["year"], "k": if f.episode.is_some() { "show" } else { "movie" }}), Some(f.path.clone()))),
                None => lost += 1,
            }
            continue;
        }
        let t = have.iter().find(|t| t["id"] == id.as_str()).or_else(|| {
            let n = norm(x["title"].as_str()?);
            let y = x["year"].as_i64();
            have.iter().find(|t| norm(t["t"].as_str().unwrap_or("")) == n && y.is_none_or(|y| (y - t["y"].as_i64().unwrap_or(0)).abs() <= 1))
        });
        match t {
            Some(t) => jobs.push((t["id"].as_str().unwrap_or("").into(), x.clone(), t.clone(), None)),
            None => lost += 1,
        }
    }
    let mut once = std::collections::HashSet::new();
    jobs.retain(|j| once.insert(j.0.clone()));
    let n = AtomicUsize::new(0);
    let out: Mutex<Vec<(usize, String, Value, Value)>> = Mutex::new(vec![]);
    let list: Vec<(usize, &(String, Value, Value, Option<String>))> = jobs.iter().enumerate().collect();
    scan::pool(&list, 4, |(at, (id, x, t, file))| {
        let mut pics = Map::new();
        for k in KINDS {
            let v = first(x, match k {
                "banner" => &["banner", "background", "backdrop"],
                "logo" => &["logo", "title_art"],
                _ => &["poster"],
            });
            let Some(src) = v.as_str().or(v["url"].as_str()).or(v["file"].as_str()).map(str::trim).filter(|s| !s.is_empty()) else { continue };
            let _ = std::fs::remove_file(fresh(dir, id, k));
            let r = if src.contains("://") {
                if safe(src) {
                    load(src)
                } else {
                    Err("its address isn't an ordinary https address".into())
                }
            } else if packed {
                let want = base(src);
                zip::read(b, |n| base(n) == want).into_iter().next().map(|x| x.1).ok_or_else(|| "it isn't in the file".into())
            } else {
                Err("it isn't in the file".into())
            };
            let r = r.and_then(|b| check(k, &b)).and_then(|(i, say)| stage(dir, id, k, &i).map(|_| json!({"w": i.width(), "h": i.height(), "say": say})));
            pics.insert(k.into(), r.unwrap_or_else(|e| json!({"bad": e})));
        }
        let mut set = facts(x, t["k"].as_str().unwrap_or("movie"));
        set.retain(|k, v| &t[k] != v);
        let was: Map<String, Value> = set.keys().map(|k| (k.clone(), t[k].clone())).collect();
        let show = json!({"id": id, "t": t["t"], "y": t["y"], "k": t["k"], "file": file, "set": set, "was": was, "pics": pics});
        out.lock().unwrap().push((*at, id.clone(), json!({"set": set, "was": was}), show));
        let _ = app.emit("fix", json!([n.fetch_add(1, Ordering::Relaxed) + 1, list.len()]));
    });
    let mut out = out.into_inner().unwrap();
    out.sort_by_key(|x| x.0);
    *READ.lock().unwrap_or_else(|e| e.into_inner()) = out.iter().map(|x| (x.1.clone(), x.2.clone())).collect();
    Ok(json!({"lost": lost, "got": out.into_iter().map(|x| x.3).collect::<Vec<_>>()}))
}

#[tauri::command(async)]
pub fn fix_file(app: AppHandle) -> Result<Option<Value>, String> {
    let Some(p) = rfd::FileDialog::new().add_filter("The AI's file", &["zip", "json", "txt", "md"]).pick_file() else { return Ok(None) };
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 900 << 20) {
        return Err("That file is too big".into());
    }
    let b = std::fs::read(&p).map_err(|_| "That file couldn't be opened".to_string())?;
    read(&app, &p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), &b).map(Some)
}
#[tauri::command(async)]
pub fn fix_drop(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<Value, String> {
    match request.body() {
        tauri::ipc::InvokeBody::Raw(b) => read(&app, "file", b),
        _ => Err("That file couldn't be read".into()),
    }
}
#[tauri::command(async)]
pub fn fix_text(app: AppHandle, text: String) -> Result<Value, String> {
    read(&app, "", text.as_bytes())
}
#[tauri::command(async)]
pub fn fix_copy(text: String) {
    if std::env::var_os("ABA_TEST").is_some() {
        let _ = std::fs::write(crate::data_dir().join("clip.txt"), text);
    } else {
        crate::ai::set_clip(&text)
    }
}
#[tauri::command(async)]
pub fn fix_files(app: AppHandle) -> Vec<Value> {
    app.state::<App>().store.files().into_iter().filter(|f| f.state == "look" || f.state == "new").map(|f| json!({"id": file_no(&f.path), "p": f.path, "show": f.episode.is_some(), "min": (f.secs / 60.).round()})).collect()
}

fn send(app: &AppHandle, id: &str) {
    if let Some(x) = scan::one(&app.state::<App>().store, id) {
        let _ = app.emit("title", x);
    }
}
#[tauri::command(async)]
pub fn fix_use(app: AppHandle, ids: Vec<String>) -> usize {
    let st = app.state::<App>();
    let (s, dir) = (&st.store, &st.art);
    let got = std::mem::take(&mut *READ.lock().unwrap_or_else(|e| e.into_inner()));
    let mut keep = kept(s);
    let mut n = 0;
    for (id, x) in got.iter().filter(|x| ids.contains(&x.0)) {
        let Some(mut t) = s.title(id) else { continue };
        let e = keep.entry(id.clone()).or_insert_with(|| json!({"set": {}, "was": {}, "art": t["art"].clone(), "pics": []}));
        for (k, v) in x["set"].as_object().into_iter().flatten() {
            if e["was"].get(k).is_none() {
                e["was"][k] = t[k].clone()
            }
            e["set"][k] = v.clone();
            t[k] = v.clone();
        }
        let new: Vec<&str> = KINDS.into_iter().filter(|k| fresh(dir, id, k).is_file()).collect();
        if !new.is_empty() {
            if e["pics"].as_array().is_some_and(|a| a.is_empty()) {
                for k in MADE {
                    let _ = std::fs::copy(art::path(dir, id, k), before(dir, id, k));
                }
            }
            let mut a = t["art"].clone();
            if !a.is_object() {
                a = json!({})
            }
            for k in &new {
                let _ = std::fs::rename(fresh(dir, id, k), mine(dir, id, k));
                if !e["pics"].as_array().is_some_and(|a| a.iter().any(|x| x == k)) {
                    e["pics"].as_array_mut().unwrap().push(json!(k))
                }
                if let Some(i) = std::fs::read(mine(dir, id, k)).ok().and_then(|b| open(&b).ok()) {
                    art::replace(dir, id, if *k == "banner" { "bg" } else { k }, &i, &mut a)
                }
            }
            let _ = std::fs::remove_file(art::path(&dir.join("live"), id, "wall"));
            t["art"] = a;
        }
        s.put_title(id, &t);
        send(&app, id);
        n += 1;
    }
    s.kv_set(KEY, &json!(keep).to_string());
    n
}
#[tauri::command(async)]
pub fn fix_undo(app: AppHandle, ids: Vec<String>) -> usize {
    let st = app.state::<App>();
    let (s, dir) = (&st.store, &st.art);
    let mut keep = kept(s);
    let mut n = 0;
    for id in &ids {
        let Some(e) = keep.remove(id) else { continue };
        let Some(mut t) = s.title(id) else { continue };
        for (k, v) in e["was"].as_object().into_iter().flatten() {
            t[k] = v.clone()
        }
        if e["pics"].as_array().is_some_and(|a| !a.is_empty()) {
            for k in KINDS {
                let _ = std::fs::remove_file(mine(dir, id, k));
            }
            for k in MADE {
                let (old, now) = (before(dir, id, k), art::path(dir, id, k));
                if old.is_file() {
                    let _ = std::fs::rename(old, now);
                } else {
                    let _ = std::fs::remove_file(now);
                }
            }
            let _ = std::fs::remove_file(art::path(&dir.join("live"), id, "wall"));
            t["art"] = e["art"].clone();
            if t["art"].is_object() {
                t["art"]["v"] = json!(crate::store::now())
            }
        }
        s.put_title(id, &t);
        send(&app, id);
        n += 1;
    }
    s.kv_set(KEY, &json!(keep).to_string());
    n
}
#[tauri::command(async)]
pub fn fix_list(app: AppHandle) -> Vec<String> {
    kept(&app.state::<App>().store).into_keys().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_the_answer() {
        let t = titles(values("Here you go!\n```json\n{\"aba\":1,\"titles\":[{\"id\":\"tt0133093\",\"year\":1999}]}\n```\nand part two [not json] {\"titles\": [{\"id\":\"tt1375666\"}]} {broken"));
        assert_eq!(t.iter().filter_map(|x| x["id"].as_str()).collect::<Vec<_>>(), ["tt0133093", "tt1375666"]);
        assert!(titles(values("Sorry, I can't do that. {\"a\": 1} []")).is_empty());
    }
    #[test]
    fn only_real_addresses() {
        for u in ["https://image.tmdb.org/t/p/original/a.jpg", "https://assets.fanart.tv/x.png?y=1"] {
            assert!(safe(u), "{u}")
        }
        for u in ["http://image.tmdb.org/a.jpg", "https://localhost/a.jpg", "https://127.0.0.1/a.jpg", "https://192.168.1.1/a.jpg", "https://router.local/a.jpg", "https://a@b.com/x.jpg", "https://b.com:8080/x.jpg", "file:///c:/x.jpg", "https://[::1]/a.jpg", "https://nas/a.jpg"] {
            assert!(!safe(u), "{u}")
        }
    }
    #[test]
    fn cleans_facts() {
        let f = facts(&json!({"plot": "A hacker learns that his world is not real.", "directors": "Lana Wachowski, Lilly Wachowski", "actors": ["Keanu Reeves", "<b>x</b>"], "year": "1999", "genres": ["Action"], "country": null}), "movie");
        assert_eq!((f["dir"].as_array().unwrap().len(), f["cast"].as_array().unwrap().len(), f["y"].as_u64(), f.contains_key("ct")), (2, 1, Some(1999), false));
        assert!(facts(&json!({"plot": "See https://x.com for everything about it", "director": ["A B"]}), "show").is_empty());
    }
    fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut b = vec![];
        DynamicImage::ImageRgba8(image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(f(x, y)))).write_to(&mut Cursor::new(&mut b), image::ImageFormat::Png).unwrap();
        b
    }
    #[test]
    fn checks_pictures() {
        let plain = |w, h| png(w, h, |x, _| [(x % 200) as u8 / 8, 40, 60, 255]);
        assert!(check("poster", &plain(600, 900)).is_ok());
        assert!(check("poster", &plain(900, 600)).unwrap_err().contains("2 wide"));
        assert!(check("poster", &plain(300, 450)).unwrap_err().contains("too small"));
        assert!(check("banner", &plain(1280, 720)).unwrap().1.is_none());
        assert!(check("banner", &png(1280, 720, |x, y| if (x / 16 + y / 16) % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] })).unwrap().1.is_some());
        assert!(check("banner", &plain(1000, 562)).is_err());
        assert!(check("logo", &plain(500, 200)).unwrap_err().contains("see-through"));
        assert!(check("logo", &png(500, 200, |x, _| if x % 100 < 50 { [255; 4] } else { [0; 4] })).is_ok());
        let mut ai = plain(600, 900);
        ai.extend_from_slice(b"<x>trainedAlgorithmicMedia</x>");
        assert!(check("poster", &ai).unwrap_err().contains("AI"));
        assert!(check("poster", b"<html>no</html>").is_err());
    }
    #[test]
    fn same_number_for_the_same_file() {
        assert_eq!(file_no("a\\b.mkv"), file_no("a\\b.mkv"));
        assert!(file_no("a") != file_no("b") && file_no("a").len() == 13);
    }
}
