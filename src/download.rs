//! Media download through yt-dlp: options, the argument builder and output parsing.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const VIDEO_QUALITIES: [u32; 7] = [0, 2160, 1440, 1080, 720, 480, 360]; // 0 = best
pub const CONTAINERS: [&str; 3] = ["mp4", "mkv", "webm"];
pub const AUDIO_FORMATS: [&str; 5] = ["mp3", "m4a", "opus", "flac", "wav"];
pub const AUDIO_QUALITIES: [u32; 5] = [0, 320, 256, 192, 128]; // 0 = best (VBR 0)

pub const INSTALL_MSG: &str =
    "yt-dlp was not found on PATH. Install it (Windows: `winget install yt-dlp`; macOS: `brew install yt-dlp`; Linux: `pipx install yt-dlp`), then restart this app. It also needs ffmpeg.";

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Mode {
    Video,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DlOpts {
    pub mode: Mode,
    /// Max video height; 0 = best available.
    pub height: u32,
    pub container: String,
    pub audio_format: String,
    /// Audio bitrate in kbps; 0 = best.
    pub audio_kbps: u32,
    pub playlist: bool,
    pub metadata: bool,
    pub thumbnail: bool,
}

impl Default for DlOpts {
    fn default() -> Self {
        Self {
            mode: Mode::Video,
            height: 1080,
            container: "mp4".into(),
            audio_format: "mp3".into(),
            audio_kbps: 0,
            playlist: false,
            metadata: true,
            thumbnail: true,
        }
    }
}

fn thumbnail_supported(o: &DlOpts) -> bool {
    match o.mode {
        Mode::Video => o.container != "webm",
        Mode::Audio => o.audio_format != "wav",
    }
}

/// Pure: yt-dlp argument list for one URL, saving into `dir`.
pub fn build_dl_args(url: &str, dir: &Path, o: &DlOpts) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "--newline".into(),
        "--no-colors".into(),
        "--encoding".into(),
        "utf-8".into(),
        "--progress".into(),
        "--progress-template".into(),
        "download:RKPROG %(progress.downloaded_bytes)s %(progress.total_bytes,progress.total_bytes_estimate)s %(progress.speed)s %(progress.eta)s".into(),
        "--print".into(),
        "before_dl:RKTITLE %(title)s".into(),
        "--print".into(),
        "after_move:RKFILE %(filepath)s".into(),
        "--no-simulate".into(),
        "--windows-filenames".into(),
        "--trim-filenames".into(),
        "160".into(),
        "-P".into(),
        dir.to_string_lossy().into_owned(),
        "-o".into(),
        "%(title)s [%(id)s].%(ext)s".into(),
        if o.playlist { "--yes-playlist" } else { "--no-playlist" }.into(),
    ];
    match o.mode {
        Mode::Video => {
            let mut sort = if o.height > 0 { format!("res:{}", o.height) } else { "res".into() };
            match o.container.as_str() {
                "mp4" => sort.push_str(",ext:mp4:m4a"),
                "webm" => sort.push_str(",ext:webm:webm"),
                _ => {}
            }
            a.extend(["-f".into(), "bv*+ba/b".into(), "-S".into(), sort, "--merge-output-format".into(), o.container.clone()]);
        }
        Mode::Audio => {
            a.extend(["-f".into(), "ba/b".into(), "-x".into(), "--audio-format".into(), o.audio_format.clone()]);
            if !matches!(o.audio_format.as_str(), "flac" | "wav") {
                let q = if o.audio_kbps == 0 { "0".to_string() } else { format!("{}K", o.audio_kbps) };
                a.extend(["--audio-quality".into(), q]);
            }
        }
    }
    if o.metadata {
        a.push("--embed-metadata".into());
    }
    if o.thumbnail && thumbnail_supported(o) {
        a.push("--embed-thumbnail".into());
    }
    a.push("--".into()); // the URL can never be read as an option
    a.push(url.into());
    a
}

#[derive(Clone, Debug, PartialEq)]
pub enum DlEvent {
    Progress { frac: Option<f32>, speed: Option<f64>, eta: Option<f64> },
    Title(String),
    File(PathBuf),
    /// Playlist position, e.g. (2, 10).
    Item(u32, u32),
    /// Post-processing (merging, extracting audio, embedding).
    Processing,
}

