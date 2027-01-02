<p align="center"><img src="docs/icon.png" width="128" alt="ABA"></p>

# ABA

[![Tests](https://github.com/one-zzzz/aba/actions/workflows/tests.yml/badge.svg)](https://github.com/one-zzzz/aba/actions/workflows/tests.yml)

A Windows app for the movies and shows that are already on your PC. It turns a folder of video files into a library with posters, backgrounds, descriptions, collections, lists and a player.

<img src="https://github.com/user-attachments/assets/1716ff66-edb4-4b9b-8f50-bab7beb00029" width="100%" alt="Home">

There is no account, no server and no subscription. Names and pictures are fetched once and saved, so your library also works without internet. When it starts, and every six hours while it is open, it asks GitHub whether there is a newer version. A new one waits behind the bell. Nothing about you or your library is sent, and with the internet set to Never in Settings it does not ask. Your video files are only read, never renamed, moved or changed. Only Delete and Tidy change them, and only when you ask for it: Delete uses the Recycle Bin, right away or on a later day you picked, and Tidy can be undone.

## Download

**[Download ABA for Windows](https://github.com/one-zzzz/aba/releases/latest/download/ABA.exe)**, open it and choose your movie folder. There is nothing to install apart from [VLC](#what-you-need).

The file is not signed, so Windows may show a warning the first time. Every version is built from this code, and GitHub shows the checksum of each file on the releases page. What changed in each version is on the [releases page](https://github.com/one-zzzz/aba/releases).

## Screenshots

<p align="center"><b>The player</b><br><img src="https://github.com/user-attachments/assets/e562cce3-89f9-4f60-a5a3-3ceec3ead1d3" width="100%" alt="The player"></p>

<table>
<tr>
<td width="50%" align="center"><b>All your movies</b><br><img src="https://github.com/user-attachments/assets/bb34ce7e-2760-4bb6-b711-841930001ace" width="100%" alt="All your movies"></td>
<td width="50%" align="center"><b>All your shows</b><br><img src="https://github.com/user-attachments/assets/e9fc2929-c767-40c5-b99e-e3b82d9310a1" width="100%" alt="All your shows"></td>
</tr>
<tr>
<td width="50%" align="center"><b>A movie's page</b><br><img src="https://github.com/user-attachments/assets/daef0abc-be68-4b8c-b2a8-3edbed692d1f" width="100%" alt="A movie's page"></td>
<td width="50%" align="center"><b>A show's page</b><br><img src="https://github.com/user-attachments/assets/7bead76c-2e25-40be-a9b3-67747e440b48" width="100%" alt="A show's page"></td>
</tr>
<tr>
<td width="50%" align="center"><b>Seasons and episodes</b><br><img src="https://github.com/user-attachments/assets/444ef3e3-1aeb-4891-8ab0-b706fe0d1aaa" width="100%" alt="Seasons and episodes"></td>
<td width="50%" align="center"><b>Switching episodes in the player</b><br><img src="https://github.com/user-attachments/assets/d0552891-470c-415c-aefd-25cee2d279c6" width="100%" alt="Switching episodes in the player"></td>
</tr>
<tr>
<td width="50%" align="center"><b>Recently added and your top 10</b><br><img src="https://github.com/user-attachments/assets/f13d8103-8ee9-4edf-bfa9-7c57ed09937e" width="100%" alt="Recently added and your top 10"></td>
<td width="50%" align="center"><b>Collections and genres</b><br><img src="https://github.com/user-attachments/assets/db40bee3-cbc0-4ecd-b2f0-b804ae27e3b9" width="100%" alt="Collections and genres"></td>
</tr>
</table>

## What it does

- **Finds the right title from messy file names**, using the name, the year and the real length of the video. When it isn't sure, it asks instead of guessing.
- **As many folders as you like**, also on other drives. What is on a drive that isn't plugged in stays in your library.
- **Directors and actors** on every page, with a photo of the director. Press a name to see everything from that person, or search and filter by director, actor, country or year.
- **Real posters with any AI** (optional): when a poster, a banner or a fact is missing or wrong, ABA writes the question, any AI that can search the web answers it, and ABA checks the pictures before it uses them.
- **Full screen for the whole app**, for a big TV. The taskbar and the window buttons go away.
- **Uses what is beside your videos**: `.nfo` files, posters, banners and episode pictures from Kodi, Jellyfin or Emby come before the internet. ABA only reads them.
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
- **Discord status** (optional): what you watch and how many minutes are remaining.
- **Lists**, with import and export as `.json`.
- **Skips the theme song** when the times are known, from chapters in the file or from free databases.
- **Subtitles** from files beside the video, from inside `.mkv` files, found online for free, or dropped on the player or on a title's page.
- **Letterboxd**: films from your public diary are ticked as watched.
- **Four themes**, several fonts, and settings for nearly everything.
- **Check with AI** (optional): asks Gemini with your own free key, or opens Claude with the question already written, when a file can't be recognized.

## Privacy

ABA has no server of its own, no account and no statistics, and nothing can connect to it from outside. To find names, pictures and subtitles it asks these services, and like every website they see the address you connect from:

- Cinemeta and Metahub get the title or its number. Wikidata and Wikimedia Commons get numbers of titles, for collections and photos of directors.
- OpenSubtitles, TheIntroDB and IntroDB get the number of a title or episode when subtitles or theme song times are looked up.
- TMDB's picture server sends posters for titles in a list you import. GitHub is asked for a newer version.
- Only if you use them: Letterboxd gets your member name there, Gemini gets a file name with its length and year, the Internet Archive gets a title, and Discord shows what you watch.

ABA never sends file paths, your ticks or where you stopped. Settings, Internet, Use the internet: Never stops all of it. The window itself is Microsoft's WebView2, which talks to Microsoft the way Edge does.

## What you need

- Windows 11, 64-bit (Windows 10 should work too, but it was not tested)
- [VLC](https://www.videolan.org/vlc/) 3, 64-bit
- [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) (Windows 11 already has it)

## Build it

Install [Rust](https://rustup.rs/) with the Visual Studio C++ build tools, then run this in the project folder:

```powershell
cargo build --release
```

The program is `target\release\aba.exe`. Open it and choose your movie folder.

Everything it saves goes to your Windows user folder. To keep it beside the program instead, put an empty file called `portable.txt` next to `aba.exe`.

Run the tests with `cargo test`.

## How it is put together

| Folder | What is in it |
|---|---|
| `src` | Rust: reading files and names, pictures, the database, subtitles, and driving VLC |
| `ui-src` | The screens: plain JavaScript and CSS, joined into one page by `build.rs` |
| `ui/fonts` | The fonts and their licenses |

It is built with [Tauri](https://tauri.app/) and SQLite.

## Where the information comes from

Titles and descriptions come from Cinemeta, collections from Wikidata, pictures from Metahub and TMDB, theme song times from TheIntroDB and IntroDB, and subtitles from OpenSubtitles. ABA isn't connected with or approved by any of them, or by VideoLAN, Letterboxd, Google or Anthropic. This product uses TMDB images but is not endorsed or certified by TMDB.

No movies, shows or posters are included. The ones in the screenshots belong to their owners.

## License

[MIT](LICENSE). The fonts in `ui/fonts` keep their own licenses, which are in the same folder.
