//! Posters, backgrounds and title art: fetched once, stored at the size they are shown.
use fast_image_resize::{images::Image as FImg, FilterType, IntoImageView, ResizeAlg, ResizeOptions, Resizer};
use image::{codecs::jpeg::JpegEncoder, DynamicImage, GenericImageView, Rgba, RgbaImage}; use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::LazyLock};
use crate::net::bytes;

/// Notes about single titles, by IMDb number: "block" pictures that are not used, "ok" titles whose pictures are never hidden, and how to crop some.
static REVIEW: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("review.json")).expect("review.json"));
/// Built-in pictures: ("tt0000000-poster", include_bytes!("...")). They always win, also when all pictures are made again.
static FIXED: &[(&str, &[u8])] = &[
];
/// Titles whose background changed: made once more in libraries that already have the old one.
pub fn redone() -> Vec<String> { REVIEW["redone"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() }
fn fixed(id: &str, k: &str) -> Option<&'static [u8]> { FIXED.iter().find(|x| x.0 == format!("{id}-{k}")).map(|x| x.1) }
pub fn hand(id: &str, k: &str) -> bool { fixed(id, k).is_some() }
pub fn blocked(id: &str, k: &str) -> bool { REVIEW["block"][id].as_array().is_some_and(|a| a.iter().any(|x| x == k)) }
/// 1: dark letters, shown in white. 2: a little dark, shown brighter. 0: fine as it is.
/// Coloured letters on a black shadow are dark on average, but painting them white would leave one blob, so they are only brightened.
pub fn tone(l: &RgbaImage) -> u8 {
    let (mut s, mut n) = (0f64, 0f64);
    for p in l.pixels().filter(|p| p[3] > 128) { s += 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64; n += 1. }
    let m = s / n.max(1.);
    if m >= 78. || n / (l.width() * l.height()) as f64 > 0.58 { return 0 }
    let (mut inside, mut edge) = (0f64, 0f64);
    for y in 0..l.height() { for x in 0..l.width().saturating_sub(3) {
        let (p, q) = (l.get_pixel(x, y).0, l.get_pixel(x + 3, y).0);
        if p[3] > 200 && q[3] > 200 { if (0..3).any(|c| p[c].abs_diff(q[c]) > 90) { inside += 1. } } else if (p[3] > 200) != (q[3] > 200) { edge += 1. }
    } }
    if m < 62. && inside <= 1.5 * edge.max(1.) { 1 } else { 2 }
}
/// Puts a built-in poster in place. True when it was not there yet.
pub fn picked(dir: &Path, id: &str) -> bool {
    let Some(b) = fixed(id, "poster") else { return false }; let p = path(dir, id, "poster");
    if std::fs::read(&p).is_ok_and(|now| now == b) { return false } std::fs::write(&p, b).is_ok()
}
/// The same check once more for a title picture that is already saved.
pub fn tone_of(dir: &Path, id: &str) -> Option<u8> { image::open(path(dir, id, "logo")).ok().map(|i| tone(&i.to_rgba8())) }
/// Photos whose main person would end up behind the banner's text.
pub fn no_banner(id: &str) -> bool { REVIEW["nobanner"].as_array().is_some_and(|a| a.iter().any(|x| x == id)) }
/// Photos where a head is right at the top edge: shown from the very top.
pub fn from_top(id: &str) -> bool { REVIEW["top"].as_array().is_some_and(|a| a.iter().any(|x| x == id)) }
pub fn reviewed(id: &str) -> bool { REVIEW["ok"].as_array().is_some_and(|a| a.iter().any(|x| x == id)) || !REVIEW["block"][id].is_null() }

const NET: &str = "https://images.metahub.space";
fn open(b: &[u8]) -> Result<DynamicImage, String> { image::load_from_memory(b).map_err(|e| e.to_string()) }
/// Sharp resize that fills w x h, keeping the part at (cx, cy) when the shapes differ.
pub fn fit(i: &DynamicImage, w: u32, h: u32, at: (f64, f64)) -> DynamicImage {
    let i = DynamicImage::ImageRgb8(i.to_rgb8()); let mut o = FImg::new(w, h, i.pixel_type().unwrap());
    Resizer::new().resize(&i, &mut o, &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3)).fit_into_destination(Some(at))).expect("resize"); DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, o.into_vec()).unwrap())
}
pub fn jpg(i: &DynamicImage, p: &Path, q: u8) -> Result<(), String> { let mut v = vec![]; JpegEncoder::new_with_quality(&mut v, q).encode_image(&i.to_rgb8()).map_err(|e| e.to_string())?; let t = p.with_extension("part"); std::fs::write(&t, v).and_then(|_| std::fs::rename(&t, p)).map_err(|e| e.to_string()) }
fn lum(i: &DynamicImage) -> f64 { let g = fit(i, 32, 32, (0.5, 0.5)).to_luma8(); g.pixels().map(|p| p[0] as f64).sum::<f64>() / g.len() as f64 / 255. }
fn dim(i: &mut DynamicImage, m: f64) { let mut r = i.to_rgb8(); for p in r.pixels_mut() { for c in 0..3 { p[c] = (p[c] as f64 * m) as u8 } } *i = DynamicImage::ImageRgb8(r) }
/// A soft wash of the picture's colours in which nothing can be recognised.
fn wash(i: &DynamicImage) -> DynamicImage { let mut a = fit(&fit(i, 12, 7, (0.5, 0.5)).blur(2.2), 1920, 1080, (0.5, 0.5)); { let mut r = a.to_rgb8(); for p in r.pixels_mut() { let g = 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64; for c in 0..3 { p[c] = (g + (p[c] as f64 - g) * 1.4).clamp(0., 255.) as u8 } } a = DynamicImage::ImageRgb8(r) } let l = lum(&a); dim(&mut a, (0.3 / l.max(0.05)).min(1.)); a }
/// Keeps only the clean part of a picture (from a to b of its width), at the right, fading into its own colours.
fn strip(i: &DynamicImage, a: f64, b: f64) -> DynamicImage { let f = fit(i, 1920, 1080, (0.5, 0.3)); let mut o = wash(i).to_rgb8(); let f = f.to_rgb8(); let (x0, w) = ((a * 1920.) as u32, ((b - a) * 1920.) as u32); let left = 1920 - w; for (x, y, p) in o.enumerate_pixels_mut() { if x < left { continue } let k = ((x - left) as f64 / 260.).min(1.); let k = k * k * (3. - 2. * k); let q = f.get_pixel((x0 + x - left).min(1919), y); for c in 0..3 { p[c] = (p[c] as f64 * (1. - k) + q[c] as f64 * k) as u8 } } DynamicImage::ImageRgb8(o) }
/// Moves a picture down by part k of its height, so that heads are clear of the buttons at the top. The new space continues the colours of the top edge.
fn lower(i: &DynamicImage, k: f64) -> DynamicImage {
    let f = fit(i, 1920, 1080, (0.5, 0.3)).to_rgb8(); let n = (k * 1080.) as u32; let edge = fit(&DynamicImage::ImageRgb8(f.view(0, 0, 1920, 8).to_image()), 60, 1, (0.5, 0.5)); let edge = fit(&edge, 1920, 1, (0.5, 0.5)).to_rgb8();
    DynamicImage::ImageRgb8(image::RgbImage::from_fn(1920, 1080, |x, y| { let e = edge.get_pixel(x, 0).0; if y < n { return image::Rgb(e) } let q = f.get_pixel(x, y - n).0; let t = ((y - n) as f64 / 24.).min(1.); image::Rgb([0, 1, 2].map(|c| (e[c] as f64 * (1. - t) + q[c] as f64 * t) as u8)) }))
}
fn solid_art(l: &RgbaImage) -> bool { l.pixels().filter(|p| p[3] > 128).count() as f64 / (l.width() * l.height()) as f64 > 0.58 }
/// How well title art stands out from the colour behind it (1 to 21).
fn contrast(l: &RgbaImage, b: [u8; 3]) -> f64 { let f = |v: f64| { let v = v / 255.; if v <= 0.04 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } }; let r = |c: [f64; 3]| 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]); let (mut s, mut n) = ([0f64; 3], 0f64); for p in l.pixels().filter(|p| p[3] > 128) { for i in 0..3 { s[i] += p[i] as f64 } n += 1. } let (a, b) = (r(s.map(|v| v / n.max(1.))), r(b.map(|v| v as f64))); (a.max(b) + 0.05) / (a.min(b) + 0.05) }
fn trim(l: &DynamicImage) -> Option<RgbaImage> { let r = l.to_rgba8(); let (mut a, mut b, mut c, mut d) = (u32::MAX, u32::MAX, 0, 0); for (x, y, p) in r.enumerate_pixels() { if p[3] > 12 { a = a.min(x); b = b.min(y); c = c.max(x); d = d.max(y) } } (a < c && b < d).then(|| r.view(a, b, c - a + 1, d - b + 1).to_image()) }

