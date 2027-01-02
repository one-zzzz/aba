//! Everything fetched from the internet. All sources are free and need no key.
use serde_json::{json, Value}; use std::{collections::{HashMap, HashSet}, sync::LazyLock, time::Duration};
use crate::media::{alike, Named};

static WEB: LazyLock<ureq::Agent> = LazyLock::new(|| ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(25))).user_agent("ABA/0.1 (movie library)").build().into());
pub const CINE: &str = "https://v3-cinemeta.strem.io";
/// "Use the internet: Never" in Settings.
pub static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn off() -> bool { OFF.load(std::sync::atomic::Ordering::SeqCst) }
pub fn bytes(u: &str) -> Result<Vec<u8>, String> { if off() { return Err("The internet is turned off in Settings".into()) } for n in 0..2 { match WEB.get(u).call() { Ok(mut r) => return r.body_mut().with_config().limit(60 << 20).read_to_vec().map_err(|e| e.to_string()), Err(ureq::Error::StatusCode(c)) if c < 500 => return Err(format!("{c}")), Err(e) if n == 1 => return Err(e.to_string()), _ => std::thread::sleep(Duration::from_millis(500)) } } Err("no answer".into()) }
const WHO: &str = concat!("ABA/", env!("CARGO_PKG_VERSION"), " (https://github.com/one-zzzz/aba)");
pub fn ordinary(u: &str) -> bool {
    let Some(r) = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")) else { return false };
    let host = r.split(['/', '?', '#']).next().unwrap_or("").to_lowercase(); let last = host.rsplit('.').next().unwrap_or("");
    host.contains('.') && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') && last.len() > 1 && last.bytes().all(|b| b.is_ascii_alphabetic()) && !["local", "localhost", "lan", "internal", "home", "corp", "arpa"].contains(&last)
}
pub fn wiki(u: &str) -> Result<Vec<u8>, String> { if off() { return Err("The internet is turned off in Settings".into()) } let mut r = WEB.get(u).header("User-Agent", WHO).call().map_err(|e| match e { ureq::Error::StatusCode(c) => c.to_string(), e => e.to_string() })?; r.body_mut().with_config().limit(20 << 20).read_to_vec().map_err(|e| e.to_string()) }
pub fn get(u: &str) -> Result<Value, String> { serde_json::from_slice(&bytes(u)?).map_err(|e| e.to_string()) }
pub fn get_with(u: &str, k: &str, v: &str) -> Result<Value, String> { WEB.get(u).header(k, v).call().map_err(|e| match e { ureq::Error::StatusCode(c) => c.to_string(), e => e.to_string() })?.body_mut().read_json().map_err(|e| e.to_string()) }
pub fn post(u: &str, head: &[(&str, &str)], body: &Value) -> Result<Value, String> { if off() { return Err("The internet is turned off in Settings".into()) } let mut r = WEB.post(u).config().http_status_as_error(false).timeout_global(Some(Duration::from_secs(60))).build(); for (k, v) in head { r = r.header(*k, *v) } let mut a = r.send_json(body).map_err(|e| e.to_string())?; let ok = a.status().is_success(); let s = a.status().as_u16(); let v: Value = a.body_mut().read_json().map_err(|e| e.to_string())?; if ok { Ok(v) } else { Err(format!("{s} {}", v["error"]["message"].as_str().unwrap_or(""))) } }
static ASK: LazyLock<ureq::Agent> = LazyLock::new(|| ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).user_agent("ABA/0.1 (movie library)").build().into());
static GONE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
pub fn online() -> bool {
    if off() || GONE.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
        return false;
    }
    let ok = ASK.get(&format!("{CINE}/manifest.json")).call().ok().and_then(|mut r| r.body_mut().read_json::<Value>().ok()).is_some_and(|v| v["id"].is_string());
    *GONE.lock().unwrap_or_else(|e| e.into_inner()) = (!ok).then(std::time::Instant::now);
    ok
}
pub fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

