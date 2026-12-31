//! Reads what a file name and the file itself say. Files are only ever opened for reading.
use std::{fs::{File, Metadata}, io::{Read, Seek, SeekFrom}, os::windows::{ffi::OsStrExt, fs::MetadataExt}, collections::HashMap, path::{Path, PathBuf}, sync::Mutex, time::{Duration, SystemTime}};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Named { pub title: String, pub year: Option<i32>, pub season: Option<u32>, pub episode: Option<u32>, pub ep_title: String, pub quality: String, pub hdr: bool }

pub const VIDEO: &[&str] = &["mp4", "mkv", "avi", "mov", "m4v", "webm", "wmv", "ts", "m2ts", "mts", "mpg", "mpeg", "flv", "ogv", "ogm", "divx"];
const STOP: &[&str] = &["480p", "576p", "720p", "1080p", "1080i", "1080", "2160p", "4k", "uhd", "bluray", "blu-ray", "brrip", "bdrip", "bd-rip", "bdremux", "remux", "webrip", "web-rip", "web", "web-dl", "hdrip", "dvdrip", "dvd-rip", "dvdscr", "hdcam", "hdts", "x264", "x265", "h264", "h265", "hevc", "xvid", "ac3", "yify", "remastered", "repack", "extended", "unrated", "amzn", "dsnp", "nf", "10bit", "hdtv", "hsbs", "h-sbs", "half-sbs"];
/// Words for a season in the languages folders are often written in.
const SEASON: &[&str] = &["season", "series", "saison", "staffel", "temporada", "stagione", "seizoen", "сезон", "الموسم", "موسم"];

