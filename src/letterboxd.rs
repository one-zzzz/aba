//! Letterboxd, for one thing only: which films were watched. No account access, no reviews, no stars.
//! New films come from the member's public diary feed, older ones from the export file Letterboxd gives its members.
use crate::{net, zip};
use serde_json::{json, Value};

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> { let i = s.find(a)? + a.len(); let e = s[i..].find(b)?; Some(&s[i..i + e]) }
/// &amp; and friends, also by number.
fn plain(s: &str) -> String {
    let mut o = String::new();
    let mut r = s.trim();
    r = r.strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")).unwrap_or(r);
    while let Some(i) = r.find('&') {
        o.push_str(&r[..i]);
        r = &r[i..];
        let end = r.char_indices().take(10).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| match &r[1..e] {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''),
            n => n.strip_prefix('#').and_then(|n| match n.strip_prefix(['x', 'X']) { Some(h) => u32::from_str_radix(h, 16).ok(), None => n.parse().ok() }).and_then(char::from_u32),
        });
        match (c, end) { (Some(c), Some(e)) => { o.push(c); r = &r[e + 1..] } _ => { o.push('&'); r = &r[1..] } }
    }
    o.push_str(r);
    o
}
fn films(xml: &str) -> Vec<Value> {
    xml.split("<item>").skip(1).filter_map(|x| {
        let t = plain(between(x, "<letterboxd:filmTitle>", "<")?);
        // lists have no film title, and a diary entry always has the day it was watched
        Some(json!({"t": t, "y": between(x, "<letterboxd:filmYear>", "<").and_then(|y| y.trim().parse::<i32>().ok()), "d": between(x, "<letterboxd:watchedDate>", "<").unwrap_or(""), "tm": between(x, "<tmdb:movieId>", "<").unwrap_or("")}))
    }).collect()
}
/// The latest films a member logged. Only the name typed in Settings is sent, and only to Letterboxd.
pub fn feed(user: &str) -> Result<Vec<Value>, String> {
    let u = user.trim().trim_start_matches('@').to_lowercase();
    if u.is_empty() || u.len() > 40 || !u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { return Err("That isn't a Letterboxd name. It is the part after letterboxd.com/".into()) }
    match net::bytes(&format!("https://letterboxd.com/{u}/rss/")) {
        Ok(b) => Ok(films(&String::from_utf8_lossy(&b))),
        Err(e) if e == "404" => Err(format!("Letterboxd has no member called {u}")),
        Err(_) => Err("Letterboxd did not answer".into()),
    }
}

/// Rows of a .csv file: commas, quotes, and line breaks inside quotes.
fn rows(s: &str) -> Vec<Vec<String>> {
    let (mut out, mut row, mut f, mut q) = (vec![], vec![], String::new(), false);
    let mut c = s.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(x) = c.next() {
        match x {
            '"' if q && c.peek() == Some(&'"') => { c.next(); f.push('"') }
            '"' => q = !q,
            ',' if !q => row.push(std::mem::take(&mut f)),
            '\n' if !q => { row.push(std::mem::take(&mut f)); out.push(std::mem::take(&mut row)) }
            '\r' if !q => {}
            x => f.push(x),
        }
    }
    if !f.is_empty() || !row.is_empty() { row.push(f); out.push(row) }
    out
}
fn table(s: &str) -> Vec<Value> {
    let r = rows(s);
    let Some(h) = r.first() else { return vec![] };
    let col = |n: &str| h.iter().position(|x| x.trim().eq_ignore_ascii_case(n));
    let Some(t) = col("Name").or(col("Title")) else { return vec![] };
    let (y, d) = (col("Year"), col("Watched Date").or(col("WatchedDate")).or(col("Date")));
    let get = |r: &Vec<String>, i: Option<usize>| i.and_then(|i| r.get(i)).map(|s| s.trim().to_string()).unwrap_or_default();
    // the diary is written oldest first, and the last time a film was seen is the one that counts
    r[1..].iter().rev().filter(|r| !get(r, Some(t)).is_empty()).map(|r| json!({"t": get(r, Some(t)), "y": get(r, y).parse::<i32>().ok(), "d": get(r, d), "tm": ""})).collect()
}
/// The export from Letterboxd (.zip), or a watched.csv or diary.csv out of it.
pub fn history(name: &str, b: &[u8]) -> Result<Vec<Value>, String> {
    let n = name.to_lowercase();
    let v = if n.ends_with(".zip") {
        // the diary first, because it knows the real day; removed entries sit in folders and are left out
        let mut f = zip::read(b, |n| matches!(n, "watched.csv" | "diary.csv"));
        f.sort_by(|a, b| a.0.cmp(&b.0));
        if f.is_empty() { return Err("That zip isn't a Letterboxd export".into()) }
        f.iter().flat_map(|x| table(&String::from_utf8_lossy(&x.1))).collect()
    } else if n.ends_with(".csv") && n.contains("watchlist") { return Err("That is your watchlist, not what you have watched. Choose watched.csv, diary.csv or the whole .zip".into())
    } else if n.ends_with(".csv") { table(&String::from_utf8_lossy(b)) } else { return Err("Choose the .zip file from Letterboxd".into()) };
    if v.is_empty() { Err("No watched films were found in that file".into()) } else { Ok(v) }
}
/// Puts the list where it can be dropped on Letterboxd's import page: the page opens, and so does the folder.
pub fn send(csv: &str) -> Result<(), String> {
    let p = crate::data_dir().join("Watched in ABA.csv");
    std::fs::write(&p, csv).map_err(|_| "Close 'Watched in ABA.csv' first, then press Send again")?;
    crate::ai::open("https://letterboxd.com/import/");
    if std::env::var_os("ABA_TEST").is_none() { use std::os::windows::process::CommandExt; let _ = std::process::Command::new(crate::open::tool("explorer.exe")).raw_arg(format!("/select,\"{}\"", p.display())).spawn(); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn reads_the_feed() {
        let x = "<item> <title>x</title> <letterboxd:watchedDate>2026-12-26</letterboxd:watchedDate> <letterboxd:filmTitle>Tom &amp; Jerry&#039;s</letterboxd:filmTitle> <letterboxd:filmYear>2021</letterboxd:filmYear> <tmdb:movieId>587807</tmdb:movieId></item><item><title>My list</title></item>";
        assert_eq!(films(x), vec![json!({"t": "Tom & Jerry's", "y": 2021, "d": "2026-12-26", "tm": "587807"})]);
        assert_eq!(plain("a & b &nope; &#x27;"), "a & b &nope; '");
    }
    #[test] fn reads_the_export() {
        let v = history("watched.csv", "Date,Name,Year,Letterboxd URI\r\n2024-01-02,\"Good, the \"\"Bad\"\"\",1966,https://boxd.it/x\n2024-01-03,Up,2009,https://boxd.it/y".as_bytes()).unwrap();
        assert_eq!((v.len(), v[1]["t"].as_str(), v[0]["y"].as_i64(), v[0]["d"].as_str()), (2, Some("Good, the \"Bad\""), Some(2009), Some("2024-01-03")));
        assert!(history("a.txt", b"").is_err()); assert!(history("watchlist.csv", b"Date,Name,Year\n2024-01-02,Up,2009").is_err()); assert!(history("a.zip", b"PK").is_err()); assert!(history("a.csv", b"x,y\n1,2").is_err());
    }
    #[test] fn names() { for u in ["", "a b", "../x", "é"] { assert!(feed(u).is_err()) } }
}
