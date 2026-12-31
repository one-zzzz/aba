use super::*;

static TURN: AtomicU64 = AtomicU64::new(0);

fn aout() -> Vec<String> {
    let v = std::env::var("AFTERGLOW_VLC").unwrap_or_default();
    match (std::env::var_os("AFTERGLOW_TEST").is_some(), v.contains("--aout")) {
        (true, true) => {
            let id = v.rsplit('{').next().map(|x| format!("--directx-audio-device={{{x}")).unwrap_or_default();
            vec!["--aout=directsound,none".into(), id]
        }
        (true, false) => vec!["--aout=adummy".into()],
        _ => vec!["--aout=directsound,none".into()],
    }
}

pub fn stop() {
    TURN.fetch_add(1, Ordering::SeqCst);
}

fn song(s: &crate::store::Store, id: &str) -> Option<(PathBuf, f64, f64)> {
    let mut v: Vec<_> = s.files().into_iter().filter(|f| f.id.as_deref() == Some(id) && f.state == "ok" && f.season.is_some_and(|n| n > 0)).collect();
    v.sort_by_key(|f| (f.season, f.episode));
    let (f, a, b) = v.into_iter().find_map(|f| {
        let (m, _) = s.marks(&f.path)?;
        let (a, b) = (m["intro"][0].as_f64()?, m["intro"][1].as_f64()?);
        (b - a > 8. && b - a < 150.).then_some((f, a, b))
    })?;
    Some((PathBuf::from(s.kv("folder").unwrap_or_default()).join(&f.path), a, b))
}

pub fn play(app: &AppHandle, id: &str, loud: f64) -> Option<f64> {
    let st = app.state::<App>();
    if st.player.on.load(Ordering::SeqCst) {
        return None;
    }
    let (full, a, b) = song(&st.store, id)?;
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let top = (loud.clamp(0., 1.).cbrt() * 100.).round();
    ALIVE.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let _ = (|| -> Result<(), String> {
            let own = aout();
            let mut args = vec!["--vout=vdummy", "--quiet", "--no-osd", "--no-lua", "--no-sub-autodetect-file"];
            args.extend(own.iter().map(String::as_str));
            let v = Vlc::open(&args)?;
            let c = CString::new(full.to_string_lossy().as_bytes()).map_err(|_| "name")?;
            let gone = || TURN.load(Ordering::SeqCst) != turn;
            unsafe {
                let m = f!(v, "libvlc_media_new_path", fn(P, *const c_char) -> P)(v.inst, c.as_ptr());
                if m.is_null() || gone() {
                    return Ok(());
                }
                let add = f!(v, "libvlc_media_add_option", fn(P, *const c_char));
                for x in [format!(":start-time={a:.1}"), format!(":stop-time={b:.1}"), ":avcodec-hw=none".into(), ":avcodec-skip-frame=4".into(), ":avcodec-skip-idct=4".into(), ":avcodec-skiploopfilter=4".into(), ":avcodec-threads=1".into(), ":no-spu".into()] {
                    add(m, CString::new(x).unwrap().as_ptr());
                }
                f!(v, "libvlc_media_player_set_media", fn(P, P))(v.mp, m);
                f!(v, "libvlc_media_release", fn(P))(m);
                let vol = f!(v, "libvlc_audio_set_volume", fn(P, c_int) -> c_int);
                vol(v.mp, 0);
                f!(v, "libvlc_media_player_play", fn(P) -> c_int)(v.mp);
                let state = f!(v, "libvlc_media_player_get_state", fn(P) -> c_int);
                let (mut n, mut now, t0) = (0, 0f64, std::time::Instant::now());
                while !gone() && t0.elapsed().as_secs_f64() < b - a + 6. {
                    std::thread::sleep(Duration::from_millis(60));
                    let k = state(v.mp);
                    if k > 4 {
                        break;
                    }
                    if k == 3 {
                        n += 1;
                        let end = (b - a - t0.elapsed().as_secs_f64()).clamp(0., 3.) / 3.;
                        now = top * (n as f64 / 3.).min(1.) * end;
                        vol(v.mp, now as c_int);
                    }
                }
                if !QUICK.load(Ordering::SeqCst) {
                    for i in (0..6).rev() {
                        vol(v.mp, (now * i as f64 / 6.) as c_int);
                        std::thread::sleep(Duration::from_millis(45));
                    }
                } else {
                    vol(v.mp, 0);
                }
            }
            Ok(())
        })();
        ALIVE.fetch_sub(1, Ordering::SeqCst);
    });
    Some(b - a)
}