/// Leaves out what is not part of a name: {tmdb-949}, {edition-Final Cut}, [imdbid-tt0113277].
fn strip(s: &str) -> String {
    let s = s.replace('【', "[").replace('】', "]"); let (mut o, mut r) = (String::new(), s.as_str());
    while let Some(i) = r.find(['{', '[']) {
        let curly = r[i..].starts_with('{'); let Some(j) = r[i..].find(if curly { '}' } else { ']' }) else { break }; let inner = r[i + 1..i + j].to_ascii_lowercase();
        let id = ["imdb", "tmdb", "tvdb", "anidb", "tvmaze"].iter().any(|x| inner.strip_prefix(x).is_some_and(|y| y.starts_with(['-', 'i', ':', '=']))); o.push_str(&r[..i]); if curly || id { o.push(' ') } else { o.push_str(&r[i..=i + j]) } r = &r[i + j + 1..];
    } o.push_str(r); o
}
fn digits(x: &str) -> bool { !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()) }
fn words(s: &str) -> Vec<String> {
    let t: String = strip(s).chars().map(|c| if matches!(c, '.' | '_' | '[' | ']' | '(' | ')') { ' ' } else { c }).collect();
    t.split_whitespace().filter(|w| !(w.len() > 8 && w.strip_prefix("tt").is_some_and(digits))).map(str::to_string).collect()
}
fn low(w: &[String]) -> Vec<String> { w.iter().map(|x| x.to_lowercase()).collect() }
fn year_of(w: &str) -> Option<i32> { if w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()) { let y: i32 = w.parse().ok()?; (1900..=1971 + (crate::store::now() / 31_556_952) as i32).contains(&y) /* a year still to come belongs to the title */.then_some(y) } else { None } }
/// An episode number as people write it: "5", "05", "05v2", "01-02". Never more than four digits.
fn epnum(x: &str) -> Option<u32> { let d: String = x.chars().take_while(|c| c.is_ascii_digit()).collect(); let r = x[d.len()..].to_ascii_lowercase(); (!d.is_empty() && d.len() < 5 && (r.is_empty() || r.strip_prefix('v').is_some_and(|v| v.len() == 1 && digits(v)) || r.strip_prefix('-').is_some_and(|v| v.len() == d.len() && digits(v)))).then(|| d.parse().ok()).flatten() }
fn se(w: &str) -> Option<(u32, u32)> {
    let l = w.to_ascii_lowercase(); let r = l.strip_prefix('s')?; let e = r.find('e')?;
    let s: u32 = r[..e].parse().ok()?; let n = &r[e + 1..]; let n: String = n.strip_prefix('p').unwrap_or(n).chars().take_while(|c| c.is_ascii_digit()).collect(); Some((s, n.parse().ok()?))
}
/// "1x05" and "01x05-06", also joined to a second one.
fn cross(x: &str) -> Option<(u32, u32)> { let (a, b) = x.split_once('x')?; let b = b.split('-').next()?; (a.len() < 3 && b.len() > 1 && b.len() < 4 && digits(a) && digits(b)).then(|| Some((a.parse().ok()?, b.parse().ok()?))).flatten() }
/// "1x05", "S01 E05" and "Season 1 Episode 5". The last number says how many words were used.
fn apart(w: &[String], i: usize) -> Option<(u32, u32, usize)> {
    if w[i] == "-" { return None }
    let l: Vec<String> = w[i..].iter().filter(|x| *x != "-").take(4).map(|x| x.to_ascii_lowercase()).collect(); let num = |x: &str| (x.len() < 4 && digits(x)).then(|| x.parse::<u32>().ok()).flatten(); let at = |n: usize| l.get(n).map_or("", |x| x.as_str()); let e = |x: &str| x.strip_prefix("ep").or(x.strip_prefix('e')).and_then(num);
    let gap = |n: usize| { let mut k = 0; let mut j = i; while k < n { if w[j] != "-" { k += 1 } j += 1 } j - i };
    if i > 0 { if let Some((s, e)) = cross(at(0)) { return Some((s, e, 1)) } }
    if let (Some(s), Some(e)) = (at(0).strip_prefix('s').and_then(num), e(at(1))) { return Some((s, e, gap(2))) }
    if at(0) == "season" { if let Some(n) = e(at(2)) { return Some((num(at(1))?, n, gap(3))) } if matches!(at(2), "episode" | "ep" | "e") { return Some((num(at(1))?, num(at(3))?, gap(4))) } } None
}
/// An episode with no season in its name: "E05", "Ep 05", "Episode 5", "1of6". The place, the number, the words used.
fn loose(w: &[String]) -> Option<(usize, u32, usize)> {
    let l = low(w); (1..l.len()).find_map(|i| {
        let x = l[i].as_str(); let short = |x: &str| epnum(x).filter(|_| x.chars().take_while(|c| c.is_ascii_digit()).count() < 4);
        if let Some(n) = x.strip_prefix("ep").and_then(short).or_else(|| x.strip_prefix('e').filter(|d| d.len() > 1).and_then(short)) { return Some((i, n, 1)) }
        if matches!(x, "episode" | "ep" | "eps") && norm(&l[..i].join(" ")) != "starwars" { if let Some(n) = l.get(i + 1).and_then(|x| short(x)) { return Some((i, n, 2)) } }
        let of = |a: &str, b: &str| -> Option<u32> { let (n, m): (u32, u32) = (a.parse().ok()?, b.parse().ok()?); (n > 0 && m > 2 && n <= m && m < 100).then_some(n) };
        let p = (i > 1 && l[i - 1] == "part") as usize; if let Some(n) = x.split_once("of").and_then(|(a, b)| of(a, b)) { return Some((i - p, n, 1 + p)) } if l.get(i + 1).is_some_and(|x| x == "of") { if let Some(n) = l.get(i + 2).and_then(|b| of(x, b)) { return Some((i - p, n, 3 + p)) } } None
    })
}
/// The day in the name of a daily show: "2024.03.15", "15-03-2024". The place, the year, month and day, the words used.
fn dated(w: &[String]) -> Option<(usize, i32, u32, usize)> {
    let day = |a: &str, b: &str, c: &str| -> Option<(i32, u32)> { let (y, m, d) = if let Some(y) = year_of(a) { (y, b, c) } else { (year_of(c)?, b, a) }; if m.len() != 2 || d.len() != 2 { return None } let (m, d): (u32, u32) = (m.parse().ok()?, d.parse().ok()?); ((1..13).contains(&m) && (1..32).contains(&d)).then_some((y, m * 100 + d)) };
    (1..w.len()).find_map(|i| { let p: Vec<&str> = w[i].split('-').collect(); if let [a, b, c] = p[..] { if let Some((y, d)) = day(a, b, c) { return Some((i, y, d, 1)) } } if i + 2 < w.len() { if let Some((y, d)) = day(&w[i], &w[i + 1], &w[i + 2]) { return Some((i, y, d, 3)) } } None })
}
/// "LordoftheRings" -> "Lordofthe Rings"
fn split_camel(s: &str) -> String {
    if s.contains(' ') || s.len() < 12 { return s.to_string() }
    let mut o = String::new(); let mut prev = ' ';
    for c in s.chars() { if c.is_uppercase() && prev.is_lowercase() { o.push(' ') } o.push(c); prev = c } o
}
fn tidy(mut v: Vec<String>) -> String {
    while v.len() > 1 && v.last().is_some_and(|w| !w.eq_ignore_ascii_case("web") && STOP.contains(&w.to_ascii_lowercase().as_str()) || w == "-") { v.pop(); }
    let mut s = v.join(" ");
    if let Some(i) = s.find("---") { s.truncate(i) } // "---5" at the end of a name is only a number somebody added
    let s = split_camel(s.trim_matches(|c: char| c == '-' || c == ' ')).trim().to_string();
    // "Matrix, The"
    for a in ["The", "A", "An"] { if let Some(r) = s.strip_suffix(&format!(", {a}")) { return format!("{a} {r}") } } s
}
/// The name of an episode: up to the quality words, without "v2", "END" and dates.
fn ept(w: &[String]) -> String { tidy(w.iter().skip_while(|x| *x == "-").take_while(|x| !STOP.contains(&x.to_ascii_lowercase().as_str())).filter(|x| !(matches!(x.as_str(), "END" | "BD") || x.len() == 2 && x.starts_with('v') && digits(&x[1..]) || x.len() == 6 && digits(x))).cloned().collect()) }
/// Names from the internet often start with where they came from: "[YTS.MX] Coco", "www.site.com - Leo". True when something was taken off.
fn untag(name: &str) -> (&str, bool) {
    let t = name.trim_start(); if let Some((tag, rest)) = t.strip_prefix('[').and_then(|r| r.split_once(']')) { let r = rest.trim_start_matches([' ', '.', '_', '-']); if !tag.eq_ignore_ascii_case("rec") && year_of(tag.trim()).is_none() && words(r).first().is_some_and(|w| year_of(w).is_none()) { return (r, true) } }
    if t.to_ascii_lowercase().starts_with("www.") { if let Some((site, rest)) = t.split_once(" - ").or_else(|| t.split_once(' ')) { if !site.trim().contains(' ') && !rest.trim().is_empty() { return (rest.trim_start_matches([' ', '-']), true) } } } (name, false)
}
/// "[Group] Frieren - 05": the number after the dash is the episode. The season can be in the name: "2nd Season", "Season 2", "S2".
/// Without a [Group] only a number with a zero in front counts, because "Ocean - 11" can be a film.
fn fansub(w: &[String], tagged: bool) -> Option<(usize, Option<u32>, u32, usize)> {
    let zero = |x: &str| x.len() > 1 && x.starts_with('0'); let stop = w.iter().position(|x| STOP.contains(&x.to_ascii_lowercase().as_str())).unwrap_or(w.len());
    let (i, at) = match (1..w.len().saturating_sub(1)).rev().find(|&i| w[i] == "-" && epnum(&w[i + 1]).is_some() && (tagged || zero(&w[i + 1]))) { Some(i) => (i, i + 1), None if tagged => { let j = (1..stop).rev().find(|&j| epnum(&w[j]).is_some() && year_of(&w[j]).is_none() && (zero(&w[j]) || w[j].len() > 2))?; (j, j) } None => return None };
    let e = epnum(&w[at])?; let l = low(&w[..i]); let n = l.len(); if let Some((k, s, used)) = season_at(&l) { if k + used == n { return Some((k, Some(s), e, at + 1)) } } Some((n, None, e, at + 1))
}
fn one(name: &str) -> Named {
    let full = strip(name); let (name, tagged) = untag(&full); let mut w = words(name); let low1 = name.to_ascii_lowercase(); let mut n = Named::default(); let is_stop = |x: &str| STOP.contains(&x.to_ascii_lowercase().as_str());
    n.quality = if low1.contains("2160p") || low1.contains("4k") || low1.contains("uhd blu") && low1.contains("2160") { "4K" } else if low1.contains("1080") { "HD" } else if low1.contains("720p") { "HD" } else { "" }.into();
    n.hdr = low1.contains("hdr") || low1.contains(".dv.");
    // the show before the episode number, with its year when it has one
    let show = |n: &mut Named, w: &[String]| { let mut t = w.to_vec(); while t.len() > 1 && t.last().is_some_and(|x| x == "-") { t.pop(); } if let Some(y) = t.last().and_then(|x| year_of(x)) { if t.len() > 1 { n.year = Some(y); t.pop(); } } n.title = tidy(t) };
    if let Some((i, (s, e, used))) = (0..w.len()).find_map(|i| se(&w[i]).map(|v| (v.0, v.1, 1)).or_else(|| apart(&w, i)).map(|v| (i, v))) { n.season = Some(s); n.episode = Some(e); show(&mut n, &w[..i]); n.ep_title = ept(&w[i + used..]); return n }
    if let Some((i, y, d, used)) = dated(&w) { n.season = Some(y as u32); n.episode = Some(d); n.title = tidy(w[..i].to_vec()); n.ep_title = ept(&w[i + used..]); return n }
    // "Show - 12.5" is a special between two episodes
    { let r: Vec<&str> = name.split_whitespace().collect(); if let Some(i) = (1..r.len().saturating_sub(1)).find(|&i| r[i] == "-" && r[i + 1].trim_end_matches(['[', '(']).strip_suffix(".5").is_some_and(|x| x.len() < 4 && digits(x))) { let x = r[i + 1]; n.season = Some(0); n.episode = x.split('.').next().and_then(|x| x.parse().ok()); n.title = tidy(words(&r[..i].join(" "))); n.ep_title = format!("Episode {x}"); return n } }
    if let Some((i, e, used)) = loose(&w) { n.episode = Some(e); show(&mut n, &w[..i]); n.ep_title = ept(&w[i + used..]); return n }
    if tagged || !w.iter().any(|x| year_of(x).is_some()) { if let Some((i, s, e, used)) = fansub(&w, tagged) { n.season = s; n.episode = Some(e); n.title = tidy(w[..i].to_vec()); n.ep_title = ept(&w[used..]); return n } }
    // "01 - Iron Man (2008)": a number somebody added. "1995 - Heat" and "(1995) Heat": the year is in front
    if w.len() > 2 && digits(&w[0]) {
        let later = w[1..].iter().any(|x| year_of(x).is_some());
        if w[0].len() < 4 && (w[0].len() > 1 && w[0].starts_with('0') || w[1] == "-" && later && w[0].len() < 3) { w.remove(0); if w[0] == "-" { w.remove(0); } }
        else if let Some(y) = year_of(&w[0]).filter(|_| !later && w[1] == "-") { w.drain(..2); w.push(y.to_string()) }
    } if w.len() > 1 && name.trim_start().starts_with(['(', '[']) && !w[1..].iter().any(|x| year_of(x).is_some()) { if let Some(y) = year_of(&w[0]) { w.remove(0); let at = w.iter().position(|x| is_stop(x)).unwrap_or(w.len()); w.insert(at, y.to_string()) } }
    let stop = w.iter().enumerate().position(|(i, x)| i > 0 && is_stop(x) && !(x.eq_ignore_ascii_case("web") && w[i + 1..].iter().any(|y| year_of(y).is_some()))).unwrap_or(w.len());
    // the last year before the quality words is the release year ("Wonder Woman 1984 2020"). "Summer of 1942" is a whole title
    let yi = (1..w.len()).rev().filter(|&i| i <= stop + 2).find(|&i| year_of(&w[i]).is_some()).filter(|&i| !matches!(w[i - 1].to_ascii_lowercase().as_str(), "of" | "in" | "from"));
    let end = match yi { Some(i) => { n.year = year_of(&w[i]); i.min(stop.max(1)) } None => stop.max(1).min(w.len()) };
    let dotted = !name.contains(' '); let mut t = w[..end].to_vec(); let bare_the = |t: &[String]| t.len() < 2 || t.len() == 2 && t[0].eq_ignore_ascii_case("the");
    if n.year.is_none() { while !bare_the(&t) { let x = t.last().unwrap().to_ascii_lowercase(); let next = w.get(t.len()).map(|x| x.to_ascii_lowercase()).unwrap_or_default(); let q = stop < w.len(); if q && matches!(x.as_str(), "proper" | "multi" | "imax" | "french" | "german" | "italian" | "spanish" | "hindi" | "dubbed" | "subbed" | "theatrical" | "uncut" | "internal" | "limited" | "criterion") || dotted && matches!(x.as_str(), "imax" | "multi" | "proper") || x == "3d" && next.ends_with("sbs") { t.pop(); } else { break } } }
    if n.year.is_some() || dotted || stop < w.len() { let l: Vec<String> = t.iter().map(|x| x.to_ascii_lowercase().replace(['\'', '’'], "")).collect(); for cut in [&["the", "final", "cut"][..], &["final", "cut"], &["directors", "cut"], &["ultimate", "cut"], &["special", "edition"], &["collectors", "edition"], &["anniversary", "edition"]] { if l.len() > cut.len() && l[..l.len() - cut.len()] != ["the".to_string()] && l.ends_with(&cut.iter().map(|x| x.to_string()).collect::<Vec<_>>()) { t.truncate(t.len() - cut.len()); break } } }
    // one film on two discs: "Gladiator CD1", "Gladiator - Disc 2". "part1" is written as "Part 1", which can be the film's own name
    { let l = low(&t); let k = l.len(); let disc = |x: &str| matches!(x, "cd" | "dvd" | "disc" | "disk"); if k > 1 && l[k - 1].len() < 6 && disc(l[k - 1].trim_end_matches(|c: char| c.is_ascii_digit())) && l[k - 1].ends_with(|c: char| c.is_ascii_digit()) { t.pop(); } else if k > 2 && disc(&l[k - 2]) && digits(&l[k - 1]) { t.truncate(k - 2) } else if k > 1 { if let Some(x) = l[k - 1].strip_prefix("part").filter(|x| digits(x)) { t.pop(); t.push("Part".into()); t.push(x.into()) } } }
    n.title = tidy(t); n
}
fn number(x: &str) -> Option<u32> { x.parse().ok().or_else(|| ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"].iter().position(|y| *y == x).map(|i| i as u32 + 1)).or_else(|| [["الاول", "الأول"], ["الثاني", "الثانى"], ["الثالث", "الثالث"], ["الرابع", "الرابع"], ["الخامس", "الخامس"]].iter().position(|y| y.contains(&x)).map(|i| i as u32 + 1)) }
/// Where a season is written: "Season 1", "Season1", "S02", "2nd Season", "Staffel 1", "Season One". The place, the season, the words used.
fn season_at(l: &[String]) -> Option<(usize, u32, usize)> {
    let nth = |x: &str| x.strip_suffix("st").or(x.strip_suffix("nd")).or(x.strip_suffix("rd")).or(x.strip_suffix("th")).and_then(|x| x.parse::<u32>().ok());
    l.iter().enumerate().find_map(|(i, x)| {
        if SEASON.contains(&x.as_str()) { if let Some(n) = l.get(i + 1).and_then(|y| number(y)) { return Some((i, n, 2)) } if let Some(n) = i.checked_sub(1).and_then(|k| nth(&l[k])) { return Some((i - 1, n, 2)) } }
        if i == 0 && x == "book" { if let Some(n) = l.get(1).and_then(|y| number(y)) { return Some((0, n, 2)) } }
        SEASON.iter().find_map(|s| x.strip_prefix(s)).or(x.strip_prefix('s')).filter(|n| n.len() < 3 && digits(n)).and_then(|n| n.parse().ok()).map(|n| (i, n, 1))
    })
}
/// The season a folder is for: "Season 1", "Breaking Bad Season 2 Complete", "S02".
fn season_of(dir: &str) -> Option<u32> { if dir.trim().eq_ignore_ascii_case("specials") { return Some(0) } season_at(&low(&words(dir))).map(|x| x.1) }
/// "Season 1\\03 - Pilot.mkv", "Season 1\\Episode 3.mkv", "S01\\E03.mkv", "Season 1\\1x03.mkv": only a number, because the folder says the rest.
fn bare(stem: &str, season: u32) -> Option<Named> {
    let w = words(stem); if one(stem).year.is_some() { return None } let l = w.first()?.to_ascii_lowercase(); let num = |x: &str| epnum(x).filter(|_| x.chars().take_while(|c| c.is_ascii_digit()).count() < 4);
    let (s, e, used) = if let Some((s, e)) = cross(&l) { (s, e, 1) } else if let Some(n) = num(&l).or_else(|| l.strip_prefix("ep").and_then(num)).or_else(|| l.strip_prefix('e').and_then(num)) { (season, n, 1) } else if matches!(l.as_str(), "episode" | "ep" | "e") { (season, num(w.get(1)?)?, 2) } else { return None };
    let e = if e > 100 && e / 100 == season { e % 100 } else { e }; let q = one(stem); Some(Named { season: Some(s), episode: Some(e), ep_title: ept(&w[used..]), title: String::new(), year: None, quality: q.quality, hdr: q.hdr })
}
/// The same without a season folder: "Dark\\E05.mkv", "Dark\\Episode 5.mkv", "Dark\\1x05.mkv", "One Piece\\1085.mkv".
fn lone(stem: &str) -> Option<Named> {
    let w = words(stem); let l = w.first()?.to_ascii_lowercase(); let only = w.len() == 1 && digits(&l) && year_of(&l).is_none() && (l.len() == 4 || l.len() > 1 && l.starts_with('0'));
    if only { return Some(Named { episode: l.parse().ok(), ..Named::default() }) } if digits(&l) { return None } bare(stem, 1)
}
/// "Dark\Season 1\S01E01.mkv": the show's name is only in a folder above the file.
fn from_folder(p: &Path, mut f: Named) -> Named {
    for d in p.ancestors().skip(1).filter_map(|d| d.file_name()) {
        let w = words(&d.to_string_lossy()); let l = low(&w);
        let end = season_at(&l).map(|x| x.0).or_else(|| l.iter().position(|x| x == "specials" || x == "season")).or_else(|| (1..l.len()).find(|&i| l[i] == "complete" && l.get(i + 1).is_none_or(|x| matches!(x.as_str(), "series" | "season" | "seasons" | "collection" | "box"))).map(|i| if l[i - 1] == "the" && i > 1 { i - 1 } else { i })).unwrap_or(w.len());
        if end > 0 { let g = one(&w[..end].join(" ")); f.title = g.title; f.year = f.year.or(g.year); break }
    }
    f
}
/// The other episodes in a file that holds several: "S02E01E02", "S02E01-E03", "S02E01-02", "S02E01-S02E02", "S02E01 & E02", "1x01-1x02".
pub fn with(rel: &str, season: u32, e: u32) -> Vec<u32> {
    let n = rel.rsplit('\\').next().unwrap_or("").to_ascii_lowercase(); let Some(at) = [format!("s{season:02}e{e:02}"), format!("s{season}e{e}"), format!("s{season:02}ep{e:02}"), format!("{season}x{e:02}"), format!("- {e:02}")].iter().find_map(|k| n.find(k.as_str()).map(|i| i + k.len())) else { return vec![] };
    let (mut r, mut last, mut o) = (&n[at..], e, vec![]);
    loop {
        let t = r.trim_start_matches(' '); let (t, join) = match t.chars().next() { Some(c @ ('-' | '+' | '&')) => (t[1..].trim_start_matches(' '), Some(c)), _ => (t, None) }; let tight = r.len() - t.len() <= join.is_some() as usize;
        let (t, again) = [format!("s{season:02}"), format!("s{season}"), format!("{season:02}x"), format!("{season}x")].iter().find_map(|k| t.strip_prefix(k.as_str()).filter(|x| k.ends_with('x') || x.starts_with('e'))).map_or((t, false), |x| (x, true));
        let (t, letter) = t.strip_prefix("ep").or(t.strip_prefix('e')).or(t.strip_prefix('x').filter(|_| tight)).map_or((t, false), |x| (x, true)); let d: String = t.chars().take_while(|c| c.is_ascii_digit()).collect(); let Ok(x) = d.parse::<u32>() else { break };
        let ok = again || letter && (join.is_some() || tight || d.len() > 1) || join == Some('-') && tight && d.len() == 2; if !ok || x <= last || x > last + 9 || t[d.len()..].starts_with(|c: char| c.is_alphabetic() && c != 'e' && c != 'x') { break } if join == Some('-') { o.extend(last + 1..=x) } else { o.push(x) } last = x; r = &t[d.len()..]
    } o
}
/// `rel` is the path inside the movie folder. The folder name wins for a movie that has its own folder with a year.
pub fn parse(rel: &str) -> Named {
    let p = Path::new(rel); let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(); let mut f = one(&stem); let dir = p.parent().and_then(|d| d.file_name()).map(|s| s.to_string_lossy().into_owned()); let ds = dir.as_deref().and_then(season_of);
    if let (None, Some(s)) = (f.episode, ds) {
        /* "Naruto\Season 1\Naruto - 05": the show's own name in front of the number is skipped, also when it is written a little differently */
        let name = from_folder(p, Named::default()).title; let show = norm(&name); let w = words(&stem); let l = low(&w); let same = |i: usize| { let k = match season_at(&l[..i]) { Some((k, _, u)) if k + u == i => k, _ => i }; k == 0 || alike(&w[..k].join(" "), &name) > 0.5 };
        let at = (1..w.len()).find(|&i| !show.is_empty() && norm(&w[..i].join(" ")) == show).or_else(|| (1..w.len().saturating_sub(1)).rev().find(|&i| w[i] == "-" && epnum(&w[i + 1]).is_some() && same(i))).or_else(|| (w.len() > 1 && epnum(&w[w.len() - 1]).is_some() && year_of(&w[w.len() - 1]).is_none() && same(w.len() - 1)).then(|| w.len() - 1));
        let rest = at.map(|i| w[i..].iter().skip_while(|x| *x == "-").cloned().collect::<Vec<_>>().join(" ")); if let Some(b) = bare(rest.as_deref().unwrap_or(&stem), s) { f = b }
    } else if let (true, Some(d), None) = (f.episode.is_none(), &dir, f.year) { let g = one(d); if g.year.is_none() && norm(&g.title) != norm(&stem) { if let Some(b) = lone(&stem) { f = b } } }
    if f.episode.is_some() {
        if f.season.is_none() { f.season = Some(ds.unwrap_or(1)); let g = from_folder(p, Named::default()); if ds.is_some() && alike(&f.title, &g.title) > 0.5 { f.title = g.title; f.year = f.year.or(g.year) } }
        if f.title.is_empty() { return from_folder(p, f) } if f.year.is_none() { let g = from_folder(p, Named::default()); if alike(&f.title, &g.title) > 0.8 { f.year = g.year } } return f
    }
    if let Some(d) = dir { let g = one(&d); /* "The Godfather Trilogy (1972)" holds three films, each with its own name */ let many = low(&words(&d)).iter().any(|x| matches!(x.as_str(), "collection" | "trilogy" | "saga" | "quadrilogy" | "anthology" | "duology" | "pentalogy" | "hexalogy")) && !norm(&g.title).contains(&norm(&f.title));
        if g.year.is_some() && g.season.is_none() && g.episode.is_none() && !many && !(f.year.is_some() && alike(&f.title, &g.title) < 0.5) { return Named { quality: if g.quality.is_empty() { f.quality } else { g.quality.clone() }, hdr: g.hdr || f.hdr, ..g } } }
    f
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Probe { pub secs: f64, pub width: u32 }
fn be(b: &[u8]) -> u64 { b.iter().fold(0, |a, x| a << 8 | *x as u64) }
fn read_at(f: &mut File, at: u64, n: usize) -> Option<Vec<u8>> { f.seek(SeekFrom::Start(at)).ok()?; let mut b = vec![0; n]; f.read_exact(&mut b).ok()?; Some(b) }
/// Download programs often make the whole file first and fill it in later. If any of a few spots is still empty,
/// the file is not finished.
static HALF: Mutex<Option<HashMap<PathBuf, (u64, u64, Option<SystemTime>)>>> = Mutex::new(None);
static FULL: Mutex<Option<HashMap<PathBuf, u64>>> = Mutex::new(None);
pub fn whole(p: &Path) -> bool {
    let Ok(m) = std::fs::metadata(p) else { return false }; let now = (m.len(), there(p, &m), m.modified().ok());
    if HALF.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|h| h.get(p)).is_some_and(|x| *x == now) { return false }
    let ok = read_whole(p); let mut g = HALF.lock().unwrap_or_else(|e| e.into_inner()); let h = g.get_or_insert_with(HashMap::new); if ok { h.remove(p); } else { h.insert(p.to_path_buf(), now); } ok
}
fn read_whole(p: &Path) -> bool {
    let Ok(mut f) = File::open(p) else { return false }; let Ok(m) = f.metadata() else { return false }; let z = m.len(); if there(p, &m) < z { return false }
    if m.modified().ok().and_then(|t| t.elapsed().ok()).is_none_or(|d| d < Duration::from_secs(172_800)) && total(&mut f, z).is_some_and(|t| t > z) { return false }
    let mut b = vec![0u8; 65536]; for i in 0..6u64 { let at = (z.saturating_sub(65536)) / 5 * i; if f.seek(SeekFrom::Start(at)).is_err() { return false } let Ok(n) = f.read(&mut b) else { return false }; let n = if i == 0 { n.min(16) } else { n }; if n == 0 || b[..n].iter().all(|x| *x == 0) { return false } } true
}
pub fn sparse(m: &Metadata) -> bool { m.file_attributes() & 0x200 != 0 }
fn there(p: &Path, m: &Metadata) -> u64 {
    if !sparse(m) { return m.len() }
    let w: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect(); let mut hi = 0u32;
    let lo = unsafe { windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW(w.as_ptr(), &mut hi) };
    if lo == u32::MAX && hi == 0 { m.len() } else { (hi as u64) << 32 | lo as u64 }
}
fn total(f: &mut File, z: u64) -> Option<u64> {
    let b = read_at(f, 0, z.min(4096) as usize)?;
    if b.get(..4)? == [0x1A, 0x45, 0xDF, 0xA3] {
        let (n, u) = vint(&b[4..], false)?; let at = 4 + u + n as usize; if b.get(at..at + 4)? != [0x18, 0x53, 0x80, 0x67] { return None }
        let (n, u) = vint(b.get(at + 4..)?, false)?; return (n != (1u64 << (7 * u)) - 1).then_some((at + 4 + u) as u64 + n);
    }
    if !matches!(b.get(4..8)?, b"ftyp") { return None } let mut o = 0u64;
    for _ in 0..64 { if o >= z { return Some(o) } let h = read_at(f, o, 16.min((z - o) as usize))?; let mut n = be(h.get(..4)?); if n == 1 { n = be(h.get(8..16)?) } if n < 8 || !h.get(4..8)?.iter().all(|c| c.is_ascii_graphic() || *c == b' ') { return None } o += n } None
}
pub fn progress(p: &Path) -> Option<u8> {
    let m = std::fs::metadata(p).ok()?; let known = FULL.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|h| h.get(p).copied());
    let t = match known { Some(t) => t, None => { if there(p, &m) == 0 { return None } let t = total(&mut File::open(p).ok()?, m.len())?.max(1); FULL.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(p.to_path_buf(), t); t } }; Some((there(p, &m).min(t) * 100 / t).min(99) as u8)
}
pub fn settled(p: &Path) -> bool { let Ok(m) = std::fs::metadata(p) else { return true }; m.len() > 5 << 20 && m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(60)) && whole(p) }
pub fn probe(p: &Path) -> Probe { let mut f = match File::open(p) { Ok(f) => f, Err(_) => return Probe::default() }; mp4(&mut f).or_else(|| mkv(&mut f)).unwrap_or_default() }
fn mp4(f: &mut File) -> Option<Probe> {
    let end = f.metadata().ok()?.len(); let mut o = 0;
    while o + 8 <= end {
        let h = read_at(f, o, 16.min((end - o) as usize))?; let mut z = be(&h[..4]); let mut hd = 8; if z == 1 { z = be(h.get(8..16)?); hd = 16 } if z == 0 { z = end - o }
        if o == 0 && !matches!(&h[4..8], b"ftyp" | b"moov" | b"free" | b"mdat" | b"wide" | b"skip") { return None }
        if z < hd { return None } if &h[4..8] == b"moov" { if z > 80 << 20 { return None } let m = read_at(f, o + hd, (z - hd) as usize)?; let mut r = Probe::default(); atoms(&m, &mut r); return (r.secs > 0.).then_some(r) }
        if z < hd { return None } o += z
    } None
}
fn atoms(b: &[u8], r: &mut Probe) {
    let mut o = 0;
    while o + 8 <= b.len() {
        let z = be(&b[o..o + 4]) as usize; if z < 8 || o + z > b.len() { return } let d = &b[o + 8..o + z];
        match &b[o + 4..o + 8] {
            b"trak" => atoms(d, r),
            b"mvhd" if d.len() >= 32 => { let (t, n) = if d[0] == 1 { (be(&d[20..24]), be(&d[24..32])) } else { (be(&d[12..16]), be(&d[16..20])) }; if t > 0 { r.secs = n as f64 / t as f64 } }
            b"tkhd" => { let at = if d[0] == 1 { 88 } else { 76 }; if d.len() >= at + 4 { r.width = r.width.max((be(&d[at..at + 4]) >> 16) as u32) } }
            _ => {}
        } o += z
    }
}
pub fn vint(b: &[u8], keep: bool) -> Option<(u64, usize)> { let f = *b.first()?; let n = f.leading_zeros() as usize + 1; if n > 8 || b.len() < n { return None } let mut v = be(&b[..n]); if !keep { v &= (1u64 << (7 * n)) - 1 } Some((v, n)) }
fn mkv(f: &mut File) -> Option<Probe> {
    let z = f.metadata().ok()?.len().min(6 << 20) as usize; let b = read_at(f, 0, z)?; if b.get(..4)? != [0x1A, 0x45, 0xDF, 0xA3] { return None }
    let (mut r, mut scale, mut dur) = (Probe::default(), 1_000_000f64, 0f64); walk(&b, &mut r, &mut scale, &mut dur); r.secs = dur * scale / 1e9; (r.secs > 0.).then_some(r)
}
fn walk(b: &[u8], r: &mut Probe, scale: &mut f64, dur: &mut f64) {
    let mut o = 0;
    while o < b.len() {
        let Some((id, a)) = vint(&b[o..], true) else { return }; let Some((z, c)) = vint(&b[o + a..], false) else { return };
        let s = o + a + c; let e = s.saturating_add(z.min(1 << 40) as usize).min(b.len()); if s > b.len() { return } let d = &b[s..e];
        match id {
            0x18538067 | 0x1549A966 | 0x1654AE6B | 0xAE | 0xE0 => walk(d, r, scale, dur),
            0x2AD7B1 => *scale = be(d) as f64,
            0x4489 => *dur = if d.len() == 4 { f32::from_bits(be(d) as u32) as f64 } else { f64::from_bits(be(d)) },
            0xB0 => r.width = r.width.max(be(d) as u32),
            0x1F43B675 => return, // pictures start here, nothing more to learn
            _ => {}
        } if e <= o { return } o = e
    }
}

