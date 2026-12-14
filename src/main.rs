#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod convert;
mod download;
mod proc;
mod roblox;
mod theme;

use convert::*;
use download::{DlEvent, DlOpts, Mode};
use eframe::egui::{self, Margin, RichText, Rounding, Stroke};
use proc::{Runner, CANCELLED, NOT_FOUND};
use roblox::{Auth, AvatarKind};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use theme::{caption, card, chip, ghost_button, pill, primary_button, progress_bar, segmented, surface, toggle, Palette, Style};

const SPEED_PRESETS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
const PITCH_PRESETS: [f64; 5] = [-12.0, -2.0, 0.0, 2.0, 12.0];
const FFMPEG_MISSING: &str =
    "ffmpeg was not found on PATH. Install it (Windows: `winget install Gyan.FFmpeg`; macOS: `brew install ffmpeg`; Linux: your package manager), then restart this app.";

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Tab {
    Convert,
    Download,
    Roblox,
}

// ---------- job types ----------

#[derive(Clone, Debug, PartialEq)]
enum JobState {
    Pending,
    Working(f32),
    Done,
    Failed(String),
    Cancelled,
}

struct Job {
    input: PathBuf,
    size: Option<u64>,
    info: Option<SrcInfo>,
    output: Option<PathBuf>,
    state: JobState,
}

#[derive(Clone, Debug, PartialEq)]
struct DlProgress {
    frac: Option<f32>,
    speed: Option<f64>,
    eta: Option<f64>,
    item: Option<(u32, u32)>,
    processing: bool,
}

struct DlJob {
    url: String,
    title: Option<String>,
    files: Vec<PathBuf>,
    progress: Option<DlProgress>,
    state: JobState,
}

struct RbxJob {
    id: u64,
    name: Option<String>,
    type_id: Option<u32>,
    creator: Option<String>,
    files: Vec<PathBuf>,
    note: Option<String>,
    state: JobState,
}

enum Msg {
    FfmpegCheck(bool),
    YtdlpCheck(Option<String>),
    Probed(PathBuf, SrcInfo),
    Progress(usize, f32),
    JobDone(usize, Result<(), String>),
    AllDone,
    Dl(usize, DlEvent),
    DlStart(usize),
    DlDone(usize, Result<(), String>),
    DlAllDone,
    RbxMeta(usize, Option<String>, Option<u32>, Option<String>),
    RbxProgress(usize, f32),
    RbxDone(usize, Result<(Vec<PathBuf>, Option<String>), String>),
    RbxAllDone,
    RbxWhoami(Result<String, String>),
    AvatarDone(Result<Vec<PathBuf>, String>),
}

/// Settings remembered between launches.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    tab: Tab,
    style: Style,
    dark: bool,
    format: String,
    bitrate: u32,
    speed: f64,
    pitch: f64,
    gain_db: f64,
    normalize: bool,
    channels: Channels,
    fade_in: f64,
    fade_out: f64,
    output_dir: Option<PathBuf>,
    dl: DlOpts,
    dl_dir: Option<PathBuf>,
    rbx_dir: Option<PathBuf>,
    rbx_obj: bool,
    avatar_size: u32,
}

impl Default for Saved {
    fn default() -> Self {
        let o = Opts::default();
        Self {
            tab: Tab::Convert,
            style: Style::Rokit,
            dark: true,
            format: o.format.into(),
            bitrate: o.bitrate,
            speed: o.speed,
            pitch: o.pitch,
            gain_db: o.gain_db,
            normalize: o.normalize,
            channels: o.channels,
            fade_in: o.fade_in,
            fade_out: o.fade_out,
            output_dir: None,
            dl: DlOpts::default(),
            dl_dir: None,
            rbx_dir: None,
            rbx_obj: true,
            avatar_size: 420,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum LoginMode {
    ApiKey,
    Cookie,
}

struct App {
    tab: Tab,
    style: Style,
    dark: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ffmpeg_ok: Option<bool>,
    ytdlp: Option<Option<String>>,
    // convert
    jobs: Vec<Job>,
    opts: Opts,
    trim_start: String,
    trim_end: String,
    output_dir: Option<PathBuf>,
    working: bool,
    summary: Option<String>,
    error: String,
    runner: Runner,
    // download
    dl_text: String,
    dl: DlOpts,
    dl_dir: PathBuf,
    dl_jobs: Vec<DlJob>,
    dl_working: bool,
    dl_runner: Runner,
    dl_error: String,
    // roblox
    rbx_auth: Option<Auth>,
    rbx_account: Option<Result<String, String>>,
    login_mode: LoginMode,
    secret_input: String,
    rbx_ids: String,
    rbx_version: String,
    rbx_obj: bool,
    rbx_dir: PathBuf,
    rbx_jobs: Vec<RbxJob>,
    rbx_working: bool,
    rbx_runner: Runner,
    rbx_users: String,
    avatar_kind: AvatarKind,
    avatar_size: u32,
    avatar_busy: bool,
    avatar_result: Option<Result<Vec<PathBuf>, String>>,
    rbx_error: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let saved: Saved = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default();
        let ctx = cc.egui_ctx.clone();
        theme::apply_style(&ctx, &Palette::new(saved.style, saved.dark), saved.dark);
        let (tx, rx) = channel();
        // Check tools in the background so the window opens immediately.
        let (t, c) = (tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let ok = proc::tool_version("ffmpeg", "-version").is_some();
            let _ = t.send(Msg::FfmpegCheck(ok));
            let _ = t.send(Msg::YtdlpCheck(proc::tool_version("yt-dlp", "--version")));
            c.request_repaint();
        });
        let rbx_auth = roblox::load_auth();
        if let Some(a) = rbx_auth.clone() {
            let (t, c) = (tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = t.send(Msg::RbxWhoami(roblox::whoami(&a)));
                c.request_repaint();
            });
        }
        let format = FORMATS.iter().copied().find(|f| *f == saved.format).unwrap_or("mp3");
        let bitrate = if BITRATES.contains(&saved.bitrate) { saved.bitrate } else { 192 };
        let dir_or = |d: Option<PathBuf>| d.filter(|d| d.is_dir()).unwrap_or_else(download::default_download_dir);
        Self {
            tab: saved.tab,
            style: saved.style,
            dark: saved.dark,
            tx,
            rx,
            ffmpeg_ok: None,
            ytdlp: None,
            jobs: Vec::new(),
            opts: Opts {
                format,
                bitrate,
                speed: saved.speed.clamp(0.25, 4.0),
                pitch: saved.pitch.clamp(-12.0, 12.0),
                gain_db: saved.gain_db.clamp(-20.0, 20.0),
                normalize: saved.normalize,
                channels: saved.channels,
                trim_start: None,
                trim_end: None,
                fade_in: saved.fade_in.clamp(0.0, 10.0),
                fade_out: saved.fade_out.clamp(0.0, 10.0),
            },
            trim_start: String::new(),
            trim_end: String::new(),
            output_dir: saved.output_dir.filter(|d| d.is_dir()),
            working: false,
            summary: None,
            error: String::new(),
            runner: Runner::default(),
            dl_text: String::new(),
            dl: saved.dl,
            dl_dir: dir_or(saved.dl_dir),
            dl_jobs: Vec::new(),
            dl_working: false,
            dl_runner: Runner::default(),
            dl_error: String::new(),
            rbx_account: None,
            rbx_auth,
            login_mode: LoginMode::ApiKey,
            secret_input: String::new(),
            rbx_ids: String::new(),
            rbx_version: String::new(),
            rbx_obj: saved.rbx_obj,
            rbx_dir: dir_or(saved.rbx_dir),
            rbx_jobs: Vec::new(),
            rbx_working: false,
            rbx_runner: Runner::default(),
            rbx_users: String::new(),
            avatar_kind: AvatarKind::Full,
            avatar_size: if [150, 420, 720].contains(&saved.avatar_size) { saved.avatar_size } else { 420 },
            avatar_busy: false,
            avatar_result: None,
            rbx_error: String::new(),
        }
    }

    fn send(tx: &Sender<Msg>, ctx: &egui::Context, m: Msg) {
        let _ = tx.send(m);
        ctx.request_repaint();
    }

    // ---------- convert ----------