fn series(k: &str) -> &str { if k == "show" { "series" } else { "movie" } }
pub fn search(kind: &str, q: &str) -> Result<Vec<Value>, String> { Ok(get(&format!("{CINE}/catalog/{}/top/search={}.json", series(kind), enc(q)))?["metas"].as_array().cloned().unwrap_or_default()) }
pub fn meta(kind: &str, id: &str) -> Result<Value, String> { let m = get(&format!("{CINE}/meta/{}/{id}.json", series(kind)))?["meta"].take(); if m["name"].is_string() { Ok(m) } else { Err("not found".into()) } }
pub fn year(v: &Value) -> i32 { v["releaseInfo"].as_str().or(v["year"].as_str()).and_then(|s| s.get(..4)).and_then(|s| s.parse().ok()).unwrap_or(0) }
pub fn minutes(v: &Value) -> Option<u32> { let s = v["runtime"].as_str()?.to_lowercase(); let (mut n, mut t) = (String::new(), 0); for c in s.chars() { if c.is_ascii_digit() { n.push(c) } else if !n.is_empty() && c != ' ' { t += n.parse::<u32>().unwrap_or(0) * if c == 'h' { 60 } else { 1 }; n.clear() } } if !n.is_empty() { t += n.parse::<u32>().unwrap_or(0) } (t > 0).then_some(t) }

