//! Audio conversion: settings, the ffmpeg argument builder and small pure helpers.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub const FORMATS: [&str; 6] = ["mp3", "wav", "flac", "ogg", "m4a", "opus"];
pub const BITRATES: [u32; 7] = [64, 96, 128, 160, 192, 256, 320];
pub const INPUT_EXTS: [&str; 11] = ["mp3", "wav", "flac", "ogg", "m4a", "opus", "aac", "wma", "mp4", "mkv", "webm"];
const FALLBACK_RATE: u32 = 44_100;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Channels {
    Keep,
    Mono,
    Stereo,
}

/// Conversion settings shared by every file in the queue.
#[derive(Clone, Debug)]
pub struct Opts {
    pub format: &'static str,
    pub bitrate: u32,
    pub speed: f64,
    /// Pitch shift in semitones, independent of speed.
    pub pitch: f64,
    pub gain_db: f64,
    /// EBU R128 loudness normalisation; replaces `gain_db` when on.
    pub normalize: bool,
    pub channels: Channels,
    /// Seconds into the source where output starts / ends.
    pub trim_start: Option<f64>,
    pub trim_end: Option<f64>,
    /// Fade lengths in seconds, measured on the output.
    pub fade_in: f64,
    pub fade_out: f64,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            format: "mp3",
            bitrate: 192,
            speed: 1.0,
            pitch: 0.0,
            gain_db: 0.0,
            normalize: false,
            channels: Channels::Keep,
            trim_start: None,
            trim_end: None,
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }
}

/// What ffprobe told us about a source file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SrcInfo {
    pub duration: Option<f64>,
    pub rate: Option<u32>,
}

pub fn is_lossless(fmt: &str) -> bool {
    matches!(fmt, "wav" | "flac")
}

fn codec(fmt: &str) -> &'static str {
    match fmt {
        "mp3" => "libmp3lame",
        "wav" => "pcm_s16le",
        "flac" => "flac",
        "ogg" => "libvorbis",
        "m4a" => "aac",
        _ => "libopus",
    }
}

/// atempo only accepts 0.5..=2.0 per instance, so larger/smaller speeds are chained.
fn atempo_chain(mut speed: f64) -> Vec<String> {
    let mut v = Vec::new();
    while speed > 2.0 {
        v.push("atempo=2".to_string());
        speed /= 2.0;
    }
    while speed < 0.5 {
        v.push("atempo=0.5".to_string());
        speed /= 0.5;
    }
    v.push(format!("atempo={}", speed));
    v
}

fn pitch_ratio(semitones: f64) -> f64 {
    2f64.powf(semitones / 12.0)
}

pub fn nonzero(x: f64) -> bool {
    x.abs() > 1e-9
}

/// Pure: length of the converted audio in seconds, when the source length is known.
pub fn output_duration(o: &Opts, src: &SrcInfo) -> Option<f64> {
    let end = o.trim_end.or(src.duration)?;
    let start = o.trim_start.unwrap_or(0.0);
    Some((end - start).max(0.0) / o.speed)
}