    fn add_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let mut new = Vec::new();
        for p in paths {
            if p.is_file() && !self.jobs.iter().any(|j| j.input == p) {
                let size = std::fs::metadata(&p).ok().map(|m| m.len());
                self.jobs.push(Job { input: p.clone(), size, info: None, output: None, state: JobState::Pending });
                new.push(p);
            }
        }
        if new.is_empty() {
            return;
        }
        self.summary = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            for p in new {
                let info = probe(&p);
                Self::send(&tx, &ctx, Msg::Probed(p, info));
            }
        });
    }

    fn convertible(&self) -> usize {
        self.jobs.iter().filter(|j| j.state != JobState::Done).count()
    }

    fn convert(&mut self, ctx: &egui::Context) {
        self.error.clear();
        self.summary = None;
        let start = match parse_time(&self.trim_start) {
            Ok(v) => v,
            Err(e) => return self.error = format!("Trim start: {e}"),
        };
        let end = match parse_time(&self.trim_end) {
            Ok(v) => v,
            Err(e) => return self.error = format!("Trim end: {e}"),
        };
        self.opts.trim_start = start;
        self.opts.trim_end = end;

        let mut batch = Vec::new();
        for (i, j) in self.jobs.iter_mut().enumerate() {
            if j.state == JobState::Done {
                continue;
            }
            let out = output_for(&j.input, self.opts.format, self.output_dir.as_deref());
            let info = j.info.unwrap_or_default();
            match build_args(&j.input.to_string_lossy(), &out.to_string_lossy(), &self.opts, &info) {
                Ok(args) => {
                    j.state = JobState::Pending;
                    j.output = Some(out.clone());
                    batch.push((i, args, output_duration(&self.opts, &info), out));
                }
                Err(e) => {
                    self.error = e.clone();
                    j.state = JobState::Failed(e);
                }
            }
        }
        if batch.is_empty() {
            return;
        }
        self.working = true;
        self.runner.reset();
        let (tx, ctx, runner) = (self.tx.clone(), ctx.clone(), self.runner.clone());
        std::thread::spawn(move || {
            for (i, args, expected, out) in batch {
                if runner.cancelled() {
                    break;
                }
                Self::send(&tx, &ctx, Msg::Progress(i, 0.0));
                let r = runner.run("ffmpeg", &args, |line| {
                    if let (Some(t), Some(total)) = (parse_progress_line(line), expected) {
                        if total > 0.0 {
                            Self::send(&tx, &ctx, Msg::Progress(i, (t / total).clamp(0.0, 1.0) as f32));
                        }
                    }
                });
                let r = r.map_err(|e| if e == NOT_FOUND { FFMPEG_MISSING.to_string() } else { e });
                if matches!(&r, Err(e) if e == CANCELLED) {
                    let _ = std::fs::remove_file(&out); // partial file
                }
                Self::send(&tx, &ctx, Msg::JobDone(i, r));
            }
            Self::send(&tx, &ctx, Msg::AllDone);
        });
    }

    // ---------- download ----------

    fn start_downloads(&mut self, ctx: &egui::Context) {
        self.dl_error.clear();
        let (urls, bad) = download::parse_urls(&self.dl_text);
        if urls.is_empty() {
            self.dl_error = "Paste at least one link that starts with https://".into();
            return;
        }
        if !bad.is_empty() {
            self.dl_error = format!("Skipped {} line(s) that are not links: {}", bad.len(), bad.join(" "));
        }
        let first = self.dl_jobs.len();
        for u in urls {
            self.dl_jobs.push(DlJob { url: u, title: None, files: Vec::new(), progress: None, state: JobState::Pending });
        }
        self.dl_text.clear();
        let batch: Vec<(usize, Vec<String>)> = self.dl_jobs[first..]
            .iter()
            .enumerate()
            .map(|(k, j)| {
                let mut args = download::build_dl_args(&j.url, &self.dl_dir, &self.dl);
                // Let yt-dlp merge and convert with the ffmpeg that ships with rokit.
                if let Some(dir) = proc::bundled_ffmpeg_dir() {
                    args.splice(0..0, ["--ffmpeg-location".to_string(), dir.to_string_lossy().into_owned()]);
                }
                (first + k, args)
            })
            .collect();
        self.dl_working = true;
        self.dl_runner.reset();
        let (tx, ctx, runner) = (self.tx.clone(), ctx.clone(), self.dl_runner.clone());
        std::thread::spawn(move || {
            for (i, args) in batch {
                if runner.cancelled() {
                    break;
                }
                Self::send(&tx, &ctx, Msg::DlStart(i));
                let r = runner.run("yt-dlp", &args, |line| {
                    if let Some(ev) = download::parse_dl_line(line) {
                        Self::send(&tx, &ctx, Msg::Dl(i, ev));
                    }
                });
                let r = r.map_err(|e| if e == NOT_FOUND { download::INSTALL_MSG.to_string() } else { e });
                Self::send(&tx, &ctx, Msg::DlDone(i, r));
            }
            Self::send(&tx, &ctx, Msg::DlAllDone);
        });
    }

    // ---------- roblox ----------

    fn rbx_sign_in(&mut self, ctx: &egui::Context) {
        let secret = match self.login_mode {
            LoginMode::ApiKey => self.secret_input.trim().to_string(),
            LoginMode::Cookie => roblox::clean_cookie(&self.secret_input),
        };
        self.secret_input.clear();
        if secret.is_empty() {
            self.rbx_error = "Paste the key or cookie first.".into();
            return;
        }
        let auth = match self.login_mode {
            LoginMode::ApiKey => Auth::ApiKey(secret),
            LoginMode::Cookie => Auth::Cookie(secret),
        };
        if let Err(e) = roblox::save_auth(&auth) {
            // Keep it for this session only.
            self.rbx_error = format!("{e} It will be used until you close rokit.");
        } else {
            self.rbx_error.clear();
        }
        self.rbx_account = None;
        self.rbx_auth = Some(auth.clone());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || Self::send(&tx, &ctx, Msg::RbxWhoami(roblox::whoami(&auth))));
    }

    fn rbx_download(&mut self, ctx: &egui::Context) {
        self.rbx_error.clear();
        let Some(auth) = self.rbx_auth.clone() else {
            self.rbx_error = "Sign in first: Roblox only gives asset files to signed-in requests.".into();
            return;
        };
        let ids = roblox::parse_asset_ids(&self.rbx_ids);
        if ids.is_empty() {
            self.rbx_error = "Enter an asset ID or a Roblox asset link.".into();
            return;
        }
        let version = match self.rbx_version.trim() {
            "" => None,
            v => match v.parse::<u32>() {
                Ok(n) if n > 0 => Some(n),
                _ => {
                    self.rbx_error = "Version must be a whole number, or empty for the latest.".into();
                    return;
                }
            },
        };
        let first = self.rbx_jobs.len();
        for id in &ids {
            self.rbx_jobs.push(RbxJob { id: *id, name: None, type_id: None, creator: None, files: Vec::new(), note: None, state: JobState::Pending });
        }
        self.rbx_ids.clear();
        self.rbx_working = true;
        self.rbx_runner.reset();
        let (tx, ctx, runner, dir, obj) = (self.tx.clone(), ctx.clone(), self.rbx_runner.clone(), self.rbx_dir.clone(), self.rbx_obj);
        std::thread::spawn(move || {
            for (k, id) in ids.into_iter().enumerate() {
                let i = first + k;
                if runner.cancelled() {
                    Self::send(&tx, &ctx, Msg::RbxDone(i, Err(CANCELLED.into())));
                    continue;
                }
                Self::send(&tx, &ctx, Msg::RbxProgress(i, 0.0));
                let meta = roblox::asset_meta(id);
                Self::send(&tx, &ctx, Msg::RbxMeta(i, meta.name.clone(), meta.type_id, meta.creator.clone()));
                let r = roblox::fetch_asset(id, version, &auth, |f| Self::send(&tx, &ctx, Msg::RbxProgress(i, f))).and_then(|(bytes, t)| {
                    let type_id = t.or(meta.type_id);
                    let ext = roblox::sniff_ext(&bytes, type_id);
                    let base = format!(
                        "{} [{id}]{}",
                        roblox::safe_name(meta.name.as_deref().unwrap_or("asset")),
                        version.map(|v| format!(" v{v}")).unwrap_or_default()
                    );
                    let path = dir.join(format!("{base}.{ext}"));
                    std::fs::write(&path, &bytes).map_err(|e| format!("Could not save {}: {e}", path.display()))?;
                    let mut files = vec![path];
                    let mut note = None;
                    if ext == "mesh" && obj {
                        match roblox::parse_mesh(&bytes) {
                            Ok(m) => {
                                let p = dir.join(format!("{base}.obj"));
                                std::fs::write(&p, roblox::mesh_to_obj(&m, &base)).map_err(|e| format!("Could not save OBJ: {e}"))?;
                                files.push(p);
                            }
                            Err(e) => note = Some(e),
                        }
                    }
                    Ok((files, note))
                });
                Self::send(&tx, &ctx, Msg::RbxDone(i, r));
            }
            Self::send(&tx, &ctx, Msg::RbxAllDone);
        });
    }

    fn rbx_avatars(&mut self, ctx: &egui::Context) {
        let (ids, names) = roblox::parse_users(&self.rbx_users);
        if ids.is_empty() && names.is_empty() {
            self.avatar_result = Some(Err("Enter a user ID, username or profile link.".into()));
            return;
        }
        self.avatar_busy = true;
        self.avatar_result = None;
        let (tx, ctx, dir, kind, size) = (self.tx.clone(), ctx.clone(), self.rbx_dir.clone(), self.avatar_kind, self.avatar_size);
        std::thread::spawn(move || {
            let r = (|| {
                let mut users: Vec<(u64, String)> = ids.iter().map(|i| (*i, i.to_string())).collect();
                let found = roblox::lookup_usernames(&names)?;
                for n in &names {
                    if !found.iter().any(|(_, f)| f.eq_ignore_ascii_case(n)) {
                        return Err(format!("No Roblox user named {n}."));
                    }
                }
                users.extend(found);
                let mut files = Vec::new();
                for (id, name) in users {
                    let png = roblox::fetch_avatar(id, kind, size)?;
                    let s = size.min(kind.max_size());
                    let p = dir.join(format!("{}_{}_{s}.png", roblox::safe_name(&name), kind.label()));
                    std::fs::write(&p, png).map_err(|e| format!("Could not save {}: {e}", p.display()))?;
                    files.push(p);
                }
                Ok(files)
            })();
            Self::send(&tx, &ctx, Msg::AvatarDone(r));
        });
    }

    // ---------- messages ----------

    fn handle_messages(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::FfmpegCheck(ok) => {
                    self.ffmpeg_ok = Some(ok);
                    if !ok {
                        self.error = FFMPEG_MISSING.into();
                    }
                }
                Msg::YtdlpCheck(v) => self.ytdlp = Some(v),
                Msg::Probed(p, info) => {
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.input == p) {
                        j.info = Some(info);
                    }
                }
                Msg::Progress(i, f) => {
                    if let Some(j) = self.jobs.get_mut(i) {
                        j.state = JobState::Working(f);
                    }
                }
                Msg::JobDone(i, r) => {
                    if let Some(j) = self.jobs.get_mut(i) {
                        j.state = match r {
                            Ok(()) => JobState::Done,
                            Err(e) if e == CANCELLED => JobState::Cancelled,
                            Err(e) => {
                                self.error = format!("{}:\n{e}", j.input.file_name().unwrap_or_default().to_string_lossy());
                                JobState::Failed(e)
                            }
                        };
                    }
                }
                Msg::AllDone => {
                    self.working = false;
                    let cancelled = self.runner.cancelled();
                    for j in &mut self.jobs {
                        if matches!(j.state, JobState::Working(_)) || (cancelled && j.state == JobState::Pending && j.output.is_some()) {
                            j.state = JobState::Cancelled;
                        }
                    }
                    let done = self.jobs.iter().filter(|j| j.state == JobState::Done).count();
                    let failed = self.jobs.iter().filter(|j| matches!(j.state, JobState::Failed(_))).count();
                    self.summary = Some(match failed {
                        0 => format!("{done} of {} files converted.", self.jobs.len()),
                        f => format!("{done} converted, {f} failed."),
                    });
                }
                Msg::DlStart(i) => {
                    if let Some(j) = self.dl_jobs.get_mut(i) {
                        j.state = JobState::Working(0.0);
                    }
                }
                Msg::Dl(i, ev) => {
                    if let Some(j) = self.dl_jobs.get_mut(i) {
                        let p = j.progress.get_or_insert(DlProgress { frac: None, speed: None, eta: None, item: None, processing: false });
                        match ev {
                            DlEvent::Progress { frac, speed, eta } => {
                                p.frac = frac;
                                p.speed = speed;
                                p.eta = eta;
                                p.processing = false;
                                j.state = JobState::Working(frac.unwrap_or(0.0));
                            }
                            DlEvent::Title(t) => j.title = Some(t),
                            DlEvent::File(f) => j.files.push(f),
                            DlEvent::Item(a, b) => p.item = Some((a, b)),
                            DlEvent::Processing => p.processing = true,
                        }
                    }
                }
                Msg::DlDone(i, r) => {
                    if let Some(j) = self.dl_jobs.get_mut(i) {
                        j.state = match r {
                            Ok(()) => JobState::Done,
                            Err(e) if e == CANCELLED => JobState::Cancelled,
                            Err(e) => {
                                self.dl_error = e.lines().filter(|l| l.contains("ERROR")).last().unwrap_or(e.lines().last().unwrap_or("")).to_string();
                                if self.dl_error.is_empty() {
                                    self.dl_error = e.clone();
                                }
                                JobState::Failed(e)
                            }
                        };
                    }
                }
                Msg::DlAllDone => {
                    self.dl_working = false;
                    for j in &mut self.dl_jobs {
                        if matches!(j.state, JobState::Working(_) | JobState::Pending) {
                            j.state = JobState::Cancelled;
                        }
                    }
                }
                Msg::RbxMeta(i, name, t, creator) => {
                    if let Some(j) = self.rbx_jobs.get_mut(i) {
                        j.name = name;
                        j.type_id = t;
                        j.creator = creator;
                    }
                }
                Msg::RbxProgress(i, f) => {
                    if let Some(j) = self.rbx_jobs.get_mut(i) {
                        j.state = JobState::Working(f);
                    }
                }
                Msg::RbxDone(i, r) => {
                    if let Some(j) = self.rbx_jobs.get_mut(i) {
                        j.state = match r {
                            Ok((files, note)) => {
                                j.files = files;
                                j.note = note;
                                JobState::Done
                            }
                            Err(e) if e == CANCELLED => JobState::Cancelled,
                            Err(e) => {
                                self.rbx_error = format!("Asset {}: {e}", j.id);
                                JobState::Failed(e)
                            }
                        };
                    }
                }
                Msg::RbxAllDone => self.rbx_working = false,
                Msg::RbxWhoami(r) => self.rbx_account = Some(r),
                Msg::AvatarDone(r) => {
                    self.avatar_busy = false;
                    self.avatar_result = Some(r);
                }
            }
        }
    }

    // ---------- shared UI ----------

    fn set_theme(&mut self, ctx: &egui::Context, style: Style, dark: bool) {
        self.style = style;
        self.dark = dark;
        theme::apply_style(ctx, &Palette::new(style, dark), dark);
    }

    fn header(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, Rounding::same(p.card_round.min(12.0)), p.accent);
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "🎵", egui::FontId::proportional(19.0), p.on_accent);
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("Rokit").size(20.0).strong().color(p.text));
                ui.label(RichText::new("Convert · Download · Roblox assets").size(12.0).color(p.muted));
            });
            ui.add_space(18.0);
            ui.allocate_ui(egui::vec2(360.0, 36.0), |ui| {
                segmented(ui, p, &mut self.tab, &[(Tab::Convert, "🎶  Convert"), (Tab::Download, "⬇  Download"), (Tab::Roblox, "📦  Roblox")]);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ctx = ui.ctx().clone();
                let resp = ghost_button(ui, p, "🎨  Theme");
                let popup = ui.make_persistent_id("theme_popup");
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(popup));
                }
                egui::popup_below_widget(ui, popup, &resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                    ui.set_min_width(250.0);
                    ui.label(RichText::new("Style").size(12.0).color(p.muted));
                    for s in Style::ALL {
                        let selected = self.style == s;
                        let r = ui.add(egui::SelectableLabel::new(
                            selected,
                            RichText::new(format!("{}\n", s.name())).strong().append_blurb(s.blurb(), p),
                        ));
                        if r.clicked() && !selected {
                            self.set_theme(&ctx, s, self.dark);
                        }
                    }
                    ui.separator();
                    ui.label(RichText::new("Mode").size(12.0).color(p.muted));
                    let mut dark = self.dark;
                    if segmented(ui, p, &mut dark, &[(false, "☀  Light"), (true, "🌙  Dark")]) {
                        self.set_theme(&ctx, self.style, dark);
                    }
                });
                match self.tab {
                    Tab::Convert => match self.ffmpeg_ok {
                        Some(true) => pill(ui, "⏺ ffmpeg ready", p.success.gamma_multiply(0.18), p.success),
                        Some(false) => pill(ui, "⏺ ffmpeg missing", p.danger_soft, p.danger),
                        None => pill(ui, "⏺ checking ffmpeg…", p.widget, p.muted),
                    },
                    Tab::Download => match &self.ytdlp {
                        Some(Some(v)) => pill(ui, &format!("⏺ yt-dlp {v}"), p.success.gamma_multiply(0.18), p.success),
                        Some(None) => pill(ui, "⏺ yt-dlp missing", p.danger_soft, p.danger),
                        None => pill(ui, "⏺ checking yt-dlp…", p.widget, p.muted),
                    },
                    Tab::Roblox => match (&self.rbx_auth, &self.rbx_account) {
                        (None, _) => pill(ui, "⏺ not signed in", p.widget, p.muted),
                        (Some(_), Some(Ok(n))) => pill(ui, &format!("⏺ {n}"), p.success.gamma_multiply(0.18), p.success),
                        (Some(_), Some(Err(_))) => pill(ui, "⏺ sign-in problem", p.danger_soft, p.danger),
                        (Some(_), None) => pill(ui, "⏺ checking account…", p.widget, p.muted),
                    },
                };
            });
        });
    }

    fn error_box(ui: &mut egui::Ui, p: &Palette, error: &mut String) {
        if error.is_empty() {
            return;
        }
        egui::Frame::none()
            .fill(p.danger_soft)
            .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.5)))
            .rounding(Rounding::same(p.card_round.min(16.0)))
            .inner_margin(Margin::same(14.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⚠  Something went wrong").strong().color(p.danger));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Dismiss").clicked() {
                            error.clear();
                        }
                        if ui.small_button("Copy").clicked() {
                            ui.ctx().copy_text(error.clone());
                        }
                    });
                });
                egui::ScrollArea::vertical().max_height(140.0).id_salt("err").show(ui, |ui| {
                    ui.label(RichText::new(error.as_str()).monospace().size(12.0).color(p.text));
                });
            });
    }

    fn folder_card(ui: &mut egui::Ui, p: &Palette, title: &str, dir: &mut PathBuf, enabled: bool) {
        caption(ui, p, title);
        surface(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string());
            ui.add(egui::Label::new(RichText::new(name).strong().color(p.text)).truncate());
            ui.add(egui::Label::new(RichText::new(dir.display().to_string()).size(12.0).color(p.muted)).truncate());
            ui.add_enabled_ui(enabled, |ui| {
                ui.horizontal(|ui| {
                    if ghost_button(ui, p, "📁  Change…").clicked() {
                        if let Some(d) = rfd::FileDialog::new().set_directory(&*dir).pick_folder() {
                            *dir = d;
                        }
                    }
                    if ghost_button(ui, p, "Open").clicked() {
                        open_path(dir);
                    }
                });
            });
        });
    }

    /// Row with a type badge, title, meta line, status icon and optional progress bar.
    fn row(ui: &mut egui::Ui, p: &Palette, badge: &str, title: &str, meta: &str, state: &JobState, mut extra: impl FnMut(&mut egui::Ui)) {
        let active = matches!(state, JobState::Working(_));
        let mut frame = surface(p).inner_margin(Margin::symmetric(12.0, 10.0));
        if active {
            frame = frame.stroke(Stroke::new(1.0_f32, p.accent));
        }
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
                ui.painter().rect_filled(r, Rounding::same(10.0), p.accent_soft);
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, badge, egui::FontId::proportional(10.5), p.accent);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match state {
                        JobState::Done => {
                            ui.label(RichText::new("✔").color(p.success));
                        }
                        JobState::Failed(e) => {
                            ui.label(RichText::new("✖").color(p.danger)).on_hover_text(e.lines().last().unwrap_or(""));
                        }
                        JobState::Cancelled => {
                            ui.label(RichText::new("⏹").color(p.muted)).on_hover_text("Cancelled");
                        }
                        JobState::Working(_) => {
                            ui.add(egui::Spinner::new().size(14.0).color(p.accent));
                        }
                        JobState::Pending => {}
                    }
                    extra(ui);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(egui::Label::new(RichText::new(title).strong().color(p.text)).truncate());
                        ui.add(egui::Label::new(RichText::new(meta).size(12.0).color(p.muted)).truncate());
                    });
                });
            });
            if let JobState::Working(f) = state {
                progress_bar(ui, p, *f, 4.0);
            }
        });
    }

    fn drop_zone(ui: &mut egui::Ui, p: &Palette, big: bool, hovering: bool, enabled: bool) -> bool {
        let h = if big { 200.0 } else { 92.0 };
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click());
        let hot = (resp.hovered() || hovering) && enabled;
        let painter = ui.painter();
        painter.rect(
            rect,
            Rounding::same(p.card_round.min(18.0)),
            if hot { p.accent_soft } else { p.surface },
            Stroke::new(if hovering { 2.0_f32 } else { 1.0_f32 }, if hot { p.accent } else { p.border }),
        );
        let c = rect.center();
        if big {
            let icon_rect = egui::Rect::from_center_size(c - egui::vec2(0.0, 36.0), egui::vec2(52.0, 52.0));
            painter.rect_filled(icon_rect, Rounding::same(16.0), p.accent_soft);
            painter.text(icon_rect.center(), egui::Align2::CENTER_CENTER, "📂", egui::FontId::proportional(24.0), p.accent);
            let title = if hovering { "Drop to add files" } else { "Drag audio or video files here" };
            painter.text(c + egui::vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, title, egui::FontId::proportional(15.0), p.text);
            painter.text(c + egui::vec2(0.0, 40.0), egui::Align2::CENTER_CENTER, "anywhere on the window, or click to browse", egui::FontId::proportional(12.0), p.muted);
            painter.text(c + egui::vec2(0.0, 64.0), egui::Align2::CENTER_CENTER, "mp3 · wav · flac · ogg · m4a · opus · mp4 · mkv …", egui::FontId::proportional(11.0), p.muted);
        } else {
            let title = if hovering { "Drop to add files" } else { "+  Add more files" };
            painter.text(c - egui::vec2(0.0, 9.0), egui::Align2::CENTER_CENTER, title, egui::FontId::proportional(14.5), p.text);
            painter.text(c + egui::vec2(0.0, 13.0), egui::Align2::CENTER_CENTER, "drag files anywhere, or click to browse", egui::FontId::proportional(12.0), p.muted);
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && enabled
    }

    // ---------- convert UI ----------

    fn convert_side(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        ui.horizontal(|ui| {
            caption(ui, p, "QUEUE");
            if !self.jobs.is_empty() {
                pill(ui, &self.jobs.len().to_string(), p.accent_soft, p.accent);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!self.working && !self.jobs.is_empty(), |ui| {
                    if ui.add(egui::Button::new(RichText::new("Clear").size(12.5).color(p.muted)).frame(false)).clicked() {
                        self.jobs.clear();
                        self.summary = None;
                        self.error.clear();
                    }
                });
            });
        });
        if Self::drop_zone(ui, p, self.jobs.is_empty(), hovering, !self.working) {
            if let Some(files) = rfd::FileDialog::new().add_filter("Audio/video", &INPUT_EXTS).add_filter("All files", &["*"]).pick_files() {
                self.add_files(&ctx, files);
            }
        }
        let mut remove = None;
        for (i, j) in self.jobs.iter().enumerate() {
            let ext = j.input.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_else(|| "FILE".into());
            let name = j.input.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut meta = Vec::new();
            if let Some(sz) = j.size {
                meta.push(human_size(sz));
            }
            match j.info {
                Some(SrcInfo { duration: Some(d), .. }) => meta.push(fmt_time(d)),
                Some(_) => {}
                None => meta.push("reading…".into()),
            }
            if let Some(SrcInfo { rate: Some(r), .. }) = j.info {
                meta.push(format!("{} kHz", fmt_num(r as f64 / 1000.0)));
            }
            if let JobState::Working(f) = j.state {
                meta.push(format!("{:.0}%", f * 100.0));
            }
            let working = self.working;
            Self::row(ui, p, &ext, &name, &meta.join(" · "), &j.state, |ui| {
                if !working && ui.add(egui::Button::new(RichText::new("🗙").size(12.0).color(p.muted)).frame(false)).on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.jobs.remove(i);
        }

        ui.add_space(6.0);
        caption(ui, p, "SAVE TO");
        surface(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &self.output_dir {
                None => {
                    ui.label(RichText::new("Same folder as each source").strong().color(p.text));
                    ui.label(RichText::new("Files get the new extension, or _out when it is the same.").size(12.0).color(p.muted));
                }
                Some(d) => {
                    let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.display().to_string());
                    ui.add(egui::Label::new(RichText::new(name).strong().color(p.text)).truncate());
                    ui.add(egui::Label::new(RichText::new(d.display().to_string()).size(12.0).color(p.muted)).truncate());
                }
            }
            ui.add_enabled_ui(!self.working, |ui| {
                ui.horizontal(|ui| {
                    if ghost_button(ui, p, "📁  Choose folder…").clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            self.output_dir = Some(d);
                        }
                    }
                    if self.output_dir.is_some() && ghost_button(ui, p, "Reset").clicked() {
                        self.output_dir = None;
                    }
                });
            });
        });
    }

    fn convert_settings(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let fmt_badge = if is_lossless(self.opts.format) {
            format!("{} · lossless", self.opts.format.to_uppercase())
        } else {
            format!("{} · {} kbps", self.opts.format.to_uppercase(), self.opts.bitrate)
        };
        card(ui, p, "🎶", "Format & quality", Some(fmt_badge), |ui| {
            let items: Vec<(&'static str, &str)> = FORMATS.iter().map(|f| (*f, *f)).collect();
            segmented(ui, p, &mut self.opts.format, &items);
            ui.label(RichText::new("Bitrate (kbps)").size(12.0).color(p.muted));
            ui.add_enabled_ui(!is_lossless(self.opts.format), |ui| {
                let labels: Vec<String> = BITRATES.iter().map(|b| b.to_string()).collect();
                let items: Vec<(u32, &str)> = BITRATES.iter().zip(labels.iter()).map(|(b, l)| (*b, l.as_str())).collect();
                segmented(ui, p, &mut self.opts.bitrate, &items);
            });
            if is_lossless(self.opts.format) {
                ui.label(RichText::new("Lossless format: bitrate does not apply.").size(12.0).color(p.muted));
            }
        });

        card(ui, p, "⚡", "Speed", Some(speed_label(self.opts.speed)), |ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 80.0).max(120.0);
            ui.add(egui::Slider::new(&mut self.opts.speed, 0.25..=4.0).step_by(0.05).suffix("×"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for s in SPEED_PRESETS {
                    if chip(ui, p, &speed_label(s), (self.opts.speed - s).abs() < 1e-6).clicked() {
                        self.opts.speed = s;
                    }
                }
            });
            ui.label(RichText::new(speed_hint(self.opts.speed)).size(12.0).color(p.accent));
        });

        let pitch_badge = if nonzero(self.opts.pitch) {
            format!("{}{} st", if self.opts.pitch > 0.0 { "+" } else { "−" }, fmt_num(self.opts.pitch.abs()))
        } else {
            "0 st".into()
        };
        card(ui, p, "🎼", "Pitch", Some(pitch_badge), |ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 80.0).max(120.0);
            ui.add(egui::Slider::new(&mut self.opts.pitch, -12.0..=12.0).step_by(0.5).suffix(" st"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for s in PITCH_PRESETS {
                    let label = match s as i32 {
                        -12 => "−1 octave".to_string(),
                        12 => "+1 octave".to_string(),
                        0 => "Original".to_string(),
                        n => format!("{n:+}"),
                    };
                    if chip(ui, p, &label, (self.opts.pitch - s).abs() < 1e-6).clicked() {
                        self.opts.pitch = s;
                    }
                }
            });
            ui.label(RichText::new(pitch_hint(self.opts.pitch)).size(12.0).color(p.accent));
        });

        card(ui, p, "✂", "Trim & fade", None, |ui| {
            ui.horizontal(|ui| {
                for (label, value) in [("Start", &mut self.trim_start), ("End", &mut self.trim_end)] {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.label(RichText::new(label).size(12.0).color(p.muted));
                        ui.add(
                            egui::TextEdit::singleline(value)
                                .hint_text(if label == "Start" { "0:00" } else { "end of file" })
                                .desired_width(120.0)
                                .margin(Margin::symmetric(10.0, 7.0)),
                        );
                    });
                }
            });
            ui.label(RichText::new("Seconds (90), m:ss (1:30) or h:mm:ss. Empty keeps the whole file.").size(12.0).color(p.muted));
            ui.spacing_mut().slider_width = (ui.available_width() - 140.0).max(100.0);
            for (label, v) in [("Fade in", &mut self.opts.fade_in), ("Fade out", &mut self.opts.fade_out)] {
                ui.horizontal(|ui| {
                    ui.add_sized([70.0, 20.0], egui::Label::new(RichText::new(label).color(p.text)));
                    ui.add(egui::Slider::new(v, 0.0..=10.0).step_by(0.5).suffix(" s"));
                });
            }
        });

        let vol_badge = if self.opts.normalize { "auto".to_string() } else { format!("{:+.1} dB", self.opts.gain_db) };
        card(ui, p, "🔊", "Volume", Some(vol_badge), |ui| {
            ui.horizontal(|ui| {
                toggle(ui, p, &mut self.opts.normalize);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new("Normalize loudness").color(p.text));
                    ui.label(RichText::new("Makes every file equally loud (−16 LUFS).").size(12.0).color(p.muted));
                });
            });
            ui.add_enabled_ui(!self.opts.normalize, |ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 80.0).max(120.0);
                ui.add(egui::Slider::new(&mut self.opts.gain_db, -20.0..=20.0).step_by(0.5).suffix(" dB"));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for g in [-6.0, -3.0, 0.0, 3.0, 6.0] {
                        let label = if g == 0.0 { "0 dB".to_string() } else { format!("{g:+} dB") };
                        if chip(ui, p, &label, (self.opts.gain_db - g).abs() < 1e-6).clicked() {
                            self.opts.gain_db = g;
                        }
                    }
                });
            });
        });

        card(ui, p, "🎧", "Channels", None, |ui| {
            segmented(ui, p, &mut self.opts.channels, &[(Channels::Keep, "Keep original"), (Channels::Mono, "Mono"), (Channels::Stereo, "Stereo")]);
        });

        if ui.add(egui::Button::new(RichText::new("↺  Reset all settings").size(12.5).color(p.muted)).frame(false)).clicked() {
            self.opts = Opts::default();
            self.trim_start.clear();
            self.trim_end.clear();
        }
    }

    fn convert_footer(&mut self, ui: &mut egui::Ui, p: &Palette, ctx: &egui::Context) {
        let total = self.jobs.len();
        if self.working {
            let in_batch: Vec<&Job> = self.jobs.iter().filter(|j| j.output.is_some() && j.state != JobState::Pending || matches!(j.state, JobState::Working(_))).collect();
            let pending = self.jobs.iter().filter(|j| j.state == JobState::Pending && j.output.is_some()).count();
            let current = self.jobs.iter().find_map(|j| if let JobState::Working(f) = j.state { Some(f) } else { None }).unwrap_or(0.0);
            let finished = in_batch.iter().filter(|j| !matches!(j.state, JobState::Working(_))).count();
            let all = (in_batch.len() + pending).max(1);
            progress_bar(ui, p, ((finished as f32 + current) / all as f32).clamp(0.0, 1.0), 6.0);
            ui.add_space(2.0);
        }
        ui.horizontal(|ui| {
            let n = self.convertible();
            let (dot, text) = if self.working {
                let idx = self.jobs.iter().position(|j| matches!(j.state, JobState::Working(_))).map(|i| i + 1).unwrap_or(1);
                (p.accent, format!("Converting file {idx} of {total}…"))
            } else if let Some(s) = &self.summary {
                let ok = !self.jobs.iter().any(|j| matches!(j.state, JobState::Failed(_)));
                (if ok { p.success } else { p.danger }, s.clone())
            } else if total == 0 {
                (p.muted, "Drag files onto the window to begin.".to_string())
            } else {
                (p.accent, format!("{n} file{} ready to convert.", if n == 1 { "" } else { "s" }))
            };
            Self::status_dot(ui, p, self.working, dot);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.working {
                    primary_button(ui, p, "Converting…", egui::vec2(190.0, 42.0), false);
                    if ghost_button(ui, p, "⏹  Cancel").clicked() {
                        self.runner.cancel();
                    }
                } else {
                    let can = n > 0 && self.ffmpeg_ok != Some(false);
                    let label = if n > 1 { format!("Convert {n} files  ➡") } else { "Convert  ➡".to_string() };
                    if primary_button(ui, p, &label, egui::vec2(190.0, 42.0), can).clicked() {
                        self.convert(ctx);
                    }
                    let last_dir = self.jobs.iter().rev().find(|j| j.state == JobState::Done).and_then(|j| j.output.as_ref()).and_then(|o| o.parent());
                    if let Some(dir) = last_dir {
                        if ghost_button(ui, p, "📂  Open folder").clicked() {
                            open_path(dir);
                        }
                    }
                }
                ui.add(egui::Label::new(RichText::new(text).color(p.text)).truncate());
            });
        });
    }

    fn status_dot(ui: &mut egui::Ui, p: &Palette, busy: bool, dot: egui::Color32) {
        if busy {
            ui.add(egui::Spinner::new().size(16.0).color(p.accent));
        } else {
            ui.label(RichText::new("⏺").color(dot));
        }
    }

    // ---------- download UI ----------

    fn download_side(&mut self, ui: &mut egui::Ui, p: &Palette) {
        caption(ui, p, "LINKS");
        surface(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let links = ui.add(
                egui::TextEdit::multiline(&mut self.dl_text)
                    .hint_text("Paste one or more links, one per line\nYouTube, SoundCloud, TikTok, X, Vimeo …")
                    .desired_rows(5)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10.0, 8.0)),
            );
            ui.horizontal(|ui| {
                if ghost_button(ui, p, "📋  Paste").clicked() {
                    // Focus the box first so the pasted text lands in it.
                    links.request_focus();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                if !self.dl_text.is_empty() && ghost_button(ui, p, "Clear").clicked() {
                    self.dl_text.clear();
                }
            });
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            caption(ui, p, "DOWNLOADS");
            if !self.dl_jobs.is_empty() {
                pill(ui, &self.dl_jobs.len().to_string(), p.accent_soft, p.accent);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!self.dl_working, |ui| {
                        if ui.add(egui::Button::new(RichText::new("Clear").size(12.5).color(p.muted)).frame(false)).clicked() {
                            self.dl_jobs.clear();
                        }
                    });
                });
            }
        });
        if self.dl_jobs.is_empty() {
            ui.label(RichText::new("Nothing downloaded yet.").size(12.5).color(p.muted));
        }
        let mut to_convert: Vec<PathBuf> = Vec::new();
        for j in &self.dl_jobs {
            let title = j.title.clone().unwrap_or_else(|| j.url.clone());
            let meta = match (&j.state, &j.progress) {
                (JobState::Working(_), Some(pr)) => {
                    let mut m = Vec::new();
                    if let Some((a, b)) = pr.item {
                        m.push(format!("item {a}/{b}"));
                    }
                    if pr.processing || pr.frac == Some(1.0) {
                        m.push("finishing…".into());
                    } else {
                        if let Some(f) = pr.frac {
                            m.push(format!("{:.0}%", f * 100.0));
                        }
                        if let Some(s) = pr.speed {
                            m.push(format!("{}/s", human_size(s as u64)));
                        }
                        if let Some(e) = pr.eta {
                            m.push(format!("{} left", fmt_time(e)));
                        }
                    }
                    m.join(" · ")
                }
                (JobState::Working(_), None) => "starting…".into(),
                (JobState::Pending, _) => "waiting".into(),
                (JobState::Done, _) => match j.files.len() {
                    0 => "done".into(),
                    1 => j.files[0].file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    n => format!("{n} files"),
                },
                (JobState::Failed(e), _) => e.lines().last().unwrap_or("failed").to_string(),
                (JobState::Cancelled, _) => "cancelled".into(),
            };
            let badge = match self.dl.mode {
                _ if j.files.iter().any(|f| f.extension().is_some_and(|e| ["mp3", "m4a", "opus", "flac", "wav", "ogg"].contains(&e.to_string_lossy().as_ref()))) => "♪",
                _ => "▶",
            };
            let files = j.files.clone();
            let done = j.state == JobState::Done && !files.is_empty();
            Self::row(ui, p, badge, &title, &meta, &j.state, |ui| {
                if done {
                    if ui.add(egui::Button::new(RichText::new("🎶").size(13.0)).frame(false)).on_hover_text("Send to Convert").clicked() {
                        to_convert.extend(files.iter().cloned());
                    }
                    if ui.add(egui::Button::new(RichText::new("📂").size(13.0)).frame(false)).on_hover_text("Show in folder").clicked() {
                        if let Some(d) = files[0].parent() {
                            open_path(d);
                        }
                    }
                }
            });
        }
        if !to_convert.is_empty() {
            let ctx = ui.ctx().clone();
            self.add_files(&ctx, to_convert);
            self.tab = Tab::Convert;
        }
        ui.add_space(6.0);
        let enabled = !self.dl_working;
        Self::folder_card(ui, p, "SAVE TO", &mut self.dl_dir, enabled);
    }

    fn download_settings(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if self.ytdlp == Some(None) {
            let mut msg = download::INSTALL_MSG.to_string();
            Self::error_box(ui, p, &mut msg);
        }
        Self::error_box(ui, p, &mut self.dl_error);
        let badge = match self.dl.mode {
            Mode::Video => format!("{} · {}", if self.dl.height == 0 { "best".into() } else { format!("{}p", self.dl.height) }, self.dl.container.to_uppercase()),
            Mode::Audio => format!("{} · {}", self.dl.audio_format.to_uppercase(), if self.dl.audio_kbps == 0 { "best".into() } else { format!("{} kbps", self.dl.audio_kbps) }),
        };
        card(ui, p, "⬇", "What to download", Some(badge), |ui| {
            segmented(ui, p, &mut self.dl.mode, &[(Mode::Video, "🎬  Video"), (Mode::Audio, "🎵  Music / audio")]);
            match self.dl.mode {
                Mode::Video => {
                    ui.label(RichText::new("Max resolution").size(12.0).color(p.muted));
                    let labels: Vec<String> = download::VIDEO_QUALITIES.iter().map(|h| if *h == 0 { "Best".into() } else { format!("{h}p") }).collect();
                    let items: Vec<(u32, &str)> = download::VIDEO_QUALITIES.iter().zip(labels.iter()).map(|(h, l)| (*h, l.as_str())).collect();
                    segmented(ui, p, &mut self.dl.height, &items);
                    ui.label(RichText::new("Container").size(12.0).color(p.muted));
                    let mut c: &str = download::CONTAINERS.iter().copied().find(|c| *c == self.dl.container).unwrap_or("mp4");
                    let items: Vec<(&str, &str)> = download::CONTAINERS.iter().map(|c| (*c, *c)).collect();
                    if segmented(ui, p, &mut c, &items) {
                        self.dl.container = c.to_string();
                    }
                    ui.label(RichText::new("MP4 plays everywhere. MKV and WebM can keep higher-quality streams.").size(12.0).color(p.muted));
                }
                Mode::Audio => {
                    ui.label(RichText::new("Format").size(12.0).color(p.muted));
                    let mut f: &str = download::AUDIO_FORMATS.iter().copied().find(|c| *c == self.dl.audio_format).unwrap_or("mp3");
                    let items: Vec<(&str, &str)> = download::AUDIO_FORMATS.iter().map(|c| (*c, *c)).collect();
                    if segmented(ui, p, &mut f, &items) {
                        self.dl.audio_format = f.to_string();
                    }
                    let lossless = matches!(self.dl.audio_format.as_str(), "flac" | "wav");
                    ui.label(RichText::new("Quality").size(12.0).color(p.muted));
                    ui.add_enabled_ui(!lossless, |ui| {
                        let labels: Vec<String> = download::AUDIO_QUALITIES.iter().map(|q| if *q == 0 { "Best".into() } else { format!("{q}k") }).collect();
                        let items: Vec<(u32, &str)> = download::AUDIO_QUALITIES.iter().zip(labels.iter()).map(|(q, l)| (*q, l.as_str())).collect();
                        segmented(ui, p, &mut self.dl.audio_kbps, &items);
                    });
                }
            }
        });
        card(ui, p, "⚙", "Options", None, |ui| {
            for (on, title, sub) in [
                (&mut self.dl.playlist, "Whole playlist", "When a link is part of a playlist, download every item."),
                (&mut self.dl.metadata, "Add tags", "Title, artist and chapters are written into the file."),
                (&mut self.dl.thumbnail, "Add cover art", "Embeds the thumbnail (not for WebM or WAV)."),
            ] {
                ui.horizontal(|ui| {
                    toggle(ui, p, on);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new(title).color(p.text));
                        ui.label(RichText::new(sub).size(12.0).color(p.muted));
                    });
                });
            }
        });
        ui.label(
            RichText::new("Works with every site yt-dlp supports. Only download media you have the right to save, and follow each site's terms.")
                .size(12.0)
                .color(p.muted),
        );
    }

    fn download_footer(&mut self, ui: &mut egui::Ui, p: &Palette, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            let n = download::parse_urls(&self.dl_text).0.len();
            let active = self.dl_jobs.iter().position(|j| matches!(j.state, JobState::Working(_)));
            let text = if let Some(i) = active {
                format!("Downloading {} of {}…", i + 1, self.dl_jobs.len())
            } else if n > 0 {
                format!("{n} link{} ready.", if n == 1 { "" } else { "s" })
            } else {
                let done = self.dl_jobs.iter().filter(|j| j.state == JobState::Done).count();
                if self.dl_jobs.is_empty() { "Paste a link to begin.".to_string() } else { format!("{done} of {} downloads finished.", self.dl_jobs.len()) }
            };
            Self::status_dot(ui, p, self.dl_working, if n > 0 { p.accent } else { p.muted });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.dl_working {
                    primary_button(ui, p, "Downloading…", egui::vec2(190.0, 42.0), false);
                    if ghost_button(ui, p, "⏹  Cancel").clicked() {
                        self.dl_runner.cancel();
                    }
                } else {
                    let can = n > 0 && self.ytdlp != Some(None);
                    if primary_button(ui, p, "Download  ⬇", egui::vec2(190.0, 42.0), can).clicked() {
                        self.start_downloads(ctx);
                    }
                }
                ui.add(egui::Label::new(RichText::new(text).color(p.text)).truncate());
            });
        });
    }

    // ---------- roblox UI ----------

    fn roblox_side(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        caption(ui, p, "ROBLOX ACCOUNT");
        surface(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(a) = self.rbx_auth.clone() {
                let how = match a {
                    Auth::ApiKey(_) => "Signed in with an API key",
                    Auth::Cookie(_) => "Signed in with your session",
                };
                ui.label(RichText::new(how).strong().color(p.text));
                match &self.rbx_account {
                    Some(Ok(n)) => ui.label(RichText::new(n).size(12.0).color(p.success)),
                    Some(Err(e)) => ui.label(RichText::new(e).size(12.0).color(p.danger)),
                    None => ui.label(RichText::new("Checking…").size(12.0).color(p.muted)),
                };
                ui.label(RichText::new("Saved in your system's credential store. Only sent to roblox.com.").size(12.0).color(p.muted));
                if ghost_button(ui, p, "Sign out").clicked() {
                    roblox::sign_out();
                    self.rbx_auth = None;
                    self.rbx_account = None;
                }
                return;
            }
            ui.label(RichText::new("Roblox only gives asset files to signed-in requests.").size(12.5).color(p.text));
            segmented(ui, p, &mut self.login_mode, &[(LoginMode::ApiKey, "API key"), (LoginMode::Cookie, "Session")]);
            match self.login_mode {
                LoginMode::ApiKey => {
                    ui.label(RichText::new("Recommended. Create a key in the Creator Dashboard (Open Cloud > API keys), add the asset delivery permission, then paste it here. You can revoke it any time.").size(12.0).color(p.muted));
                    if ui.add(egui::Button::new(RichText::new("Open Creator Dashboard ↗").size(12.5).color(p.accent)).frame(false)).clicked() {
                        open_path(Path::new("https://create.roblox.com/dashboard/credentials"));
                    }
                }
                LoginMode::Cookie => {
                    ui.label(
                        RichText::new("Uses your logged-in browser session (the .ROBLOSECURITY cookie). Anyone with this value can use your account, so never paste it anywhere else. Signing out of Roblox in your browser ends it.")
                            .size(12.0)
                            .color(p.danger),
                    );
                }
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.secret_input)
                    .password(true)
                    .hint_text(if self.login_mode == LoginMode::ApiKey { "API key" } else { ".ROBLOSECURITY value" })
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10.0, 7.0)),
            );
            if primary_button(ui, p, "Sign in", egui::vec2(ui.available_width(), 36.0), !self.secret_input.trim().is_empty()).clicked() {
                self.rbx_sign_in(&ctx);
            }
        });
        ui.add_space(6.0);
        let enabled = !self.rbx_working;
        Self::folder_card(ui, p, "SAVE TO", &mut self.rbx_dir, enabled);
    }

    fn roblox_main(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        Self::error_box(ui, p, &mut self.rbx_error);
        card(ui, p, "📦", "Assets", Some("audio · mesh · image · model · place".into()), |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.rbx_ids)
                    .hint_text("Asset IDs or links, e.g. 1818 or https://create.roblox.com/store/asset/…")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10.0, 8.0)),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new("Version").size(12.5).color(p.muted));
                ui.add(egui::TextEdit::singleline(&mut self.rbx_version).hint_text("latest").desired_width(70.0).margin(Margin::symmetric(8.0, 6.0)));
                ui.add_space(10.0);
                toggle(ui, p, &mut self.rbx_obj);
                ui.label(RichText::new("Also export meshes as OBJ").color(p.text));
            });
            let n = roblox::parse_asset_ids(&self.rbx_ids).len();
            ui.horizontal(|ui| {
                let label = if n > 1 { format!("Download {n} assets") } else { "Download asset".to_string() };
                if primary_button(ui, p, &label, egui::vec2(180.0, 38.0), n > 0 && !self.rbx_working && self.rbx_auth.is_some()).clicked() {
                    self.rbx_download(&ctx);
                }
                if self.rbx_working && ghost_button(ui, p, "⏹  Stop").clicked() {
                    self.rbx_runner.cancel();
                }
                if self.rbx_auth.is_none() {
                    ui.label(RichText::new("Sign in on the left first.").size(12.0).color(p.muted));
                }
            });
        });

        let mut to_convert = Vec::new();
        let mut remove = None;
        for (i, j) in self.rbx_jobs.iter().enumerate() {
            let badge = j.type_id.map(roblox::asset_type_name).unwrap_or("Asset");
            let badge: String = badge.chars().take(5).collect::<String>().to_uppercase();
            let mut title = j.name.clone().unwrap_or_else(|| format!("Asset {}", j.id));
            if let Some(c) = &j.creator {
                title.push_str(&format!("  ·  by {c}"));
            }
            let meta = match &j.state {
                JobState::Working(f) => format!("{} · {:.0}%", j.id, f * 100.0),
                JobState::Done => {
                    let names: Vec<String> = j.files.iter().filter_map(|f| f.extension().map(|e| e.to_string_lossy().to_uppercase())).collect();
                    let mut s = format!("{} · saved {}", j.id, names.join(" + "));
                    if let Some(n) = &j.note {
                        s.push_str(&format!(" · {n}"));
                    }
                    s
                }
                JobState::Failed(e) => format!("{} · {e}", j.id),
                JobState::Cancelled => format!("{} · stopped", j.id),
                JobState::Pending => format!("{} · waiting", j.id),
            };
            let files = j.files.clone();
            let audio = files.iter().any(|f| f.extension().is_some_and(|e| matches!(e.to_str(), Some("ogg" | "mp3" | "wav" | "flac"))));
            let working = self.rbx_working;
            Self::row(ui, p, &badge, &title, &meta, &j.state, |ui| {
                if !working && ui.add(egui::Button::new(RichText::new("🗙").size(12.0).color(p.muted)).frame(false)).on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
                if audio && ui.add(egui::Button::new(RichText::new("🎶").size(13.0)).frame(false)).on_hover_text("Send to Convert").clicked() {
                    to_convert.extend(files.iter().filter(|f| f.extension().is_some_and(|e| matches!(e.to_str(), Some("ogg" | "mp3" | "wav" | "flac")))).cloned());
                }
                if let Some(f) = files.first() {
                    if ui.add(egui::Button::new(RichText::new("📂").size(13.0)).frame(false)).on_hover_text("Show in folder").clicked() {
                        if let Some(d) = f.parent() {
                            open_path(d);
                        }
                    }
                }
            });
        }
        if let Some(i) = remove {
            self.rbx_jobs.remove(i);
        }
        if !to_convert.is_empty() {
            self.add_files(&ctx, to_convert);
            self.tab = Tab::Convert;
        }

        card(ui, p, "👤", "Avatar pictures", None, |ui| {
            ui.label(RichText::new("Works without signing in.").size(12.0).color(p.muted));
            ui.add(
                egui::TextEdit::singleline(&mut self.rbx_users)
                    .hint_text("Usernames, user IDs or profile links")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10.0, 7.0)),
            );
            segmented(ui, p, &mut self.avatar_kind, &[(AvatarKind::Full, "Full body"), (AvatarKind::Bust, "Bust"), (AvatarKind::Headshot, "Headshot")]);
            let max = self.avatar_kind.max_size();
            if self.avatar_size > max {
                self.avatar_size = max;
            }
            let sizes: Vec<(u32, &str)> = [(150, "150 px"), (420, "420 px"), (720, "720 px")].into_iter().filter(|(s, _)| *s <= max).collect();
            segmented(ui, p, &mut self.avatar_size, &sizes);
            ui.horizontal(|ui| {
                let can = !self.avatar_busy && !self.rbx_users.trim().is_empty();
                if primary_button(ui, p, "Save pictures", egui::vec2(160.0, 38.0), can).clicked() {
                    self.rbx_avatars(&ctx);
                }
                if self.avatar_busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                }
                match &self.avatar_result {
                    Some(Ok(files)) => {
                        ui.label(RichText::new(format!("Saved {} picture{}.", files.len(), if files.len() == 1 { "" } else { "s" })).color(p.success));
                        if let Some(d) = files.first().and_then(|f| f.parent()) {
                            if ghost_button(ui, p, "📂").clicked() {
                                open_path(d);
                            }
                        }
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(e).color(p.danger));
                    }
                    None => {}
                }
            });
        });
        ui.label(
            RichText::new("Only download assets you own or have the creator's permission to use. Roblox's terms protect other creators' work.")
                .size(12.0)
                .color(p.muted),
        );
    }
}

