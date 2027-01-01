use crate::{media, scan, soon, store::{FileRow, Store}, App};
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, path::Path};
use tauri::{AppHandle, Emitter, Manager};

pub const STATE: &str = "extra";

fn deleted(rel: &str) -> bool {
    let low = rel.to_lowercase();
    ["deleted scene", "deleted.scene", "-deleted", "extended scene"].iter().any(|w| low.contains(w))
}

pub fn name(rel: &str) -> (Option<(u32, u32)>, String) {
    let stem = Path::new(rel).file_stem().map(|s| s.to_string_lossy().replace(['_'], " ")).unwrap_or_default();
    let n = media::parse(&format!("{}.mkv", stem));
    let at = n.season.zip(n.episode).filter(|_| stem.to_lowercase().contains(&format!("s{:02}e{:02}", n.season.unwrap_or(0), n.episode.unwrap_or(0))));
    let text = match at {
        Some((s, e)) => {
            let low = stem.to_lowercase();
            let i = low.find(&format!("s{s:02}e{e:02}")).map_or(0, |i| i + 6);
            stem.get(i..).unwrap_or(&stem).to_string()
        }
        None => stem.clone(),
    };
    let mut words: Vec<&str> = text.split_whitespace().collect();
    while at.is_some() && words.first().is_some_and(|w| w.trim_start_matches(['-', '+', '&']).trim_start_matches(['e', 'E']).bytes().all(|b| b.is_ascii_digit())) {
        words.remove(0);
    }
    let mut t = words.join(" ");
    for end in ["deleted scenes", "deleted scene", "extended scenes", "-deleted", "-deletedscene", "-featurette", "-behindthescenes", "-interview"] {
        if t.len() > end.len() && t.to_lowercase().ends_with(end) && t.is_char_boundary(t.len() - end.len()) {
            t.truncate(t.len() - end.len());
        }
    }
    let t = t.trim_matches([' ', '-', '.']).to_string();
    (at, if t.is_empty() { stem } else { t })
}

fn number(rel: &str, at: Option<(u32, u32)>) -> u32 {
    let h = rel.bytes().fold(2_166_136_261u32, |h, b| (h ^ b as u32).wrapping_mul(16_777_619));
    match at {
        Some((s, e)) if deleted(rel) => 10_000 + s * 100 + e,
        _ => 100_000 + h % 800_000,
    }
}

fn owner(rel: &str, own: &HashMap<String, String>) -> Option<String> {
    let mut d = Path::new(rel).parent()?;
    for _ in 0..Path::new(crate::roots::inner(rel)).components().count().saturating_sub(1) {
        let ids: HashSet<&String> = own.iter().filter(|(p, _)| Path::new(p).starts_with(d)).map(|x| x.1).collect();
        match ids.len() {
            0 => {}
            1 => return ids.into_iter().next().cloned(),
            _ => return None,
        }
        d = d.parent()?;
    }
    None
}

pub fn list(files: &[FileRow], id: &str, f: impl Fn(&FileRow) -> Value) -> Vec<Value> {
    let mut v: Vec<(&FileRow, Option<(u32, u32)>, String)> = files.iter().filter(|x| x.state == STATE && x.id.as_deref() == Some(id)).map(|x| {
        let (at, t) = name(&x.path);
        (x, at, t)
    }).collect();
    v.sort_by(|a, b| (!deleted(&a.0.path), a.1.is_none(), a.1, &a.2).cmp(&(!deleted(&b.0.path), b.1.is_none(), b.1, &b.2)));
    v.into_iter().map(|(x, at, t)| json!({"s": 0, "e": x.episode, "t": t, "x": if deleted(&x.path) { 1 } else { 2 }, "at": at.map(|a| json!([a.0, a.1])), "f": f(x)})).collect()
}

pub fn update(app: &AppHandle, found: Vec<(String, i64, bool)>) {
    let st = app.state::<App>();
    let s: &Store = &st.store;
    let root = s.kv("folder").unwrap_or_default();
    let files = s.files();
    let mut own: HashMap<String, String> = files.iter().filter(|f| f.state == "ok").filter_map(|f| Some((f.path.clone(), f.id.clone()?))).collect();
    own.extend(soon::all().into_iter().map(|r| (r.path, r.id)));
    let had: HashMap<&str, &FileRow> = files.iter().filter(|f| f.state == STATE).map(|f| (f.path.as_str(), f)).collect();
    let (mut keep, mut touched) = (HashSet::new(), HashSet::new());
    for (p, size, fresh) in &found {
        let old = had.get(p.as_str());
        let same = old.is_some_and(|f| f.size == *size);
        if !same && (*fresh || !media::whole(&Path::new(&root).join(p))) {
            continue;
        }
        let Some(id) = owner(p, &own) else { continue };
        keep.insert(p.clone());
        if same && old.is_some_and(|f| f.id.as_ref() == Some(&id)) {
            continue;
        }
        let v = media::probe(&Path::new(&root).join(p));
        let (at, t) = name(p);
        let q = match v.width { 3000.. => "4K", 1100..=2999 => "HD", _ => "SD" };
        s.put_file(&FileRow { path: p.clone(), size: *size, secs: v.secs, title: t.clone(), season: Some(0), episode: Some(number(p, at)), ep_title: t, q: q.into(), id: Some(id.clone()), state: STATE.into(), guesses: json!([]), ..Default::default() });
        touched.insert(id);
    }
    for (p, f) in had {
        if !keep.contains(p) {
            s.drop_file(p);
            touched.extend(f.id.clone());
        }
    }
    for id in touched {
        if let Some(t) = scan::one(s, &id) {
            let _ = app.emit("title", t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_names() {
        let n = |x: &str| { let (a, t) = name(&format!(r"Show\Featurettes\Deleted Scenes\{x}")); (a, t) };
        assert_eq!(n("S02E09 The Long Way Home Deleted Scenes.mkv"), (Some((2, 9)), "The Long Way Home".into()));
        assert_eq!(n("S03E12-E13 North and South Deleted Scenes.mkv"), (Some((3, 12)), "North and South".into()));
        assert_eq!(n("Director Interview.mkv"), (None, "Director Interview".into()));
        assert_eq!(n("Convention 2007 - Cast Q&A.mkv"), (None, "Convention 2007 - Cast Q&A".into()));
    }

    #[test]
    fn finds_the_owner() {
        let own: HashMap<String, String> = [(r"Top\S02\a.mkv", "x"), (r"Top\S03\b.mkv", "x"), (r"Other\c.mkv", "y")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(owner(r"Top\S02\Featurettes\Deleted Scenes\q.mkv", &own).as_deref(), Some("x"));
        assert_eq!(owner(r"Top\S04\Featurettes\q.mkv", &own).as_deref(), Some("x"));
        assert_eq!(owner(r"Alone\Featurettes\q.mkv", &own), None);
    }
}
