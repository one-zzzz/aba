use crate::{art, media, net, roots, scan, store::{FileRow, Store}, subs, App};
use image::{DynamicImage, ImageReader, Limits};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};
use tauri::{AppHandle, Emitter, Manager};

const KEY: &str = "near";
const KINDS: [&str; 3] = ["poster", "bg", "logo"];
pub static STILL: Mutex<()> = Mutex::new(());
static PICS: LazyLock<Mutex<HashMap<String, BTreeMap<String, PathBuf>>>> = LazyLock::new(Default::default);

#[derive(Default, Debug, Clone)]
struct Tag {
    name: String,
    attr: String,
    text: String,
    kids: Vec<Tag>,
}
impl Tag {
    fn all<'a>(&'a self, n: &'a str) -> impl Iterator<Item = &'a Tag> + 'a {
        self.kids.iter().filter(move |k| k.name == n)
    }
    fn get(&self, n: &str) -> String {
        self.all(n).map(|k| k.text.trim().to_string()).find(|t| !t.is_empty()).unwrap_or_default()
    }
    fn is(&self, n: &str, v: &str) -> bool {
        let a = self.attr.to_lowercase();
        a.contains(&format!("{n}=\"{v}\"")) || a.contains(&format!("{n}='{v}'"))
    }
}
fn plain(s: &str) -> String {
    let mut o = String::new();
    let mut r = s;
    while let Some(i) = r.find('&') {
        o.push_str(&r[..i]);
        r = &r[i..];
        let Some(e) = r.get(..r.len().min(12)).or(Some(r)).and_then(|h| h.find(';')) else {
            o.push('&');
            r = &r[1..];
            continue;
        };
        let c = match &r[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            x => x.strip_prefix('#').and_then(|n| n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                o.push(c);
                r = &r[e + 1..]
            }
            None => {
                o.push('&');
                r = &r[1..]
            }
        }
    }
    o + r
}
fn parse(s: &str) -> Tag {
    let mut open = vec![Tag::default()];
    let mut r = s;
    while let Some(i) = r.find('<') {
        if let Some(t) = open.last_mut() {
            t.text.push_str(&plain(&r[..i]))
        }
        r = &r[i..];
        if let Some(x) = r.strip_prefix("<![CDATA[") {
            let e = x.find("]]>").unwrap_or(x.len());
            if let Some(t) = open.last_mut() {
                t.text.push_str(&x[..e])
            }
            r = x.get(e + 3..).unwrap_or("");
            continue;
        }
        if let Some(x) = r.strip_prefix("<!--") {
            r = x.find("-->").map_or("", |e| &x[e + 3..]);
            continue;
        }
        let Some(e) = r.find('>') else { break };
        let t = &r[1..e];
        r = &r[e + 1..];
        if t.starts_with(['?', '!']) {
            continue;
        }
        if let Some(n) = t.strip_prefix('/') {
            let n = n.trim().to_lowercase();
            if open.iter().skip(1).any(|x| x.name == n) {
                while open.len() > 1 {
                    let x = open.pop().unwrap();
                    let end = x.name == n;
                    open.last_mut().unwrap().kids.push(x);
                    if end {
                        break;
                    }
                }
            }
            continue;
        }
        let (n, a) = t.trim_end_matches('/').split_once(char::is_whitespace).unwrap_or((t.trim_end_matches('/'), ""));
        let x = Tag { name: n.trim().to_lowercase(), attr: a.into(), ..Default::default() };
        if t.ends_with('/') {
            open.last_mut().unwrap().kids.push(x)
        } else if open.len() < 40 {
            open.push(x)
        }
    }
    while open.len() > 1 {
        let x = open.pop().unwrap();
        open.last_mut().unwrap().kids.push(x)
    }
    open.pop().unwrap()
}

