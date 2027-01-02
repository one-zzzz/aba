//! Just enough of the zip format to read what subtitle sites and Letterboxd hand out.
use std::io::Read;

fn n16(b: &[u8], o: usize) -> Option<usize> { Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?) as usize) }
fn n32(b: &[u8], o: usize) -> Option<usize> { Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize) }

/// Every file inside whose name is wanted, unpacked. Never more than 64 MB each, and nothing is written to the disk.
pub fn read(b: &[u8], want: impl Fn(&str) -> bool) -> Vec<(String, Vec<u8>)> {
    let mut out = vec![];
    let Some(end) = (0..=b.len().saturating_sub(22)).rev().take(66_000).find(|&i| b[i..].starts_with(b"PK\x05\x06")) else { return out };
    let (Some(count), Some(mut o)) = (n16(b, end + 10), n32(b, end + 16)) else { return out };
    let mut left = 512usize << 20;
    for _ in 0..count.min(5000) {
        if !b.get(o..).is_some_and(|x| x.starts_with(b"PK\x01\x02")) { break }
        let (Some(how), Some(packed), Some(nl), Some(xl), Some(cl), Some(at)) = (n16(b, o + 10), n32(b, o + 20), n16(b, o + 28), n16(b, o + 30), n16(b, o + 32), n32(b, o + 42)) else { break };
        let name = String::from_utf8_lossy(b.get(o + 46..o + 46 + nl).unwrap_or(&[])).into_owned();
        o += 46 + nl + xl + cl;
        if !want(&name) { continue }
        let (Some(nl), Some(xl)) = (n16(b, at + 26), n16(b, at + 28)) else { continue };
        let s = at + 30 + nl + xl;
        let Some(raw) = s.checked_add(packed).and_then(|e| b.get(s..e)) else { continue };
        let data = match how {
            0 => raw.to_vec(),
            8 => { let mut v = vec![]; if flate2::read::DeflateDecoder::new(raw).take(64 << 20).read_to_end(&mut v).is_err() { continue } v }
            _ => continue,
        };
        if data.len() > left { break }
        left -= data.len();
        out.push((name, data));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    /// A small zip made by hand: one stored file, one packed file.
    pub fn make(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let (mut b, mut dir) = (vec![], vec![]);
        for (name, data, pack) in files {
            let raw = if *pack { let mut e = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::default()); e.write_all(data).unwrap(); e.finish().unwrap() } else { data.to_vec() };
            let at = b.len() as u32;
            let head = |sig: &[u8], v: &mut Vec<u8>, central: bool| {
                v.extend_from_slice(sig);
                if central { v.extend_from_slice(&20u16.to_le_bytes()) }
                v.extend_from_slice(&20u16.to_le_bytes()); v.extend_from_slice(&0u16.to_le_bytes()); v.extend_from_slice(&(if *pack { 8u16 } else { 0 }).to_le_bytes()); v.extend_from_slice(&[0; 8]);
                v.extend_from_slice(&(raw.len() as u32).to_le_bytes()); v.extend_from_slice(&(data.len() as u32).to_le_bytes()); v.extend_from_slice(&(name.len() as u16).to_le_bytes()); v.extend_from_slice(&0u16.to_le_bytes());
                if central { v.extend_from_slice(&[0; 10]); v.extend_from_slice(&at.to_le_bytes()) }
                v.extend_from_slice(name.as_bytes());
            };
            head(b"PK\x03\x04", &mut b, false); b.extend_from_slice(&raw); head(b"PK\x01\x02", &mut dir, true);
        }
        let at = b.len() as u32; b.extend_from_slice(&dir); b.extend_from_slice(b"PK\x05\x06\0\0\0\0"); for _ in 0..2 { b.extend_from_slice(&(files.len() as u16).to_le_bytes()) } b.extend_from_slice(&(dir.len() as u32).to_le_bytes()); b.extend_from_slice(&at.to_le_bytes()); b.extend_from_slice(&0u16.to_le_bytes()); b
    }
    #[test] fn both_kinds() {
        let z = make(&[("a.srt", b"hello", false), ("x/b.srt", "again and again and again".as_bytes(), true), ("c.txt", b"no", false)]);
        assert_eq!(read(&z, |n| n.ends_with(".srt")), vec![("a.srt".into(), b"hello".to_vec()), ("x/b.srt".into(), b"again and again and again".to_vec())]);
    }
    #[test] fn nonsense() { assert!(read(b"", |_| true).is_empty()); assert!(read(&[0x50; 300], |_| true).is_empty()); let z = make(&[("a", b"12345", true)]); for n in 0..z.len() { read(&z[..n], |_| true); } }
}