static QUICK: AtomicBool = AtomicBool::new(false);
static ALIVE: AtomicU64 = AtomicU64::new(0);

pub fn hush() {
    if ALIVE.load(Ordering::SeqCst) == 0 {
        return;
    }
    cut();
    let t = std::time::Instant::now();
    while ALIVE.load(Ordering::SeqCst) > 0 && t.elapsed().as_millis() < 2500 {
        std::thread::sleep(Duration::from_millis(15));
    }
    ready();
}

pub fn cut() {
    QUICK.store(true, Ordering::SeqCst);
    CUTS.fetch_add(1, Ordering::SeqCst);
    stop();
}

pub fn ready() {
    QUICK.store(false, Ordering::SeqCst);
}

fn home() -> PathBuf {
    crate::data_dir().join("songs")
}

fn name(id: &str, p: &Path, a: f64, b: f64) -> String {
    let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let h = format!("{}|{size}|{a:.2}|{b:.2}|1", p.display()).bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| (h ^ c as u64).wrapping_mul(0x0100_0000_01b3));
    format!("{}.{h:016x}.ogg", id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>())
}

pub fn read(n: &str) -> Option<Vec<u8>> {
    (n.ends_with(".ogg") && !n.contains(['/', '\\', ':']) && !n.contains("..")).then(|| std::fs::read(home().join(n)).ok()).flatten()
}

fn shows(s: &crate::store::Store) -> Vec<String> {
    let mut v: Vec<String> = s.files().into_iter().filter(|f| f.state == "ok" && f.season.is_some_and(|n| n > 0)).filter_map(|f| f.id).collect();
    v.sort();
    v.dedup();
    v
}

pub fn kept(app: &AppHandle) -> Value {
    let st = app.state::<App>();
    let o: serde_json::Map<String, Value> = shows(&st.store).into_iter().filter_map(|id| {
        let (p, a, b) = song(&st.store, &id)?;
        let n = name(&id, &p, a, b);
        home().join(&n).is_file().then(|| (id, json!(n)))
    }).collect();
    Value::Object(o)
}

fn trim(w: &[u8]) -> Option<Vec<u8>> {
    let at = w.windows(4).position(|x| x == b"data")? + 8;
    let (rate, ch) = (u32::from_le_bytes(w.get(24..28)?.try_into().ok()?), u16::from_le_bytes(w.get(22..24)?.try_into().ok()?) as usize);
    if ch == 0 || rate < 8000 || u16::from_le_bytes(w.get(34..36)?.try_into().ok()?) != 16 {
        return None;
    }
    let mut v: Vec<i16> = w[at..].as_chunks::<2>().0.iter().map(|x| i16::from_le_bytes(*x)).collect();
    v.truncate(v.len() / ch * ch);
    let top = v.iter().map(|x| x.unsigned_abs()).max()?;
    let first = v.iter().position(|x| x.unsigned_abs() > (top / 40).max(60))? / ch;
    let from = first.saturating_sub(rate as usize / 250) * ch;
    v.drain(..from);
    let (n, out) = (v.len() / ch, rate as usize * 3);
    if n < rate as usize * 5 {
        return None;
    }
    for i in n - out.min(n)..n {
        let k = (n - i) as f32 / out as f32;
        v[i * ch..(i + 1) * ch].iter_mut().for_each(|x| *x = (*x as f32 * k) as i16);
    }
    let len = (v.len() * 2) as u32;
    let mut o = Vec::with_capacity(44 + len as usize);
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + len).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    o.extend_from_slice(&16u32.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&(ch as u16).to_le_bytes());
    o.extend_from_slice(&rate.to_le_bytes());
    o.extend_from_slice(&(rate * ch as u32 * 2).to_le_bytes());
    o.extend_from_slice(&(ch as u16 * 2).to_le_bytes());
    o.extend_from_slice(&16u16.to_le_bytes());
    o.extend_from_slice(b"data");
    o.extend_from_slice(&len.to_le_bytes());
    v.iter().for_each(|x| o.extend_from_slice(&x.to_le_bytes()));
    Some(o)
}

