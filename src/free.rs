use crate::{media, net, open, scan, store::now, tidy, App};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
    time::{Duration, SystemTime},
};
use tauri::{AppHandle, Emitter, Manager};

const SITE: &str = "https://archive.org";
static ON: Mutex<Option<HashMap<String, Arc<AtomicBool>>>> = Mutex::new(None);

fn site() -> String {
    std::env::var_os("AFTERGLOW_TEST").and(std::env::var("AFTERGLOW_FREE").ok()).unwrap_or_else(|| SITE.into())
}

fn last_year(secs: i64) -> i32 {
    (1970. + secs as f64 / 31_556_952.) as i32 - 96
}

fn bare(t: &str) -> String {
    let cut = t.find(['(', '[']).filter(|i| *i > 2).unwrap_or(t.len());
    let s = t[..cut].trim();
    s.rsplit_once(' ').filter(|(_, y)| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit())).map_or(s, |x| x.0).trim_end_matches([',', '-', ' ']).to_string()
}

fn group(n: &str) -> bool {
    let l = n.to_lowercase();
    ["yts", "yify", "rarbg", "ettv", "eztv", "tgx", "www."].iter().any(|w| l.contains(w))
}

fn other(n: &str) -> bool {
    let l = format!(" {} ", n.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " "));
    ["esp", "spanish", "español", "castellano", "german", "deutsch", "french", "vostfr", "italian", "ita", "rus", "russian", "portuguese", "legendado", "dublado", "polski", "napisy", "turkish", "hindi"].iter().any(|w| l.contains(&format!(" {w} ")))
}

fn num(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.)
}

fn best(id: &str, files: &[Value], mins: f64) -> Option<(f64, Value)> {
    files
        .iter()
        .filter_map(|f| {
            let name = f["name"].as_str()?;
            let (size, len, high) = (num(&f["size"]), num(&f["length"]), num(&f["height"]));
            let ok = name.to_lowercase().ends_with(".mp4") && !group(name) && size > 6e6 && size < 6e9 && len > 60. && (mins <= 0. || (len / 60. / mins > 0.6 && len / 60. / mins < 1.6));
            ok.then(|| (high.min(1080.) * 10. + (size / 1e9).min(3.) - if other(name) || other(id) { 9000. } else { 0. } - if size > 3.5e9 { 4000. } else { 0. }, json!({"u": format!("{}/download/{id}/{}", site(), name.split('/').map(net::enc).collect::<Vec<_>>().join("/")), "size": size, "h": high})))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

fn find(title: &str, year: i32, mins: f64) -> Result<Option<Value>, String> {
    if year < 1888 || year > last_year(now()) || title.trim().is_empty() {
        return Ok(None);
    }
    let q = format!("title:(\"{}\") AND mediatype:movies AND licenseurl:*publicdomain* AND year:[{} TO {}]", title.replace(['"', '\\'], " "), year - 1, year + 1);
    let v = net::get(&format!("{}/advancedsearch.php?q={}&fl%5B%5D=identifier&fl%5B%5D=title&fl%5B%5D=licenseurl&sort%5B%5D=downloads+desc&rows=20&output=json", site(), net::enc(&q)))?;
    let mut top: Option<(f64, Value)> = None;
    let fits = v["response"]["docs"].as_array().into_iter().flatten().filter(|d| {
        d["licenseurl"].as_str().is_some_and(|l| l.contains("publicdomain")) && d["title"].as_str().is_some_and(|t| !group(t) && media::alike(&bare(t), title) > 0.9)
    });
    for d in fits.take(6) {
        let Some(id) = d["identifier"].as_str().filter(|i| !group(i) && i.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))) else { continue };
        let Ok(m) = net::get(&format!("{}/metadata/{id}/files", site())) else { continue };
        if let Some(b) = m["result"].as_array().and_then(|f| best(id, f, mins)) {
            if top.as_ref().is_none_or(|t| b.0 > t.0 + 1.) {
                top = Some(b);
            }
        }
    }
    Ok(top.map(|t| t.1))
}

fn fetch(app: &AppHandle, id: &str, u: &str, size: u64, part: &Path, stop: &AtomicBool) -> Result<(), String> {
    let web: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(40))).user_agent("Afterglow/0.1 (movie library)").build().into();
    let mut f = fs::File::create(part).map_err(|e| e.to_string())?;
    let (mut have, mut told, mut shown, mut tries) = (0u64, 0, false, 0);
    let mut buf = vec![0u8; 1 << 17];
    while have < size {
        if stop.load(Ordering::SeqCst) {
            return Err("stopped".into());
        }
        let got = web.get(u).header("Range", &format!("bytes={have}-")).call();
        let mut r = match got {
            Ok(r) if r.status().as_u16() == 206 || have == 0 => r,
            _ if tries < 6 => {
                tries += 1;
                std::thread::sleep(Duration::from_secs(tries * 2));
                continue;
            }
            Ok(_) => return Err("The download could not go on where it stopped".into()),
            Err(e) => return Err(e.to_string()),
        };
        let mut body = r.body_mut().as_reader();
        loop {
            if stop.load(Ordering::SeqCst) {
                return Err("stopped".into());
            }
            let n = match body.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n.min((size - have) as usize),
            };
            f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            have += n as u64;
            tries = 0;
            if !shown && have > 6 << 20 {
                shown = true;
                let _ = f.flush();
                scan::check(app, false);
            }
            let pc = have * 100 / size;
            if pc > told {
                told = pc;
                let _ = app.emit("free", json!([id, pc]));
            }
            if have >= size {
                break;
            }
        }
        if have < size {
            tries += 1;
            if tries > 6 {
                return Err("The connection broke".into());
            }
            std::thread::sleep(Duration::from_secs(tries));
        }
    }
    f.sync_all().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn free_get(app: AppHandle, id: String, title: String, year: i32, mins: f64) -> Result<Value, String> {
    let root = PathBuf::from(app.state::<App>().store.kv("folder").unwrap_or_default());
    if !root.is_dir() {
        return Err("Choose your movie folder first".into());
    }
    let Some(v) = find(&title, year, mins)? else { return Ok(Value::Null) };
    let size = v["size"].as_f64().unwrap_or(0.);
    if open::disk(&root.to_string_lossy()).and_then(|d| d["free"].as_f64()).is_some_and(|g| g < size / 1e9 + 1.) {
        return Err(format!("There is not enough room for {:.1} GB on that drive", size / 1e9));
    }
    let name = format!("{} ({year})", tidy::clean(&title));
    let dir = root.join(&name);
    let (part, whole) = (dir.join(format!("{name}.mp4.part")), dir.join(format!("{name}.mp4")));
    if whole.exists() {
        return Err("It is already in your movie folder".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut g = ON.lock().unwrap_or_else(|e| e.into_inner());
        let m = g.get_or_insert_with(HashMap::new);
        if m.contains_key(&id) {
            return Err("It is already downloading".into());
        }
        m.insert(id.clone(), stop.clone());
    }
    let made = !dir.exists();
    let ready = fs::create_dir_all(&dir).map_err(|e| e.to_string());
    if let Err(e) = ready {
        ON.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|m| m.remove(&id));
        return Err(e);
    }
    let u = v["u"].as_str().unwrap_or("").to_string();
    std::thread::spawn(move || {
        let r = fetch(&app, &id, &u, size as u64, &part, &stop).and_then(|_| fs::rename(&part, &whole).map_err(|e| e.to_string()));
        if r.is_ok() {
            if let Ok(f) = fs::File::options().write(true).open(&whole) {
                let _ = f.set_modified(SystemTime::now() - Duration::from_secs(600));
            }
        } else {
            let _ = fs::remove_file(&part);
            if made {
                let _ = fs::remove_dir(&dir);
            }
        }
        ON.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|m| m.remove(&id));
        let _ = app.emit("free", json!([id, if r.is_ok() { 101 } else { -1 }, r.err().filter(|e| e != "stopped")]));
        scan::check(&app, true);
    });
    Ok(v)
}