fn num(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Pure: interprets one stdout line from yt-dlp run with `build_dl_args`.
pub fn parse_dl_line(line: &str) -> Option<DlEvent> {
    if let Some(rest) = line.strip_prefix("RKPROG ") {
        let f: Vec<&str> = rest.split_whitespace().collect();
        let done = f.first().and_then(|s| num(s));
        let total = f.get(1).and_then(|s| num(s)).filter(|t| *t > 0.0);
        let frac = match (done, total) {
            (Some(d), Some(t)) => Some((d / t).clamp(0.0, 1.0) as f32),
            _ => None,
        };
        return Some(DlEvent::Progress { frac, speed: f.get(2).and_then(|s| num(s)), eta: f.get(3).and_then(|s| num(s)) });
    }
    if let Some(t) = line.strip_prefix("RKTITLE ") {
        return Some(DlEvent::Title(t.trim().to_string()));
    }
    if let Some(p) = line.strip_prefix("RKFILE ") {
        return Some(DlEvent::File(PathBuf::from(p.trim())));
    }
    if let Some(rest) = line.strip_prefix("[download] Downloading item ") {
        let mut it = rest.split(" of ");
        let i = it.next()?.trim().parse().ok()?;
        let n = it.next()?.trim().parse().ok()?;
        return Some(DlEvent::Item(i, n));
    }
    for tag in ["[Merger]", "[ExtractAudio]", "[EmbedThumbnail]", "[Metadata]", "[VideoConvertor]", "[FixupM4a]"] {
        if line.starts_with(tag) {
            return Some(DlEvent::Processing);
        }
    }
    None
}

/// Pure: splits pasted text into web links (deduplicated) and lines that are not links.
pub fn parse_urls(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut ok, mut bad) = (Vec::new(), Vec::new());
    for w in text.split_whitespace() {
        let lower = w.to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            if !ok.iter().any(|u: &String| u == w) {
                ok.push(w.to_string());
            }
        } else {
            bad.push(w.to_string());
        }
    }
    (ok, bad)
}

/// The user's Downloads folder, or the home folder, or the current folder.
pub fn default_download_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    match home {
        Some(h) if h.join("Downloads").is_dir() => h.join("Downloads"),
        Some(h) => h,
        None => PathBuf::from("."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(a: &[String], pair: [&str; 2]) -> bool {
        a.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1])
    }

    #[test]
    fn video_args() {
        let o = DlOpts::default();
        let a = build_dl_args("https://x.test/v", Path::new("/dl"), &o);
        assert!(has(&a, ["-S", "res:1080,ext:mp4:m4a"]));
        assert!(has(&a, ["--merge-output-format", "mp4"]));
        assert!(has(&a, ["-P", "/dl"]));
        assert!(a.contains(&"--no-playlist".to_string()));
        assert!(a.contains(&"--embed-thumbnail".to_string()));
        assert_eq!(&a[a.len() - 2..], ["--", "https://x.test/v"]);
        let best_mkv = DlOpts { height: 0, container: "mkv".into(), ..o.clone() };
        assert!(has(&build_dl_args("u", Path::new("d"), &best_mkv), ["-S", "res"]));
        let webm = DlOpts { container: "webm".into(), ..o };
        assert!(!build_dl_args("u", Path::new("d"), &webm).contains(&"--embed-thumbnail".to_string()));
    }

    #[test]
    fn audio_args() {
        let o = DlOpts { mode: Mode::Audio, audio_kbps: 192, playlist: true, ..DlOpts::default() };
        let a = build_dl_args("u", Path::new("d"), &o);
        assert!(a.contains(&"-x".to_string()));
        assert!(has(&a, ["--audio-format", "mp3"]));
        assert!(has(&a, ["--audio-quality", "192K"]));
        assert!(a.contains(&"--yes-playlist".to_string()));
        assert!(!a.contains(&"--merge-output-format".to_string()));
        let flac = DlOpts { audio_format: "flac".into(), ..o.clone() };
        assert!(!build_dl_args("u", Path::new("d"), &flac).contains(&"--audio-quality".to_string()));
        let wav = DlOpts { audio_format: "wav".into(), ..o };
        assert!(!build_dl_args("u", Path::new("d"), &wav).contains(&"--embed-thumbnail".to_string()));
    }

    #[test]
    fn parses_lines() {
        assert_eq!(
            parse_dl_line("RKPROG 512 1024 2048.5 3"),
            Some(DlEvent::Progress { frac: Some(0.5), speed: Some(2048.5), eta: Some(3.0) })
        );
        assert_eq!(parse_dl_line("RKPROG 512 NA NA NA"), Some(DlEvent::Progress { frac: None, speed: None, eta: None }));
        assert_eq!(parse_dl_line("RKTITLE My song"), Some(DlEvent::Title("My song".into())));
        assert_eq!(parse_dl_line("RKFILE /dl/My song [x].mp3"), Some(DlEvent::File(PathBuf::from("/dl/My song [x].mp3"))));
        assert_eq!(parse_dl_line("[download] Downloading item 2 of 10"), Some(DlEvent::Item(2, 10)));
        assert_eq!(parse_dl_line("[ExtractAudio] Destination: a.mp3"), Some(DlEvent::Processing));
        assert_eq!(parse_dl_line("[youtube] abc: Downloading webpage"), None);
    }

    #[test]
    fn url_parsing() {
        let (ok, bad) = parse_urls("https://a.test/1\n  http://b.test/2 https://a.test/1\nhello");
        assert_eq!(ok, ["https://a.test/1", "http://b.test/2"]);
        assert_eq!(bad, ["hello"]);
        assert_eq!(parse_urls("   ").0.len(), 0);
    }
}