fn run(args: &[&str], file: &Path, more: &[String], secs: f64, out: &Path, gone: &dyn Fn() -> bool) -> Result<bool, String> {
    let v = Vlc::open(args)?;
    let c = CString::new(file.to_string_lossy().replace('/', "\\")).map_err(|_| "name")?;
    unsafe {
        let m = f!(v, "libvlc_media_new_path", fn(P, *const c_char) -> P)(v.inst, c.as_ptr());
        if m.is_null() {
            return Ok(false);
        }
        let add = f!(v, "libvlc_media_add_option", fn(P, *const c_char));
        for x in more {
            add(m, CString::new(x.as_str()).map_err(|_| "option")?.as_ptr());
        }
        f!(v, "libvlc_media_player_set_media", fn(P, P))(v.mp, m);
        f!(v, "libvlc_media_release", fn(P))(m);
        f!(v, "libvlc_media_player_play", fn(P) -> c_int)(v.mp);
        let state = f!(v, "libvlc_media_player_get_state", fn(P) -> c_int);
        let t0 = std::time::Instant::now();
        let (mut size, mut since) = (0, t0);
        while t0.elapsed().as_secs_f64() < secs {
            std::thread::sleep(Duration::from_millis(100));
            if gone() {
                return Ok(false);
            }
            let z = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
            if z != size {
                (size, since) = (z, std::time::Instant::now());
            } else if z > 60_000 && since.elapsed().as_millis() > 2500 {
                return Ok(true);
            }
            match state(v.mp) {
                6 => return Ok(true),
                7 => return Ok(false),
                _ => {}
            }
        }
    }
    Ok(false)
}