/// letters and digits only, roman numbers as digits, so "Part II" and "Part 2" are equal
pub fn norm(s: &str) -> String {
    let s: String = s.to_lowercase().replace('&', " and ").replace(['\'', '’', '·'], "").chars().map(|c| match c { 'á' | 'à' | 'â' | 'ä' | 'ã' => 'a', 'é' | 'è' | 'ê' | 'ë' => 'e', 'í' | 'ï' | 'î' => 'i', 'ó' | 'ö' | 'ô' => 'o', 'ú' | 'ü' | 'û' => 'u', 'ñ' => 'n', 'ç' => 'c', c if c.is_alphanumeric() => c, _ => ' ' }).collect();
    let n = s.split_whitespace().count();
    s.split_whitespace().enumerate().map(|(i, w)| if n > 1 && (w == "and" || i == 0 && w == "the") { "" } else { match w { "ii" | "two" => "2", "iii" | "three" => "3", "iv" | "four" => "4", "vi" => "6", "one" if i > 0 => "1", w => w } }).collect()
}
/// 0..1, how alike two titles are (shared letter pairs)
pub fn alike(a: &str, b: &str) -> f64 {
    let (a, b) = (norm(a), norm(b)); if a.is_empty() || b.is_empty() { return 0. } if a == b { return 1. }
    let g = |s: &str| { let c: Vec<char> = s.chars().collect(); c.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>() }; let (x, mut y) = (g(&a), g(&b)); let t = x.len() + y.len(); if t == 0 { return 0. }
    let mut n = 0; for p in &x { if let Some(i) = y.iter().position(|q| q == p) { y.swap_remove(i); n += 1 } } 2. * n as f64 / t as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(p: &str, title: &str, year: Option<i32>) { let n = parse(p); assert_eq!((n.title.as_str(), n.year), (title, year), "{p}"); }
    /// Real-looking names from everywhere, with what a person would read in them.
    #[test] fn many_names() { let l: &[(&str, &str, Option<i32>, Option<u32>, Option<u32>)] = &[
        (r"Breaking Bad\Season 1\Breaking Bad - 01 - Pilot.mkv", "Breaking Bad", None, Some(1), Some(1)),
        (r"24\Season 1\24 - 03.mkv", "24", None, Some(1), Some(3)),
        (r"[REC] (2007).mkv", "[REC]", Some(2007), None, None),
        (r"[REC] 2 (2009).mkv", "[REC] 2", Some(2009), None, None),
        (r"Season 2\101 Dalmatians (1996).mkv", "101 Dalmatians", Some(1996), None, None),
        (r"Dark\Season 2\205 - Lost and Found.mkv", "Dark", None, Some(2), Some(5)),
        (r"[Judas] Vinland Saga - S02E03v2.mkv", "Vinland Saga", None, Some(2), Some(3)),
        (r"[HorribleSubs] Mob Psycho 100 S2 - 04 [720p].mkv", "Mob Psycho 100", None, Some(2), Some(4)),
        (r"The Final Cut (2004).mkv", "The Final Cut", Some(2004), None, None),
        (r"The.Matrix.1999.2160p.UHD.BluRay.x265.10bit.HDR.DTS-HD.MA.TrueHD.7.1.Atmos-SWTYBLZ.mkv", "The Matrix", Some(1999), None, None),
        (r"1917.2019.1080p.BluRay.x264-SPARKS.mkv", "1917", Some(2019), None, None),
        (r"2012.2009.1080p.BluRay.mkv", "2012", Some(2009), None, None),
        (r"2001.A.Space.Odyssey.1968.1080p.mkv", "2001 A Space Odyssey", Some(1968), None, None),
        (r"300.2006.1080p.BluRay.mkv", "300", Some(2006), None, None),
        (r"300 (2006).mp4", "300", Some(2006), None, None),
        (r"1408 (2007)\1408.mp4", "1408", Some(2007), None, None),
        (r"21.Jump.Street.2012.1080p.mkv", "21 Jump Street", Some(2012), None, None),
        (r"22 Jump Street (2014) [1080p]\22.Jump.Street.2014.1080p.BluRay.x264.YIFY.mp4", "22 Jump Street", Some(2014), None, None),
        (r"12.Angry.Men.1957.Criterion.1080p.mkv", "12 Angry Men", Some(1957), None, None),
        (r"Se7en.1995.REMASTERED.1080p.mkv", "Se7en", Some(1995), None, None),
        (r"F1.The.Movie.2025.1080p.WEBRip.mkv", "F1 The Movie", Some(2025), None, None),
        (r"Wall-E (2008).mp4", "Wall-E", Some(2008), None, None),
        (r"WALL·E.2008.1080p.mkv", "WALL·E", Some(2008), None, None),
        (r"Mission.Impossible.-.Dead.Reckoning.Part.One.2023.1080p.WEB-DL.DDP5.1.mkv", "Mission Impossible Dead Reckoning Part One", Some(2023), None, None),
        (r"Spider-Man.No.Way.Home.2021.EXTENDED.1080p.mkv", "Spider-Man No Way Home", Some(2021), None, None),
        (r"X-Men.Days.of.Future.Past.2014.The.Rogue.Cut.1080p.mkv", "X-Men Days of Future Past", Some(2014), None, None),
        (r"The Lord of the Rings The Return of the King (2003) Extended Edition.mkv", "The Lord of the Rings The Return of the King", Some(2003), None, None),
        (r"The.Lord.of.the.Rings.The.Two.Towers.EXTENDED.2002.1080p.mkv", "The Lord of the Rings The Two Towers", Some(2002), None, None),
        (r"Star Wars Episode IV - A New Hope (1977).mkv", "Star Wars Episode IV A New Hope", Some(1977), None, None),
        (r"Star.Wars.Episode.V.The.Empire.Strikes.Back.1980.mkv", "Star Wars Episode V The Empire Strikes Back", Some(1980), None, None),
        (r"Dune.Part.Two.2024.IMAX.2160p.WEB-DL.mkv", "Dune Part Two", Some(2024), None, None),
        (r"Kill.Bill.Vol.1.2003.1080p.mkv", "Kill Bill Vol 1", Some(2003), None, None),
        (r"Kill Bill: Vol. 2 (2004).mkv", "Kill Bill Vol 2", Some(2004), None, None),
        (r"Ocean's Eleven (2001).mkv", "Ocean's Eleven", Some(2001), None, None),
        (r"Oceans.8.2018.1080p.mkv", "Oceans 8", Some(2018), None, None),
        (r"Up.2009.720p.mkv", "Up", Some(2009), None, None),
        (r"It.2017.1080p.mkv", "It", Some(2017), None, None),
        (r"It Chapter Two (2019).mp4", "It Chapter Two", Some(2019), None, None),
        (r"Us.2019.mkv", "Us", Some(2019), None, None),
        (r"X.2022.1080p.mkv", "X", Some(2022), None, None),
        (r"Pi.1998.mkv", "Pi", Some(1998), None, None),
        (r"(500) Days of Summer (2009).mp4", "(500) Days of Summer", Some(2009), None, None),
        (r"10.Cloverfield.Lane.2016.mkv", "10 Cloverfield Lane", Some(2016), None, None),
        (r"Apollo.13.1995.1080p.mkv", "Apollo 13", Some(1995), None, None),
        (r"District.9.2009.mkv", "District 9", Some(2009), None, None),
        (r"The.Hateful.Eight.2015.mkv", "The Hateful Eight", Some(2015), None, None),
        (r"Blade.Runner.2049.2017.1080p.mkv", "Blade Runner 2049", Some(2017), None, None),
        (r"Blade Runner The Final Cut (1982).mkv", "Blade Runner", Some(1982), None, None),
        (r"Death.Race.2000.1975.mkv", "Death Race 2000", Some(1975), None, None),
        (r"Space Jam A New Legacy (2021).mkv", "Space Jam A New Legacy", Some(2021), None, None),
        (r"[YTS.MX] Coco (2017) 1080p.mp4", "Coco", Some(2017), None, None),
        (r"www.1TamilMV.com - Leo (2023) 1080p.mkv", "Leo", Some(2023), None, None),
        (r"www.UIndex.org    -    Sinners.2025.1080p.mkv", "Sinners", Some(2025), None, None),
        (r"Coco 2017 1080p BluRay DD+5.1 x264.mkv", "Coco", Some(2017), None, None),
        (r"Moana.2.2024.1080p.mkv", "Moana 2", Some(2024), None, None),
        (r"Inside Out 2 (2024) (1080p BluRay x265 10bit Tigole).mkv", "Inside Out 2", Some(2024), None, None),
        (r"How to Train Your Dragon The Hidden World 2019 720p WEB-DL 900MB.mkv", "How to Train Your Dragon The Hidden World", Some(2019), None, None),
        (r"Amélie (2001).mkv", "Amélie", Some(2001), None, None),
        (r"Amelie.2001.FRENCH.1080p.mkv", "Amelie", Some(2001), None, None),
        (r"Parasite.2019.KOREAN.1080p.BluRay.mkv", "Parasite", Some(2019), None, None),
        (r"Your Name (2016) [Dual Audio].mkv", "Your Name", Some(2016), None, None),
        (r"Spirited.Away.2001.JAPANESE.1080p.mkv", "Spirited Away", Some(2001), None, None),
        (r"The.French.Dispatch.2021.1080p.mkv", "The French Dispatch", Some(2021), None, None),
        (r"The.Italian.Job.2003.1080p.mkv", "The Italian Job", Some(2003), None, None),
        (r"The English Patient (1996).mkv", "The English Patient", Some(1996), None, None),
        (r"The.Danish.Girl.2015.mkv", "The Danish Girl", Some(2015), None, None),
        (r"The.Spanish.Prisoner.1997.mkv", "The Spanish Prisoner", Some(1997), None, None),
        (r"Uncut.Gems.2019.1080p.mkv", "Uncut Gems", Some(2019), None, None),
        (r"Extended Family (2023).mkv", "Extended Family", Some(2023), None, None),
        (r"The.Final.Cut.2004.mkv", "The Final Cut", Some(2004), None, None),
        (r"Proper.Conduct.2010.mkv", "Proper Conduct", Some(2010), None, None),
        (r"Remastered (2018).mkv", "Remastered", Some(2018), None, None),
        (r"The Internal Affairs (2002).mkv", "The Internal Affairs", Some(2002), None, None),
        (r"Limited (2015).mkv", "Limited", Some(2015), None, None),
        (r"Cam.2018.1080p.WEBRip.mkv", "Cam", Some(2018), None, None),
        (r"TS (2020).mkv", "TS", Some(2020), None, None),
        (r"Ray.2004.mkv", "Ray", Some(2004), None, None),
        (r"Blu (2020).mkv", "Blu", Some(2020), None, None),
        (r"Rio.2.2014.1080p.3D.HSBS.mkv", "Rio 2", Some(2014), None, None),
        (r"Step Up 3D (2010).mkv", "Step Up 3D", Some(2010), None, None),
        (r"Ip.Man.4.The.Finale.2019.mkv", "Ip Man 4 The Finale", Some(2019), None, None),
        (r"Saw X (2023).mkv", "Saw X", Some(2023), None, None),
        (r"Fast.X.2023.1080p.mkv", "Fast X", Some(2023), None, None),
        (r"Rocky II (1979).mkv", "Rocky II", Some(1979), None, None),
        (r"Rocky.IV.Rocky.vs.Drago.1985.mkv", "Rocky IV Rocky vs Drago", Some(1985), None, None),
        (r"Home.Alone.2.Lost.in.New.York.1992.mkv", "Home Alone 2 Lost in New York", Some(1992), None, None),
        (r"Movie 43 (2013).mkv", "Movie 43", Some(2013), None, None),
        (r"The.40.Year.Old.Virgin.2005.UNRATED.mkv", "The 40 Year Old Virgin", Some(2005), None, None),
        (r"Three.Billboards.Outside.Ebbing.Missouri.2017.mkv", "Three Billboards Outside Ebbing Missouri", Some(2017), None, None),
        (r"tick,.tick...BOOM!.2021.1080p.mkv", "tick, tick BOOM!", Some(2021), None, None),
        (r"Dr.Strangelove.1964.mkv", "Dr Strangelove", Some(1964), None, None),
        (r"Mr. & Mrs. Smith (2005).mkv", "Mr & Mrs Smith", Some(2005), None, None),
        (r"Mr.Nobody.2009.EXTENDED.mkv", "Mr Nobody", Some(2009), None, None),
        (r"E.T.the.Extra-Terrestrial.1982.mkv", "E.T. the Extra-Terrestrial", Some(1982), None, None),
        (r"E.T. the Extra-Terrestrial (1982).mkv", "E.T. the Extra-Terrestrial", Some(1982), None, None),
        (r"S.W.A.T.2003.mkv", "S.W.A.T.", Some(2003), None, None),
        (r"R.I.P.D.2013.1080p.mkv", "R.I.P.D.", Some(2013), None, None),
        (r"The.Man.from.U.N.C.L.E.2015.1080p.mkv", "The Man from U.N.C.L.E.", Some(2015), None, None),
        (r"L.A. Confidential (1997).mkv", "L.A. Confidential", Some(1997), None, None),
        (r"Lilo & Stitch (2025).mkv", "Lilo & Stitch", Some(2025), None, None),
        (r"Fantastic.Mr.Fox.2009.mkv", "Fantastic Mr Fox", Some(2009), None, None),
        (r"Monsters, Inc. (2001).mkv", "Monsters, Inc", Some(2001), None, None),
        (r"Zack.Snyders.Justice.League.2021.HMAX.mkv", "Zack Snyders Justice League", Some(2021), None, None),
        (r"Deadpool.and.Wolverine.2024.AMZN.WEB-DL.mkv", "Deadpool and Wolverine", Some(2024), None, None),
        (r"Nosferatu.2024.EXTENDED.CUT.1080p.mkv", "Nosferatu", Some(2024), None, None),
        (r"The Batman 2022 4K HDR.mkv", "The Batman", Some(2022), None, None),
        (r"Oppenheimer 4K (2023).mkv", "Oppenheimer", Some(2023), None, None),
        (r"Interstellar.2014.IMAX.EDITION.1080p.mkv", "Interstellar", Some(2014), None, None),
        (r"Alien Director's Cut (1979).mkv", "Alien", Some(1979), None, None),
        (r"Aliens.1986.Special.Edition.mkv", "Aliens", Some(1986), None, None),
        (r"Terminator 2 Judgment Day (1991) Theatrical.mkv", "Terminator 2 Judgment Day", Some(1991), None, None),
        (r"Black.Swan.2010.Bluray.1080p.DTS-HD.x264-Grym.mkv", "Black Swan", Some(2010), None, None),
        (r"A.I.Artificial.Intelligence.2001.mkv", "A.I. Artificial Intelligence", Some(2001), None, None),
        (r"Breaking.Bad.S01E01.Pilot.1080p.BluRay.mkv", "Breaking Bad", None, Some(1), Some(1)),
        (r"Breaking Bad\Season 1\01 - Pilot.mkv", "Breaking Bad", None, Some(1), Some(1)),
        (r"Breaking Bad\Season 01\Episode 02.mkv", "Breaking Bad", None, Some(1), Some(2)),
        (r"Breaking Bad\S02\E03.mkv", "Breaking Bad", None, Some(2), Some(3)),
        (r"The.Office.US.S03E10E11.A.Benihana.Christmas.mkv", "The Office US", None, Some(3), Some(10)),
        (r"The Office (US) - S03E10-E11 - A Benihana Christmas.mkv", "The Office (US)", None, Some(3), Some(10)),
        (r"Friends - 1x01 - The One Where It All Began.avi", "Friends", None, Some(1), Some(1)),
        (r"Friends.S10E17.The.Last.One.mkv", "Friends", None, Some(10), Some(17)),
        (r"Doctor.Who.2005.S04E10.Midnight.mkv", "Doctor Who", Some(2005), Some(4), Some(10)),
        (r"Doctor Who (2005) - S04E10 - Midnight.mkv", "Doctor Who", Some(2005), Some(4), Some(10)),
        (r"24.S01E01.1080p.mkv", "24", None, Some(1), Some(1)),
        (r"1923.S01E01.1080p.mkv", "1923", None, Some(1), Some(1)),
        (r"1883 (2021)\Season 1\1883 S01E02.mkv", "1883", Some(2021), Some(1), Some(2)),
        (r"The 100 S01E01.mkv", "The 100", None, Some(1), Some(1)),
        (r"Stranger.Things.S05E01.1080p.NF.WEB-DL.mkv", "Stranger Things", None, Some(5), Some(1)),
        (r"Chernobyl (2019)\Chernobyl.S01E01.1.23.45.1080p.mkv", "Chernobyl", Some(2019), Some(1), Some(1)),
        (r"Avatar The Last Airbender - S01E01 - The Boy in the Iceberg (1080p).mkv", "Avatar The Last Airbender", None, Some(1), Some(1)),
        (r"[SubsPlease] Frieren - 01 (1080p) [ABCD1234].mkv", "Frieren", None, Some(1), Some(1)),
        (r"[Erai-raws] Jujutsu Kaisen 2nd Season - 05 [1080p].mkv", "Jujutsu Kaisen", None, Some(2), Some(5)),
        (r"Attack on Titan S04E30 1080p.mkv", "Attack on Titan", None, Some(4), Some(30)),
        (r"Mr.Robot.S01E01.eps1.0_hellofriend.mov.1080p.mkv", "Mr Robot", None, Some(1), Some(1)),
        (r"Marvels.Agents.of.S.H.I.E.L.D.S01E01.mkv", "Marvels Agents of S.H.I.E.L.D.", None, Some(1), Some(1)),
        (r"Gravity.Falls.S02E20.Weirdmageddon.3.mkv", "Gravity Falls", None, Some(2), Some(20)),
        (r"Gravity Falls Season 2 Complete\Gravity Falls S02E01.mkv", "Gravity Falls", None, Some(2), Some(1)),
        (r"Sherlock.S01E00.Unaired.Pilot.mkv", "Sherlock", None, Some(1), Some(0)),
        (r"Planet.Earth.II.S01E01.2160p.mkv", "Planet Earth II", None, Some(1), Some(1)),
        (r"Cosmos - A Spacetime Odyssey\S01E01.mkv", "Cosmos A Spacetime Odyssey", None, Some(1), Some(1)),
        (r"The Last of Us S01\The.Last.of.Us.S01E03.mkv", "The Last of Us", None, Some(1), Some(3)),
        (r"Loki.s02e06.2160p.mkv", "Loki", None, Some(2), Some(6)),
        (r"House.of.the.Dragon.S02E08.The.Queen.Who.Ever.Was.mkv", "House of the Dragon", None, Some(2), Some(8)),
        (r"9-1-1.S01E01.mkv", "9-1-1", None, Some(1), Some(1)),
        (r"Law.and.Order.SVU.S20E10.mkv", "Law and Order SVU", None, Some(20), Some(10)),
        (r"Squid.Game.E05.1080p.mkv", "Squid Game", None, Some(1), Some(5)),
        (r"Crash Landing on You E01.mkv", "Crash Landing on You", None, Some(1), Some(1)),
        (r"Chernobyl\Chernobyl Episode 2.mkv", "Chernobyl", None, Some(1), Some(2)),
        (r"Vincenzo.S01.EP01.mkv", "Vincenzo", None, Some(1), Some(1)),
        (r"Show Name.S01EP05.1080p.mkv", "Show Name", None, Some(1), Some(5)),
        (r"Show Name Season 1 Ep 04.mkv", "Show Name", None, Some(1), Some(4)),
        (r"Show Name\E05.mkv", "Show Name", None, Some(1), Some(5)),
        (r"Show Name\Episode 5.mkv", "Show Name", None, Some(1), Some(5)),
        (r"One Piece\1085.mkv", "One Piece", None, Some(1), Some(1085)),
        (r"Movies\300.mkv", "300", None, None, None),
        (r"Star Wars Episode 1 The Phantom Menace.mkv", "Star Wars Episode 1 The Phantom Menace", None, None, None),
        (r"Friends\Season1\01.mkv", "Friends", None, Some(1), Some(1)),
        (r"Friends\Staffel 2\01.mkv", "Friends", None, Some(2), Some(1)),
        (r"Friends\Season One\01.mkv", "Friends", None, Some(1), Some(1)),
        (r"Friends\الموسم 1\01.mkv", "Friends", None, Some(1), Some(1)),
        (r"Avatar\Book 2\03 - The Swamp.mkv", "Avatar", None, Some(2), Some(3)),
        (r"A Series of Unfortunate Events\S01E02.mkv", "A Series of Unfortunate Events", None, Some(1), Some(2)),
        (r"The Office US\Season 1\The Office - 01.mkv", "The Office US", None, Some(1), Some(1)),
        (r"The Office {tvdb-73244}\Season 1\The Office - 01.mkv", "The Office", None, Some(1), Some(1)),
        (r"Friends\Season 01\Friends S01 - 01.mkv", "Friends", None, Some(1), Some(1)),
        (r"Friends\Season 3\S3 - 01.mkv", "Friends", None, Some(3), Some(1)),
        (r"Naruto\Naruto - 005.mkv", "Naruto", None, Some(1), Some(5)),
        (r"Naruto\Season 2\Naruto - 05.mkv", "Naruto", None, Some(2), Some(5)),
        (r"Attack on Titan - 05 [1080p].mkv", "Attack on Titan", None, Some(1), Some(5)),
        (r"Show_-_05_[720p].mkv", "Show", None, Some(1), Some(5)),
        (r"【Group】Frieren - 05.mkv", "Frieren", None, Some(1), Some(5)),
        (r"[Group][Frieren][05][1080p].mp4", "Frieren", None, Some(1), Some(5)),
        (r"[Group] Naruto Shippuden 345 [720p].mkv", "Naruto Shippuden", None, Some(1), Some(345)),
        (r"[Group] Show - 12.5 (BD 1080p).mkv", "Show", None, Some(0), Some(12)),
        (r"Show Name\Season 1\05v2.mkv", "Show Name", None, Some(1), Some(5)),
        (r"Show Name\Season 1\Show Name - 05v2 [720p].mkv", "Show Name", None, Some(1), Some(5)),
        (r"Friends\Season 1\1x01.mkv", "Friends", None, Some(1), Some(1)),
        (r"Planet.Earth.1of11.From.Pole.to.Pole.mkv", "Planet Earth", None, Some(1), Some(1)),
        (r"Show Name (2 of 6).mkv", "Show Name", None, Some(1), Some(2)),
        (r"The.Daily.Show.2024.03.15.Guest.720p.mkv", "The Daily Show", None, Some(2024), Some(315)),
        (r"Jeopardy 15-03-2024.mkv", "Jeopardy", None, Some(2024), Some(315)),
        (r"Show Name 1x01-1x02.mkv", "Show Name", None, Some(1), Some(1)),
        (r"Heat.REMUX.mkv", "Heat", None, None, None),
        (r"Heat.IMAX.mkv", "Heat", None, None, None),
        (r"Heat.3D.HSBS.mkv", "Heat", None, None, None),
        (r"Heat.Directors.Cut.mkv", "Heat", None, None, None),
        (r"Heat.MULTi.1080p.mkv", "Heat", None, None, None),
        (r"Heat {tmdb-949}.mkv", "Heat", None, None, None),
        (r"Heat [imdbid-tt0113277].mkv", "Heat", None, None, None),
        (r"The Office [tvdbid-73244]\Season 1\01.mkv", "The Office", None, Some(1), Some(1)),
        (r"Heat {edition-Final Cut}.mkv", "Heat", None, None, None),
        (r"Gladiator - Disc 2.avi", "Gladiator", None, None, None),
        (r"Gladiator.CD1.avi", "Gladiator", None, None, None),
        (r"Deathly Hallows part1.mkv", "Deathly Hallows Part 1", None, None, None),
        (r"The Lost Valley Part 1 of 3.mkv", "The Lost Valley", None, Some(1), Some(1)),
        (r"The.Lost.Valley.Part.3of3.720p.mkv", "The Lost Valley", None, Some(1), Some(3)),
        (r"Night Train 2 of 6.mkv", "Night Train", None, Some(1), Some(2)),
        (r"The Godfather Trilogy (1972)\The Godfather Part II.mkv", "The Godfather Part II", None, None, None),
        (r"The Twilight Saga New Moon (2009)\New Moon.mp4", "The Twilight Saga New Moon", Some(2009), None, None),
        (r"Marvel Collection\01 - Iron Man (2008).mkv", "Iron Man", Some(2008), None, None),
        (r"001. Heat.1995.mkv", "Heat", Some(1995), None, None),
        (r"1995 - Heat.mkv", "Heat", Some(1995), None, None),
        (r"(1995) Heat.mkv", "Heat", Some(1995), None, None),
        (r"[1995] Heat 1080p.mkv", "Heat", Some(1995), None, None),
        (r"Matrix, The.mkv", "The Matrix", None, None, None),
        (r"Heat, The (1995).mkv", "The Heat", Some(1995), None, None),
        (r"Summer of 1942.mkv", "Summer of 1942", None, None, None),
        (r"Class of 1999.1080p.mkv", "Class of 1999", None, None, None),
        (r"1917.mkv", "1917", None, None, None),
        (r"Friends\Friends - 1x05-06.mkv", "Friends", None, Some(1), Some(5)),
        (r"Moon Knight Complete Series\S01E01.mkv", "Moon Knight", None, Some(1), Some(1)),
        (r"S.W.A.T.2017.S01E01.mkv", "S.W.A.T.", Some(2017), Some(1), Some(1))];
        let same = |a: &str, b: &str| norm(a) == norm(b); let mut bad = 0; for (p, t, y, s, e) in l { let n = parse(p); if !same(&n.title, t) || n.year != *y || n.season != *s || n.episode != *e { println!("{p}\n    got {:?} {:?} {:?} {:?}   want {t:?} {y:?} {s:?} {e:?}", n.title, n.year, n.season, n.episode); bad += 1 } } assert_eq!(bad, 0) }
    /// Set AFTERGLOW_NAMES to a text file with one path a line to see how each is read.
    #[test] fn read_names() { let Some(p) = std::env::var_os("AFTERGLOW_NAMES") else { return }; for l in std::fs::read_to_string(p).unwrap().lines().filter(|l| !l.trim().is_empty()) { let n = parse(&l.replace('/', "\\")); println!("{l}\n    title={:?} year={:?} S{:?} E{:?} ep_title={:?} q={:?}", n.title, n.year, n.season, n.episode, n.ep_title, n.quality) } }
    #[test] fn several() { assert_eq!(with(r"a\F.S02E01E02.mkv", 2, 1), [2]); assert_eq!(with("F.S02E01-E03.1080p.mkv", 2, 1), [2, 3]); assert_eq!(with("F.S02E01-02.mkv", 2, 1), [2]); assert!(with("F.S02E01-1080p.mkv", 2, 1).is_empty()); assert!(with("F.S02E01.E2.mkv", 2, 1).is_empty()); assert_eq!(with("F - 1x05-06.mkv", 1, 5), [6]);
        for (n, w) in [("Show S01E01-S01E02.mkv", vec![2]), ("Show S01E01+E02.mkv", vec![2]), ("Show S01E01 & E02.mkv", vec![2]), ("Show 1x01-1x02.mkv", vec![2]), ("Show - 01-02.mkv", vec![2]), ("Show S01E01 E02 Name.mkv", vec![2]), ("Show S01E01 - 24 Hours.mkv", vec![]), ("Show.S01E01.Eleven.mkv", vec![]), ("Show S01E01-E04.mkv", vec![2, 3, 4])] { assert_eq!(with(n, 1, 1), w, "{n}") } }
    #[test] fn comparing() { assert_eq!(alike("Men In Black II", "Men in Black 2"), 1.); assert_eq!(alike("The Incredibles", "Incredibles"), 1.); assert_eq!(alike("Peter Pan Wendy", "Peter Pan & Wendy"), 1.); assert!(alike("Nope", "NOPE (Reimagined)") < 0.7); assert!(alike("PiratesoftheCaribbeanCurseoftheBlackPearl", "Pirates of the Caribbean: The Curse of the Black Pearl") > 0.9); }
}
#[cfg(test)]
mod part_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn half_files_are_not_whole() {
        let d = std::env::temp_dir().join("afterglow-part");
        std::fs::create_dir_all(&d).unwrap();
        let head = |n: u64| {
            let mut b = vec![0x1A, 0x45, 0xDF, 0xA3, 0x84, 1, 2, 3, 4, 0x18, 0x53, 0x80, 0x67, 0x01];
            b.extend(&n.to_be_bytes()[1..]);
            b
        };
        let body = vec![7u8; 6 << 20];
        let p = d.join("a.mkv");
        let write = |total: u64, len: usize| {
            let mut f = File::create(&p).unwrap();
            let h = head(total - 21);
            f.write_all(&h).unwrap();
            f.write_all(&body[..len - h.len()]).unwrap();
        };
        write(6_000_000, 6_000_000);
        assert!(whole(&p));
        assert_eq!(progress(&p), Some(99));
        write(6_000_000, 3_000_000);
        assert!(!whole(&p));
        assert_eq!(progress(&p), Some(50));
        let q = d.join("b.mkv");
        std::fs::write(&q, []).unwrap();
        assert!(std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&q).output().unwrap().status.success());
        {
            let mut f = std::fs::OpenOptions::new().write(true).open(&q).unwrap();
            f.write_all(&head(60_000_000 - 21)).unwrap();
            f.write_all(&body).unwrap();
            for i in 1..6u64 {
                f.seek(SeekFrom::Start(59_934_464 / 5 * i)).unwrap();
                f.write_all(&body[..65536]).unwrap();
            }
        }
        let n = progress(&q).unwrap();
        assert!(!whole(&q) && (8..20).contains(&n), "{n}");
    }
}
