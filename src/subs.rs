//! Subtitles as text, so the app can draw them itself at any size and place. They come from subtitle files beside the
//! movie (also inside a "Subs" folder) and from text tracks inside mkv files. Files are only ever read.
use crate::{media::vint, net, store::FileRow, zip, App};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};

type Cue = (f64, f64, String);
const EXT: &[&str] = &["srt", "vtt", "ass", "ssa"];
use crate::media::VIDEO;
const LANG: &[(&str, &[&str])] = &[
    ("English", &["eng", "en"]), ("Arabic", &["ara", "ar"]), ("French", &["fre", "fra", "fr"]), ("Spanish", &["spa", "es"]),
    ("German", &["ger", "deu", "de"]), ("Turkish", &["tur", "tr"]), ("Italian", &["ita", "it"]), ("Portuguese", &["por", "pt"]),
    ("Russian", &["rus", "ru"]), ("Ukrainian", &["ukr", "uk"]), ("Polish", &["pol", "pl"]), ("Dutch", &["dut", "nld", "nl"]),
    ("Swedish", &["swe", "sv"]), ("Danish", &["dan", "da"]), ("Norwegian", &["nor", "nob", "no", "nb"]), ("Finnish", &["fin", "fi"]),
    ("Greek", &["gre", "ell", "el"]), ("Hebrew", &["heb", "he"]), ("Hindi", &["hin", "hi"]), ("Urdu", &["urd", "ur"]),
    ("Persian", &["per", "fas", "fa"]), ("Indonesian", &["ind", "id"]), ("Malay", &["may", "msa", "ms"]), ("Filipino", &["fil", "tl"]),
    ("Thai", &["tha", "th"]), ("Vietnamese", &["vie", "vi"]), ("Japanese", &["jpn", "ja"]), ("Korean", &["kor", "ko"]),
    ("Chinese", &["chi", "zho", "zh", "cmn"]), ("Czech", &["cze", "ces", "cs"]), ("Slovak", &["slo", "slk", "sk"]), ("Hungarian", &["hun", "hu"]),
    ("Romanian", &["rum", "ron", "ro"]), ("Bulgarian", &["bul", "bg"]), ("Croatian", &["hrv", "hr"]), ("Serbian", &["srp", "sr"]),
    ("Slovenian", &["slv", "sl"]), ("Estonian", &["est", "et"]), ("Latvian", &["lav", "lv"]), ("Lithuanian", &["lit", "lt"]),
    ("Icelandic", &["ice", "isl", "is"]), ("Tamil", &["tam", "ta"]), ("Telugu", &["tel", "te"]), ("Catalan", &["cat", "ca"]),
    ("Basque", &["baq", "eus", "eu"]), ("Galician", &["glg", "gl"]),
];
pub fn lang(code: &str) -> Option<&'static str> {
    let c = code.to_lowercase();
    let c = c.split('-').next().unwrap_or("");
    LANG.iter().find(|l| l.1.contains(&c)).map(|l| l.0)
}
/// "SDH.eng.HI" becomes "English, SDH"; "Español (Latinoamérica).spa" becomes "Spanish, Español (Latinoamérica)".
fn file_name(stem: &str) -> String {
    let mut l = None;
    let mut rest: Vec<&str> = vec![];
    // "en-forced" is a language and a word, "pt-BR" is one language
    for p in stem.split(['.', '_']).map(|p| p.trim_matches([' ', '-'])).flat_map(|p| match p.split_once('-') { Some((a, b)) if lang(a).is_some() && b.len() > 2 && !b.starts_with(|c: char| c.is_ascii_digit()) => vec![a, b], _ => vec![p] }).filter(|p| !p.trim().is_empty() && *p != "HI") {
        // only three-letter codes count in the middle of a name, because "it" or "no" are also words
        let last = stem.ends_with(p) || stem.ends_with(&format!("{p}-forced")) || stem.ends_with(&format!("{p}-sdh")) || stem.ends_with(&format!("{p}-cc"));
        match lang(p) { /* the real code is the last one: "Ice.Age.eng" */ Some(x) if l.is_none() && stem.split(['.', '_']).filter(|q| q.len() == 3).filter_map(lang).next_back().is_none_or(|y| y == x) && (p.len() == 3 || rest.is_empty() || last) => l = Some(x), _ => if !p.chars().all(|c| c.is_ascii_digit()) { rest.push(p) } }
    }
    label(l, &rest.join(" "))
}
fn label(l: Option<&str>, rest: &str) -> String {
    let rest = rest.trim();
    match l { None if rest.is_empty() => "Subtitles".into(), None => rest.into(), Some(l) if rest.is_empty() || rest.eq_ignore_ascii_case(l) => l.into(), Some(l) if rest.to_lowercase().contains(&l.to_lowercase()) => rest.into(), Some(l) => format!("{l}, {rest}") }
}

