use crate::{extras, media, roots, scan, soon, store::{FileRow, Store}, App};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, HashSet}, path::{Path, PathBuf}, sync::atomic::Ordering};
use tauri::{AppHandle, Emitter, Manager};

type Step = (String, String);

#[derive(Default, Debug)]
struct Item {
    id: String,
    t: String,
    steps: Vec<Step>,
    files: Vec<Step>,
    skip: Option<&'static str>,
}

pub fn clean(t: &str) -> String {
    let s: String = t.replace(": ", " - ").replace([':', '/', '\\', '|'], "-").chars().filter(|c| !matches!(c, '<' | '>' | '"' | '?' | '*') && !c.is_control()).take(110).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.trim_end_matches(['.', ' ']).to_string()
}

fn torrents() -> HashSet<String> {
    let mut o = HashSet::new();
    let Some(d) = std::env::var_os("LOCALAPPDATA").map(|a| PathBuf::from(a).join("qBittorrent").join("BT_backup")) else { return o };
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let Ok(b) = std::fs::read(e.path()) else { continue };
        for key in [&b"4:name"[..], b"15:qBt-contentPath"] {
            for i in b.windows(key.len()).enumerate().filter(|x| x.1 == key).map(|x| x.0 + key.len()) {
                let n: String = b[i..].iter().take(5).take_while(|c| c.is_ascii_digit()).map(|c| *c as char).collect();
                let s = i + n.len() + 1;
                if let Some(v) = n.parse::<usize>().ok().and_then(|n| b.get(s..s + n)) {
                    o.insert(String::from_utf8_lossy(v).to_lowercase());
                }
            }
        }
    }
    o
}

fn split(rel: &str) -> (&str, &str) {
    rel.rsplit_once('\\').unwrap_or(("", rel))
}

fn join(d: &str, n: &str) -> String {
    if d.is_empty() { n.into() } else { format!("{d}\\{n}") }
}

fn at(root: &Path, d: &str) -> PathBuf {
    if d.ends_with(':') { PathBuf::from(format!("{d}\\")) } else { root.join(d) }
}

fn beside(root: &Path, rel: &str) -> Vec<(String, String)> {
    let (d, n) = split(rel);
    let stem = n.rsplit_once('.').map_or(n, |x| x.0).to_lowercase();
    let other = crate::remove::longer(&at(root, d), &stem);
    std::fs::read_dir(at(root, d)).into_iter().flatten().flatten().filter_map(|e| {
        let f = e.file_name().to_string_lossy().into_owned();
        if !e.path().is_file() || f.eq_ignore_ascii_case(n) {
            return None;
        }
        let low = f.to_lowercase();
        let rest = low.strip_prefix(&stem).filter(|r| crate::local::belongs(r) && !other.iter().any(|o| crate::local::of(&low, o)))?;
        let ext = rest.rsplit('.').next().unwrap_or("");
        ["srt", "sub", "idx", "ass", "ssa", "vtt", "sup", "smi", "nfo", "jpg", "jpeg", "png", "webp"].contains(&ext).then(|| (join(d, &f), f[f.len() - rest.len()..].to_string()))
    }).collect()
}

fn videos(d: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        let low = e.file_name().to_string_lossy().to_lowercase();
        if p.is_dir() {
            if depth < 5 && !scan::EXTRAS.contains(&low.as_str()) {
                videos(&p, depth + 1, out);
            }
        } else if media::VIDEO.contains(&low.rsplit('.').next().unwrap_or("")) && !scan::sample(&low) {
            out.push(p);
        }
    }
}

fn label(f: &FileRow) -> &'static str {
    match f.q.as_str() { "4K" => "4K", "HD" => "HD", _ => "SD" }
}

