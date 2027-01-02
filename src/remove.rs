use crate::{extras, media, roots, scan, soon, store::{FileRow, Store}, App};
use serde_json::{json, Value};
use std::{collections::HashSet, os::windows::{ffi::OsStrExt, fs::MetadataExt}, path::{Path, PathBuf}, sync::atomic::Ordering};
use tauri::{AppHandle, Emitter, Manager};

const ALONG: &[&str] = &["srt", "sub", "idx", "ass", "ssa", "vtt", "sup", "smi", "nfo", "txt", "jpg", "jpeg", "png", "webp", "url", "website", "md5", "sfv", "torrent"];

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn locate(s: &Store, id: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let root = PathBuf::from(s.kv("folder").unwrap_or_default());
    let mut v: Vec<PathBuf> = s.files().into_iter().filter(|f| f.id.as_deref() == Some(id) && f.state != extras::STATE).map(|f| root.join(f.path)).collect();
    v.extend(soon::all().into_iter().filter(|r| r.id == id).map(|r| root.join(r.path)));
    let first = v.iter().find(|p| p.exists()).cloned().ok_or("Its files aren't there. Is the drive connected?")?;
    let mut top = first.parent().map(PathBuf::from).unwrap_or_default();
    let all = roots::all(s);
    while !v.iter().all(|p| p.starts_with(&top)) && !roots::edge(&all, &top) && top.pop() {}
    let (arg, shown) = if v.len() == 1 || roots::edge(&all, &top) { (format!("/select,\"{}\"", first.display()), first) } else { (format!("\"{}\"", top.display()), top) };
    if std::env::var_os("ABA_TEST").is_none() {
        std::process::Command::new(crate::open::tool("explorer.exe")).raw_arg(arg).spawn().map_err(|e| e.to_string())?;
    }
    Ok(shown.to_string_lossy().into_owned())
}

fn ours(d: &Path, del: &HashSet<PathBuf>, depth: u8, extra: bool) -> bool {
    let Ok(rd) = std::fs::read_dir(d) else { return false };
    for e in rd {
        let Ok(e) = e else { return false };
        let (Ok(m), p) = (e.metadata(), e.path()) else { return false };
        if m.file_attributes() & 0x400 != 0 {
            return false;
        }
        let low = e.file_name().to_string_lossy().to_lowercase();
        if m.is_dir() {
            if depth > 6 || !ours(&p, del, depth + 1, extra || scan::EXTRAS.contains(&low.as_str())) {
                return false;
            }
        } else if !(del.contains(&p) || ALONG.contains(&ext(&p).as_str()) || extra && media::VIDEO.contains(&ext(&p).as_str()) || matches!(low.as_str(), "thumbs.db" | "desktop.ini")) {
            return false;
        }
    }
    true
}

pub fn longer(dir: &Path, stem: &str) -> Vec<String> {
    let head = format!("{stem}.");
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| media::VIDEO.contains(&ext(p).as_str())).filter_map(|p| Some(p.file_stem()?.to_string_lossy().to_lowercase())).filter(|s| s.starts_with(&head)).map(|s| s + ".").collect()
}

fn plan(all: &[String], files: &[PathBuf]) -> Vec<PathBuf> {
    let del: HashSet<PathBuf> = files.iter().cloned().collect();
    let mut out: Vec<PathBuf> = vec![];
    for f in files {
        if out.iter().any(|o| f.starts_with(o)) {
            continue;
        }
        let mut best = None;
        let mut d = f.parent();
        let home = roots::home(all, f);
        while let Some(x) = d.filter(|x| home.as_ref().is_some_and(|h| x.starts_with(h)) && !roots::edge(all, x)) {
            if !ours(x, &del, 0, false) {
                break;
            }
            best = Some(x.to_path_buf());
            d = x.parent();
        }
        if let Some(b) = best {
            out.retain(|o| !o.starts_with(&b));
            out.push(b);
            continue;
        }
        out.push(f.clone());
        let stem = f.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let other = f.parent().map(|d| longer(d, &stem)).unwrap_or_default();
        for e in f.parent().and_then(|p| std::fs::read_dir(p).ok()).into_iter().flatten().flatten() {
            let (p, low) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
            let next = low.strip_prefix(&stem).is_some_and(crate::local::belongs) && !other.iter().any(|o| crate::local::of(&low, o));
            if next && p.is_file() && ALONG.contains(&ext(&p).as_str()) {
                out.push(p);
            }
        }
    }
    out
}

fn weigh(p: &Path) -> (usize, u64) {
    let Ok(m) = std::fs::symlink_metadata(p) else { return (0, 0) };
    if !m.is_dir() {
        return (1, m.len());
    }
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| weigh(&e.path())).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

fn recycle(owner: isize, v: &[PathBuf]) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW};
    if v.iter().any(|p| p.as_os_str().encode_wide().count() > 258) {
        return Err("That name is too long for the Recycle Bin. Use Show in File Explorer and delete it there".into());
    }
    let from: Vec<u16> = v.iter().flat_map(|p| p.as_os_str().encode_wide().chain([0])).chain([0]).collect();
    let mut o: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    o.hwnd = owner as _;
    o.wFunc = FO_DELETE;
    o.pFrom = from.as_ptr();
    o.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
    match unsafe { SHFileOperationW(&mut o) } {
        0 if o.fAnyOperationsAborted == 0 => Ok(()),
        0 | 1223 => Err("Nothing more was deleted".into()),
        _ => Err("Windows couldn't delete it. Another program may be using it, such as your download program".into()),
    }
}