fn ext(p: &Path) -> String { p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default() }
fn dir(p: &Path) -> Vec<PathBuf> { let mut v: Vec<PathBuf> = std::fs::read_dir(p).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default(); v.sort(); v }
/// Subtitle files that belong to this video.
fn beside(video: &Path, root: &Path) -> Vec<(PathBuf, String)> {
    let Some(home) = video.parent() else { return vec![] };
    let stem = video.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let all = dir(home);
    // samples and tiny clips are not a second film
    let alone = home != root && all.iter().filter(|p| VIDEO.contains(&ext(p).as_str()) && p.as_path() != video).all(|p| std::fs::metadata(p).is_ok_and(|m| m.len() < 5 << 20 || m.len() < 120 << 20 && p.file_name().is_some_and(|n| crate::scan::sample(&n.to_string_lossy().to_lowercase()))));
    let longer: Vec<String> = all.iter().filter(|p| VIDEO.contains(&ext(p).as_str())).filter_map(|p| Some(p.file_stem()?.to_string_lossy().to_lowercase())).filter(|o| o.len() > stem.len() && o.starts_with(&stem)).collect();
    let mut out = vec![];
    let mut take = |p: &Path, any: bool| {
        if !EXT.contains(&ext(p).as_str()) { return }
        let s = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let low = s.to_lowercase(); if low.strip_prefix(&stem).is_some_and(|r| !r.starts_with(char::is_alphanumeric)) && !longer.iter().any(|o| low.starts_with(o)) { out.push((p.to_path_buf(), file_name(s.get(stem.len()..).unwrap_or("")))) } else if any { out.push((p.to_path_buf(), file_name(&s))) }
    };
    for p in &all {
        if p.is_dir() {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !matches!(n.as_str(), "subs" | "sub" | "subtitles") { continue }
            for q in dir(p) {
                if q.is_dir() { let own = q.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == stem); if own || alone { for z in dir(&q) { take(&z, true) } } } else { take(&q, alone) }
            }
        } else { take(p, alone) }
    }
    out
}