fn moves(root: &Path, f: &FileRow, dir: &str, name: &str) -> (Vec<Step>, Step) {
    let (d, n) = split(&f.path);
    let ext = n.rsplit_once('.').map_or("", |x| x.1);
    let new = format!("{name}.{ext}");
    let side = beside(root, &f.path);
    let mut v = vec![];
    videos(&at(root, d), 0, &mut v);
    let top = split(roots::inner(&f.path)).0;
    let own = !top.is_empty() && !top.contains('\\') && v.len() == 1 && !roots::stop(root, Path::new(d));
    let mut s = vec![];
    if own {
        for (a, rest) in side {
            s.push((a, join(d, &format!("{name}{rest}"))));
        }
        s.push((f.path.clone(), join(d, &new)));
        s.push((d.to_string(), dir.to_string()));
    } else {
        for (a, rest) in side {
            s.push((a, join(dir, &format!("{name}{rest}"))));
        }
        s.push((f.path.clone(), join(dir, &new)));
    }
    s.retain(|(a, b)| a != b);
    (s, (f.path.clone(), join(dir, &new)))
}

fn items(s: &Store, root: &Path) -> Vec<Item> {
    let files = s.files();
    let busy = torrents();
    let wait = soon::all();
    let mut by: BTreeMap<String, Vec<&FileRow>> = BTreeMap::new();
    for f in files.iter().filter(|f| f.state == "ok") {
        if let Some(i) = &f.id {
            by.entry(i.clone()).or_default().push(f);
        }
    }
    let mut out = vec![];
    let on: HashSet<String> = roots::all(s).into_iter().filter(|r| Path::new(r).is_dir()).collect();
    let mut taken: HashSet<String> = HashSet::new();
    for (id, mut v) in by {
        let Some(t) = s.title(&id) else { continue };
        let title = t["t"].as_str().unwrap_or("").to_string();
        let year = t["y"].as_i64().filter(|y| *y > 0).map(|y| format!(" ({y})")).unwrap_or_default();
        let base = clean(&title);
        let mut it = Item { id: id.clone(), t: title, ..Default::default() };
        if base.is_empty() || v.iter().any(|f| !roots::of(s, &f.path).is_some_and(|r| on.contains(&r))) {
            continue;
        }
        let whole = format!("{base}{year}");
        v.sort_by_key(|f| (match f.q.as_str() { "4K" => 0, "HD" => 1, _ => 2 }, f.path.clone()));
        if t["k"] == "show" {
            for f in &v {
                let (Some(a), Some(b)) = (f.season, f.episode) else { continue };
                let more = media::with(&f.path, a, b).last().map(|n| format!("-E{n:02}")).unwrap_or_default();
                let et = t["eps"].as_array().and_then(|e| e.iter().find(|e| e["s"] == a && e["e"] == b)).and_then(|e| e["t"].as_str()).filter(|x| !x.is_empty() && !x.eq_ignore_ascii_case("tba")).map(|x| format!(" - {}", clean(x))).unwrap_or_default();
                let dir = format!("{}{whole}\\{}", roots::prefix(&f.path), if a == 0 { "Specials".into() } else { format!("Season {a:02}") });
                let name = format!("{base} - S{a:02}E{b:02}{more}{et}");
                let (d, n) = split(&f.path);
                let to = join(&dir, &format!("{name}.{}", n.rsplit_once('.').map_or("", |x| x.1)));
                let _ = d;
                for (x, rest) in beside(root, &f.path) {
                    it.steps.push((x, join(&dir, &format!("{name}{rest}"))));
                }
                it.steps.push((f.path.clone(), to.clone()));
                it.files.push((f.path.clone(), to));
            }
            it.steps.retain(|(a, b)| a != b);
            if files.iter().any(|f| f.state == extras::STATE && f.id.as_ref() == Some(&id)) {
                it.skip = Some("It has extra clips that belong to its folders");
            }
        } else {
            for (i, f) in v.iter().enumerate() {
                let mut name = whole.clone();
                if i > 0 {
                    name = format!("{whole} [{}]", label(f));
                    let mut n = 2;
                    while taken.contains(&name.to_lowercase()) {
                        name = format!("{whole} [{} {n}]", label(f));
                        n += 1;
                    }
                }
                taken.insert(name.to_lowercase());
                let (st, mv) = moves(root, f, &format!("{}{name}", roots::prefix(&f.path)), &name);
                it.steps.extend(st);
                it.files.push(mv);
            }
        }
        if it.steps.is_empty() {
            continue;
        }
        let tops: HashSet<String> = v.iter().map(|f| roots::inner(&f.path).split('\\').next().unwrap_or("").to_lowercase()).collect();
        if wait.iter().any(|r| r.id == id) {
            it.skip = Some("Part of it is still downloading");
        } else if tops.iter().any(|t| busy.iter().any(|b| b == t || b.replace('/', "\\").ends_with(&format!("\\{t}")))) {
            it.skip = Some("Your download program still uses it");
        } else if it.steps.iter().any(|(_, b)| root.join(b).as_os_str().len() > 245) {
            it.skip = Some("The new name would be too long for Windows");
        } else if it.skip.is_none() {
            let from: HashSet<String> = it.steps.iter().map(|x| x.0.to_lowercase()).collect();
            let mut seen = HashSet::new();
            if it.steps.iter().any(|(a, b)| !seen.insert(b.to_lowercase()) || root.join(b).exists() && !a.eq_ignore_ascii_case(b) && !from.contains(&b.to_lowercase())) {
                it.skip = Some("Something with that name is already there");
            }
        }
        out.push(it);
    }
    out.sort_by_key(|x| (x.skip.is_some(), x.t.to_lowercase()));
    out
}