pub enum Found { Sure(Value), Maybe(Vec<Value>) }
/// Title, year and length must agree. If they do not, the guesses are returned and a person decides.
pub fn identify(n: &Named, secs: f64) -> Result<Found, String> {
    let kind = if n.episode.is_some() { "show" } else { "movie" }; let mut qs = vec![n.title.clone()]; if let Some(y) = n.year { qs.push(format!("{} {y}", n.title)) }
    for sep in [" - ", " Part ", " And The ", ": "] { if let Some((a, b)) = n.title.split_once(sep) { if a.len() > 3 { qs.push(if sep == " - " { format!("{a} {b}") } else { a.into() }) } } }
    let solid = n.title.replace(' ', ""); if solid != n.title { qs.push(solid.clone()) } let (mut seen, mut c) = (HashSet::new(), vec![]);
    for (i, q) in qs.iter().enumerate() {
        if *q == solid && !c.is_empty() { break } for m in search(kind, q)? { let id = m["id"].as_str().unwrap_or("").to_string(); if !id.starts_with("tt") || !seen.insert(id) || crate::scan::skipped(m["name"].as_str().unwrap_or(""), Some(year(&m))) { continue } let s = alike(&n.title, m["name"].as_str().unwrap_or("")); let y = year(&m); let dy = match n.year { Some(a) if y > 0 => (a - y).abs(), _ => 0 }; /* the year can be a part of the title: Wonder Woman 1984, Reply 1988 */ let (s, dy) = match n.year.map(|a| alike(&format!("{} {a}", n.title), m["name"].as_str().unwrap_or(""))) { Some(z) if z > 0.97 && s < 0.97 => (z, 0), _ => (s, dy) }; let at = c.len(); let rank = at.min(12) as f64 * 0.004; c.push((s - 0.12 * dy.min(5) as f64 - rank, s, dy, m, at)) }
        if i >= 1 && c.iter().any(|x| x.1 > 0.95 && x.2 <= 1) { break }
    }
    c.sort_by(|a, b| b.0.total_cmp(&a.0)); c.truncate(6); let mut good: Vec<(f64, Value)> = vec![]; let mut twins: Vec<(usize, f64, Value)> = vec![]; let mut exact = vec![]; let mut all = vec![];
    for (sc, s, dy, m, at) in c { let x = match meta(kind, m["id"].as_str().unwrap()) { Ok(x) => x, Err(e) if e == "404" || e == "not found" => continue, Err(e) => { if s > 0.88 { return Err(e) } continue } }; let real = secs / 60.; let off = minutes(&x).map(|r| (r as f64 - real).abs()); let y0 = year(&x);
        let fits = if kind == "show" { s > 0.97 && (n.year.is_none() || dy <= 1) && has_ep(&x, n) } else { match off { _ if n.year.is_some() && dy > 1 => false, Some(o) if real > 0. => (s > 0.97 && dy == 0 && o <= 45.) || (s > 0.88 && o <= 12.) || (s > 0.55 && dy == 0 && n.year.is_some() && o <= 3.), _ => s > 0.97 && dy <= 1 } };
        if fits && kind == "movie" && s > 0.97 && dy == 0 && n.year.is_some() { let pal = minutes(&x).map_or(99., |r| (r as f64 * 0.96 - real).abs()); twins.push((at, off.unwrap_or(99.).min(pal), x.clone())) }
        if fits { good.push((sc * 10. - off.unwrap_or(30.) / 12. - if y0 == 0 { 3. } else { 0. } + x["imdbRating"].as_str().map_or(-1., |_| 0.), x.clone())) } if s > 0.97 && dy == 0 && n.year.is_some() && y0 > 0 && kind == "movie" { exact.push(x.clone()) } all.push(x) }
    if good.is_empty() && exact.len() == 1 { return Ok(Found::Sure(exact.remove(0))) } // a longer or shorter cut of the one film with that name and year
    good.sort_by(|a, b| b.0.total_cmp(&a.0));
    if twins.len() > 1 && good.first().is_some_and(|g| twins.iter().any(|t| t.2["id"] == g.1["id"])) { if let Some(t) = twins.iter().filter(|t| t.1 <= 6.).min_by_key(|t| t.0) { return Ok(Found::Sure(t.2.clone())) } }
    Ok(match good.len() { 0 => Found::Maybe(all), 1 => Found::Sure(good.remove(0).1), _ if good[0].0 - good[1].0 > 1. || kind == "movie" && good[0].0 > good[1].0 + 0.02 => Found::Sure(good.remove(0).1), _ => Found::Maybe(good.into_iter().map(|x| x.1).collect()) })
}
fn has_ep(m: &Value, n: &Named) -> bool { if let Some(y) = n.season.filter(|y| *y >= 1900) { let d = format!("{y}-{:02}-{:02}", n.episode.unwrap_or(0) / 100, n.episode.unwrap_or(0) % 100); return m["videos"].as_array().is_some_and(|v| v.iter().any(|e| e["released"].as_str().or(e["firstAired"].as_str()).is_some_and(|r| r.starts_with(&d)))) } m["videos"].as_array().is_some_and(|v| v.iter().any(|e| e["season"].as_u64() == n.season.map(u64::from) && (e["episode"].as_u64().or(e["number"].as_u64())) == n.episode.map(u64::from) && (n.ep_title.is_empty() || alike(&n.ep_title, e["name"].as_str().or(e["title"].as_str()).unwrap_or("")) > 0.5 || !v.iter().any(|z| alike(&n.ep_title, z["name"].as_str().or(z["title"].as_str()).unwrap_or("")) > 0.9)))) }