// ---------------------------------------------------------------- mkv
struct Track { num: u64, codec: String, name: String, pack: Option<(u64, Vec<u8>)> }
impl Track { fn text(&self) -> bool { self.codec.starts_with("S_TEXT/") } }
struct Mkv { f: File, seg: u64, cues: Option<u64>, scale: f64, tracks: Vec<Track> }
fn num(b: &[u8]) -> u64 { b.iter().take(8).fold(0, |a, x| a << 8 | *x as u64) }
fn el(b: &[u8]) -> Option<(u64, usize, u64)> { let (id, a) = vint(b, true)?; let (z, c) = vint(b.get(a..)?, false)?; Some((id, a + c, z)) }
fn kids(b: &[u8]) -> Vec<(u64, &[u8])> {
    let (mut o, mut v) = (0, vec![]);
    while o < b.len() { let Some((id, h, z)) = el(&b[o..]) else { break }; let s = o + h; let e = s.saturating_add(z as usize).min(b.len()); if s > b.len() { break } v.push((id, &b[s..e])); if e <= o { break } o = e; }
    v
}
fn get<'a>(v: &[(u64, &'a [u8])], id: u64) -> Option<&'a [u8]> { v.iter().find(|x| x.0 == id).map(|x| x.1) }
fn at(f: &mut File, pos: u64, n: usize) -> Option<Vec<u8>> { f.seek(SeekFrom::Start(pos)).ok()?; let mut b = vec![]; f.take(n as u64).read_to_end(&mut b).ok()?; Some(b) }
impl Mkv {
    fn open(p: &Path) -> Option<Self> {
        let mut f = File::open(p).ok()?;
        let b = at(&mut f, 0, 4 << 20)?;
        if b.get(..4)? != [0x1A, 0x45, 0xDF, 0xA3] { return None }
        let (_, h, z) = el(&b)?;
        let s = h + z as usize;
        let (id, h, _) = el(b.get(s..)?)?;
        if id != 0x18538067 { return None }
        let seg = s + h;
        let mut m = Mkv { f, seg: seg as u64, cues: None, scale: 1e-3, tracks: vec![] };
        let mut o = seg;
        while let Some((id, h, z)) = b.get(o..).and_then(el) {
            if id == 0x1F43B675 { break }
            if id == 0x1C53BB6B { m.cues = Some(o as u64) }
            let s = o + h;
            let e = s.saturating_add(z as usize);
            if e > b.len() { break }
            let d = &b[s..e];
            match id {
                0x114D9B74 => for (_, k) in kids(d) { let k = kids(k); if get(&k, 0x53AB).map(num) == Some(0x1C53BB6B) { m.cues = get(&k, 0x53AC).map(|p| m.seg + num(p)) } },
                0x1549A966 => if let Some(t) = get(&kids(d), 0x2AD7B1) { m.scale = num(t) as f64 / 1e9 },
                0x1654AE6B => for (id, t) in kids(d) {
                    let k = kids(t);
                    if id != 0xAE || get(&k, 0x83).map(num) != Some(0x11) { continue }
                    let s = |id| get(&k, id).map(|x| String::from_utf8_lossy(x).trim_end_matches('\0').to_string()).unwrap_or_default();
                    let pack = get(&k, 0x6D80).and_then(|e| get(&kids(e), 0x6240)).and_then(|e| get(&kids(e), 0x5034)).map(|c| { let c = kids(c); (get(&c, 0x4254).map(num).unwrap_or(0), get(&c, 0x4255).unwrap_or(&[]).to_vec()) });
                    let code = s(0x22B59C);
                    m.tracks.push(Track { num: get(&k, 0xD7).map(num)?, codec: s(0x86), name: label(lang(if code.is_empty() { "eng" } else { &code }), &s(0x536E)), pack });
                },
                _ => {}
            }
            o = e;
        }
        Some(m)
    }
    /// Every line of one track. The file's own index says where they are, so only those spots are read.
    fn read(&mut self, n: u64) -> Option<Vec<Cue>> {
        let i = self.tracks.iter().position(|t| t.num == n)?;
        let pos = self.cues?;
        let h = at(&mut self.f, pos, 16)?;
        let (id, a, z) = el(&h)?;
        if id != 0x1C53BB6B || z > 96 << 20 { return None }
        let idx = at(&mut self.f, pos + a as u64, z as usize)?;
        let mut starts: HashMap<u64, u64> = HashMap::new();
        let mut out = vec![];
        for (id, p) in kids(&idx) {
            if id != 0xBB { continue }
            let p = kids(p);
            let t = get(&p, 0xB3).map(num)? as f64 * self.scale;
            for (id, q) in &p {
                if *id != 0xB7 { continue }
                let q = kids(q);
                if get(&q, 0xF7).map(num) != Some(n) { continue }
                let (Some(cl), Some(rel)) = (get(&q, 0xF1).map(num), get(&q, 0xF0).map(num)) else { return None };
                let base = match starts.get(&cl) { Some(b) => *b, None => { let h = at(&mut self.f, self.seg + cl, 16)?; let (id, a, _) = el(&h)?; if id != 0x1F43B675 { return None } let b = self.seg + cl + a as u64; starts.insert(cl, b); b } };
                let h = at(&mut self.f, base + rel, 16)?;
                let Some((id, a, z)) = el(&h) else { continue };
                if z > 1 << 20 { continue }
                let d = at(&mut self.f, base + rel + a as u64, z as usize)?;
                let (block, dur) = if id == 0xA0 { let k = kids(&d); (get(&k, 0xA1).map(<[u8]>::to_vec), get(&k, 0x9B).map(num)) } else { (Some(d), None) };
                let Some(block) = block else { continue };
                let Some((tn, a)) = vint(&block, false) else { continue };
                if tn != n || block.len() < a + 3 { continue }
                let dur = dur.or(get(&q, 0xB2).map(num)).map(|d| d as f64 * self.scale).filter(|d| *d > 0.).unwrap_or(4.);
                let raw = unpack(&block[a + 3..], &self.tracks[i].pack);
                let mut s = String::from_utf8_lossy(&raw).into_owned();
                if self.tracks[i].codec.ends_with("ASS") || self.tracks[i].codec.ends_with("SSA") { s = notes(s.splitn(9, ',').nth(8).unwrap_or("")) }
                out.push((t, t + dur, s));
            }
        }
        (!out.is_empty()).then(|| finish(out))
    }
}
fn unpack(b: &[u8], p: &Option<(u64, Vec<u8>)>) -> Vec<u8> {
    match p { Some((0, _)) => { let mut o = vec![]; if flate2::read::ZlibDecoder::new(b).take(1 << 20).read_to_end(&mut o).is_ok() { o } else { b.to_vec() } } Some((3, head)) => [head.as_slice(), b].concat(), _ => b.to_vec() }
}