fn step(root: &Path, a: &str, b: &str) -> Result<(), String> {
    let (x, y) = (root.join(a), root.join(b));
    if !x.exists() {
        return Err(format!("{a} isn't there any more"));
    }
    if y.exists() && !a.eq_ignore_ascii_case(b) {
        return Err(format!("{b} is already there"));
    }
    if let Some(p) = y.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&x, &y).map_err(|_| "A file is in use by another program".to_string())
}

fn sweep(root: &Path, rel: &str) {
    let mut d = Path::new(rel).parent();
    while let Some(p) = d.filter(|p| !p.as_os_str().is_empty() && !roots::stop(root, p)) {
        if std::fs::remove_dir(root.join(p)).is_err() {
            break;
        }
        d = p.parent();
    }
}

type Past = Vec<(u64, Vec<Step>)>;

fn past(v: &str) -> Past {
    serde_json::from_str(v).or_else(|_| serde_json::from_str::<Vec<Vec<Step>>>(v).map(|o| o.into_iter().map(|x| (0, x)).collect())).unwrap_or_default()
}

fn saved(s: &Store) -> Past {
    s.kv("tidy").map(|v| past(&v)).unwrap_or_default()
}

fn latest(p: &Past) -> usize {
    p.last().map_or(0, |l| p.iter().filter(|x| x.0 == l.0).count())
}

fn back(root: &Path, steps: &[Step]) -> Result<(usize, usize), String> {
    let (mut done, mut lost): (Vec<&Step>, usize) = (vec![], 0);
    for x in steps.iter().rev() {
        if !root.join(&x.1).exists() {
            lost += !root.join(&x.0).exists() as usize;
            continue;
        }
        if let Err(e) = step(root, &x.1, &x.0) {
            for y in done.iter().rev() {
                let _ = step(root, &y.0, &y.1);
            }
            return Err(e);
        }
        done.push(x);
    }
    for (_, b) in steps {
        sweep(root, b);
    }
    Ok((done.len(), lost))
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    let st = app.state::<App>();
    let r = PathBuf::from(st.store.kv("folder").unwrap_or_default());
    if !roots::any(&st.store) {
        return Err("The movie folder isn't there right now".into());
    }
    if roots::testing_only(&st.store) {
        return Err("A test copy only tidies made-up files".into());
    }
    if st.player.on.load(Ordering::SeqCst) {
        return Err("Close the player first".into());
    }
    crate::player::theme::hush();
    Ok(r)
}

pub fn plan(app: &AppHandle) -> Result<Value, String> {
    let st = app.state::<App>();
    let r = PathBuf::from(st.store.kv("folder").unwrap_or_default());
    if !roots::any(&st.store) {
        return Err("The movie folder isn't there right now".into());
    }
    let undo = latest(&saved(&st.store));
    Ok(json!({"undo": undo, "items": items(&st.store, &r).iter().map(|i| json!({"id": i.id, "t": i.t, "f": i.files, "skip": i.skip})).collect::<Vec<_>>()}))
}

fn tell(app: &AppHandle, id: &str, files: &[Step]) {
    let st = app.state::<App>();
    for (a, b) in files.iter().filter(|(a, b)| a != b) {
        st.store.move_file(a, b);
        let _ = app.emit("moved", (a, b));
    }
    if let Some(t) = scan::one(&st.store, id) {
        let _ = app.emit("title", t);
    }
}