fn newer(p: &Path, since: f64) -> bool {
    std::fs::metadata(p).and_then(|m| m.created()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|d| d.as_millis() as f64 > since)
}

pub fn files(app: &AppHandle, id: &str, paths: &[String], go: bool, since: Option<f64>) -> Result<Value, String> {
    let st = app.state::<App>();
    let s = &st.store;
    let root = PathBuf::from(s.kv("folder").unwrap_or_default());
    if !roots::any(s) {
        return Err("The movie folder isn't there right now".into());
    }
    if st.player.on.load(Ordering::SeqCst) {
        return Err("Close the player first".into());
    }
    let rows: Vec<FileRow> = s.files().into_iter().filter(|f| f.id.as_deref() == Some(id) && paths.contains(&f.path)).collect();
    if rows.is_empty() || rows.len() != paths.iter().collect::<HashSet<_>>().len() {
        return Err("Those files have changed. Check for new files, then try again".into());
    }
    let all = roots::all(s);
    let on: Vec<String> = all.iter().filter(|r| Path::new(r).is_dir()).cloned().collect();
    let there = |p: &str| roots::of(s, p).is_some_and(|r| on.contains(&r));
    if let Some(r) = rows.iter().filter(|f| !there(&f.path)).find_map(|f| roots::of(s, &f.path)) {
        return Err(format!("{r} isn't there right now. Is the drive connected?"));
    }
    let full: Vec<PathBuf> = rows.iter().map(|f| root.join(&f.path)).filter(|p| p.is_file()).collect();
    if since.is_some_and(|t| full.iter().any(|p| newer(p, t))) {
        return Err("It was downloaded again after you picked the day, so it stays".into());
    }
    let go_away = plan(&all, &full);
    let (many, size) = go_away.iter().map(|p| weigh(p)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let gb = (size as f64 / 1e6).round() / 1e3;
    if !go {
        return Ok(json!({"n": full.len(), "more": many.saturating_sub(full.len()), "folder": go_away.iter().any(|p| p.is_dir()), "gb": gb}));
    }
    if roots::testing_only(s) {
        return Err("A test copy only deletes made-up files".into());
    }
    let h = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map_or(0, |h| h.0 as isize);
    crate::player::theme::hush();
    let r = if full.is_empty() { Ok(()) } else { recycle(h, &go_away) };
    let mut n = 0;
    for f in s.files().iter().filter(|f| f.id.as_deref() == Some(id)) {
        if there(&f.path) && !root.join(&f.path).exists() {
            if f.state != extras::STATE {
                scan::remember(s, f);
            }
            s.drop_file(&f.path);
            n += 1;
        }
    }
    if let Some(t) = scan::one(s, id) {
        let _ = app.emit("title", t);
    }
    match r {
        Err(e) if n == 0 => Err(e),
        Err(e) => Ok(json!({"n": n, "gb": gb, "left": e})),
        Ok(()) => Ok(json!({"n": n, "gb": gb})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_newer_file() {
        let p = std::env::temp_dir().join(format!("aba-newer-{}", std::process::id()));
        std::fs::write(&p, "x").unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as f64;
        assert!(newer(&p, now - 9e4) && !newer(&p, now + 9e4) && !newer(&p.with_extension("gone"), 0.));
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn plans_only_its_own() {
        let root = std::env::temp_dir().join(format!("aba-plan-{}", std::process::id()));
        let all = [root.to_string_lossy().into_owned()];
        let mk = |p: &str| { let p = root.join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(&p, "x").unwrap(); p };
        let a = mk(r"Alone (2001)\Alone.mkv");
        mk(r"Alone (2001)\Subs\2_English.srt");
        mk(r"Alone (2001)\Featurettes\Making of.mkv");
        let b = mk(r"Shared\One.mkv");
        let c = mk(r"Shared\One.en.srt");
        mk(r"Shared\One More.mkv");
        mk(r"Shared\One More.srt");
        let g = mk(r"Two\Heat.1995.mp4");
        mk(r"Two\Heat.1995.1080p.mp4");
        mk(r"Two\Heat.1995.1080p.srt");
        let h = mk(r"Two\Heat.1995.en.srt");
        assert_eq!(plan(&all, &[g.clone()]), [g, h]);
        let d = mk(r"Mine\Film.mkv");
        mk(r"Mine\homework.docx");
        let e = mk("Loose.mkv");
        let f = mk("Loose.srt");
        let s1 = mk(r"Show\S01\S01E01.mkv");
        let s2 = mk(r"Show\S02\S02E01.mkv");
        assert_eq!(plan(&all, &[a]), [root.join("Alone (2001)")]);
        assert_eq!(weigh(&root.join("Alone (2001)")), (3, 3));
        assert_eq!(plan(&all, &[b]), [root.join(r"Shared\One.mkv"), c]);
        assert_eq!(plan(&all, &[d.clone()]), [d]);
        assert_eq!(plan(&all, &[e.clone()]), [e, f]);
        assert_eq!(plan(&all, &[s1.clone()]), [root.join(r"Show\S01")]);
        assert_eq!(plan(&all, &[s1.clone(), s2.clone()]), [root.join("Show")]);
        let near = [all[0].clone(), root.join(r"Show\S02").to_string_lossy().into_owned()];
        assert_eq!(plan(&near, &[s1, s2.clone()]), [root.join(r"Show\S01"), s2.clone()]);
        assert_eq!(plan(&[], &[s2.clone()]), [s2]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