/// Pure: the full ffmpeg argument list, in order (stdin is closed via -nostdin).
pub fn build_args(input: &str, output: &str, o: &Opts, src: &SrcInfo) -> Result<Vec<String>, String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-y"].iter().map(|s| s.to_string()).collect();
    if let (Some(s), Some(e)) = (o.trim_start, o.trim_end) {
        if e <= s {
            return Err("Trim end must be after trim start.".into());
        }
    }
    if let Some(s) = o.trim_start.filter(|s| *s > 0.0) {
        a.extend(["-ss".into(), format!("{s}")]);
    }
    if let Some(e) = o.trim_end {
        a.extend(["-t".into(), format!("{}", e - o.trim_start.unwrap_or(0.0))]);
    }
    a.extend(["-i".into(), input.into(), "-vn".into()]);

    let rate = src.rate.unwrap_or(FALLBACK_RATE);
    let mut filters = Vec::new();
    let mut tempo = o.speed;
    if nonzero(o.pitch) {
        // Shift pitch by re-labelling the sample rate, resample back, then undo the tempo change.
        let r = pitch_ratio(o.pitch);
        filters.push(format!("asetrate={}", (rate as f64 * r).round() as u64));
        filters.push(format!("aresample={rate}"));
        tempo /= r;
    }
    if nonzero(tempo - 1.0) {
        filters.extend(atempo_chain(tempo));
    }
    if o.normalize {
        filters.push("loudnorm=I=-16:TP=-1.5:LRA=11".into());
    } else if nonzero(o.gain_db) {
        filters.push(format!("volume={}dB", o.gain_db));
    }
    if o.fade_in > 0.0 {
        filters.push(format!("afade=t=in:st=0:d={}", o.fade_in));
    }
    if o.fade_out > 0.0 {
        let total = output_duration(o, src).ok_or("Fade out needs the file length, which ffprobe could not read.")?;
        let st = (total - o.fade_out).max(0.0);
        filters.push(format!("afade=t=out:st={st:.3}:d={}", o.fade_out));
    }
    if !filters.is_empty() {
        a.push("-af".into());
        a.push(filters.join(","));
    }
    match o.channels {
        Channels::Keep => {}
        Channels::Mono => a.extend(["-ac".into(), "1".into()]),
        Channels::Stereo => a.extend(["-ac".into(), "2".into()]),
    }
    // loudnorm resamples to 192 kHz and pitch needs a known rate: pin the output rate.
    if o.normalize || nonzero(o.pitch) {
        let out_rate = if o.format == "opus" { 48_000 } else { rate };
        a.extend(["-ar".into(), out_rate.to_string()]);
    }
    a.extend(["-c:a".into(), codec(o.format).into()]);
    if !is_lossless(o.format) {
        a.extend(["-b:a".into(), format!("{}k", o.bitrate)]);
    }
    a.extend(["-progress".into(), "pipe:1".into(), "-nostats".into()]);
    a.push(output.into());
    Ok(a)
}

/// Pure: hint telling which speed undoes `speed` (1/speed, 3 decimals).
pub fn speed_hint(speed: f64) -> String {
    if (speed - 1.0).abs() < 5e-4 {
        return "Speed normal (1x)".into();
    }
    let inv = 1.0 / speed;
    let dir = if inv > 1.0 { "lebih cepat" } else { "lebih lambat" };
    format!("Untuk kembali normal: ubah speed ke {inv:.3}x ({dir})")
}

/// Pure: describes a pitch shift, e.g. "+2 semitones (higher), tempo unchanged".
pub fn pitch_hint(semi: f64) -> String {
    if !nonzero(semi) {
        return "Original pitch".into();
    }
    let dir = if semi > 0.0 { "higher" } else { "lower" };
    let n = semi.abs();
    let unit = if (n - 1.0).abs() < 1e-9 { "semitone" } else { "semitones" };
    format!("{}{} {unit} ({dir}), tempo unchanged", if semi > 0.0 { "+" } else { "−" }, fmt_num(n))
}

/// Pure: number without trailing zeros, at most 2 decimals.
pub fn fmt_num(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn default_output(input: &Path, fmt: &str) -> PathBuf {
    let mut p = input.with_extension(fmt);
    if p == input {
        let stem = input.file_stem().unwrap_or_default().to_string_lossy();
        p = input.with_file_name(format!("{stem}_out.{fmt}"));
    }
    p
}

/// Output path for `input`, optionally placed in another folder.
pub fn output_for(input: &Path, fmt: &str, dir: Option<&Path>) -> PathBuf {
    match dir {
        None => default_output(input, fmt),
        Some(d) => {
            let moved = d.join(input.file_name().unwrap_or_default());
            let p = moved.with_extension(fmt);
            if p == input {
                default_output(input, fmt)
            } else {
                p
            }
        }
    }
}

/// Pure: parses "90", "1:30", "01:02:03.5" into seconds. Empty ➡ None.
pub fn parse_time(s: &str) -> Result<Option<f64>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let bad = || format!("\"{s}\" is not a time. Use seconds, m:ss or h:mm:ss.");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 {
        return Err(bad());
    }
    let mut total = 0.0;
    for p in parts {
        let v: f64 = p.trim().parse().map_err(|_| bad())?;
        if v < 0.0 || !v.is_finite() {
            return Err(bad());
        }
        total = total * 60.0 + v;
    }
    Ok(Some(total))
}