fn imdb_in(s: &str) -> Option<String> {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(8)).find_map(|i| {
        if &b[i..i + 2] != b"tt" || i > 0 && b[i - 1].is_ascii_alphanumeric() {
            return None;
        }
        let n = b[i + 2..].iter().take_while(|c| c.is_ascii_digit()).count();
        ((7..=9).contains(&n) && !b.get(i + 2 + n).is_some_and(|c| c.is_ascii_alphanumeric())).then(|| s[i..i + 2 + n].to_string())
    })
}
const GENRES: [&str; 26] = ["Action", "Adventure", "Animation", "Biography", "Comedy", "Crime", "Documentary", "Drama", "Family", "Fantasy", "Film-Noir", "Game-Show", "History", "Horror", "Music", "Musical", "Mystery", "News", "Reality-TV", "Romance", "Sci-Fi", "Short", "Sport", "Talk-Show", "Thriller", "War"];
fn genres(v: Vec<String>) -> Vec<String> {
    let mut o: Vec<String> = vec![];
    for g in v.iter().flat_map(|g| g.split(['/', ',', '|', '&'])).map(str::trim) {
        let g = match g.to_lowercase().as_str() {
            "science fiction" | "scifi" | "sci-fi" => "Sci-Fi",
            "suspense" => "Thriller",
            "kids" | "children" => "Family",
            "sports" => "Sport",
            "western" => "Western",
            l => match GENRES.iter().find(|x| x.to_lowercase() == l) {
                Some(x) => x,
                None => continue,
            },
        };
        if !o.iter().any(|x| x == g) {
            o.push(g.into())
        }
    }
    o.truncate(3);
    o
}
fn clean(s: &str, max: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}
fn rating(r: &Tag) -> Option<f64> {
    let v: Vec<&Tag> = r.all("ratings").flat_map(|x| x.all("rating")).collect();
    let one = v.iter().find(|x| x.is("name", "imdb")).or_else(|| v.iter().find(|x| x.is("default", "true"))).or(v.first());
    let n: f64 = one.map(|x| x.get("value")).filter(|x| !x.is_empty()).unwrap_or_else(|| r.get("rating")).replace(',', ".").parse().ok()?;
    let max: f64 = one.and_then(|x| x.attr.to_lowercase().split_once("max=").and_then(|x| x.1.trim_matches(|c: char| !c.is_ascii_digit()).split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())).unwrap_or(10.);
    let n = if max > 0. { n / max * 10. } else { n };
    (n > 0. && n <= 10.).then(|| (n * 10.).round() / 10.)
}
fn facts(r: &Tag) -> Value {
    let list = |n: &str| r.all(n).map(|x| clean(&x.text, 60)).filter(|x| x.len() > 1).collect::<Vec<_>>();
    let split = |v: Vec<String>| v.iter().flat_map(|x| x.split(" / ").map(|y| y.trim().to_string()).collect::<Vec<_>>()).collect::<Vec<_>>();
    let mut o = Map::new();
    let mut put = |k: &str, v: Value| {
        if !v.is_null() && v != json!("") && v != json!([]) {
            o.insert(k.into(), v);
        }
    };
    let id = r.all("uniqueid").find(|x| x.is("type", "imdb")).map(|x| x.text.trim().to_string()).or_else(|| ["imdbid", "imdb_id", "imdb", "id"].iter().map(|k| r.get(k)).find(|x| imdb_in(x).is_some())).and_then(|x| imdb_in(&x));
    let tmdb = r.all("uniqueid").find(|x| x.is("type", "tmdb")).map(|x| x.text.trim().to_string()).filter(|x| !x.is_empty()).unwrap_or_else(|| r.get("tmdbid"));
    put("id", json!(id));
    put("tm", json!(tmdb.chars().take_while(char::is_ascii_digit).collect::<String>()));
    put("t", json!(clean(&r.get("title"), 200)));
    let day = [r.get("premiered"), r.get("releasedate"), r.get("aired")].into_iter().find_map(|x| x.get(..10).filter(|d| d.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })).map(String::from));
    let y = r.get("year").parse::<i64>().ok().or_else(|| day.as_ref().and_then(|d| d[..4].parse().ok())).filter(|y| (1888..2100).contains(y));
    put("y", json!(y));
    put("rel", json!(day));
    put("d", json!(clean(&[r.get("plot"), r.get("outline")].into_iter().find(|x| !x.is_empty()).unwrap_or_default(), 2000)));
    put("r", json!(rating(r)));
    put("m", json!(r.get("runtime").split(|c: char| !c.is_ascii_digit()).find_map(|x| x.parse::<i64>().ok()).filter(|m| (1..1000).contains(m))));
    put("g", json!(genres(list("genre"))));
    put("dir", json!(split(list("director")).into_iter().take(4).collect::<Vec<_>>()));
    put("cast", json!(r.all("actor").map(|a| clean(&a.get("name"), 60)).filter(|n| n.len() > 1).take(6).collect::<Vec<_>>()));
    put("ct", json!(split(list("country")).into_iter().take(3).collect::<Vec<_>>()));
    Value::Object(o)
}
fn read(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    if m.len() > 4 << 20 {
        return None;
    }
    std::fs::read(p).ok().map(|b| match std::str::from_utf8(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)) {
        Ok(s) => s.to_string(),
        _ => subs::decode(&b),
    })
}
fn nfo(p: &Path, root: &[&str]) -> Option<Value> {
    let s = read(p)?;
    let t = parse(&s);
    if let Some(r) = t.kids.iter().find(|k| root.contains(&k.name.as_str())) {
        let mut f = facts(r);
        if f["id"].is_null() {
            if let Some(i) = s.rfind("</").and_then(|e| s[e..].find('>').map(|n| e + n + 1)).and_then(|e| imdb_in(&s[e..])) {
                f["id"] = json!(i)
            }
        }
        return Some(f);
    }
    (t.kids.is_empty() || s.contains("imdb.com/")).then(|| imdb_in(&s)).flatten().map(|i| json!({"id": i}))
}
fn episodes(p: &Path) -> Vec<(u64, u64, Value)> {
    let Some(s) = read(p) else { return vec![] };
    let t = parse(&s);
    t.all("episodedetails").filter_map(|r| {
        let f = facts(r);
        Some((r.get("season").parse().ok()?, r.get("episode").parse().ok()?, json!({"t": f["t"], "d": f["d"], "a": f["rel"]})))
    }).collect()
}

