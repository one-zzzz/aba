<p align="center"><img src="docs/icon.png" width="128" alt="Afterglow"></p>

# Afterglow

[![Tests](https://github.com/one-zzzz/afterglow/actions/workflows/tests.yml/badge.svg)](https://github.com/one-zzzz/afterglow/actions/workflows/tests.yml)

A Windows app for the movies and shows that are already on your PC. It turns a folder of video files into a library with posters, backgrounds, descriptions, collections, lists and a player.

![The Home page: a large picture of one movie, and a row of what you were watching](docs/screens/home.jpg)

There is no account, no server and no subscription. Names and pictures are fetched once and saved, so your library also works without internet. When it starts, it asks GitHub once whether there is a newer version. Nothing about you or your library is sent, and with the internet set to Never in Settings it does not ask. Your video files are only read, never renamed, moved or changed. Only Delete and Tidy change them, and only when you ask for it: Delete uses the Recycle Bin, right away or on a later day you picked, and Tidy can be undone.

| | |
|---|---|
| ![All movies with their posters](docs/screens/movies.jpg) | ![A show with its episodes](docs/screens/show.jpg) |
| ![The player with subtitles](docs/screens/player.jpg) | ![Rows on Home with ideas for tonight](docs/screens/rows.jpg) |

These are real screenshots. The movies in them are made up, and so are their posters.

## Download

**[Download Afterglow for Windows](https://github.com/one-zzzz/afterglow/releases/latest/download/afterglow.exe)**, open it and choose your movie folder. There is nothing to install apart from [VLC](#what-you-need).

The file is not signed, so Windows may show a warning the first time. What changed in each version is on the [releases page](https://github.com/one-zzzz/afterglow/releases).

## What it does

- **Finds the right title from messy file names**, using the name, the year and the real length of the video. When it isn't sure, it asks instead of guessing.
- **Plays with VLC inside its own window**: subtitles, audio tracks, speed, sleep timer, pictures on the timeline, an episode viewer, and volume up to 200%.
- **Pops the video out** into a small window that stays on top while you do something else.
- **Shows downloads as they come in**, with how far each one is, and never takes a half-finished file for a whole one.
- **Keeps deleted scenes and extras apart**, in their own rows under the seasons.
- **Counts down to the next episode** of shows you have, with the date in your own time.
- **Home** has rows for what plays next, movies kept for a few days, series you started, the best of a decade and movies you forgot about.
- **Helps you choose**: only what ends before a time you pick, this or that, or a whole series in a row.
- **Your own stars**, a poster card for the whole screen, and corrections to any detail.
- **Themes from your own colors or a picture**, which can also be the background.
- **Cleans up**: watched movies and finished seasons in one place, delete now or on a later day, the biggest files, and clean names for files and folders with undo.
- **Darkens your other screens** in full screen, pauses when the PC is locked, and plays the theme song on the page of a show.
- **Remembers where you stopped**, what you watched and which episode comes next.
- **For titles you don't have**: where to watch them in your country, and a free download from the Internet Archive for films that are in the public domain.
- **Discord status** (optional): what you watch, with its poster and the time.
- **Lists**, with import and export as `.json`.
- **Skips the theme song** when the times are known, from chapters in the file or from free databases.
- **Subtitles** from files beside the video, from inside `.mkv` files, found online for free, or dropped on the player or on a title's page.
- **Letterboxd**: films from your public diary are ticked as watched.
- **Four themes**, several fonts, and settings for nearly everything.
- **Check with AI** (optional): asks Gemini with your own free key, or opens Claude with the question already written, when a file can't be recognized.

## What you need

- Windows 11, 64-bit (Windows 10 should work too, but it was not tested)
- [VLC](https://www.videolan.org/vlc/) 3, 64-bit
- [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) (Windows 11 already has it)

## Build it

Install [Rust](https://rustup.rs/) with the Visual Studio C++ build tools, then run this in the project folder:

```powershell
cargo build --release
```

The program is `target\release\afterglow.exe`. Open it and choose your movie folder.

Everything it saves goes to your Windows user folder. To keep it beside the program instead, put an empty file called `portable.txt` next to `afterglow.exe`.

Run the tests with `cargo test`.

## How it is put together

| Folder | What is in it |
|---|---|
| `src` | Rust: reading files and names, pictures, the database, subtitles, and driving VLC |
| `ui-src` | The screens: plain JavaScript and CSS, joined into one page by `build.rs` |
| `ui/fonts` | The fonts and their licenses |

It is built with [Tauri](https://tauri.app/) and SQLite.

## Where the information comes from

Titles and descriptions come from Cinemeta, collections from Wikidata, pictures from Metahub and TMDB, theme song times from TheIntroDB and IntroDB, and subtitles from OpenSubtitles. Afterglow isn't connected with or approved by any of them, or by VideoLAN, Letterboxd, Google or Anthropic. This product uses TMDB images but is not endorsed or certified by TMDB.

No movies, shows or posters are included.

## License

[MIT](LICENSE). The fonts in `ui/fonts` keep their own licenses, which are in the same folder.