/// Pure: seconds as m:ss or h:mm:ss.
pub fn fmt_time(secs: f64) -> String {
    let t = secs.max(0.0).round() as u64;
    let (h, m, s) = (t / 3600, (t % 3600) / 60, t % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Pure: reads the output position (seconds) from one ffmpeg `-progress` line.
pub fn parse_progress_line(line: &str) -> Option<f64> {
    let v = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms="))?;
    v.trim().parse::<f64>().ok().map(|us| us / 1_000_000.0)
}

/// Pure: human readable file size, e.g. 3.4 MB.
pub fn human_size(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", units[i])
    }
}

/// Pure: short label for a speed value, e.g. 1.25×.
pub fn speed_label(speed: f64) -> String {
    format!("{}×", fmt_num(speed))
}

/// Pure: parses ffprobe's `default=nw=1` output.
pub fn parse_probe(out: &str) -> SrcInfo {
    let mut info = SrcInfo::default();
    for line in out.lines() {
        if let Some(v) = line.strip_prefix("sample_rate=") {
            info.rate = info.rate.or(v.trim().parse().ok());
        } else if let Some(v) = line.strip_prefix("duration=") {
            info.duration = info.duration.or(v.trim().parse().ok().filter(|d: &f64| *d > 0.0));
        }
    }
    info
}

pub fn probe(path: &Path) -> SrcInfo {
    let out = crate::proc::quiet_command("ffprobe")
        .args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=sample_rate:format=duration", "-of", "default=nw=1"])
        .arg(path)
        .stdin(Stdio::null())
        .output();
    match out {
        Ok(o) => parse_probe(&String::from_utf8_lossy(&o.stdout)),
        Err(_) => SrcInfo::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(format: &'static str) -> Opts {
        Opts { format, bitrate: 128, ..Opts::default() }
    }
    fn args(x: &Opts) -> Vec<String> {
        build_args("i", "o", x, &SrcInfo { duration: Some(100.0), rate: Some(44_100) }).unwrap()
    }
    fn has(a: &[String], pair: [&str; 2]) -> bool {
        a.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1])
    }
    fn af(a: &[String]) -> String {
        a.windows(2).find(|w| w[0] == "-af").map(|w| w[1].clone()).unwrap_or_default()
    }

    #[test]
    fn codecs_per_format() {
        for (f, c) in [("mp3", "libmp3lame"), ("wav", "pcm_s16le"), ("flac", "flac"), ("ogg", "libvorbis"), ("m4a", "aac"), ("opus", "libopus")] {
            assert!(has(&args(&o(f)), ["-c:a", c]), "{f}");
        }
    }

    #[test]
    fn bitrate_omitted_for_lossless() {
        assert!(!args(&o("wav")).contains(&"-b:a".to_string()));
        assert!(!args(&o("flac")).contains(&"-b:a".to_string()));
        assert!(has(&args(&o("mp3")), ["-b:a", "128k"]));
    }

    #[test]
    fn atempo_chaining() {
        assert_eq!(atempo_chain(1.5), ["atempo=1.5"]);
        assert_eq!(atempo_chain(4.0), ["atempo=2", "atempo=2"]);
        assert_eq!(atempo_chain(3.0), ["atempo=2", "atempo=1.5"]);
        assert_eq!(atempo_chain(0.25), ["atempo=0.5", "atempo=0.5"]);
        let mut x = o("mp3");
        x.speed = 4.0;
        assert!(has(&args(&x), ["-af", "atempo=2,atempo=2"]));
        x.speed = 0.25;
        assert!(has(&args(&x), ["-af", "atempo=0.5,atempo=0.5"]));
    }

    #[test]
    fn volume_and_no_filter_by_default() {
        assert!(!args(&o("mp3")).contains(&"-af".to_string()));
        let mut x = o("mp3");
        x.gain_db = -6.5;
        x.speed = 0.5;
        assert!(has(&args(&x), ["-af", "atempo=0.5,volume=-6.5dB"]));
    }

    #[test]
    fn channels() {
        assert!(!args(&o("mp3")).contains(&"-ac".to_string()));
        let mut x = o("mp3");
        x.channels = Channels::Mono;
        assert!(has(&args(&x), ["-ac", "1"]));
        x.channels = Channels::Stereo;
        assert!(has(&args(&x), ["-ac", "2"]));
    }

    #[test]
    fn arg_order_and_progress() {
        let a = args(&o("mp3"));
        assert_eq!(&a[..6], ["-hide_banner", "-nostdin", "-y", "-i", "i", "-vn"]);
        assert!(has(&a, ["-progress", "pipe:1"]));
        assert_eq!(a.last().unwrap(), "o");
    }

    #[test]
    fn trim_goes_before_input() {
        let mut x = o("mp3");
        x.trim_start = Some(10.0);
        x.trim_end = Some(40.0);
        let a = args(&x);
        let i = a.iter().position(|s| s == "-i").unwrap();
        assert!(has(&a[..i], ["-ss", "10"]));
        assert!(has(&a[..i], ["-t", "30"]));
        x.trim_start = Some(50.0);
        assert!(build_args("i", "o", &x, &SrcInfo::default()).is_err());
        let mut y = o("mp3");
        y.trim_end = Some(20.0);
        let a = args(&y);
        assert!(!a.contains(&"-ss".to_string()));
        assert!(has(&a, ["-t", "20"]));
    }

    #[test]
    fn pitch_keeps_tempo() {
        let mut x = o("mp3");
        x.pitch = 12.0;
        let a = args(&x);
        assert_eq!(af(&a), "asetrate=88200,aresample=44100,atempo=0.5");
        assert!(has(&a, ["-ar", "44100"]));
        x.speed = 2.0; // speed and pitch combine into one tempo
        assert_eq!(af(&args(&x)), "asetrate=88200,aresample=44100");
        x.pitch = -12.0;
        x.speed = 1.0;
        assert_eq!(af(&args(&x)), "asetrate=22050,aresample=44100,atempo=2");
        x.format = "opus";
        assert!(has(&args(&x), ["-ar", "48000"]));
    }

    #[test]
    fn normalize_replaces_gain() {
        let mut x = o("mp3");
        x.gain_db = 5.0;
        x.normalize = true;
        let a = args(&x);
        assert_eq!(af(&a), "loudnorm=I=-16:TP=-1.5:LRA=11");
        assert!(has(&a, ["-ar", "44100"]));
    }

    #[test]
    fn fades() {
        let mut x = o("mp3");
        x.fade_in = 2.0;
        x.fade_out = 3.0;
        assert_eq!(af(&args(&x)), "afade=t=in:st=0:d=2,afade=t=out:st=97.000:d=3");
        // fade-out uses the output length: trimmed and sped up
        x.trim_start = Some(10.0);
        x.trim_end = Some(70.0);
        x.speed = 2.0;
        assert_eq!(af(&args(&x)), "atempo=2,afade=t=in:st=0:d=2,afade=t=out:st=27.000:d=3");
        // unknown length ➡ error rather than a wrong fade
        let mut y = o("mp3");
        y.fade_out = 1.0;
        assert!(build_args("i", "o", &y, &SrcInfo::default()).is_err());
    }

    #[test]
    fn output_paths() {
        assert_eq!(default_output(Path::new("a/b.mp3"), "wav"), PathBuf::from("a/b.wav"));
        assert_eq!(default_output(Path::new("a/b.mp3"), "mp3"), PathBuf::from("a/b_out.mp3"));
        assert_eq!(output_for(Path::new("a/b.mp3"), "wav", Some(Path::new("c"))), PathBuf::from("c/b.wav"));
        assert_eq!(output_for(Path::new("a/b.mp3"), "mp3", Some(Path::new("c"))), PathBuf::from("c/b.mp3"));
        assert_eq!(output_for(Path::new("a/b.mp3"), "mp3", Some(Path::new("a"))), PathBuf::from("a/b_out.mp3"));
        assert_eq!(output_for(Path::new("a/b.mp3"), "mp3", None), PathBuf::from("a/b_out.mp3"));
    }

    #[test]
    fn time_parsing() {
        assert_eq!(parse_time(""), Ok(None));
        assert_eq!(parse_time("90"), Ok(Some(90.0)));
        assert_eq!(parse_time("1:30"), Ok(Some(90.0)));
        assert_eq!(parse_time("1:02:03.5"), Ok(Some(3723.5)));
        assert!(parse_time("abc").is_err());
        assert!(parse_time("1:2:3:4").is_err());
        assert_eq!(fmt_time(3723.4), "1:02:03");
        assert_eq!(fmt_time(65.0), "1:05");
    }

    #[test]
    fn progress_and_probe_parsing() {
        assert_eq!(parse_progress_line("out_time_us=1500000"), Some(1.5));
        assert_eq!(parse_progress_line("out_time_us=N/A"), None);
        assert_eq!(parse_progress_line("speed=2x"), None);
        assert_eq!(parse_probe("sample_rate=48000\nduration=12.5\n"), SrcInfo { duration: Some(12.5), rate: Some(48000) });
        assert_eq!(parse_probe("duration=N/A\n"), SrcInfo::default());
    }

    #[test]
    fn speed_hint_inverse() {
        assert_eq!(speed_hint(1.0), "Speed normal (1x)");
        assert_eq!(speed_hint(1.5), "Untuk kembali normal: ubah speed ke 0.667x (lebih lambat)");
        assert_eq!(speed_hint(0.5), "Untuk kembali normal: ubah speed ke 2.000x (lebih cepat)");
        assert_eq!(speed_hint(4.0), "Untuk kembali normal: ubah speed ke 0.250x (lebih lambat)");
    }

    #[test]
    fn labels() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2.0 KB");
        assert_eq!(human_size(3_565_158), "3.4 MB");
        assert_eq!(speed_label(1.0), "1×");
        assert_eq!(speed_label(1.25), "1.25×");
        assert_eq!(pitch_hint(0.0), "Original pitch");
        assert_eq!(pitch_hint(2.0), "+2 semitones (higher), tempo unchanged");
        assert_eq!(pitch_hint(-1.0), "−1 semitone (lower), tempo unchanged");
    }
}

