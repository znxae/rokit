# rokit

A desktop app in Rust (egui/eframe) with three tools in one window:

- **Convert** audio and video files to another audio format, with speed, pitch, trim, fades and loudness.
- **Download** music and videos from any site [yt-dlp](https://github.com/yt-dlp/yt-dlp) supports.
- **Roblox** asset downloads (audio, meshes, images, models, places) and avatar pictures.

![Convert tab, Rokit dark theme](docs/convert-rokit-dark.png)

## Convert

- Drag files onto **any part of the window**, or click the drop zone to browse. Files are converted one after another in a queue.
- Formats: mp3, wav, flac, ogg (vorbis), m4a (aac), opus. Bitrate 64–320 kbps (off for lossless wav/flac).
- **Speed** 0.25×–4× with pitch kept (chained `atempo`). Under the slider the app shows the inverse speed that brings converted audio back to normal, e.g. 1.5× → 0.667×.
- **Pitch** −12 to +12 semitones without changing the speed.
- **Trim** by start and end time (`90`, `1:30` or `1:02:03.5`), **fade in / fade out** up to 10 s.
- **Normalize loudness** to −16 LUFS (EBU R128 `loudnorm`), or amplify ±20 dB by hand.
- Mono, stereo or keep the original channels.
- Progress bar for each file and for the whole queue, and a **Cancel** button (partial files are removed).
- Save next to each source, or choose an output folder. **Open folder** when done.
- All settings, the theme and the folders are remembered between launches.

## Download

Paste one or more links (one per line). Choose **Video** (best, 2160p … 360p; mp4, mkv or webm) or **Music / audio** (mp3, m4a, opus, flac, wav; best or 320–128 kbps). Options: whole playlist, add tags, add cover art. Each download shows progress, speed and time left, and a finished file can be sent straight to the Convert tab.

![Download tab, Glass dark theme](docs/download.png)

Only download media you have the right to save, and follow each site's terms.

## Roblox

- **Assets**: paste asset IDs or links (catalog, Creator Store, library, `rbxassetid://…`), optionally a version number. Files are saved with their real type (ogg/mp3, png/jpg, rbxm, rbxl, mesh, …) as `Name [id].ext`.
- **Meshes** can also be exported as **OBJ** (mesh versions 1.00–7.00; v6/v7 meshes that use Draco compression are saved as `.mesh` only).
- **Avatar pictures**: full body, bust or headshot, 150/420/720 px, by username, user ID or profile link. No sign-in needed.

![Roblox tab, Apple-style light theme](docs/roblox.png)

### Signing in

Since 2025 Roblox only serves asset files to signed-in requests, so the Roblox tab has a sign-in card with two options:

1. **API key (recommended).** Create a key in the [Creator Dashboard](https://create.roblox.com/dashboard/credentials) under Open Cloud → API keys, give it asset access, and paste it in. You can limit and revoke it at any time.
2. **Session.** Your browser's `.ROBLOSECURITY` cookie. Anyone who has this value can use your account, so only use it if you understand that.

Either one is stored in the operating system's credential store (Windows Credential Manager, macOS Keychain; on Linux the kernel keyring, which is cleared when you log out). It is only ever sent to `https://*.roblox.com`; the file itself is then fetched from Roblox's CDN without credentials. **Sign out** removes it.

Only download assets you own or have the creator's permission to use. Roblox's terms protect other creators' work.

Asset downloading is a fresh Rust implementation of Roblox's public web APIs. The feature list was inspired by the [RoValra](https://github.com/NotValra/RoValra) browser extension, but no code was copied from it (RoValra is GPL-3.0).

## Themes

Click **Theme** in the top right corner. Four original styles, each in light and dark:

| Style | Look |
|---|---|
| Rokit | Clean indigo, the default |
| Glass | Frosted, see-through panels over a soft colour backdrop |
| Material | Soft tonal colours, pill controls |
| Apple-style | Grouped cards, system blue, green switches |

![Glass dark](docs/convert-glass-dark.png)
![Apple-style light](docs/convert-apple-light.png)

## Download for Windows

Get `Rokit-<version>-win64.zip` from the [Releases](https://github.com/znxae/rokit/releases) page, unzip it anywhere and run `Rokit.exe`. The zip includes ffmpeg, ffprobe and yt-dlp in its `bin` folder, so nothing else needs installing. The exe is not code-signed, so Windows SmartScreen may warn the first time (More info → Run anyway). See `THIRD_PARTY_NOTICES.md` for the bundled tools' licenses.

## Requirements (when building it yourself)

- `ffmpeg` and `ffprobe` on PATH, for Convert. Windows: `winget install Gyan.FFmpeg`. macOS: `brew install ffmpeg`.
- `yt-dlp` on PATH, for Download (not bundled). Windows: `winget install yt-dlp.yt-dlp`. macOS: `brew install yt-dlp`. Elsewhere: `pipx install yt-dlp`. Update it now and then (`yt-dlp -U`), because sites change often.

Copies in a `bin` folder next to the app win over the ones on PATH. The header shows whether each tool was found.

## Build

### Windows, GNU toolchain (no MSVC needed)

`rust-toolchain.toml` pins `stable-x86_64-pc-windows-gnu` (install with `rustup toolchain install stable-x86_64-pc-windows-gnu`; needs mingw gcc). Run cargo from PowerShell, not Git Bash.

```
cargo test
cargo run --release
```

### Linux / macOS

Override the pinned toolchain:

```
RUSTUP_TOOLCHAIN=stable cargo test
RUSTUP_TOOLCHAIN=stable cargo run --release
```

### Windows exe from Linux

```
sudo apt install gcc-mingw-w64-x86-64
rustup target add x86_64-pc-windows-gnu
RUSTUP_TOOLCHAIN=stable cargo build --release --target x86_64-pc-windows-gnu
```

GitHub Actions (`.github/workflows/build.yml`) runs the tests on every push and attaches `rokit.exe` to the run as the **rokit-windows** artifact.

## Code layout

| File | What it does |
|---|---|
| `src/main.rs` | Window, tabs, queues, background workers |
| `src/theme.rs` | The four themes and shared widgets |
| `src/convert.rs` | ffmpeg arguments, ffprobe, time parsing (pure, unit-tested) |
| `src/download.rs` | yt-dlp arguments and progress parsing (unit-tested) |
| `src/roblox.rs` | Roblox APIs, credential store, mesh → OBJ (unit-tested) |
| `src/proc.rs` | Cancellable child processes without console windows |
