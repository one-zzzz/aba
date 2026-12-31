use crate::App;
use serde_json::{json, Value};
use std::{io::{Read, Write}, path::{Path, PathBuf}, sync::Mutex};
use tauri::{AppHandle, Emitter, Manager};

pub static FIRST: Mutex<Option<String>> = Mutex::new(None);

pub fn wanted(args: &[String]) -> Option<String> {
    let p = PathBuf::from(args.iter().skip(1).find(|a| !a.starts_with("--"))?);
    let e = p.extension()?.to_string_lossy().to_lowercase();
    (crate::media::VIDEO.contains(&e.as_str()) && p.is_file()).then(|| p.to_string_lossy().into_owned())
}

pub fn inside(app: &AppHandle, p: &str) -> String {
    let root = app.state::<App>().store.kv("folder").unwrap_or_default();
    let full = Path::new(p);
    if root.is_empty() {
        return p.into();
    }
    let (a, b) = (p.to_lowercase(), format!("{}\\", root.trim_end_matches('\\').to_lowercase()));
    if a.starts_with(&b) { full.to_string_lossy()[b.len()..].to_string() } else { p.into() }
}

pub fn send(app: &AppHandle, args: &[String]) {
    if let Some(p) = wanted(args) {
        let _ = app.emit("open-file", inside(app, &p));
    }
}

pub fn register(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let key = r"HKCU\Software\Classes\Applications\Afterglow.exe";
    let run = |a: &[&str]| {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("reg.exe").args(a).creation_flags(0x0800_0000).output().map_err(|e| e.to_string()).and_then(|o| if o.status.success() { Ok(()) } else { Err("Windows didn't allow it".to_string()) })
    };
    if !on {
        return run(&["delete", key, "/f"]);
    }
    run(&["add", &format!(r"{key}\shell\open\command"), "/ve", "/d", &format!("\"{}\" \"%1\"", exe.display()), "/f"])?;
    run(&["add", key, "/v", "FriendlyAppName", "/d", "Afterglow", "/f"])?;
    for e in crate::media::VIDEO {
        run(&["add", &format!(r"{key}\SupportedTypes"), "/v", &format!(".{e}"), "/d", "", "/f"])?;
    }
    Ok(())
}

static PIPE: Mutex<Option<(String, std::fs::File)>> = Mutex::new(None);

fn frame(f: &mut std::fs::File, op: u32, v: &Value) -> std::io::Result<()> {
    let b = v.to_string();
    let mut o = op.to_le_bytes().to_vec();
    o.extend((b.len() as u32).to_le_bytes());
    o.extend(b.as_bytes());
    f.write_all(&o)
}

fn join(id: &str) -> Option<std::fs::File> {
    (0..4).find_map(|i| {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\{}discord-ipc-{i}", if std::env::var_os("AFTERGLOW_TEST").is_some() { "afterglow-test-" } else { "" })).ok()?;
        frame(&mut f, 0, &json!({"v": 1, "client_id": id})).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let n = u32::from_le_bytes([h[4], h[5], h[6], h[7]]).min(65536);
        let mut b = vec![0; n as usize];
        f.read_exact(&mut b).ok()?;
        (h[0] == 1).then_some(f)
    })
}

const MARK: &str = "https://raw.githubusercontent.com/one-zzzz/afterglow/main/docs/icon.png";
static ICON: Mutex<Option<(String, String)>> = Mutex::new(None);

fn icon(id: &str) -> String {
    let mut g = ICON.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|x| x.0 != id) {
        let own = crate::net::get(&format!("https://discord.com/api/v10/applications/{id}/rpc")).ok().and_then(|v| v["icon"].as_str().filter(|h| h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).map(|h| format!("https://cdn.discordapp.com/app-icons/{id}/{h}.png?size=256")));
        *g = Some((id.to_string(), own.unwrap_or_else(|| MARK.into())));
    }
    g.as_ref().map(|x| x.1.clone()).unwrap_or_default()
}

pub fn discord(id: &str, what: &Value) -> Result<(), String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("That isn't a Discord application ID".into());
    }
    let mut g = PIPE.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|x| x.0 != id) {
        *g = join(id).map(|f| (id.to_string(), f));
    }
    let Some((_, f)) = g.as_mut() else { return Err("Discord isn't open".into()) };
    let act = if what.is_null() { Value::Null } else {
        let mut a = json!({"type": 3, "details": what["t"], "state": if what["p"] == true { "Paused".to_string() } else { what["s"].as_str().unwrap_or("").to_string() }});
        if a["state"].as_str().is_some_and(|s| s.len() < 2) {
            a.as_object_mut().unwrap().remove("state");
        }
        let mark = icon(id);
        a["assets"] = match what["img"].as_str().filter(|u| u.starts_with("https://images.metahub.space/poster/")) {
            Some(u) => json!({"large_image": u, "large_text": what["t"], "small_image": mark, "small_text": "Afterglow"}),
            None => json!({"large_image": mark, "large_text": "Afterglow"}),
        };
        if let Some(e) = what["end"].as_i64().filter(|e| *e > 0) {
            a["timestamps"] = json!({"end": e});
        } else if let Some(b) = what["start"].as_i64().filter(|b| *b > 0) {
            a["timestamps"] = json!({"start": b});
        }
        a
    };
    let r = frame(f, 1, &json!({"cmd": "SET_ACTIVITY", "nonce": crate::store::now().to_string(), "args": {"pid": std::process::id(), "activity": act}}));
    if r.is_err() {
        *g = None;
    }
    r.map_err(|e| e.to_string())
}

pub fn disk(root: &str) -> Option<Value> {
    use std::os::windows::ffi::OsStrExt;
    let w: Vec<u16> = Path::new(root).as_os_str().encode_wide().chain([0]).collect();
    let (mut a, mut b) = (0u64, 0u64);
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(w.as_ptr(), &mut a, &mut b, std::ptr::null_mut()) };
    (ok != 0).then(|| json!({"free": a as f64 / 1e9, "all": b as f64 / 1e9}))
}
