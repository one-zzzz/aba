use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const OLD: &str = "Afterglow";
const OLD_DB: &str = "afterglow.db";
pub const OLD_KEY: &str = r"HKCU\Software\Classes\Applications\Afterglow.exe";
static MOVED: AtomicBool = AtomicBool::new(false);

pub fn folder(local: &Path) -> PathBuf {
    let (new, old) = (local.join("ABA"), local.join(OLD));
    let empty = !old.join(OLD_DB).exists() && !old.join("aba.db").exists();
    if new.join("aba.db").exists() || empty || fs::rename(&old, &new).is_ok() {
        return new;
    }
    old
}

fn close(db: &Path) -> Option<()> {
    let c = rusqlite::Connection::open(db).ok()?;
    let busy: i64 = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0)).ok()?;
    let mode: String = c.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0)).ok()?;
    c.close().ok()?;
    (busy == 0 && mode == "delete").then_some(())
}

pub fn file(dir: &Path) -> PathBuf {
    let (new, old) = (dir.join("aba.db"), dir.join(OLD_DB));
    if new.exists() || !old.exists() {
        return new;
    }
    let wal = dir.join(format!("{OLD_DB}-wal"));
    if close(&old).is_none() || wal.exists() || fs::rename(&old, &new).is_err() {
        return old;
    }
    MOVED.store(true, Ordering::SeqCst);
    new
}

pub fn links() {
    if MOVED.load(Ordering::SeqCst) && std::env::var_os("ABA_TEST").is_none() {
        std::thread::spawn(crate::open::taken_over);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aba-moved-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn takes_over_the_old_library() {
        let d = spot("all");
        let old = d.join(OLD);
        fs::create_dir_all(old.join("art")).unwrap();
        fs::write(old.join("art").join("a.jpg"), "x").unwrap();
        crate::store::Store::open(&old.join(OLD_DB)).unwrap().kv_set("ag3.seen", "[\"a\"]");
        let now = folder(&d);
        assert_eq!(now, d.join("ABA"));
        assert!(now.join("art").join("a.jpg").exists() && !old.exists());
        let db = file(&now);
        assert_eq!(db, now.join("aba.db"));
        assert!(!now.join(OLD_DB).exists());
        let s = crate::store::Store::open(&db).unwrap();
        assert_eq!(s.kv("ag3.seen").as_deref(), Some("[\"a\"]"));
        drop(s);
        assert_eq!((folder(&d), file(&now)), (now.clone(), db));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn leaves_an_open_library_alone() {
        let d = spot("open");
        let old = d.join(OLD);
        fs::create_dir_all(&old).unwrap();
        let s = crate::store::Store::open(&old.join(OLD_DB)).unwrap();
        s.kv_set("ag3.seen", "1");
        assert_eq!(folder(&d), old);
        assert_eq!(file(&old), old.join(OLD_DB));
        assert_eq!(s.kv("ag3.seen").as_deref(), Some("1"));
        s.kv_set("ag3.seen", "2");
        drop(s);
        let now = folder(&d);
        assert_eq!(crate::store::Store::open(&file(&now)).unwrap().kv("ag3.seen").as_deref(), Some("2"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn keeps_the_library_when_only_the_folder_is_busy() {
        let d = spot("busy");
        let old = d.join(OLD);
        fs::create_dir_all(old.join("webview")).unwrap();
        crate::store::Store::open(&old.join(OLD_DB)).unwrap().kv_set("ag3.seen", "1");
        let held = fs::File::create(old.join("webview").join("lock")).unwrap();
        for _ in 0..2 {
            let now = folder(&d);
            assert_eq!(now, old);
            assert_eq!(crate::store::Store::open(&file(&now)).unwrap().kv("ag3.seen").as_deref(), Some("1"));
        }
        drop(held);
        let now = folder(&d);
        assert_eq!(now, d.join("ABA"));
        assert_eq!(crate::store::Store::open(&file(&now)).unwrap().kv("ag3.seen").as_deref(), Some("1"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn starts_empty_without_an_old_one() {
        let d = spot("none");
        assert_eq!(folder(&d), d.join("ABA"));
        assert_eq!(file(&d), d.join("aba.db"));
        let _ = fs::remove_dir_all(d);
    }
}