/// Runs the real ffmpeg when it is installed; skipped otherwise.
#[cfg(test)]
mod ffmpeg_tests {
    use super::*;
    use crate::proc::{tool_version, Runner};

    #[test]
    fn real_conversion_with_every_option() {
        if tool_version("ffmpeg", "-version").is_none() {
            eprintln!("ffmpeg not installed, skipping");
            return;
        }
        let dir = std::env::temp_dir().join(format!("rokit_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("tone.wav");
        let gen: Vec<String> = ["-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=10:sample_rate=44100", src.to_str().unwrap()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        Runner::default().run("ffmpeg", &gen, |_| {}).unwrap();
        let info = probe(&src);
        assert_eq!(info.rate, Some(44100));
        assert!((info.duration.unwrap() - 10.0).abs() < 0.1);

        for fmt in ["mp3", "opus", "flac"] {
            let o = Opts {
                format: fmt,
                speed: 2.0,
                pitch: 3.0,
                normalize: true,
                channels: Channels::Stereo,
                trim_start: Some(1.0),
                trim_end: Some(9.0),
                fade_in: 0.5,
                fade_out: 1.0,
                ..Opts::default()
            };
            let out = output_for(&src, fmt, None);
            let args = build_args(src.to_str().unwrap(), out.to_str().unwrap(), &o, &info).unwrap();
            let mut last = 0.0;
            Runner::default()
                .run("ffmpeg", &args, |l| {
                    if let Some(t) = parse_progress_line(l) {
                        last = t;
                    }
                })
                .unwrap_or_else(|e| panic!("{fmt}: {e}"));
            let got = probe(&out);
            // 8 s trimmed, played at 2× ➡ 4 s
            assert!((got.duration.unwrap() - 4.0).abs() < 0.15, "{fmt}: {:?}", got.duration);
            assert!(last > 3.0, "{fmt}: progress reached {last}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