pub fn go(app: &AppHandle, ids: &[String]) -> Result<Value, String> {
    let r = root(app)?;
    let _g = scan::hold().ok_or("ABA is checking your folder. Try again in a moment")?;
    let st = app.state::<App>();
    let todo: Vec<Item> = items(&st.store, &r).into_iter().filter(|i| i.skip.is_none() && ids.contains(&i.id)).collect();
    let (mut log, mut bad, mut good): (Past, Vec<String>, usize) = (saved(&st.store), vec![], 0);
    let turn = log.last().map_or(1, |x| x.0 + 1);
    let n = todo.len();
    for (k, i) in todo.iter().enumerate() {
        let _ = app.emit("scan", json!({"on": true, "msg": "Tidying", "done": k + 1, "all": n}));
        let mut done: Vec<Step> = vec![];
        log.push((turn, i.steps.clone()));
        st.store.kv_set("tidy", &json!(log).to_string());
        let res = i.steps.iter().try_for_each(|(a, b)| step(&r, a, b).map(|_| done.push((a.clone(), b.clone()))));
        if let Err(e) = res {
            for (a, b) in done.iter().rev() {
                let _ = step(&r, b, a);
            }
            for (_, b) in &i.steps {
                sweep(&r, b);
            }
            log.pop();
            st.store.kv_set("tidy", &json!(log).to_string());
            bad.push(format!("{}: {e}", i.t));
            continue;
        }
        for (a, _) in &i.steps {
            sweep(&r, a);
        }
        tell(app, &i.id, &i.files);
        good += 1;
    }
    let _ = app.emit("scan", json!({"on": false, "msg": "", "look": scan::look(&st.store)}));
    Ok(json!({"n": good, "bad": bad}))
}