pub fn path(dir: &Path, id: &str, k: &str) -> PathBuf { dir.join(format!("{id}-{k}.{}", if k == "logo" { "png" } else { "jpg" })) }
/// Fetches and stores everything for one title. Returns what the screens need to know about it.
pub fn make(dir: &Path, id: &str) -> Value {
    let f = |k: &str| crate::fix::own(dir, id, k).or_else(|| fixed(id, k).map(|b| b.to_vec())).or_else(|| crate::local::pic(dir, id, k));
    let broke = std::sync::atomic::AtomicBool::new(false); let raw = |k: &str, u: &str| f(k).map(Ok).unwrap_or_else(|| bytes(&format!("{NET}/{u}/large/{id}/img")).inspect_err(|e| if e.parse::<u16>().is_err() { broke.store(true, std::sync::atomic::Ordering::SeqCst) })).and_then(|b| open(&b)).ok();
    let (bg0, po0, lo0) = std::thread::scope(|s| { let a = s.spawn(|| raw("bg", "background")); let b = s.spawn(|| raw("poster", "poster")); let c = s.spawn(|| raw("logo", "logo")); (a.join().ok().flatten(), b.join().ok().flatten(), c.join().ok().flatten()) });
    let bg0 = match (bg0, REVIEW["down"][id].as_f64()) { (Some(b), Some(k)) => Some(lower(&b, k)), (b, _) => b };
    let mut o = json!({}); let ok = |k: &str| !blocked(id, k); let cut = REVIEW["strip"][id].as_array().and_then(|v| Some((v.first()?.as_f64()?, v.get(1)?.as_f64()?))); let x = REVIEW["x"][id].as_f64().or(cut.map(|(a, b)| (1. - (b - a) / 2. * 0.86).clamp(0., 1.)).map(|c| ((c - 0.1875) / 0.625).clamp(0., 1.)));
    let logo = lo0.as_ref().and_then(trim).map(|l| { if l.width() > 640 { DynamicImage::ImageRgba8(l.clone()).resize(640, 4000, image::imageops::FilterType::Lanczos3).to_rgba8() } else { l } });
    if let Some(l) = &logo { if l.save(path(dir, id, "logo")).is_ok() { match tone(l) { 1 => o["dark"] = json!(1), 2 => o["dim"] = json!(1), _ => {} } o["lw"] = json!((l.width() as f64 / l.height() as f64 * 100.).round() / 100.); o["logo"] = json!(1) } }
    let bg = match (&bg0, &po0) { (Some(b), _) => Some(match cut { Some((x, y)) => strip(b, x, y), None if ok("bg") => fit(b, 1920, 1080, (0.5, 0.3)), None => wash(b) }), (None, Some(p)) => Some(wash(p)), _ => None };
    if let Some(b) = &bg {
        let _ = jpg(b, &path(dir, id, "bg"), 90); let _ = jpg(&fit(b, 640, 360, (0.5, 0.5)), &path(dir, id, "card"), 90);
        let mut a = fit(b, 160, 90, (0.5, 0.5)).blur(11.); let l = lum(&a); dim(&mut a, (0.24 / l.max(0.05)).min(1.)); let _ = jpg(&a, &path(dir, id, "amb"), 92);
        o["s"] = json!((lum(&b.crop_imm(0, 380, 1000, 700)) * 100.).round() / 100.); o["bg"] = json!(1); if bg0.is_none() || !ok("bg") && cut.is_none() { o["plain"] = json!(1) }
    }
    let flat = cut.is_none() && !ok("bg") || bg0.is_none(); let po = match &po0 { Some(p) if ok("poster") => Some(fit(p, 400, 600, (0.5, 0.5))), _ => bg.as_ref().map(|b| { // made from the background and the title art instead
        let mut c = fit(b, 400, 600, (x.unwrap_or(0.5), 0.5)).to_rgba8(); for (_, y, p) in c.enumerate_pixels_mut() { let k = 1. - ((y as f64 - 260.) * if flat { 0.0014 } else { 0.0032 }).clamp(0., if flat { 0.5 } else { 0.92 }); for i in 0..3 { p[i] = (p[i] as f64 * k) as u8 } }
        if let Some(l) = &logo { let (bw, bh) = if flat { (344, 290) } else { (330, 210) }; let (w, h) = (bw, (bw * l.height() / l.width()).min(bh)); let w = w.min(h * l.width() / l.height()); let mut l = image::imageops::resize(l, w, h, image::imageops::FilterType::Lanczos3); let mid = fit(&DynamicImage::ImageRgba8(c.clone()), 1, 1, (0.5, if flat { 0.5 } else { 0.9 })).to_rgb8().get_pixel(0, 0).0; if o["dark"] == 1 || flat && contrast(&l, mid) < 3. && !solid_art(&l) { for p in l.pixels_mut() { *p = Rgba([255, 255, 255, p[3]]) } } image::imageops::overlay(&mut c, &l, ((400 - w) / 2) as i64, if flat { (300 - h as i64 / 2).max(20) } else { (560 - h) as i64 }) }
        DynamicImage::ImageRgba8(c) }) };
    if let Some(p) = &po { let _ = jpg(p, &path(dir, id, "poster"), 90); o["poster"] = json!(1); o["v"] = json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)) } if po0.is_none() { o["np"] = json!(1) } if !reviewed(id) { o["new"] = json!(1) } if broke.load(std::sync::atomic::Ordering::SeqCst) { o["again"] = json!(1) } o
}
pub fn replace(dir: &Path, id: &str, k: &str, i: &DynamicImage, o: &mut Value) {
    let Some(m) = o.as_object_mut() else { return };
    match k {
        "poster" => { if jpg(&fit(i, 400, 600, (0.5, 0.5)), &path(dir, id, "poster"), 90).is_ok() { m.insert("poster".into(), json!(1)); m.remove("np"); } }
        "bg" => {
            let b = fit(i, 1920, 1080, (0.5, 0.3)); if jpg(&b, &path(dir, id, "bg"), 90).is_err() { return } let _ = jpg(&fit(&b, 640, 360, (0.5, 0.5)), &path(dir, id, "card"), 90);
            let mut a = fit(&b, 160, 90, (0.5, 0.5)).blur(11.); let l = lum(&a); dim(&mut a, (0.24 / l.max(0.05)).min(1.)); let _ = jpg(&a, &path(dir, id, "amb"), 92);
            m.insert("s".into(), json!((lum(&b.crop_imm(0, 380, 1000, 700)) * 100.).round() / 100.)); m.insert("bg".into(), json!(1)); m.remove("plain");
        }
        _ => {
            let Some(l) = trim(i) else { return }; let l = if l.width() > 640 { DynamicImage::ImageRgba8(l).resize(640, 4000, image::imageops::FilterType::Lanczos3).to_rgba8() } else { l }; let t = path(dir, id, "logo").with_extension("part.png"); if l.save(&t).and_then(|_| std::fs::rename(&t, path(dir, id, "logo")).map_err(Into::into)).is_err() { return }
            m.remove("dark"); m.remove("dim"); match tone(&l) { 1 => { m.insert("dark".into(), json!(1)); } 2 => { m.insert("dim".into(), json!(1)); } _ => {} }
            m.insert("lw".into(), json!((l.width() as f64 / l.height() as f64 * 100.).round() / 100.)); m.insert("logo".into(), json!(1));
        }
    }
    let _ = std::fs::remove_file(path(&dir.join("live"), id, "wall")); m.insert("v".into(), json!(crate::store::now()));
}
/// Pictures for titles you do not own: fetched the first time they are looked at, then kept.
/// A poster by the address in an imported list file (TMDB's picture server, no key needed). Kept like the others.
pub fn listed(dir: &Path, id: &str, name: &str) -> Option<Vec<u8>> {
    if blocked(id, "poster") || name.len() > 60 || !name.strip_suffix(".jpg")?.bytes().all(|b| b.is_ascii_alphanumeric()) { return None }
    let p = dir.join("live").join(format!("tmdb-{name}")); if let Ok(b) = std::fs::read(&p) { return Some(b) }
    let i = open(&bytes(&format!("https://image.tmdb.org/t/p/w500/{name}")).ok()?).ok()?; jpg(&fit(&i, 400, 600, (0.5, 0.3)), &p, 88).ok()?; std::fs::read(&p).ok()
}
pub fn wall(dir: &Path, id: &str) -> Option<Vec<u8>> {
    if blocked(id, "poster") { return None } let p = path(&dir.join("live"), id, "wall"); if let Ok(b) = std::fs::read(&p) { return Some(b) }
    let b = crate::fix::own(dir, id, "poster").or_else(|| fixed(id, "poster").map(|b| b.to_vec())).or_else(|| crate::local::pic(dir, id, "poster")).map(Ok).unwrap_or_else(|| bytes(&format!("{NET}/poster/large/{id}/img"))).ok()?; jpg(&fit(&open(&b).ok()?, 1000, 1500, (0.5, 0.5)), &p, 88).ok()?; std::fs::read(&p).ok()
}
pub fn live(dir: &Path, id: &str, k: &str) -> Option<Vec<u8>> {
    let p = path(&dir.join("live"), id, k); if let Ok(b) = std::fs::read(&p) { return Some(b) } if let Some(b) = fixed(id, if k == "card" { "bg" } else { k }) { if k == "card" { jpg(&fit(&open(b).ok()?, 640, 360, (0.5, 0.3)), &p, 88).ok()?; return std::fs::read(&p).ok() } return Some(b.to_vec()) } if blocked(id, k) || k == "card" && blocked(id, "bg") { return None }
    let (u, w, h) = match k { "poster" => ("poster/medium", 400, 600), "bg" => ("background/large", 1920, 1080), "card" => ("background/medium", 640, 360), "logo" => ("logo/medium", 0, 0), _ => return None };
    let i = open(&bytes(&format!("{NET}/{u}/{id}/img")).ok()?).ok()?; if k == "logo" { trim(&i)?.save(&p).ok()? } else { jpg(&fit(&i, w, h, (0.5, 0.3)), &p, 88).ok()? } std::fs::read(&p).ok()
}