type Names = BTreeMap<String, (String, u64, u64)>;
fn names(d: &Path) -> Names {
    std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        let low = n.to_lowercase();
        let x = low.rsplit('.').next().unwrap_or("");
        if !["nfo", "jpg", "jpeg", "png", "webp"].contains(&x) {
            return None;
        }
        let m = e.metadata().ok().filter(|m| m.is_file())?;
        Some((low, (n, m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()))))
    }).collect()
}
fn pick(n: &Names, stems: &[String], ext: &[&str]) -> Option<String> {
    stems.iter().flat_map(|s| ext.iter().map(move |e| format!("{s}.{e}"))).find(|k| n.contains_key(k))
}
const IMG: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

#[derive(Default, Debug)]
struct Near {
    sig: String,
    nfo: Option<PathBuf>,
    pics: BTreeMap<String, PathBuf>,
    eps: Vec<(PathBuf, u64, u64, Option<PathBuf>, Option<PathBuf>)>,
}
fn beside(dir: &Path, n: &Names, stem: Option<&str>, alone: bool, main: &[&str]) -> Near {
    let mut o = Near::default();
    let with = |ends: &[&str], free: &[&str]| {
        let mut v: Vec<String> = stem.iter().flat_map(|s| ends.iter().map(move |e| format!("{s}{e}"))).collect();
        if alone {
            v.extend(free.iter().map(|x| x.to_string()))
        }
        v
    };
    let mut take = |k: Option<String>| {
        k.map(|k| {
            let (real, z, t) = &n[&k];
            o.sig += &format!("{k}:{z}:{t}|");
            dir.join(real)
        })
    };
    let info = take(pick(n, &with(&[""], main), &["nfo"]));
    let po = take(pick(n, &with(&["-poster", ".poster", ""], &["poster", "folder", "cover", "movie"]), &IMG));
    let bg = take(pick(n, &with(&["-fanart", ".fanart", "-backdrop", "-background"], &["fanart", "backdrop", "background"]), &IMG));
    let lo = take(pick(n, &with(&["-clearlogo", "-logo", "-hdlogo"], &["clearlogo", "logo", "hdlogo"]), &["png", "webp"]));
    o.nfo = info;
    o.pics = [("poster", po), ("bg", bg), ("logo", lo)].into_iter().filter_map(|(k, p)| Some((k.to_string(), p?))).collect();
    o
}
fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}
fn key(f: &FileRow) -> String {
    f.id.clone().unwrap_or_else(|| format!("?{}", media::norm(&f.title)))
}
pub struct Look {
    root: PathBuf,
    all: Vec<String>,
    dirs: Mutex<HashMap<PathBuf, Arc<Names>>>,
    here: HashMap<PathBuf, HashSet<String>>,
    under: HashMap<PathBuf, HashSet<String>>,
}
impl Look {
    pub fn new(s: &Store, files: &[FileRow]) -> Self {
        Self::of(PathBuf::from(s.kv("folder").unwrap_or_default()), roots::all(s), files)
    }
    fn of(root: PathBuf, all: Vec<String>, files: &[FileRow]) -> Self {
        let (mut here, mut under) = (HashMap::<PathBuf, HashSet<String>>::new(), HashMap::<PathBuf, HashSet<String>>::new());
        for f in files.iter().filter(|f| f.state != crate::extras::STATE) {
            let p = root.join(&f.path);
            let k = key(f);
            if let Some(d) = p.parent() {
                here.entry(d.into()).or_default().insert(k.clone());
            }
            for d in p.ancestors().skip(1).take(7) {
                under.entry(d.into()).or_default().insert(k.clone());
            }
        }
        Look { root, all, dirs: Default::default(), here, under }
    }
    fn names(&self, d: &Path) -> Arc<Names> {
        if let Some(n) = self.dirs.lock().unwrap_or_else(|e| e.into_inner()).get(d) {
            return n.clone();
        }
        let n = Arc::new(names(d));
        self.dirs.lock().unwrap_or_else(|e| e.into_inner()).insert(d.into(), n.clone());
        n
    }
    fn movie(&self, v: &[&FileRow]) -> Near {
        let mut best = Near::default();
        for f in v {
            let p = self.root.join(&f.path);
            let Some(d) = p.parent() else { continue };
            let alone = !roots::edge(&self.all, d) && self.here.get(d).is_none_or(|h| h.len() < 2);
            let n = beside(d, &self.names(d), Some(&stem(&p)), alone, &["movie"]);
            if best.sig.is_empty() || best.nfo.is_none() && n.nfo.is_some() {
                best = n
            }
        }
        best
    }
    fn show(&self, v: &[&FileRow]) -> Near {
        let mut best = Near::default();
        let mut seen = HashSet::new();
        for f in v {
            let p = self.root.join(&f.path);
            let home = roots::home(&self.all, &p);
            let mut d = p.parent();
            while let Some(x) = d.filter(|x| best.nfo.is_none() && home.as_ref().is_some_and(|h| x.starts_with(h))) {
                if !seen.insert(x.to_path_buf()) {
                    break;
                }
                let n = self.names(x);
                let sure = n.contains_key("tvshow.nfo");
                if !sure && (roots::edge(&self.all, x) || self.under.get(x).is_some_and(|h| h.len() > 1)) {
                    break;
                }
                let n = beside(x, &n, None, true, &["tvshow"]);
                if sure || !n.sig.is_empty() && n.pics.len() >= best.pics.len() {
                    best = n;
                }
                d = x.parent();
            }
        }
        for f in v {
            let p = self.root.join(&f.path);
            let (Some(d), Some(se), Some(e)) = (p.parent(), f.season, f.episode) else { continue };
            let st = stem(&p);
            let n = self.names(d);
            let i = pick(&n, std::slice::from_ref(&st), &["nfo"]);
            let t = pick(&n, &[format!("{st}-thumb"), format!("{st}.thumb"), st.clone()], &IMG);
            for k in [&i, &t].into_iter().flatten() {
                best.sig += &format!("{k}:{}:{}|", n[k].1, n[k].2)
            }
            if i.is_some() || t.is_some() {
                best.eps.push((d.into(), se as u64, e as u64, i.map(|k| d.join(&n[&k].0)), t.map(|k| d.join(&n[&k].0))))
            }
        }
        best
    }
}