pub fn undo(app: &AppHandle) -> Result<Value, String> {
    let r = root(app)?;
    let _g = scan::hold().ok_or("ABA is checking your folder. Try again in a moment")?;
    crate::player::theme::hush();
    let st = app.state::<App>();
    let mut keep = saved(&st.store);
    let (mut log, mut bad): (Vec<Vec<Step>>, Vec<String>) = (vec![], vec![]);
    let (first, mut n, mut lost) = (keep.len() - latest(&keep), 0, 0);
    let used: HashSet<Option<String>> = keep[first..].iter().flat_map(|x| x.1.iter().map(|x| roots::of(&st.store, &x.1))).collect();
    for u in used {
        match u {
            None => return Err("The folder of that tidy isn't in your list any more. Add it again first".into()),
            Some(u) if !Path::new(&u).is_dir() => return Err(format!("{u} isn't there right now. Is the drive connected?")),
            _ => {}
        }
    }
    for i in (first..keep.len()).rev() {
        match back(&r, &keep[i].1) {
            Ok((k, l)) => {
                n += (k > 0 || l == 0) as usize;
                lost += l;
                log.insert(0, keep.remove(i).1);
                st.store.kv_set("tidy", &json!(keep).to_string());
            }
            Err(e) => bad.push(e),
        }
    }
    let mut ids = HashSet::new();
    for f in st.store.files() {
        if r.join(&f.path).exists() {
            continue;
        }
        let mut p = f.path.clone();
        for steps in log.iter().rev() {
            for (a, b) in steps.iter().rev() {
                if p.eq_ignore_ascii_case(b) {
                    p = a.clone();
                } else if p.to_lowercase().starts_with(&format!("{}\\", b.to_lowercase())) {
                    p = format!("{a}{}", &p[b.len()..]);
                }
            }
        }
        if p != f.path && r.join(&p).exists() {
            st.store.move_file(&f.path, &p);
            let _ = app.emit("moved", (&f.path, &p));
            ids.extend(f.id.clone());
        }
    }
    for i in ids {
        if let Some(t) = scan::one(&st.store, &i) {
            let _ = app.emit("title", t);
        }
    }
    Ok(json!({"n": n, "bad": bad, "lost": lost}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_names() {
        assert_eq!(clean("Mission: Impossible"), "Mission - Impossible");
        assert_eq!(clean("Face/Off"), "Face-Off");
        assert_eq!(clean("Who Framed Roger Rabbit?"), "Who Framed Roger Rabbit");
        assert_eq!(clean("Paris, Texas..."), "Paris, Texas");
    }

    #[test]
    fn undo_takes_the_latest_tidy() {
        let p = past(r#"[[1,[["a","b"]]],[1,[["c","d"]]],[2,[["e","f"]]]]"#);
        assert_eq!((p.len(), latest(&p)), (3, 1));
        assert_eq!(latest(&p[..2].to_vec()), 2);
        let old = past(r#"[[["a","b"]],[["c","d"],["e","f"]]]"#);
        assert_eq!((old.len(), old[1].1.len(), latest(&old)), (2, 2, 2));
        assert_eq!(latest(&past("")), 0);
    }

    #[test]
    fn undo_is_all_or_nothing() {
        let r = std::env::temp_dir().join("aba-tidy-undo");
        let _ = std::fs::create_dir_all(r.join("New"));
        let _ = std::fs::create_dir_all(r.join("Old"));
        std::fs::write(r.join(r"New\New.mkv"), "x").unwrap();
        std::fs::write(r.join(r"Old\Old.mkv"), "other").unwrap();
        let steps: Vec<Step> = vec![(r"Loose.srt".into(), r"New\New.srt".into()), (r"Old\Old.mkv".into(), r"New\New.mkv".into())];
        assert!(back(&r, &steps).is_err());
        assert!(r.join(r"New\New.mkv").exists());
        assert_eq!(std::fs::read(r.join(r"Old\Old.mkv")).unwrap(), b"other");
        std::fs::remove_file(r.join(r"Old\Old.mkv")).unwrap();
        assert_eq!(back(&r, &steps), Ok((1, 1)));
        assert!(r.join(r"Old\Old.mkv").exists() && !r.join("New").exists());
        let _ = std::fs::remove_file(r.join(r"Old\Old.mkv"));
    }

    #[test]
    fn a_whole_drive() {
        let r = Path::new(r"M:\films");
        assert_eq!((at(r, "D:"), at(r, r"D:\TV"), at(r, "Heat"), at(r, "")), (PathBuf::from(r"D:\"), PathBuf::from(r"D:\TV"), PathBuf::from(r"M:\films\Heat"), PathBuf::from(r"M:\films\")));
        assert_eq!(join(split(r"D:\x.mkv").0, "y.mkv"), r"D:\y.mkv");
    }

    #[test]
    fn stays_in_its_own_folder() {
        let _l = roots::lock();
        let d = std::env::temp_dir().join(format!("aba-tidy-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (a, b) = (d.join("main"), d.join("more"));
        for f in [a.join("One.2001.mp4"), b.join(r"Heat.1995.1080p\Heat.1995.mkv"), b.join("Loose.2001.mp4"), b.join("Loose.2001.srt"), b.join(r"dark\Dark.S01E01.mkv")] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, "x").unwrap();
        }
        let s = Store::open(&d.join("x.db")).unwrap();
        s.kv_set("folder", &a.to_string_lossy());
        let m = b.to_string_lossy().into_owned();
        s.kv_set("folders", &json!([m]).to_string());
        roots::load(&s);
        let key = |r: &str| format!("{m}\\{r}");
        let put = |p: String, id: &str, se: Option<u32>, e: Option<u32>| s.put_file(&FileRow { path: p, id: Some(id.into()), state: "ok".into(), season: se, episode: e, ..Default::default() });
        put("One.2001.mp4".into(), "a", None, None);
        put(key(r"Heat.1995.1080p\Heat.1995.mkv"), "b", None, None);
        put(key("Loose.2001.mp4"), "c", None, None);
        put(key(r"dark\Dark.S01E01.mkv"), "d", Some(1), Some(1));
        for (i, t, y, k) in [("a", "One", 2001, "movie"), ("b", "Heat", 1995, "movie"), ("c", "Loose", 2001, "movie"), ("d", "Dark", 2017, "show")] {
            s.put_title(i, &json!({"id": i, "t": t, "y": y, "k": k}));
        }
        let it = items(&s, &a);
        let to = |i: &str| it.iter().find(|x| x.id == i).unwrap().files[0].1.clone();
        assert_eq!(to("a"), r"One (2001)\One (2001).mp4");
        assert_eq!(to("b"), key(r"Heat (1995)\Heat (1995).mkv"));
        assert_eq!(to("c"), key(r"Loose (2001)\Loose (2001).mp4"));
        assert_eq!(to("d"), key(r"Dark (2017)\Season 01\Dark - S01E01.mkv"));
        for i in &it {
            i.steps.iter().for_each(|(x, y)| step(&a, x, y).unwrap());
            i.steps.iter().for_each(|(x, _)| sweep(&a, x));
        }
        assert!(b.join(r"Heat (1995)\Heat (1995).mkv").exists() && b.join(r"Loose (2001)\Loose (2001).srt").exists() && !b.join("dark").exists());
        for i in it.iter().rev() {
            assert_eq!(back(&a, &i.steps).unwrap().1, 0);
        }
        assert!(b.join(r"Heat.1995.1080p\Heat.1995.mkv").exists() && b.join("Loose.2001.srt").exists() && b.join(r"dark\Dark.S01E01.mkv").exists() && !b.join("Loose (2001)").exists());
        std::fs::remove_dir_all(&b).unwrap();
        assert_eq!(items(&s, &a).len(), 1);
        s.kv_set("folders", "[]");
        roots::load(&s);
        drop(s);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn moves_with_its_subtitles() {
        let r = std::env::temp_dir().join("aba-tidy-test");
        let _ = std::fs::create_dir_all(r.join("Heat.1995.1080p"));
        for f in [r"Heat.1995.1080p\Heat.1995.mkv", r"Heat.1995.1080p\Heat.1995.en.srt", "Loose.2001.mp4", "Loose.2001.srt"] {
            std::fs::write(r.join(f), "x").unwrap();
        }
        let f = |p: &str| FileRow { path: p.into(), ..Default::default() };
        let (s, m) = moves(&r, &f(r"Heat.1995.1080p\Heat.1995.mkv"), "Heat (1995)", "Heat (1995)");
        assert_eq!(m.1, r"Heat (1995)\Heat (1995).mkv");
        assert_eq!(s.last().unwrap(), &("Heat.1995.1080p".to_string(), "Heat (1995)".to_string()));
        assert!(s.contains(&(r"Heat.1995.1080p\Heat.1995.en.srt".into(), r"Heat.1995.1080p\Heat (1995).en.srt".into())));
        let (s, _) = moves(&r, &f("Loose.2001.mp4"), "Loose (2001)", "Loose (2001)");
        std::fs::write(r.join("Loose.2001.4K.mp4"), "x").unwrap();
        std::fs::write(r.join("Loose.2001.4K.srt"), "x").unwrap();
        assert_eq!(beside(&r, "Loose.2001.mp4").len(), 1);
        assert_eq!(beside(&r, "Loose.2001.4K.mp4").len(), 1);
        for f in ["Loose.2001-poster.jpg", "Loose.2001.nfo", "Loose.2001.4K-poster.jpg", "Loose.2001.4K-fanart.png", "Loose.2001-posters.jpg", "poster.jpg"] {
            std::fs::write(r.join(f), "x").unwrap();
        }
        let n = |p: &str| { let mut v: Vec<String> = beside(&r, p).into_iter().map(|x| x.1).collect(); v.sort(); v };
        assert_eq!(n("Loose.2001.mp4"), ["-poster.jpg", ".nfo", ".srt"]);
        assert_eq!(n("Loose.2001.4K.mp4"), ["-fanart.png", "-poster.jpg", ".srt"]);
        for f in ["Loose.2001-poster.jpg", "Loose.2001.nfo", "Loose.2001.4K-poster.jpg", "Loose.2001.4K-fanart.png", "Loose.2001-posters.jpg", "poster.jpg", "Loose.2001.4K.mp4", "Loose.2001.4K.srt"] {
            let _ = std::fs::remove_file(r.join(f));
        }
        assert_eq!(s, [("Loose.2001.srt".to_string(), r"Loose (2001)\Loose (2001).srt".to_string()), ("Loose.2001.mp4".to_string(), r"Loose (2001)\Loose (2001).mp4".to_string())]);
    }
}
