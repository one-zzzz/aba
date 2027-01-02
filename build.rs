use std::fs;
/// The screens are written in ui-src and joined into one page here, so nothing else is needed to build.
fn main() {
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800"); println!("cargo:rerun-if-changed=ui-src"); println!("cargo:rerun-if-changed=src/review.json");
    let r = |p: &str| fs::read_to_string(format!("ui-src/{p}")).unwrap_or_else(|e| panic!("{p}: {e}"));
    let logos = ["teal", "sunset", "forest", "silver"].iter().map(|n| format!("{n}:`{}`", r(&format!("logos/{n}.svg")))).collect::<Vec<_>>().join(",");
    let js = ["app.js", "lists.js", "look.js", "letterboxd.js", "player.js", "page.js", "home.js", "film.js", "themes.js", "clean.js", "nav.js", "people.js", "fix.js", "settings.js", "update.js"].iter().map(|f| r(f)).collect::<Vec<_>>().join("\n").replacen("/*LOGOS*/{}", &format!("{{{logos}}}"), 1).replacen("/*SUGGEST*/[]", &r("suggest.json"), 1);
    fs::create_dir_all("ui").unwrap(); fs::write("ui/app.js", format!("(async()=>{{\"use strict\";\n{js}\n}})();")).unwrap(); fs::write("ui/style.css", r("style.css")).unwrap(); fs::write("ui/index.html", r("page.html").replace("<!--MARK-->", "")).unwrap();
    tauri_build::build()
}
