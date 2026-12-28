//! The local database. One file, only on this PC.
use rusqlite::{params, Connection, OptionalExtension}; use serde::Serialize; use serde_json::{json, Value}; use std::{collections::HashMap, path::Path, sync::{Mutex, MutexGuard}};
pub struct Store(Mutex<Connection>);
#[derive(Clone, Debug, Serialize, Default)]
pub struct FileRow { pub path: String, pub size: i64, pub secs: f64, pub title: String, pub year: Option<i32>, pub season: Option<u32>, pub episode: Option<u32>, pub ep_title: String, pub q: String, pub hdr: bool, pub id: Option<String>, pub state: String, pub tries: i32, pub guesses: Value }
pub fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }
impl Store {
    pub fn open(p: &Path) -> rusqlite::Result<Self> { let c = Connection::open(p)?; c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
        CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS title(id TEXT PRIMARY KEY, data TEXT NOT NULL, col TEXT);
        CREATE TABLE IF NOT EXISTS file(path TEXT PRIMARY KEY, size INTEGER, secs REAL, title TEXT, year INTEGER, season INTEGER, episode INTEGER, ep_title TEXT, q TEXT, hdr INTEGER, id TEXT, state TEXT, tries INTEGER DEFAULT 0, guesses TEXT DEFAULT '[]', added INTEGER);
        CREATE TABLE IF NOT EXISTS watch(path TEXT PRIMARY KEY, secs REAL, total REAL, at INTEGER);
        CREATE TABLE IF NOT EXISTS marks(path TEXT PRIMARY KEY, data TEXT NOT NULL, at INTEGER);")?; Ok(Self(Mutex::new(c))) }
    fn c(&self) -> MutexGuard<'_, Connection> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn kv(&self, k: &str) -> Option<String> { self.c().query_row("SELECT v FROM kv WHERE k=?", [k], |r| r.get(0)).optional().ok().flatten() }
    pub fn kv_all(&self) -> HashMap<String, String> { let c = self.c(); let mut s = c.prepare("SELECT k,v FROM kv").unwrap(); let r = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|r| r.flatten().collect()).unwrap_or_default(); r }
    pub fn kv_set(&self, k: &str, v: &str) { let _ = self.c().execute("INSERT INTO kv VALUES(?,?) ON CONFLICT(k) DO UPDATE SET v=excluded.v", [k, v]); }
    pub fn setting(&self, k: &str) -> Value { self.kv("ag3.set").and_then(|s| serde_json::from_str::<Value>(&s).ok()).map(|v| v[k].clone()).unwrap_or(Value::Null) }
    pub fn files(&self) -> Vec<FileRow> { let c = self.c(); let mut s = c.prepare("SELECT path,size,secs,title,year,season,episode,ep_title,q,hdr,id,state,tries,guesses FROM file ORDER BY path").unwrap();
        let r = s.query_map([], |r| Ok(FileRow { path: r.get(0)?, size: r.get(1)?, secs: r.get(2)?, title: r.get(3)?, year: r.get(4)?, season: r.get(5)?, episode: r.get(6)?, ep_title: r.get(7)?, q: r.get(8)?, hdr: r.get(9)?, id: r.get(10)?, state: r.get(11)?, tries: r.get(12)?, guesses: serde_json::from_str(&r.get::<_, String>(13)?).unwrap_or(json!([])) })).map(|r| r.flatten().collect()).unwrap_or_default(); r }
    pub fn file(&self, p: &str) -> Option<FileRow> { self.files().into_iter().find(|f| f.path == p) }
    pub fn put_file(&self, f: &FileRow) { let _ = self.c().execute("INSERT INTO file(path,size,secs,title,year,season,episode,ep_title,q,hdr,id,state,tries,guesses,added) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15) ON CONFLICT(path) DO UPDATE SET size=?2,secs=?3,title=?4,year=?5,season=?6,episode=?7,ep_title=?8,q=?9,hdr=?10,id=?11,state=?12,tries=?13,guesses=?14", params![f.path, f.size, f.secs, f.title, f.year, f.season, f.episode, f.ep_title, f.q, f.hdr, f.id, f.state, f.tries, f.guesses.to_string(), now()]); }
    pub fn state_of(&self, p: &str, st: &str) { let _ = self.c().execute("UPDATE file SET state=?2, tries=0 WHERE path=?1", [p, st]); }
    pub fn drop_file(&self, p: &str) { let _ = self.c().execute("DELETE FROM file WHERE path=?", [p]); }
    pub fn title(&self, id: &str) -> Option<Value> { self.c().query_row("SELECT data FROM title WHERE id=?", [id], |r| r.get::<_, String>(0)).optional().ok().flatten().and_then(|s| serde_json::from_str(&s).ok()) }
    pub fn put_title(&self, id: &str, v: &Value) { let _ = self.c().execute("INSERT INTO title(id,data) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data=?2", [id, &v.to_string()]); }
    pub fn titles(&self) -> Vec<Value> { let c = self.c(); let mut s = c.prepare("SELECT data FROM title").unwrap(); let r = s.query_map([], |r| r.get::<_, String>(0)).map(|r| r.flatten().filter_map(|s| serde_json::from_str(&s).ok()).collect()).unwrap_or_default(); r }
    pub fn watch(&self) -> HashMap<String, (f64, f64, i64)> { let c = self.c(); let mut s = c.prepare("SELECT path,secs,total,at FROM watch").unwrap(); let r = s.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))).map(|r| r.flatten().collect()).unwrap_or_default(); r }
    pub fn set_watch(&self, p: &str, secs: f64, total: f64) { let _ = self.c().execute("INSERT INTO watch VALUES(?1,?2,?3,?4) ON CONFLICT(path) DO UPDATE SET secs=?2,total=CASE WHEN ?3>0 THEN ?3 ELSE total END,at=?4", params![p, secs.max(0.), total, now()]); }
    /// Every file as if it was never opened. A row stays for each, so old places from VLC do not come back.
    /// Everything in one new file, also while the app is in use.
    pub fn copy_to(&self, p: &Path) -> rusqlite::Result<usize> { self.c().execute("VACUUM INTO ?", [p.to_string_lossy()]) }
    pub fn forget_all(&self) { let c = self.c(); let _ = c.execute("UPDATE watch SET secs=0", []); let _ = c.execute("INSERT OR IGNORE INTO watch SELECT path,0,secs,0 FROM file", []); }
    pub fn set_watch_at(&self, p: &str, w: (f64, f64, i64)) { let _ = self.c().execute("INSERT INTO watch VALUES(?1,?2,?3,?4) ON CONFLICT(path) DO UPDATE SET secs=?2,total=?3,at=?4", params![p, w.0, w.1, w.2]); }
    pub fn marks(&self, p: &str) -> Option<(Value, i64)> { self.c().query_row("SELECT data,at FROM marks WHERE path=?", [p], |r| Ok((r.get::<_, String>(0)?, r.get(1)?))).optional().ok().flatten().and_then(|(d, a)| Some((serde_json::from_str(&d).ok()?, a))) }
    pub fn set_marks(&self, p: &str, v: &Value) { let _ = self.c().execute("INSERT INTO marks VALUES(?1,?2,?3) ON CONFLICT(path) DO UPDATE SET data=?2,at=?3", params![p, v.to_string(), now()]); }
    pub fn move_file(&self, a: &str, b: &str) { let c = self.c(); let _ = c.execute("UPDATE OR REPLACE file SET path=?2 WHERE path=?1", [a, b]); let _ = c.execute("DELETE FROM watch WHERE path=?", [b]); let _ = c.execute("UPDATE watch SET path=?2 WHERE path=?1", [a, b]); let _ = c.execute("DELETE FROM marks WHERE path=?", [b]); let _ = c.execute("UPDATE marks SET path=?2 WHERE path=?1", [a, b]); }
    pub fn drop_marks(&self, p: &str) { let _ = self.c().execute("DELETE FROM marks WHERE path=?", [p]); }
}