// ---------------------------------------------------------------- text
/// Old subtitle files are often not Unicode. Arabic ones are told apart by their letters standing side by side, tags or not.
pub fn decode(b: &[u8]) -> String { decode_as(b, None) }
/// The language in the file's name says which old alphabet it is written in.
fn page(l: &str) -> Option<&'static encoding_rs::Encoding> {
    Some(match l { "Russian" | "Ukrainian" | "Bulgarian" | "Serbian" => encoding_rs::WINDOWS_1251, "Greek" => encoding_rs::WINDOWS_1253, "Hebrew" => encoding_rs::WINDOWS_1255, "Arabic" | "Persian" | "Urdu" => encoding_rs::WINDOWS_1256, "Turkish" => encoding_rs::WINDOWS_1254,
        "Polish" | "Czech" | "Slovak" | "Hungarian" | "Romanian" | "Croatian" | "Slovenian" => encoding_rs::WINDOWS_1250, "Estonian" | "Latvian" | "Lithuanian" => encoding_rs::WINDOWS_1257, "Thai" => encoding_rs::WINDOWS_874, "Vietnamese" => encoding_rs::WINDOWS_1258, "Chinese" => encoding_rs::GBK, "Japanese" => encoding_rs::SHIFT_JIS, "Korean" => encoding_rs::EUC_KR, _ => return None })
}
fn decode_as(b: &[u8], l: Option<&str>) -> String {
    if let Some((e, n)) = encoding_rs::Encoding::for_bom(b) { return e.decode(&b[n..]).0.into_owned() }
    if let Ok(s) = std::str::from_utf8(b) { return s.to_string() }
    // one damaged letter must not turn the whole file into nonsense
    let s = String::from_utf8_lossy(b); let bad = s.matches('\u{fffd}').count(); if s.chars().filter(|c| !c.is_ascii()).count() > bad * 10 { return s.into_owned() }
    if let Some(p) = l.and_then(page) { return p.decode(b).0.into_owned() }
    let high = b.iter().filter(|x| **x >= 0x80).count();
    // ş ı ğ take the places of the Icelandic þ ý ð, and Turkish has no æ or á
    let turkish = b.iter().any(|x| matches!(x, 0xFD | 0xFE | 0xF0 | 0xDD | 0xDE)) && !b.iter().any(|x| matches!(x, 0xE6 | 0xC6 | 0xE1));
    (if b.windows(2).filter(|w| w[0] >= 0x80 && w[1] >= 0x80).count() * 3 > high { encoding_rs::WINDOWS_1256 } else if turkish { encoding_rs::WINDOWS_1254 } else { encoding_rs::WINDOWS_1252 }).decode(b).0.into_owned()
}
fn clock(s: &str) -> Option<f64> {
    let s = s.trim().split_whitespace().next()?.replace(',', ".");
    let mut t = 0.;
    for p in s.split(':') { t = t * 60. + p.parse::<f64>().ok()? }
    Some(t)
}
/// In .ass files everything in {braces} is an instruction or a note of the translator, never something to read.
fn notes(t: &str) -> String {
    if t.contains("\\p1") || t.contains("\\p2") || t.contains("\\p4") { return String::new() }
    let mut o = String::new(); let mut r = t; while let Some(i) = r.find('{') { let Some(j) = r[i..].find('}') else { break }; o.push_str(&r[..i]); r = &r[i + j + 1..] } o.push_str(r); o
}
fn parse(text: &str, kind: &str) -> Vec<Cue> {
    let mut out = vec![];
    if matches!(kind, "ass" | "ssa") {
        for l in text.lines() {
            let Some(r) = l.strip_prefix("Dialogue:") else { continue };
            let p: Vec<&str> = r.splitn(10, ',').collect();
            if let (Some(a), Some(b), Some(t)) = (p.get(1).and_then(|x| clock(x)), p.get(2).and_then(|x| clock(x)), p.get(9)) { out.push((a, b, notes(t))) }
        }
        return finish(out);
    }
    let l: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < l.len() {
        let Some((a, b)) = l[i].split_once("-->") else { i += 1; continue };
        i += 1;
        let (Some(a), Some(b)) = (clock(a), clock(b)) else { continue };
        let mut t: Vec<&str> = vec![];
        while i < l.len() && !l[i].contains("-->") { if l[i].trim().is_empty() { /* an empty line inside the text: it only ends here when a new number and time follow */ let mut k = i; while k < l.len() && l[k].trim().is_empty() { k += 1 } let new = k >= l.len() || l[k].contains("-->") || l[k].starts_with("NOTE") || k + 1 < l.len() && l[k + 1].contains("-->"); if new || k - i > 1 { break } i = k; continue } t.push(l[i]); i += 1; }
        // a missing empty line leaves the next number at the end
        if i < l.len() && l[i].contains("-->") && t.last().is_some_and(|x| x.trim().chars().all(|c| c.is_ascii_digit())) { t.pop(); }
        out.push((a, b, t.join("\n")));
    }
    finish(out)
}
/// Keeps italics, bold and underline; drops every other tag, drawing commands and advertising lines.
fn clean(s: &str) -> String {
    if s.contains("\\p1") || s.contains("\\p2") || s.contains("\\p4") { return String::new() }
    let s = s.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ").replace("&nbsp;", " ").replace("&#39;", "'").replace("&#039;", "'").replace("&apos;", "'").replace("&quot;", "\"").replace("&#34;", "\"").replace("&rlm;", "\u{200f}").replace("&lrm;", "\u{200e}").replace("&amp;", "&").replace("&lt;", "‹").replace("&gt;", "›");
    let mut p = s.split("&#"); let mut s = p.next().unwrap_or("").to_string(); /* numbered codes: &#9834; &#x266a; */
    for q in p { match q.split_once(';').and_then(|(n, r)| Some((char::from_u32(match n.strip_prefix(['x', 'X']) { Some(h) => u32::from_str_radix(h, 16).ok()?, None => n.parse().ok()? })?, r))) { Some((ch, r)) => { s.push(ch); s.push_str(r) } None => { s.push_str("&#"); s.push_str(q) } } }
    let (mut o, mut c) = (String::new(), s.chars().peekable());
    while let Some(x) = c.next() {
        match x {
            '{' => { let mut t = String::new(); while let Some(&n) = c.peek() { c.next(); if n == '}' { break } t.push(n) } if !t.starts_with('\\') { o.push('{'); o.push_str(&t); o.push('}') } }
            '<' => { let mut t = String::new(); let mut shut = false; while let Some(&n) = c.peek() { if t.len() > 120 { break } c.next(); if n == '>' { shut = true; break } t.push(n) } let l = t.trim().to_lowercase(); let tag = t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') || t.starts_with(|c: char| c.is_ascii_digit()) && t.contains(':'); if !shut || !tag { o.push('<'); o.push_str(&t); if shut { o.push('>') } } else if matches!(l.as_str(), "i" | "/i" | "b" | "/b" | "u" | "/u") { o.push('<'); o.push_str(&l); o.push('>') } }
            '\r' => {}
            x => o.push(x),
        }
    }
    o.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}
fn finish(v: Vec<Cue>) -> Vec<Cue> {
    let ad = |s: &str| { let l = s.to_lowercase(); ["yts.", "yify", "opensubtitles", "subscene", "addic7ed"].iter().any(|x| l.contains(x)) };
    let mut v: Vec<Cue> = v.into_iter().map(|(a, b, s)| (a, if b > a { b } else { a + 3. }, clean(&s))).filter(|c| !c.2.is_empty() && !ad(&c.2)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

// ---------------------------------------------------------------- what the player asks for
fn full(app: &AppHandle, rel: &str) -> (PathBuf, PathBuf) { let root = PathBuf::from(app.state::<App>().store.kv("folder").unwrap_or_default()); (root.join(rel), root) }
/// "files": subtitle files. "tracks": every subtitle track inside an mkv in its own order, also the ones only VLC can show.
pub fn list(app: &AppHandle, rel: &str) -> Value {
    let (p, root) = full(app, rel);
    let home = crate::roots::of(&app.state::<App>().store, rel).map_or_else(|| root.clone(), PathBuf::from);
    let f = app.state::<App>().store.file(rel);
    let mut files: Vec<Value> = f.map(|f| kept(&f)).unwrap_or_default();
    files.extend(beside(&p, &home).into_iter().map(|(f, n)| json!({"k": format!("f:{}", f.strip_prefix(&root).unwrap_or(&f).display()), "n": n})));
    // two files with the same name are told apart by number
    let count = |files: &mut Vec<Value>| { let was: Vec<Value> = files.iter().map(|x| x["n"].clone()).collect(); for i in 1..files.len() { let n = was[i].clone(); let same = was[..i].iter().filter(|x| **x == n).count(); if same > 0 { files[i]["n"] = json!(format!("{} {}", n.as_str().unwrap_or(""), same + 1)) } } }; count(&mut files);
    let mut tracks: Vec<Value> = Mkv::open(&p).map(|m| m.tracks.iter().map(|t| json!({"k": format!("m:{}", t.num), "n": t.name, "text": t.text()})).collect()).unwrap_or_default();
    count(&mut tracks);
    json!({"files": files, "tracks": tracks})
}
pub fn text(app: &AppHandle, rel: &str, key: &str) -> Result<Vec<Cue>, String> {
    let (p, root) = full(app, rel);
    if let Some(n) = key.strip_prefix("m:") { return Mkv::open(&p).and_then(|mut m| m.read(n.parse().ok()?)).ok_or("These subtitles can't be read as text".into()) }
    let f = match key.split_at_checked(2) { Some(("f:", r)) if !r.split(['/', '\\']).any(|x| x == "..") && (!Path::new(r).is_absolute() || beside(&p, &home()).iter().any(|(f, _)| f == Path::new(r))) => root.join(r), Some(("d:", r)) if !r.contains(['/', '\\', ':']) => home().join(r), _ => return Err("Unknown subtitles".into()) };
    let e = ext(&f);
    if !EXT.contains(&e.as_str()) || std::fs::metadata(&f).map(|m| m.len()).unwrap_or(u64::MAX) > 20 << 20 { return Err("That isn't a subtitle file".into()) }
    let stem = f.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default(); let parts: Vec<&str> = stem.split(['.', '_', '-', ' ']).collect(); let l = parts.iter().rev().filter(|x| x.len() == 3).find_map(|x| lang(x)).or_else(|| parts.last().and_then(|x| lang(x))).or_else(|| LANG.iter().map(|x| x.0).find(|x| stem.contains(&x.to_lowercase())));
    let v = parse(&decode_as(&std::fs::read(&f).map_err(|_| "That subtitle file isn't there any more")?, l), &e);
    if v.is_empty() { Err("That subtitle file is empty".into()) } else { Ok(v) }
}

// ---------------------------------------------------------------- subtitles ABA keeps itself, away from the movie folder
fn home() -> PathBuf { let d = crate::data_dir().join("subs"); let _ = std::fs::create_dir_all(&d); d }
fn tag(f: &FileRow) -> String { let id: String = f.id.as_deref().unwrap_or("none").chars().filter(char::is_ascii_alphanumeric).collect(); format!("{id}.{}.{}.", f.season.unwrap_or(0), f.episode.unwrap_or(0)) }
/// A file that got another title keeps the subtitles its owner added.
pub fn retag(old: &FileRow, new: &FileRow) { let (a, b) = (tag(old), tag(new)); if a == b { return } for p in dir(&home()) { let Some(n) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue }; if let Some(r) = n.strip_prefix(&a).filter(|r| r.starts_with("own.")) { let _ = std::fs::rename(&p, home().join(format!("{b}{r}"))); } } }
fn kept(f: &FileRow) -> Vec<Value> {
    let t = tag(f);
    let mut v: Vec<Value> = dir(&home()).into_iter().filter_map(|p| { let n = p.file_name()?.to_string_lossy().into_owned(); let r = n.strip_prefix(&t)?; let s = r.rsplit_once('.')?.0; let name = match s.strip_prefix("own.") { Some(o) => o.to_string(), None => format!("{}, online", lang(s.split('.').next()?)?) }; Some(json!({"k": format!("d:{n}"), "n": name})) }).collect();
    v.sort_by_key(|x| x["n"].as_str().is_some_and(|n| n.ends_with(", online")));
    v
}
/// A subtitle file, or the zip a website gives, copied into ABA's own folder. Returns its key.
pub fn add(app: &AppHandle, rel: &str, name: &str, bytes: &[u8]) -> Result<String, String> {
    let f = app.state::<App>().store.file(rel).ok_or("That movie isn't there any more")?;
    let (name, bytes) = if name.to_lowercase().ends_with(".zip") {
        let mut a = zip::read(bytes, |n| EXT.contains(&ext(Path::new(n)).as_str()) && !n.starts_with("__MACOSX"));
        if let (Some(s), Some(e)) = (f.season, f.episode) {
            let has = |n: &str| { let n = n.to_lowercase(); let n: String = n.chars().filter(|c| !" ._-".contains(*c)).collect(); [format!("s{s:02}e{e:02}"), format!("s{s}e{e:02}"), format!("s{s}e{e}"), format!("{s}x{e:02}")].iter().any(|t| n.match_indices(t.as_str()).any(|(i, _)| !n[i + t.len()..].starts_with(|c: char| c.is_ascii_digit()))) };
            if a.len() > 1 { a.retain(|x| has(&x.0)); if a.is_empty() { return Err("None of the subtitles in that zip are for this episode".into()) } }
        }
        a.sort_by_key(|x| std::cmp::Reverse(x.1.len()));
        a.into_iter().next().ok_or("There are no subtitles in that zip")?
    } else { (name.to_string(), bytes.to_vec()) };
    let p = Path::new(&name);
    let e = ext(p);
    if !EXT.contains(&e.as_str()) { return Err("That isn't a subtitle file".into()) }
    if bytes.len() > 20 << 20 || parse(&decode(&bytes), &e).is_empty() { return Err("That subtitle file is empty".into()) }
    let stem: String = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default().chars().map(|c| if c == '.' { ' ' } else { c }).filter(|c| c.is_alphanumeric() || " -_()".contains(*c)).take(80).collect();
    let n = format!("{}own.{}.{e}", tag(&f), if stem.trim().is_empty() { "Subtitles" } else { stem.trim() });
    std::fs::write(home().join(&n), &bytes).map_err(|e| e.to_string())?;
    Ok(format!("d:{n}"))
}
/// Free subtitles from OpenSubtitles, through the open service Stremio runs. Only the title's public number is sent.
pub fn online(app: &AppHandle, rel: &str, want: &str, skip: &[String]) -> Result<Value, String> {
    let f = app.state::<App>().store.file(rel).ok_or("That file isn't there any more")?;
    let id = f.id.clone().filter(|i| i.starts_with("tt")).ok_or("ABA doesn't know this title yet")?;
    let u = match (f.season, f.episode) { (Some(s), Some(e)) => format!("series/{id}:{s}:{e}"), _ => format!("movie/{id}") };
    let v = net::get(&format!("https://opensubtitles-v3.strem.io/subtitles/{u}.json")).map_err(|_| "The subtitle service did not answer")?;
    let file = rel.to_lowercase();
    let mut a: Vec<(i32, String, String, String)> = v["subtitles"].as_array().into_iter().flatten().filter_map(|x| {
        let (sid, code, url) = (x["id"].as_str().map(str::to_string).or(x["id"].as_i64().map(|n| n.to_string()))?, x["lang"].as_str()?, x["url"].as_str()?);
        if lang(code) != Some(want) || skip.contains(&sid) || !url.starts_with("https://") || !url.split('/').nth(2)?.ends_with(".strem.io") || !sid.bytes().all(|b| b.is_ascii_digit()) { return None }
        // the same release as the file has the same timing
        let r = x["movieReleaseName"].as_str().unwrap_or("").to_lowercase();
        let mut n = 0;
        if x["releaseGroup"].as_str().is_some_and(|g| g.len() > 2 && file.contains(&g.to_lowercase())) { n += 4 }
        for t in ["web", "bluray", "brrip", "hdtv", "dvd"] { if file.contains(t) && r.contains(t) { n += 2 } }
        if r.contains("forced") || r.contains("trailer") { n -= 6 }
        Some((n, sid, code.to_string(), url.to_string()))
    }).collect();
    a.sort_by_key(|x| std::cmp::Reverse(x.0));
    for (_, sid, code, url) in a.into_iter().take(6) {
        let Some(b) = Some(&url).filter(|u| net::ordinary(u)).and_then(|u| net::bytes(u).ok()) else { continue };
        let c = parse(&decode(&b), "srt");
        // a file for another cut or another episode ends far too early or too late
        let end = c.last().map_or(0., |x| x.1);
        if c.len() < 20 || f.secs > 60. && (end > f.secs + 90. || end < f.secs * 0.6) { continue }
        let n = format!("{}{code}.{sid}.srt", tag(&f));
        std::fs::write(home().join(&n), &b).map_err(|e| e.to_string())?;
        return Ok(json!({"k": format!("d:{n}"), "id": sid}));
    }
    Err(format!("No {want} subtitles found that fit this file"))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Set ABA_SUBS to a subtitle file to see its lines as they would be shown.
    #[test] fn read_subs() { let Some(p) = std::env::var_os("ABA_SUBS") else { return }; let p = Path::new(&p); println!("name: {:?}", file_name(&p.file_stem().unwrap().to_string_lossy())); for c in parse(&decode(&std::fs::read(p).unwrap()), &ext(p)) { println!("{:.3} {:.3} {:?}", c.0, c.1, c.2) } }
    #[test] fn names() {
        assert_eq!(file_name("English"), "English"); assert_eq!(file_name("SDH.eng.HI"), "English, SDH"); assert_eq!(file_name("Ice.Age.eng"), "English, Ice Age"); assert_eq!(file_name("English (CC).eng"), "English (CC)");
        assert_eq!(file_name("European.fre"), "French, European"); assert_eq!(file_name(".ar"), "Arabic"); assert_eq!(file_name(""), "Subtitles"); assert_eq!(file_name("2_English"), "English");
        assert_eq!(file_name(".en-forced"), "English, forced"); assert_eq!(file_name(".eng-sdh"), "English, sdh"); assert_eq!(file_name(".pt-BR"), "Portuguese"); assert_eq!(file_name("-en"), "English"); assert_eq!(file_name(" - ar"), "Arabic");
    }
    #[test] fn srt() {
        let v = parse("\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\n<font color=\"#fff\">Hi <i>there</i></font>\r\n{\\an8}Two\r\n\r\n2\r\n00:01:00.000 --> 00:01:02.000 X1:0\r\nA < B & C\r\n3\r\n01:00:00,000 --> 01:00:01,000\r\nDownloaded from YTS.MX\r\n", "srt");
        assert_eq!(v, vec![(1.5, 3., "Hi <i>there</i>\nTwo".into()), (60., 62., "A < B & C".into())]);
    }
    #[test] fn empty_line_and_codes() { let v = parse("1\n00:00:01,000 --> 00:00:03,000\nOne\n\nTwo\n\n2\n00:00:04,000 --> 00:00:05,000\nThree &#9834; &#x266a;\n\n", "srt"); assert_eq!(v, vec![(1., 3., "One\nTwo".into()), (4., 5., "Three ♪ ♪".into())]); }
    #[test] fn odd_files() { assert_eq!(clean("I&#39;m &quot;fine&quot;"), "I'm \"fine\""); let mut b = "مرحبا بك في الفيلم مرحبا بك في الفيلم".as_bytes().to_vec(); b.push(0xff); assert!(decode(&b).starts_with("مرحبا بك")); }
    /// Real files with bytes changed at random: nothing may crash, hang or take much memory. Set ABA_FUZZ to a folder of small videos.
    #[test] fn broken_files() {
        let Some(d) = std::env::var_os("ABA_FUZZ") else { return };
        let mut seed = 0x9E3779B97F4A7C15u64; let mut rnd = move |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n.max(1) as u64) as usize };
        let t = std::env::temp_dir().join(format!("aba-fuzz-{}", std::process::id())); let mut n = 0;
        for p in dir(Path::new(&d)).into_iter().filter(|p| p.is_file()) {
            let good = std::fs::read(&p).unwrap(); let f = t.with_extension(ext(&p));
            for k in 0..250 {
                let mut b = good.clone(); let near = if k % 2 == 0 { 6000 } else { b.len() };
                for _ in 0..1 + rnd(12) { let i = rnd(near.min(b.len())); b[i] = [0, 1, 0x7f, 0x80, 0xff, rnd(256) as u8][rnd(6)]; }
                if k % 5 == 0 { b.truncate(rnd(good.len())) }
                std::fs::write(&f, &b).unwrap(); let t0 = std::time::Instant::now();
                crate::media::probe(&f); crate::media::whole(&f);
                if let Some(mut m) = Mkv::open(&f) { let a: Vec<u64> = m.tracks.iter().map(|t| t.num).take(3).collect(); for x in a { m.read(x); } }
                assert!(t0.elapsed().as_secs() < 5, "slow: {} round {k}", p.display()); n += 1;
            }
            let _ = std::fs::remove_file(&f);
        }
        println!("{n} broken files read");
    }
    #[test] fn not_tags() { let v = parse("1\n00:00:01,000 --> 00:00:03,000\nI <3 you <i>really</i> <font color=red>do</font>\n", "srt"); assert_eq!(v[0].2, "I <3 you <i>really</i> do"); }
    #[test] fn ass() { assert_eq!(parse("Dialogue: 0,0:00:05.00,0:00:06.50,Default,,0,0,0,,{\\i1}Hello, you\\Nthere", "ass"), vec![(5., 6.5, "Hello, you\nthere".into())]); assert_eq!(notes("You came back.{TL note: honorific}"), "You came back."); let r = encoding_rs::WINDOWS_1251.encode("Привет, как дела").0; assert_eq!(decode_as(&r, Some("Russian")), "Привет, как дела"); }
    #[test] fn arabic() { let b = encoding_rs::WINDOWS_1256.encode("مرحبا بك").0; assert_eq!(decode(&b), "مرحبا بك"); assert_eq!(decode(b"caf\xe9 is open"), "café is open"); let t = encoding_rs::WINDOWS_1254.encode("İyi günler, çok teşekkür, ışık").0; assert_eq!(decode(&t), "İyi günler, çok teşekkür, ışık"); }
}