#[tauri::command]
pub fn free_stop(id: String) {
    if let Some(s) = ON.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&id)) {
        s.store(true, Ordering::SeqCst);
    }
}

#[tauri::command]
pub fn region() -> String {
    let mut b = [0u16; 8];
    let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultGeoName(b.as_mut_ptr(), 8) };
    let s = String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize]);
    if s.len() == 2 && s.bytes().all(|c| c.is_ascii_uppercase()) { s } else { "US".into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_old_ones() {
        assert_eq!((last_year(1_798_700_000), last_year(1_798_800_000)), (1930, 1931));
        assert!(find("Alien", 1979, 117.).unwrap().is_none() && find("", 1920, 0.).unwrap().is_none());
    }
    #[test]
    fn names() {
        for (a, b) in [("The Lost World (1925), 1080p, Blu Ray", "The Lost World"), ("The Lost World 1925", "The Lost World"), ("The Kid", "The Kid"), ("Safety Last! [HD]", "Safety Last!")] {
            assert_eq!(bare(a), b);
        }
        assert!(group("The.Lost.World.1925.1080p.x264-[YTS.AM].mp4") && !group("lost_world.mp4"));
    }
    #[test]
    fn picks() {
        let f = |n: &str, h: i32, l: i32| json!({"name": n, "size": "900000000", "length": l.to_string(), "height": h.to_string()});
        let r = best("x", &[f("a 1.mp4", 480, 5400), f("b.mp4", 1080, 5400), f("trailer.mp4", 2160, 120), f("c.avi", 1080, 5400), f("d-YTS.mp4", 1080, 5400)], 95.).unwrap().1;
        assert!(r["u"].as_str().unwrap().ends_with("/download/x/b.mp4"));
        assert!(best("x", &[f("a.mp4", 480, 600)], 95.).is_none());
        let r = best("x", &[f("a (Esp).mp4", 1080, 5400), f("b.mp4", 480, 5400)], 95.).unwrap().1;
        assert!(r["u"].as_str().unwrap().ends_with("/b.mp4") && !other("Esperanza"));
    }
    #[test]
    #[ignore]
    fn asks_the_archive() {
        for (t, y, m) in [("The Lost World", 1925, 104.), ("The General", 1926, 78.), ("Nosferatu", 1922, 94.), ("Safety Last!", 1923, 73.), ("A Trip to the Moon", 1902, 13.), ("The Kid", 1921, 68.)] {
            println!("{t}: {:?}", find(t, y, m));
        }
    }
}
