use crate::{media, net::{self, Found}, scan, store::{now, Store}, App};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, HashMap, HashSet}, path::Path, sync::{atomic::{AtomicBool, Ordering}, Mutex}, time::Duration};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Default, PartialEq)]
pub struct Row {
    pub path: String,
    pub id: String,
    pub s: Option<u32>,
    pub e: Option<u32>,
    pub t: String,
    pub pc: Option<u8>,
}

static LIST: Mutex<Vec<Row>> = Mutex::new(vec![]);
static TRIES: Mutex<Option<HashMap<String, u8>>> = Mutex::new(None);

pub fn all() -> Vec<Row> {
    LIST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn put(s: &Store, v: Vec<Row>) {
    let j: Vec<Value> = v.iter().map(|r| json!([r.path, r.id, r.s, r.e, r.t])).collect();
    s.kv_set("soon", &json!(j).to_string());
    *LIST.lock().unwrap_or_else(|e| e.into_inner()) = v;
}

pub fn load(s: &Store) {
    let root = s.kv("folder").unwrap_or_default();
    let v: Vec<Value> = s.kv("soon").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let n = |x: &Value| x.as_u64().map(|n| n as u32);
    *LIST.lock().unwrap_or_else(|e| e.into_inner()) = v.iter().filter_map(|r| {
        let path = r[0].as_str()?.to_string();
        let pc = media::progress(&Path::new(&root).join(&path));
        Some(Row { path, id: r[1].as_str()?.into(), s: n(&r[2]), e: n(&r[3]), t: r[4].as_str()?.into(), pc })
    }).collect();
}

pub fn on(o: &mut Value, id: &str) -> bool {
    let v: Vec<Row> = LIST.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|r| r.id == id).cloned().collect();
    if v.is_empty() {
        return false;
    }
    o["dl"] = rows(&v);
    true
}

fn rows(v: &[Row]) -> Value {
    json!(v.iter().map(|r| json!([r.s, r.e, r.t, r.pc])).collect::<Vec<_>>())
}

pub fn update(app: &AppHandle, waiting: Vec<String>, asked: bool) {
    let st = app.state::<App>();
    let s = &st.store;
    let root = s.kv("folder").unwrap_or_default();
    let old = all();
    let mut groups: BTreeMap<String, Vec<(String, media::Named)>> = BTreeMap::new();
    for p in waiting {
        let n = scan::named(&p);
        let k = if n.episode.is_some() { format!("{}{}", media::norm(&n.title), n.year.unwrap_or(0)) } else { p.clone() };
        groups.entry(k).or_default().push((p, n));
    }
    let mut new = vec![];
    let mut online = None;
    for (k, v) in groups {
        let kind = if v[0].1.episode.is_some() { "show" } else { "movie" };
        let known = old.iter().find(|r| v.iter().any(|x| x.0 == r.path)).map(|r| r.id.clone()).or_else(|| {
            (kind == "show").then(|| s.files().into_iter().find(|f| f.episode.is_some() && media::norm(&f.title) == media::norm(&v[0].1.title)).and_then(|f| f.id)).flatten()
        });
        let ready = known.as_ref().filter(|i| s.title(i).is_some_and(|t| t["art"]["poster"] == 1));
        let id = match ready {
            Some(i) => Some(i.clone()),
            None => {
                let mut tries = TRIES.lock().unwrap_or_else(|e| e.into_inner());
                let n = tries.get_or_insert_with(HashMap::new).entry(k.clone()).or_insert(0);
                if (*n >= 2 && !asked) || !*online.get_or_insert_with(net::online) {
                    None
                } else {
                    *n += 1;
                    drop(tries);
                    let full = Path::new(&root).join(&v[0].0);
                    let meta = match &known {
                        Some(i) => net::meta(kind, i).ok(),
                        None => match net::identify(&v[0].1, media::probe(&full).secs) {
                            Ok(Found::Sure(m)) => Some(m),
                            _ => None,
                        },
                    };
                    meta.and_then(|m| scan::entitle(app, kind, &m, &v[0].0)).and_then(|t| t["id"].as_str().map(String::from))
                }
            }
        };
        let Some(id) = id else { continue };
        for (p, n) in v {
            let pc = media::progress(&Path::new(&root).join(&p));
            new.push(Row { path: p, id: id.clone(), s: n.season, e: n.episode, t: n.ep_title, pc });
        }
    }
    let touched: HashSet<String> = old.iter().filter(|r| !new.iter().any(|x| x.path == r.path)).chain(new.iter().filter(|r| !old.iter().any(|x| x.path == r.path))).map(|r| r.id.clone()).collect();
    put(s, new);
    for id in touched {
        if let Some(t) = scan::one(s, &id) {
            let _ = app.emit("title", t);
        }
    }
    follow(app);
}

pub fn follow(app: &AppHandle) {
    static ON: AtomicBool = AtomicBool::new(false);
    if all().is_empty() || ON.swap(true, Ordering::SeqCst) {
        return;
    }
    let a = app.clone();
    std::thread::spawn(move || {
        let (mut last, mut still) = (now(), 0u32);
        loop {
            std::thread::sleep(Duration::from_secs(if still > 5 { 40 } else { 12 }));
            let st = a.state::<App>();
            let root = st.store.kv("folder").unwrap_or_default();
            let mut v = all();
            if v.is_empty() {
                break;
            }
            let (mut done, mut moved) = (false, HashSet::new());
            for r in &mut v {
                let p = Path::new(&root).join(&r.path);
                let pc = media::progress(&p);
                if pc != r.pc {
                    r.pc = pc;
                    moved.insert(r.id.clone());
                }
                done |= media::settled(&p);
            }
            {
                let mut l = LIST.lock().unwrap_or_else(|e| e.into_inner());
                for r in l.iter_mut() {
                    if let Some(x) = v.iter().find(|x| x.path == r.path) {
                        r.pc = x.pc;
                    }
                }
            }
            still = if moved.is_empty() && !done { still + 1 } else { 0 };
            for id in moved {
                let mine: Vec<Row> = v.iter().filter(|r| r.id == id).cloned().collect();
                let _ = a.emit("dl", json!({"id": id, "dl": rows(&mine)}));
            }
            let wait = now() - last;
            if crate::roots::any(&st.store) && (done && wait >= 45 || wait >= if still > 5 { 1800 } else { 240 }) {
                last = now();
                scan::check(&a, false);
            }
        }
        ON.store(false, Ordering::SeqCst);
    });
}