/// The part of a title the screens use.
pub fn card(kind: &str, x: &Value) -> Value {
    let list = |k: &str| x[k].as_array().filter(|a| !a.is_empty()).cloned(); let g: Vec<Value> = list("genres").or(list("genre")).unwrap_or_default().into_iter().take(3).collect();
    let tr: Vec<Value> = x["trailers"].as_array().map(|a| a.iter().filter_map(|t| t["source"].as_str().map(|s| json!(s))).take(3).collect()).unwrap_or_default();
    let tm = x["moviedb_id"].as_u64().map(|n| n.to_string()).or(x["moviedb_id"].as_str().map(str::to_string));
    let mut t = json!({"id": x["id"].as_str().or(x["imdb_id"].as_str()), "t": x["name"], "y": year(x), "k": kind, "r": x["imdbRating"].as_str().and_then(|s| s.parse::<f64>().ok()), "m": minutes(x), "g": g, "d": x["description"].as_str().filter(|d| { let l = d.to_lowercase(); !(l.starts_with("plot unknown") || l.starts_with("plot is unknown") || l.starts_with("plot kept under") || l == "n/a") }).unwrap_or(""), "rel": x["released"].as_str().map(|s| &s[..s.len().min(10)]), "tr": tr, "tm": tm});
    if kind == "show" { let mut s = HashSet::new(); let eps: Vec<Value> = x["videos"].as_array().map(|v| v.iter().filter_map(|e| { let n = e["season"].as_u64()?; if n == 0 { return None } s.insert(n); Some(json!({"s": n, "e": e["episode"].as_u64().or(e["number"].as_u64())?, "t": e["name"].as_str().or(e["title"].as_str()).unwrap_or(""), "d": e["overview"].as_str().or(e["description"].as_str()).unwrap_or(""), "th": e["thumbnail"], "a": e["released"].as_str().or(e["firstAired"].as_str()).unwrap_or("")})) }).collect()).unwrap_or_default(); t["seasons"] = json!(s.len()); t["eps"] = json!(eps) }
    crate::people::facts(x, &mut t); t
}