pub struct Hint {
    pub id: Option<String>,
    pub tmdb: String,
    pub title: String,
    pub year: Option<i32>,
    info: Value,
}
pub fn hint(l: &Look, v: &[FileRow], kind: &str) -> Option<Hint> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hint1(l, v, kind))).ok().flatten()
}
fn hint1(l: &Look, v: &[FileRow], kind: &str) -> Option<Hint> {
    let r: Vec<&FileRow> = v.iter().collect();
    let n = if kind == "show" { l.show(&r) } else { l.movie(&r) };
    let f = nfo(&n.nfo?, if kind == "show" { &["tvshow"] } else { &["movie"] })?;
    Some(Hint { id: f["id"].as_str().map(String::from), tmdb: f["tm"].as_str().unwrap_or("").into(), title: f["t"].as_str().unwrap_or("").into(), year: f["y"].as_i64().map(|y| y as i32), info: f })
}
impl Hint {
    pub fn find(&self, kind: &str) -> Option<Value> {
        if let Some(i) = &self.id {
            return match net::meta(kind, i) {
                Ok(m) if m["id"].as_str().or(m["imdb_id"].as_str()) == Some(i) || m["name"].is_string() => Some(m),
                Err(e) if e == "404" || e == "not found" => self.alone(i),
                _ => None,
            };
        }
        if self.tmdb.is_empty() || self.title.is_empty() {
            return None;
        }
        let c = net::search(kind, &self.title).ok()?;
        c.iter().filter(|m| media::alike(&self.title, m["name"].as_str().unwrap_or("")) > 0.6).take(6).find_map(|m| {
            let x = net::meta(kind, m["id"].as_str()?).ok()?;
            let n = x["moviedb_id"].as_u64().map(|n| n.to_string()).or(x["moviedb_id"].as_str().map(String::from))?;
            (n == self.tmdb).then_some(x)
        })
    }
    fn alone(&self, id: &str) -> Option<Value> {
        let f = &self.info;
        (!self.title.is_empty()).then(|| json!({"id": id, "name": self.title, "year": f["y"].as_i64().map(|y| y.to_string()), "runtime": f["m"].as_i64().map(|m| format!("{m} min")), "description": f["d"], "genres": f["g"], "videos": []}))
    }
}

