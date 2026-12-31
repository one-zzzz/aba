//! Looks for a newer Afterglow on GitHub and puts it in place when you ask for it.
use crate::net;
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Emitter};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE},
    System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
};

const LATEST: &str = "https://api.github.com/repos/one-zzzz/afterglow/releases/latest";
const FILES: &str = "https://github.com/one-zzzz/afterglow/releases/download/";
const NAME: &str = "afterglow.exe";
const FLAG: &str = "--after-update=";

fn testing() -> Option<String> {
    std::env::var_os("AFTERGLOW_TEST")?;
    std::env::var("AFTERGLOW_UPDATE").ok()
}

fn parts(v: &str) -> [u32; 3] {
    let mut n = v.trim().trim_start_matches(['v', 'V']).split('.').map(|x| x.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0));
    [n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0)]
}

fn read(v: &Value, now: &str) -> Option<Value> {
    let tag = v["tag_name"].as_str()?;
    if v["draft"] == true || v["prerelease"] == true || parts(tag) <= parts(now) {
        return None;
    }
    let file = v["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(NAME)))?;
    let notes: Vec<String> = v["body"]
        .as_str()
        .unwrap_or("")
        .lines()
        .filter_map(|l| l.trim().strip_prefix("- ").or(l.trim().strip_prefix("* ")))
        .map(|l| l.replace("**", "").chars().take(140).collect())
        .take(5)
        .collect();
    Some(json!({"v": tag.trim_start_matches(['v', 'V']), "now": now, "notes": notes, "url": file["browser_download_url"], "size": file["size"], "sha": file["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"))}))
}

#[tauri::command(async)]
pub fn update_check() -> Option<Value> {
    let v = net::get(testing().as_deref().unwrap_or(LATEST)).ok()?;
    read(&v, env!("CARGO_PKG_VERSION"))
}

fn sha256(b: &[u8]) -> String {
    let mut out = [0u8; 32];
    let bad = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, b.as_ptr(), b.len() as u32, out.as_mut_ptr(), 32) };
    if bad != 0 {
        return String::new();
    }
    out.iter().map(|x| format!("{x:02x}")).collect()
}

fn fetch(app: &AppHandle, u: &Value) -> Result<Vec<u8>, String> {
    let url = u["url"].as_str().unwrap_or("");
    if testing().is_none() && !url.starts_with(FILES) {
        return Err("The download is not where it should be".into());
    }
    let size = u["size"].as_u64().filter(|n| (1 << 20..300 << 20).contains(n)).ok_or("The download has no size")?;
    let sha = u["sha"].as_str().ok_or("GitHub gave no checksum for the download")?;
    let web: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_global(Some(Duration::from_secs(1800))).user_agent("Afterglow").build().into();
    let mut r = web.get(url).call().map_err(|e| e.to_string())?;
    let mut from = r.body_mut().as_reader();
    let (mut b, mut part, mut told) = (Vec::with_capacity(size as usize), vec![0u8; 1 << 16], 0);
    loop {
        let n = from.read(&mut part).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        b.extend_from_slice(&part[..n]);
        if b.len() as u64 > size {
            break;
        }
        let pc = b.len() as u64 * 100 / size;
        if pc > told {
            told = pc;
            let _ = app.emit("update", pc);
        }
    }
    if b.len() as u64 != size || !b.starts_with(b"MZ") || !sha256(&b).eq_ignore_ascii_case(sha) {
        return Err("The download arrived damaged. Nothing was changed".into());
    }
    Ok(b)
}

fn place(b: &[u8]) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let (new, old) = (me.with_extension("new"), me.with_extension("old"));
    let no = |e: std::io::Error| format!("Afterglow can't write to its own folder: {e}");
    fs::File::create(&new).and_then(|mut f| f.write_all(b).and_then(|_| f.sync_all())).map_err(no)?;
    let _ = fs::remove_file(&old);
    fs::rename(&me, &old).map_err(no)?;
    if let Err(e) = fs::rename(&new, &me) {
        let _ = fs::rename(&old, &me);
        return Err(no(e));
    }
    Ok(me)
}

#[tauri::command(async)]
pub fn update_now(app: AppHandle) -> Result<(), String> {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let done = update_check().ok_or_else(|| "GitHub could not be reached".to_string()).and_then(|u| fetch(&app, &u)).and_then(|b| place(&b)).and_then(|me| std::process::Command::new(me).arg(format!("{FLAG}{}", std::process::id())).spawn().map_err(|e| e.to_string()));
    ON.store(false, Ordering::SeqCst);
    done.map(|_| app.exit(0))
}

/// Right after an update the new version waits until the old one has closed, then clears it away.
pub fn settle() {
    if let Some(id) = std::env::args().find_map(|a| a.strip_prefix(FLAG)?.parse::<u32>().ok()) {
        unsafe {
            let p = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
            if !p.is_null() {
                WaitForSingleObject(p, 15000);
                CloseHandle(p);
            }
        }
    }
    if let Ok(me) = std::env::current_exe() {
        let _ = fs::remove_file(me.with_extension("old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(parts("v1.15") > parts("1.14.9") && parts("1.10.0") > parts("1.9.9") && parts("v2") > parts("1.99.99") && parts("1.14") == parts("v1.14.0"));
    }
    #[test]
    fn answers() {
        let a = json!({"tag_name": "v1.15.0", "body": "New:\n- **One** thing\n- Two\n", "assets": [{"name": "other.zip"}, {"name": "Afterglow.exe", "size": 5, "browser_download_url": "x", "digest": "sha256:ab"}]});
        let r = read(&a, "1.14.0").unwrap();
        assert_eq!((r["v"].as_str(), r["sha"].as_str(), r["notes"][0].as_str(), r["notes"][1].as_str()), (Some("1.15.0"), Some("ab"), Some("One thing"), Some("Two")));
        assert!(read(&a, "1.15.0").is_none() && read(&a, "1.16.0").is_none() && read(&json!({"message": "Not Found"}), "1.0.0").is_none());
        assert!(read(&json!({"tag_name": "v9", "assets": []}), "1.0.0").is_none());
    }
    #[test]
    fn checksum() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