trait BlurbExt {
    fn append_blurb(self, blurb: &str, p: &Palette) -> egui::WidgetText;
}

impl BlurbExt for RichText {
    fn append_blurb(self, blurb: &str, p: &Palette) -> egui::WidgetText {
        let mut job = egui::text::LayoutJob::default();
        let style = egui::Style::default();
        self.color(p.text).append_to(&mut job, &style, egui::FontSelection::Default, egui::Align::LEFT);
        RichText::new(blurb).size(12.0).color(p.muted).append_to(&mut job, &style, egui::FontSelection::Default, egui::Align::LEFT);
        job.into()
    }
}

/// Opens a folder or web page with the system handler (best effort).
fn open_path(target: &Path) {
    let (cmd, args): (&str, Vec<&std::ffi::OsStr>) = if cfg!(target_os = "windows") {
        if target.to_string_lossy().starts_with("https://") {
            ("rundll32", vec!["url.dll,FileProtocolHandler".as_ref(), target.as_os_str()])
        } else {
            ("explorer", vec![target.as_os_str()])
        }
    } else if cfg!(target_os = "macos") {
        ("open", vec![target.as_os_str()])
    } else {
        ("xdg-open", vec![target.as_os_str()])
    };
    let _ = std::process::Command::new(cmd).args(args).spawn();
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.handle_messages();
        // Files dropped anywhere on the window go to the Convert queue.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && !self.working {
            self.add_files(ctx, dropped);
            self.tab = Tab::Convert;
        }
        let p = Palette::new(self.style, self.dark);
        theme::paint_backdrop(ctx, &p);

        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::none().fill(p.header).inner_margin(Margin::symmetric(22.0, 12.0)).stroke(Stroke::new(1.0_f32, p.border)))
            .show_separator_line(false)
            .show(ctx, |ui| self.header(ui, &p));

        egui::TopBottomPanel::bottom("footer")
            .frame(egui::Frame::none().fill(p.header).inner_margin(Margin::symmetric(22.0, 12.0)).stroke(Stroke::new(1.0_f32, p.border)))
            .show_separator_line(false)
            .show(ctx, |ui| match self.tab {
                Tab::Convert => self.convert_footer(ui, &p, ctx),
                Tab::Download => self.download_footer(ui, &p, ctx),
                Tab::Roblox => {
                    ui.horizontal(|ui| {
                        let busy = self.rbx_working || self.avatar_busy;
                        Self::status_dot(ui, &p, busy, if self.rbx_auth.is_some() { p.success } else { p.muted });
                        let done = self.rbx_jobs.iter().filter(|j| j.state == JobState::Done).count();
                        let t = if busy {
                            "Working…".to_string()
                        } else if self.rbx_jobs.is_empty() {
                            "Paste an asset ID or link to begin.".to_string()
                        } else {
                            format!("{done} of {} assets saved to {}", self.rbx_jobs.len(), self.rbx_dir.display())
                        };
                        ui.add(egui::Label::new(RichText::new(t).color(p.text)).truncate());
                    });
                }
            });

        egui::SidePanel::left("side")
            .resizable(false)
            .exact_width(340.0)
            .frame(egui::Frame::none().fill(p.side).inner_margin(Margin::same(20.0)))
            .show_separator_line(false)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("left").show(ui, |ui| match self.tab {
                    Tab::Convert => self.convert_side(ui, &p),
                    Tab::Download => self.download_side(ui, &p),
                    Tab::Roblox => self.roblox_side(ui, &p),
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(egui::Color32::TRANSPARENT).inner_margin(Margin::same(20.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("right").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 14.0;
                    match self.tab {
                        Tab::Convert => {
                            Self::error_box(ui, &p, &mut self.error);
                            let working = self.working;
                            ui.add_enabled_ui(!working, |ui| self.convert_settings(ui, &p));
                        }
                        Tab::Download => {
                            let working = self.dl_working;
                            ui.add_enabled_ui(!working, |ui| self.download_settings(ui, &p));
                        }
                        Tab::Roblox => self.roblox_main(ui, &p),
                    }
                });
            });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let o = &self.opts;
        let s = Saved {
            tab: self.tab,
            style: self.style,
            dark: self.dark,
            format: o.format.into(),
            bitrate: o.bitrate,
            speed: o.speed,
            pitch: o.pitch,
            gain_db: o.gain_db,
            normalize: o.normalize,
            channels: o.channels,
            fade_in: o.fade_in,
            fade_out: o.fade_out,
            output_dir: self.output_dir.clone(),
            dl: self.dl.clone(),
            dl_dir: Some(self.dl_dir.clone()),
            rbx_dir: Some(self.rbx_dir.clone()),
            rbx_obj: self.rbx_obj,
            avatar_size: self.avatar_size,
        };
        eframe::set_value(storage, eframe::APP_KEY, &s);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.runner.cancel();
        self.dl_runner.cancel();
        self.rbx_runner.cancel();
    }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rokit")
            .with_app_id("rokit")
            .with_inner_size([1040.0, 740.0])
            .with_min_inner_size([860.0, 600.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("Rokit", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

#[cfg(test)]
mod tests {
    /// Every non-ASCII character in the UI must exist in egui's built-in fonts,
    /// otherwise it shows up as an empty box.
    #[test]
    fn every_ui_glyph_is_in_the_bundled_fonts() {
        let ctx = eframe::egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let src = [include_str!("main.rs"), include_str!("theme.rs"), include_str!("convert.rs"), include_str!("download.rs")].concat();
        let font = eframe::egui::FontId::proportional(14.0);
        let missing: String = ctx.fonts(|f| {
            let mut m: Vec<char> = src.chars().filter(|c| !c.is_ascii() && !f.has_glyph(&font, *c)).collect();
            m.sort();
            m.dedup();
            m.into_iter().collect()
        });
        assert!(missing.is_empty(), "missing glyphs: {missing}");
    }
}