fn kept(s: &Store) -> BTreeMap<String, Value> {
    s.kv(KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}
pub fn load(s: &Store) {
    for (id, x) in kept(s) {
        tell(&id, &x)
    }
}
fn tell(id: &str, x: &Value) {
    let p: BTreeMap<String, PathBuf> = ["pics", "still"].iter().flat_map(|k| x[*k].as_object().into_iter().flatten()).filter_map(|(k, v)| Some((k.clone(), PathBuf::from(v.as_str()?)))).collect();
    let mut g = PICS.lock().unwrap_or_else(|e| e.into_inner());
    if p.is_empty() {
        g.remove(id);
    } else {
        g.insert(id.into(), p);
    }
}
fn overlay(x: &Value, t: &mut Value) {
    let i = &x["info"];
    for k in ["t", "y", "d", "r", "g", "dir", "cast", "ct"] {
        if !i[k].is_null() {
            t[k] = i[k].clone()
        }
    }
    for k in ["rel", "tm"] {
        if t[k].is_null() && !i[k].is_null() {
            t[k] = i[k].clone()
        }
    }
    for (k, e) in x["eps"].as_object().into_iter().flatten() {
        let Some((se, n)) = k.split_once(':').and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))) else { continue };
        if !t["eps"].is_array() {
            t["eps"] = json!([])
        }
        let Some(v) = t["eps"].as_array_mut() else { continue };
        let at = match v.iter().position(|y| y["s"] == se && y["e"] == n) {
            Some(i) => i,
            None => {
                v.push(json!({"s": se, "e": n, "t": "", "d": "", "a": ""}));
                v.len() - 1
            }
        };
        for f in ["t", "d"] {
            if e[f].as_str().is_some_and(|x| !x.is_empty()) {
                v[at][f] = e[f].clone()
            }
        }
        if v[at]["a"].as_str().unwrap_or("").is_empty() && e["a"].is_string() {
            v[at]["a"] = e["a"].clone()
        }
    }
}
pub fn dress(s: &Store, id: &str, t: &mut Value) {
    if let Some(x) = kept(s).get(id) {
        overlay(x, t)
    }
}

