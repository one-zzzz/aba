use crate::{media::vint, store::Store, subs::lang};
use serde_json::{json, Value};
use std::{fs::File, io::{Read, Seek, SeekFrom}, path::Path};

#[derive(Default, Debug, PartialEq)]
struct Track {
    kind: char,
    codec: String,
    lang: String,
    w: u64,
    h: u64,
    ch: u64,
}

fn be(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |a, x| a << 8 | *x as u64)
}

fn at(f: &mut File, pos: u64, n: u64) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(pos)).ok()?;
    let mut b = vec![];
    f.take(n).read_to_end(&mut b).ok()?;
    Some(b)
}

fn kids(b: &[u8]) -> Vec<(u64, &[u8])> {
    let (mut o, mut v) = (0, vec![]);
    while o < b.len() {
        let Some((id, a)) = vint(&b[o..], true) else { break };
        let Some((z, c)) = b.get(o + a..).and_then(|b| vint(b, false)) else { break };
        let s = o + a + c;
        let e = s.saturating_add(z.min(1 << 40) as usize).min(b.len());
        if s > b.len() || e <= o {
            break;
        }
        v.push((id, &b[s..e]));
        if id == 0x1F43B675 {
            break;
        }
        o = e;
    }
    v
}

fn mkv(b: &[u8]) -> Option<Vec<Track>> {
    let seg = kids(b).into_iter().find(|x| x.0 == 0x18538067)?.1;
    let tr = kids(seg).into_iter().find(|x| x.0 == 0x1654AE6B)?.1;
    Some(kids(tr).into_iter().filter(|x| x.0 == 0xAE).map(|(_, t)| {
        let k = kids(t);
        let g = |id: u64| k.iter().find(|x| x.0 == id).map(|x| x.1);
        let s = |id: u64| g(id).map(|x| String::from_utf8_lossy(x).trim_end_matches('\0').to_string()).unwrap_or_default();
        let (v, a) = (g(0xE0).map(kids).unwrap_or_default(), g(0xE1).map(kids).unwrap_or_default());
        let n = |v: &[(u64, &[u8])], id: u64| v.iter().find(|x| x.0 == id).map_or(0, |x| be(x.1));
        let l = s(0x22B59C);
        Track { kind: match g(0x83).map(be) { Some(1) => 'v', Some(2) => 'a', Some(0x11) => 's', _ => '?' }, codec: s(0x86), lang: if l.is_empty() { "eng".into() } else { l }, w: n(&v, 0xB0), h: n(&v, 0xBA), ch: n(&a, 0x9F) }
    }).collect())
}

fn atoms(b: &[u8]) -> Vec<(&[u8], &[u8])> {
    let (mut o, mut v) = (0, vec![]);
    while o + 8 <= b.len() {
        let z = be(&b[o..o + 4]) as usize;
        if z < 8 || o + z > b.len() {
            break;
        }
        v.push((&b[o + 4..o + 8], &b[o + 8..o + z]));
        o += z;
    }
    v
}

fn mp4(f: &mut File) -> Option<Vec<Track>> {
    let end = f.metadata().ok()?.len();
    let mut o = 0;
    let moov = loop {
        let h = at(f, o, 16)?;
        let (mut z, k) = (be(h.get(..4)?), h.get(4..8)?.to_vec());
        let hd = if z == 1 { z = be(h.get(8..16)?); 16 } else { 8 };
        if z == 0 {
            z = end - o;
        }
        if z < hd {
            return None;
        }
        if k == b"moov" {
            if z > 80 << 20 {
                return None;
            }
            break at(f, o + hd, z - hd)?;
        }
        o += z;
        if o + 8 > end {
            return None;
        }
    };
    let get = |b: &[u8], n: &[u8]| atoms(b).into_iter().find(|x| x.0 == n).map(|x| x.1.to_vec());
    Some(atoms(&moov).into_iter().filter(|x| x.0 == b"trak").filter_map(|(_, t)| {
        let m = get(t, b"mdia")?;
        let kind = match get(&m, b"hdlr")?.get(8..12)? { b"vide" => 'v', b"soun" => 'a', b"sbtl" | b"text" | b"subt" => 's', _ => return None };
        let d = get(&m, b"mdhd")?;
        let c = be(d.get(if d.first() == Some(&1) { 32..34 } else { 20..22 })?);
        let code: String = [10, 5, 0].iter().map(|s| ((c >> s & 31) as u8 + 0x60) as char).collect();
        let e = get(&get(&get(&m, b"minf")?, b"stbl")?, b"stsd")?;
        let e = e.get(8..)?;
        let n = |i: usize| e.get(i..i + 2).map_or(0, be);
        Some(Track { kind, codec: String::from_utf8_lossy(e.get(4..8)?).into(), lang: code, w: if kind == 'v' { n(32) } else { 0 }, h: if kind == 'v' { n(34) } else { 0 }, ch: if kind == 'a' { n(24) } else { 0 } })
    }).collect())
}