/// The moment Wikidata may be asked again, in seconds since 1970. Kept in the database between starts.
pub static WIKI_AFTER: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
pub fn wiki_wait() -> i64 { (WIKI_AFTER.load(std::sync::atomic::Ordering::SeqCst) - crate::store::now()).max(0) }
/// Asks Wikidata one question. It allows apps one a minute, and says how long to wait when it is too busy.
/// Both are followed exactly: while waiting, this returns at once without asking.
fn sparql(q: &str) -> Result<Vec<Value>, String> {
    use std::sync::atomic::Ordering::SeqCst;
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if off() || wiki_wait() > 65 { return Err("Wikidata asked to wait".into()) }
    std::thread::sleep(Duration::from_secs(wiki_wait() as u64));
    let u = format!("https://query.wikidata.org/sparql?format=json&query={}", enc(q));
    WIKI_AFTER.store(crate::store::now() + 62, SeqCst);
    let mut r = WEB.get(&u).header("User-Agent", WHO).config().http_status_as_error(false).timeout_global(Some(Duration::from_secs(60))).build().call().map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        let w = r.headers().get("retry-after").and_then(|h| h.to_str().ok()).and_then(|h| h.parse::<i64>().ok()).unwrap_or(300).clamp(62, 6 * 3600);
        WIKI_AFTER.store(crate::store::now() + w + 5, SeqCst);
        return Err(format!("Wikidata is busy ({})", r.status().as_u16()));
    }
    let v: Value = r.body_mut().with_config().limit(20 << 20).read_json().map_err(|e| e.to_string())?;
    Ok(v["results"]["bindings"].as_array().cloned().unwrap_or_default())
}
/// List files only hold TMDB numbers. Wikidata knows which IMDb title each one is.
pub fn from_tmdb(kind: &str, ids: &[String]) -> HashMap<String, String> {
    let p = if kind == "show" { "P4983" } else { "P4947" };
    let mut o = HashMap::new();
    for part in ids.chunks(300) {
        let v = part.iter().filter(|i| i.bytes().all(|b| b.is_ascii_digit())).map(|i| format!("\"{i}\"")).collect::<Vec<_>>().join(" ");
        if let Ok(r) = sparql(&format!("SELECT ?t ?i WHERE {{ VALUES ?t {{ {v} }} ?m wdt:{p} ?t; wdt:P345 ?i. }}")) {
            for b in r {
                let i = cell(&b, "i");
                if i.starts_with("tt") { o.entry(cell(&b, "t")).or_insert(i); }
            }
        }
    }
    o
}
fn cell(b: &Value, k: &str) -> String { b[k]["value"].as_str().unwrap_or("").rsplit("/entity/").next().unwrap_or("").to_string() }
/// Which film series each title belongs to, from Wikidata, with every film of those series.
/// Returns id -> (series id, name) and (series id, imdb id) for all members.
pub type Series = (HashMap<String, (String, String)>, Vec<(String, String)>);
pub fn collections(ids: &[String]) -> Result<Series, String> {
    let (mut of, mut names, mut films) = (vec![], HashMap::new(), HashSet::new());
    for part in ids.chunks(300) { let v = part.iter().map(|i| format!("\"{i}\"")).collect::<Vec<_>>().join(" ");
        for b in sparql(&format!("SELECT DISTINCT ?i ?s ?l WHERE {{ VALUES ?i {{ {v} }} VALUES ?k {{ wd:Q24856 wd:Q13593818 }} ?m wdt:P345 ?i; wdt:P179 ?s. ?s wdt:P31 ?k; rdfs:label ?l. FILTER(LANG(?l)=\"en\") }}"))? { let l = cell(&b, "l"); if ["Universe", "Phase ", "Greatest", "Saga"].iter().any(|x| l.contains(x)) { continue } names.insert(cell(&b, "s"), l); of.push((cell(&b, "i"), cell(&b, "s"))) } }
    let all: Vec<String> = names.keys().cloned().collect();
    for part in all.chunks(200) { let v = part.iter().map(|s| format!("wd:{s}")).collect::<Vec<_>>().join(" "); for b in sparql(&format!("SELECT DISTINCT ?s ?i WHERE {{ VALUES ?s {{ {v} }} ?f wdt:P179 ?s; wdt:P345 ?i. }}"))? { films.insert((cell(&b, "s"), cell(&b, "i"))); } }
    let size = |s: &str| films.iter().filter(|f| f.0 == s).count(); let mut out: HashMap<String, (String, String)> = HashMap::new();
    for (i, s) in of { let n = size(&s); if !(2..=30).contains(&n) { continue } if out.get(&i).is_none_or(|o| size(&o.0) > n) { out.insert(i, (s.clone(), names[&s].clone())); } }
    let used: HashSet<String> = out.values().map(|v| v.0.clone()).collect(); Ok((out, films.into_iter().filter(|f| used.contains(&f.0)).collect()))
}
pub fn directors(ids: &[String]) -> Result<Vec<(String, String)>, String> {
    let v = ids.iter().map(|i| format!("\"{i}\"")).collect::<Vec<_>>().join(" ");
    let r = sparql(&format!("SELECT DISTINCT ?l ?p WHERE {{ VALUES ?i {{ {v} }} ?m wdt:P345 ?i; wdt:P57 ?d. ?d wdt:P18 ?p; rdfs:label ?l. FILTER(LANG(?l) IN (\"en\", \"mul\")) }}"))?;
    Ok(r.iter().map(|b| (cell(b, "l"), cell(b, "p"))).collect())
}
#[cfg(test)] mod tests { use super::*;
    #[test] fn only_ordinary_addresses() {
        for u in ["https://image.tmdb.org/a.jpg", "http://episodes.metahub.space/tt1/1/1/w780.jpg", "https://subs5.strem.io/en/download/x?y=1"] { assert!(ordinary(u), "{u}") }
        for u in ["http://localhost/a", "http://127.0.0.1/a", "http://172.16.5.4/a", "https://router.local/a", "https://a@b.com/x", "https://b.com:8080/x", "file:///c:/x", "http://[::1]/a", "http://nas/a", "ftp://a.com/x", "http://2130706433/"] { assert!(!ordinary(u), "{u}") }
    }
    /// Uses the internet: cargo test -- --ignored
    #[test] #[ignore] fn finds_collections() { let (c, m) = collections(&["tt0088763".into(), "tt0468569".into(), "tt1431045".into(), "tt0330373".into()]).unwrap(); println!("{c:?} {}", m.len()); assert_eq!(c["tt0088763"].1, "Back to the Future"); assert_eq!(c["tt0330373"].1, "Harry Potter"); assert!(m.len() > 14); }
}