fn cut_out(app: &AppHandle, id: &str) -> Option<String> {
    let st = app.state::<App>();
    let (p, a, b) = song(&st.store, id)?;
    let n = name(id, &p, a, b);
    let (d, out) = (home(), home().join(&n));
    if out.is_file() {
        return None;
    }
    std::fs::create_dir_all(&d).ok()?;
    let (raw, neat, ogg) = (d.join("raw.tmp"), d.join("neat.wav"), d.join("song.tmp"));
    let turn = CUTS.load(Ordering::SeqCst);
    let gone = || CUTS.load(Ordering::SeqCst) != turn || st.player.on.load(Ordering::SeqCst);
    let to = format!("--audiofile-file={}", raw.display());
    ALIVE.fetch_add(1, Ordering::SeqCst);
    let ok = run(
        &["--vout=vdummy", "--quiet", "--no-osd", "--no-lua", "--no-sub-autodetect-file", "--aout=afile", "--audiofile-format=s16", "--audiofile-channels=2", &to],
        &p,
        &[format!(":start-time={a:.1}"), format!(":stop-time={b:.1}"), ":avcodec-hw=none".into(), ":avcodec-skip-frame=4".into(), ":avcodec-skip-idct=4".into(), ":avcodec-skiploopfilter=4".into(), ":avcodec-threads=1".into(), ":no-spu".into()],
        b - a + 25.,
        &raw,
        &gone,
    );
    ALIVE.fetch_sub(1, Ordering::SeqCst);
    let made = ok == Ok(true) && std::fs::read(&raw).ok().and_then(|w| trim(&w)).is_some_and(|w| std::fs::write(&neat, w).is_ok()) && {
        let sout = format!(":sout=#transcode{{acodec=vorb,ab=192,channels=2,samplerate=48000}}:std{{access=file,mux=ogg,dst='{}'}}", ogg.display());
        run(&["--quiet", "--no-lua", "--no-video"], &neat, &[sout], 40., &ogg, &|| false) == Ok(true) && std::fs::metadata(&ogg).is_ok_and(|m| m.len() > 60_000) && std::fs::rename(&ogg, &out).is_ok()
    };
    for t in [&raw, &neat, &ogg] {
        let _ = std::fs::remove_file(t);
    }
    if made {
        let pre = format!("{}.", n.split('.').next().unwrap_or(""));
        for f in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let o = f.file_name().to_string_lossy().into_owned();
            if o.starts_with(&pre) && o != n {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    made.then_some(n)
}

static CUTS: AtomicU64 = AtomicU64::new(0);

pub fn keep(app: &AppHandle) {
    static ON: AtomicBool = AtomicBool::new(false);
    if folder().is_none() || app.state::<App>().store.setting("song") == json!(0) || ON.swap(true, Ordering::SeqCst) {
        return;
    }
    let a = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        for id in shows(&a.state::<App>().store) {
            for _ in 0..30 {
                while a.state::<App>().player.on.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_secs(5));
                }
                let t = CUTS.load(Ordering::SeqCst);
                if let Some(n) = cut_out(&a, &id) {
                    let _ = a.emit("song", json!([id, n]));
                }
                if CUTS.load(Ordering::SeqCst) == t {
                    break;
                }
                std::thread::sleep(Duration::from_secs(45));
            }
        }
        ON.store(false, Ordering::SeqCst);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn trims() {
        let mut w = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x40\x1f\0\0\0\x7d\0\0\x04\0\x10\0data\0\0\0\0".to_vec();
        for i in 0..8000 * 12 {
            let v: i16 = if i < 8000 { 3 } else { 9000 };
            w.extend_from_slice(&v.to_le_bytes());
            w.extend_from_slice(&v.to_le_bytes());
        }
        let o = super::trim(&w).unwrap();
        let v = |i: usize| i16::from_le_bytes([o[44 + i * 4], o[45 + i * 4]]);
        assert!(v(40) == 9000 && v(8000 * 5) == 9000 && v((o.len() - 44) / 4 - 1) < 20 && o.len() > 44 + 8000 * 4 * 10);
    }
    #[test]
    #[ignore]
    fn converts() {
        let d = std::path::PathBuf::from(std::env::var("SONGDIR").unwrap());
        let w = super::trim(&std::fs::read(d.join("raw.tmp")).unwrap()).unwrap();
        std::fs::write(d.join("neat.wav"), &w).unwrap();
        let ogg = d.join("out.tmp");
        let sout = format!(":sout=#transcode{{acodec=vorb,ab=192,channels=2,samplerate=48000}}:std{{access=file,mux=ogg,dst='{}'}}", ogg.display());
        let t = std::time::Instant::now();
        println!("{} bytes in, {:?} after {:?}, {:?}", w.len(), super::run(&["--quiet", "--no-lua", "--no-video"], &d.join("neat.wav"), &[sout], 40., &ogg, &|| false), t.elapsed(), std::fs::metadata(&ogg).map(|m| m.len()));
    }
    #[test]
    #[ignore]
    fn lets_go() {
        let f = std::path::PathBuf::from(std::env::var("SONGFILE").unwrap());
        for stop in [150u128, 700, 2500, 5000] {
            let raw = std::env::temp_dir().join(format!("afterglow-song-{stop}.tmp"));
            let to = format!("--audiofile-file={}", raw.display());
            let t = std::time::Instant::now();
            let r = super::run(&["--vout=vdummy", "--quiet", "--no-osd", "--no-lua", "--aout=afile", "--audiofile-format=s16", "--audiofile-channels=2", &to], &f, &[":start-time=43.5".into(), ":stop-time=79".into(), ":avcodec-hw=none".into(), ":avcodec-skip-frame=4".into()], 40., &raw, &|| t.elapsed().as_millis() > stop);
            println!("told to stop after {stop} ms, let go {} ms later, {r:?}", t.elapsed().as_millis() - stop);
            let _ = std::fs::remove_file(raw);
        }
    }
}