fn open(p: &Path) -> Option<DynamicImage> {
    if std::fs::metadata(p).ok()?.len() > 60 << 20 {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    let mut r = ImageReader::new(Cursor::new(&b)).with_guessed_format().ok()?;
    let mut l = Limits::default();
    l.max_image_width = Some(14000);
    l.max_image_height = Some(14000);
    l.max_alloc = Some(900 << 20);
    r.limits(l);
    r.decode().ok()
}
fn good(k: &str, i: &DynamicImage) -> bool {
    let (w, h) = (i.width(), i.height());
    let r = w as f64 / h.max(1) as f64;
    match k {
        "poster" => (0.5..=0.85).contains(&r) && w >= 200,
        "bg" => (1.25..=2.6).contains(&r) && w >= 600,
        "logo" => w >= 120 && i.to_rgba8().pixels().filter(|p| p[3] < 40).count() as f64 > 0.1 * w as f64 * h as f64,
        _ => (1.1..=2.6).contains(&r) && w >= 160,
    }
}
fn chosen(dir: &Path, id: &str, k: &str) -> bool {
    art::hand(id, k) || dir.join("own").join(format!("{id}-{}.{}", if k == "bg" { "banner" } else { k }, if k == "logo" { "png" } else { "jpg" })).is_file()
}
pub fn pic(dir: &Path, id: &str, k: &str) -> Option<Vec<u8>> {
    if chosen(dir, id, k) {
        return None;
    }
    let p = PICS.lock().unwrap_or_else(|e| e.into_inner()).get(id)?.get(k)?.clone();
    open(&p).filter(|i| good(k, i))?;
    std::fs::read(p).ok()
}

pub fn belongs(rest: &str) -> bool {
    rest.starts_with('.') || ["poster", "fanart", "thumb", "clearlogo", "logo", "hdlogo", "backdrop", "background", "landscape", "banner", "disc", "discart", "clearart", "keyart"].iter().any(|k| rest.strip_prefix('-').and_then(|r| r.strip_prefix(k)).is_some_and(|r| r.starts_with('.')))
}
pub fn of(low: &str, stem: &str) -> bool {
    low.strip_prefix(stem.trim_end_matches('.')).is_some_and(belongs)
}
fn on(s: &Store) -> bool {
    s.setting("near") != json!(0)
}
pub fn again(s: &Store) {
    if !on(s) {
        return;
    }
    let files = s.files();
    let l = Look::new(s, &files);
    for f in files.iter().filter(|f| f.id.is_none() && f.state == "look") {
        let n = if f.episode.is_some() { l.show(&[f]) } else { l.movie(&[f]) };
        let k = format!("asked:{}", f.path);
        if n.nfo.is_some() && s.kv(&k).as_deref() != Some(n.sig.as_str()) {
            s.kv_set(&k, &n.sig);
            s.put_file(&FileRow { state: "new".into(), tries: 0, ..f.clone() })
        }
    }
}
pub fn by_hand(app: &AppHandle, id: &str) {
    let st = app.state::<App>();
    let s = &st.store;
    let files = s.files();
    let v: Vec<&FileRow> = files.iter().filter(|f| f.id.as_deref() == Some(id) && f.state == "ok").collect();
    let Some(f) = v.first().filter(|_| on(s)) else { return };
    let show = f.episode.is_some();
    let l = Look::new(s, &files);
    let n = if show { l.show(&v) } else { l.movie(&v) };
    let x = told(&n, if show { "show" } else { "movie" });
    if let Some(i) = x["info"]["id"].as_str().filter(|i| *i != id) {
        s.kv_set(&format!("nfo-no:{id}"), i);
        let mut keep = kept(s);
        keep.insert(id.into(), json!({"sig": n.sig, "hand": 1}));
        s.kv_set(KEY, &json!(keep).to_string());
        tell(id, &Value::Null);
        return;
    }
    let a = app.clone();
    std::thread::spawn(move || {
        if let Some(_h) = scan::hold() {
            sync(&a, &|_| false)
        }
    });
}

pub fn still(dir: &Path, id: &str, se: u64, e: u64) -> bool {
    let p = PICS.lock().unwrap_or_else(|e| e.into_inner()).get(id).and_then(|m| m.get(&format!("{se}x{e}")).cloned());
    p.and_then(|p| open(&p)).filter(|i| good("still", i)).is_some_and(|i| art::jpg(&art::fit(&i, 640, 360, (0.5, 0.4)), &dir.join(format!("{id}-{se}x{e}.jpg")), 90).is_ok())
}

fn told(n: &Near, kind: &str) -> Value {
    let info = n.nfo.as_ref().and_then(|p| nfo(p, if kind == "show" { &["tvshow"] } else { &["movie"] })).unwrap_or(json!({}));
    let mut eps = Map::new();
    for (_, se, e, i, _) in &n.eps {
        for (a, b, x) in i.as_ref().map(|p| episodes(p)).unwrap_or_default() {
            if a == *se && (b == *e || i.is_some()) {
                eps.insert(format!("{a}:{b}"), x);
            }
        }
    }
    let still: BTreeMap<String, &PathBuf> = n.eps.iter().filter_map(|(_, a, b, _, t)| Some((format!("{a}x{b}"), t.as_ref()?))).collect();
    json!({"sig": n.sig, "info": info, "pics": n.pics, "eps": eps, "still": still})
}
fn send(app: &AppHandle, id: &str) {
    if let Some(x) = scan::one(&app.state::<App>().store, id) {
        let _ = app.emit("title", x);
    }
}
pub fn sync(app: &AppHandle, away: &dyn Fn(&str) -> bool) {
    let st = app.state::<App>();
    let (s, dir) = (&st.store, &st.art);
    let files: Vec<FileRow> = s.files().into_iter().filter(|f| !away(&f.path)).collect();
    let mut by: BTreeMap<String, Vec<&FileRow>> = BTreeMap::new();
    for f in files.iter().filter(|f| f.state == "ok") {
        if let Some(i) = &f.id {
            by.entry(i.clone()).or_default().push(f)
        }
    }
    let mut keep = kept(s);
    let l = Look::new(s, &files);
    let mut todo = vec![];
    for (id, v) in &by {
        let show = v[0].episode.is_some();
        let n = if !on(s) { Near::default() } else if show { l.show(v) } else { l.movie(v) };
        let old = keep.get(id).and_then(|x| x["sig"].as_str()).unwrap_or("");
        if n.sig != old {
            todo.push((id.clone(), show, n))
        }
    }
    if todo.is_empty() {
        return;
    }
    let total = todo.len();
    let done = std::sync::atomic::AtomicUsize::new(0);
    let keep1 = Mutex::new(std::mem::take(&mut keep));
    scan::pool(&todo, 4, |(id, show, n)| { let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let kind = if *show { "show" } else { "movie" };
        let mut x = told(n, kind);
        let mut id = id.clone();
        if let Some(i) = x["info"]["id"].as_str().filter(|i| *i != id && s.kv(&format!("nfo-no:{id}")).as_deref() != Some(*i)).map(String::from) {
            let i = i.as_str();
            let m = if net::online() { net::meta(kind, i) } else { Err(String::new()) };
            if m.as_ref().is_err_and(|e| e != "404" && e != "not found") {
                return;
            }
            if let Some(m) = m.ok().filter(|m| m["name"].is_string()) {
                let was = id.clone();
                keep1.lock().unwrap_or_else(|e| e.into_inner()).insert(i.to_string(), x.clone());
                s.kv_set(KEY, &json!(*keep1.lock().unwrap_or_else(|e| e.into_inner())).to_string());
                tell(i, &x);
                for f in &by[&was] {
                    let mut f = (*f).clone();
                    scan::attach(app, &mut f, kind, &m)
                }
                send(app, &was);
                id = i.to_string();
            }
        }
        if x["info"]["id"].as_str().is_some_and(|i| i != id) {
            x = json!({"sig": n.sig, "hand": 1})
        }
        let old = keep1.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), x.clone()).unwrap_or(Value::Null);
        tell(&id, &x);
        if x["info"].as_object().is_none_or(|i| i.is_empty()) && old["info"].as_object().is_some_and(|i| !i.is_empty()) {
            let Ok(m) = net::meta(kind, &id) else { return };
            s.kv_set(KEY, &json!(*keep1.lock().unwrap_or_else(|e| e.into_inner())).to_string());
            scan::entitle(app, kind, &m, &by[&id][0].path);
        }
        if let Some(mut t) = s.title(&id) {
            overlay(&x, &mut t);
            let mut a = t["art"].clone();
            if !a.is_object() {
                a = json!({})
            }
            for k in KINDS {
                if let Some(i) = n.pics.get(k).filter(|_| x["hand"].is_null() && !chosen(dir, &id, k) && !art::blocked(&id, k)).and_then(|p| open(p)).filter(|i| good(k, i)) {
                    art::replace(dir, &id, k, &i, &mut a)
                }
            }
            t["art"] = a;
            let lost = KINDS.iter().any(|k| old["pics"][k].is_string() && !n.pics.contains_key(*k));
            if lost && net::online() {
                let a = art::make(dir, &id);
                if a["poster"] == 1 {
                    t["art"] = a
                }
            }
            let mut new = 0;
            for (_, se, e, _, p) in n.eps.iter().filter(|_| x["hand"].is_null()) {
                if p.is_some() {
                    let _one = STILL.lock().unwrap_or_else(|e| e.into_inner());
                    new += still(dir, &id, *se, *e) as u32
                }
            }
            if new > 0 {
                t["ev"] = json!(crate::store::now())
            }
            s.put_title(&id, &t);
            send(app, &id);
        }
        let d = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if total > 9 && (d % 5 == 0 || d == total) {
            let _ = app.emit("scan", json!({"on": true, "msg": "Reading the files beside your videos", "done": d, "all": total}));
        }
    })); });
    let mut keep = keep1.into_inner().unwrap_or_else(|e| e.into_inner());
    keep.retain(|i, x| x["sig"] != "" && (by.contains_key(i) || s.files().iter().any(|f| f.id.as_ref() == Some(i))));
    s.kv_set(KEY, &json!(keep).to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    const KODI: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes" ?>
<movie>
    <title>Cyrus</title><originaltitle>Cyrus</originaltitle>
    <ratings><rating name="themoviedb" max="10" default="true"><value>5.900000</value></rating><rating name="imdb" max="10"><value>6.300000</value></rating></ratings>
    <plot>A man meets a woman &amp; her son&#39;s too close. <![CDATA[He & she <3]]></plot>
    <runtime>91</runtime>
    <uniqueid type="tmdb" default="true">37233</uniqueid><uniqueid type="imdb">tt1336617</uniqueid>
    <genre>Comedy</genre><genre>Drama</genre><genre>Science Fiction</genre><country>United States of America</country>
    <director>Jay Duplass</director><director>Mark Duplass</director><premiered>2010-06-18</premiered><year>2010</year>
    <actor><name>John C. Reilly</name><role>John</role><order>0</order></actor><actor><name>Jonah Hill</name><role>Cyrus</role></actor>
    <set><name>Not this name</name></set><fileinfo><streamdetails><video><codec>h264</codec></video></streamdetails></fileinfo>
</movie>"#;
    fn one(s: &str) -> Value {
        facts(parse(s).kids.iter().find(|k| k.name == "movie").unwrap())
    }
    #[test]
    fn kodi_movie() {
        let f = one(KODI);
        assert_eq!((f["id"].as_str(), f["tm"].as_str(), f["t"].as_str(), f["y"].as_i64(), f["r"].as_f64(), f["m"].as_i64()), (Some("tt1336617"), Some("37233"), Some("Cyrus"), Some(2010), Some(6.3), Some(91)));
        assert_eq!(f["d"], "A man meets a woman & her son's too close. He & she <3");
        assert_eq!(f["g"], json!(["Comedy", "Drama", "Sci-Fi"]));
        assert_eq!((&f["dir"], &f["cast"], &f["rel"]), (&json!(["Jay Duplass", "Mark Duplass"]), &json!(["John C. Reilly", "Jonah Hill"]), &json!("2010-06-18")));
    }
    #[test]
    fn other_programs() {
        assert_eq!(one("<movie><title>A</title><imdbid>tt0133093</imdbid><tmdbid>603</tmdbid><rating>8,7</rating></movie>")["id"], "tt0133093");
        assert_eq!(one("<movie><title>A</title><id>tt0133093</id><rating>8,7</rating></movie>")["r"], 8.7);
        assert_eq!(one("<movie><title>Broken<br>name</title><plot>unclosed</movie>")["t"], "Broken");
        assert_eq!(imdb_in("see https://www.imdb.com/title/tt0133093/?ref_=x"), Some("tt0133093".into()));
        assert!(imdb_in("attt0133093 tt123 tt0133093x").is_none());
        assert!(parse("<<<>>><a><b></a></c>&&&#xZZ;").kids.len() < 9);
        assert!(one("<movie><title>A</title><premiered>2010-06-1\u{e9}8</premiered></movie>")["rel"].is_null());
        assert!(one("<movie><title>A</title><aired>2010-<b>x</aired></movie>")["rel"].is_null());
    }
    fn lay(n: &str, f: &[(&str, &[u8])]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aba-near-{n}-{}", std::process::id()));
        for (p, b) in f {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        }
        d
    }
    fn row(p: &str, id: &str, ep: Option<(u32, u32)>) -> FileRow {
        FileRow { path: p.into(), id: Some(id.into()), state: "ok".into(), season: ep.map(|x| x.0), episode: ep.map(|x| x.1), title: id.into(), ..Default::default() }
    }
    #[test]
    fn pictures_go_with_their_video() {
        assert!([".srt", ".en.srt", ".nfo", ".jpg", "-poster.jpg", "-fanart.png", "-thumb.webp", "-clearlogo.png"].iter().all(|r| belongs(r)));
        assert!(!["-2.srt", " part 2.jpg", "-posters.jpg", "-poster", "2.nfo"].iter().any(|r| belongs(r)));
    }
    #[test]
    fn finds_what_is_beside() {
        let d = lay("a", &[("I Play Rocky (2026)/I Play Rocky (2026).mkv", b"v"), ("I Play Rocky (2026)/I Play Rocky (2026).nfo", KODI.as_bytes()), ("I Play Rocky (2026)/I Play Rocky (2026)-poster.jpg", b"p"), ("I Play Rocky (2026)/I Play Rocky (2026)-fanart.jpg", b"f"),
            ("Two/A.mkv", b"v"), ("Two/B.mkv", b"v"), ("Two/poster.jpg", b"p"), ("Two/B-poster.png", b"p"), ("Own/C.mkv", b"v"), ("Own/movie.nfo", b"x"), ("Own/folder.jpg", b"p"),
            ("TV/Ahsoka/tvshow.nfo", b"<tvshow><title>Ahsoka</title></tvshow>"), ("TV/Ahsoka/poster.jpg", b"p"), ("TV/Ahsoka/fanart.jpg", b"f"), ("TV/Ahsoka/Season 01/Ahsoka - S01E01.mkv", b"v"), ("TV/Ahsoka/Season 01/Ahsoka - S01E01.nfo", b"n"), ("TV/Ahsoka/Season 01/Ahsoka - S01E01-thumb.jpg", b"t"), ("TV/Dark/Dark S01E01.mkv", b"v"), ("TV/poster.jpg", b"p")]);
        let fs = [row("I Play Rocky (2026)\\I Play Rocky (2026).mkv", "r", None), row("Two\\A.mkv", "a", None), row("Two\\B.mkv", "b", None), row("Own\\C.mkv", "c", None), row("TV\\Ahsoka\\Season 01\\Ahsoka - S01E01.mkv", "s", Some((1, 1))), row("TV\\Dark\\Dark S01E01.mkv", "d", Some((1, 1)))];
        let l = Look::of(d.clone(), vec![d.to_string_lossy().into_owned()], &fs);
        let n = l.movie(&[&fs[0]]);
        assert!(n.nfo.is_some() && n.pics.len() == 2 && n.sig.matches('|').count() == 3, "{n:?}");
        assert!(l.movie(&[&fs[1]]).sig.is_empty());
        assert!(l.movie(&[&fs[2]]).pics["poster"].ends_with("B-poster.png"));
        let n = l.movie(&[&fs[3]]);
        assert!(n.nfo.is_some() && n.pics["poster"].ends_with("folder.jpg"));
        let n = l.show(&[&fs[4]]);
        assert!(n.nfo.as_ref().is_some_and(|p| p.ends_with("tvshow.nfo")) && n.pics.len() == 2 && n.eps.len() == 1 && n.eps[0].3.is_some() && n.eps[0].4.is_some(), "{n:?}");
        assert!(l.show(&[&fs[5]]).sig.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn puts_it_over_what_the_internet_says() {
        let mut t = json!({"t": "Wrong", "y": 2009, "r": 4.6, "g": ["Horror"], "rel": "2010-08-01", "eps": [{"s": 1, "e": 1, "t": "One", "d": "x", "a": "2023"}]});
        overlay(&json!({"info": {"t": "Cyrus", "r": 6.3, "rel": "2010-06-18"}, "eps": {"1:1": {"t": "Master", "d": null}, "1:2": {"t": "Two", "d": "y", "a": "2023-08-22"}}}), &mut t);
        assert_eq!((&t["t"], &t["y"], &t["r"], &t["g"][0], &t["rel"]), (&json!("Cyrus"), &json!(2009), &json!(6.3), &json!("Horror"), &json!("2010-08-01")));
        assert_eq!((&t["eps"][0]["t"], &t["eps"][0]["d"], &t["eps"][1]["t"], &t["eps"][1]["a"]), (&json!("Master"), &json!("x"), &json!("Two"), &json!("2023-08-22")));
    }
}