fn codec(c: &str) -> String {
    let l = c.to_lowercase();
    [("hevc", "HEVC"), ("hvc1", "HEVC"), ("hev1", "HEVC"), ("dvh", "HEVC"), ("avc", "H.264"), ("av1", "AV1"), ("av01", "AV1"), ("vp9", "VP9"), ("vp09", "VP9"), ("mpeg4", "MPEG-4"), ("mp4v", "MPEG-4"), ("eac3", "Dolby Digital Plus"), ("ec-3", "Dolby Digital Plus"), ("ac3", "Dolby Digital"), ("ac-3", "Dolby Digital"), ("truehd", "Dolby TrueHD"), ("dts", "DTS"), ("aac", "AAC"), ("mp4a", "AAC"), ("flac", "FLAC"), ("opus", "Opus"), ("mp3", "MP3"), ("mpeg/l3", "MP3"), ("pcm", "PCM")].iter().find(|x| l.contains(x.0)).map_or(String::new(), |x| x.1.into())
}

fn tongue(c: &str) -> String {
    lang(c).map(String::from).unwrap_or_else(|| if matches!(c, "und" | "" | "```" | "mul" | "zxx") { "Unknown language".into() } else { c.to_uppercase() })
}

pub fn file(s: &Store, rel: &str) -> Result<Value, String> {
    let p = Path::new(&s.kv("folder").unwrap_or_default()).join(rel);
    let mut f = File::open(&p).map_err(|_| "That file isn't there. Is the drive connected?")?;
    let head = at(&mut f, 0, 4 << 20).unwrap_or_default();
    let t = if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) { mkv(&head) } else { mp4(&mut f) }.unwrap_or_default();
    let v = t.iter().find(|t| t.kind == 'v');
    let sound: Vec<String> = t.iter().filter(|t| t.kind == 'a').map(|t| {
        let n = match t.ch { 1 => "mono", 2 => "stereo", 6 => "5.1", 8 => "7.1", _ => "" };
        format!("{}, {} {n}", tongue(&t.lang), codec(&t.codec)).replace(",  ", "").trim_end_matches([' ', ',']).to_string()
    }).collect();
    let mut subs: Vec<String> = t.iter().filter(|t| t.kind == 's').map(|t| tongue(&t.lang)).collect();
    subs.dedup();
    Ok(json!({"w": v.map_or(0, |t| t.w), "h": v.map_or(0, |t| t.h), "v": v.map_or(String::new(), |t| codec(&t.codec)), "a": sound, "s": subs, "gb": (f.metadata().map_or(0, |m| m.len()) as f64 / 1e7).round() / 100., "n": p.file_name().map(|n| n.to_string_lossy().into_owned())}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eb(id: &[u8], d: &[u8]) -> Vec<u8> {
        let mut b = id.to_vec();
        b.push(0x40 | (d.len() >> 8) as u8);
        b.push(d.len() as u8);
        b.extend(d);
        b
    }

    #[test]
    fn reads_tracks() {
        let v = eb(&[0xAE], &[eb(&[0x83], &[1]), eb(&[0x86], b"V_MPEGH/ISO/HEVC"), eb(&[0xE0], &[eb(&[0xB0], &[7, 128]), eb(&[0xBA], &[4, 56])].concat())].concat());
        let a = eb(&[0xAE], &[eb(&[0x83], &[2]), eb(&[0x86], b"A_EAC3"), eb(&[0x22, 0xB5, 0x9C], b"ara"), eb(&[0xE1], &eb(&[0x9F], &[6]))].concat());
        let b = [eb(&[0x1A, 0x45, 0xDF, 0xA3], &[]), eb(&[0x18, 0x53, 0x80, 0x67], &eb(&[0x16, 0x54, 0xAE, 0x6B], &[v, a].concat()))].concat();
        let t = mkv(&b).unwrap();
        assert_eq!((t[0].w, t[0].h, codec(&t[0].codec)), (1920, 1080, "HEVC".into()));
        assert_eq!((t[1].ch, tongue(&t[1].lang), codec(&t[1].codec)), (6, "Arabic".into(), "Dolby Digital Plus".into()));
        assert_eq!(tongue("und"), "Unknown language");
    }
}
