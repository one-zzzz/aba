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

pub fn play(app: &AppHandle, id: &str, loud: f64) -> Option<f64> {
    let st = app.state::<App>();
    if st.player.on.load(Ordering::SeqCst) {
        return None;
    }
    let s = &st.store;
    let mut v: Vec<_> = s.files().into_iter().filter(|f| f.id.as_deref() == Some(id) && f.state == "ok" && f.season.is_some_and(|n| n > 0)).collect();
    v.sort_by_key(|f| (f.season, f.episode));
    let (f, a, b) = v.into_iter().find_map(|f| {
        let (m, _) = s.marks(&f.path)?;
        let (a, b) = (m["intro"][0].as_f64()?, m["intro"][1].as_f64()?);
        (b - a > 8. && b - a < 150.).then_some((f, a, b))
    })?;
    let full = PathBuf::from(s.kv("folder").unwrap_or_default()).join(&f.path);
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
                        now = top * (n as f64 / 30.).min(1.) * end;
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
    stop();
}

pub fn ready() {
    QUICK.store(false, Ordering::SeqCst);
}
