//! Running external tools (ffmpeg, ffprobe, yt-dlp) in the background with cancel support.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const CANCELLED: &str = "Cancelled.";

/// Error returned when the program itself is not installed.
pub const NOT_FOUND: &str = "__not_found__";

/// Folder with tools shipped next to the app (`<app folder>\bin`), if it exists.
pub fn bundled_bin_dir() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.join("bin");
    dir.is_dir().then_some(dir)
}

/// Bundled copy of `program` from [`bundled_bin_dir`] when present, else the name for a PATH lookup.
pub fn tool_path(program: &str) -> PathBuf {
    bundled_in(bundled_bin_dir().as_deref(), program).unwrap_or_else(|| PathBuf::from(program))
}

/// Folder holding the bundled ffmpeg, to hand to yt-dlp with `--ffmpeg-location`.
pub fn bundled_ffmpeg_dir() -> Option<PathBuf> {
    let dir = bundled_bin_dir()?;
    bundled_in(Some(&dir), "ffmpeg").map(|_| dir)
}

fn bundled_in(dir: Option<&Path>, program: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{program}.exe") } else { program.to_string() };
    let p = dir?.join(exe);
    p.is_file().then_some(p)
}

/// A Command that does not flash a console window on Windows.
/// Prefers a copy of the tool in the app's `bin` folder over one on PATH.
pub fn quiet_command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(tool_path(program));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// True when `program --version` (or `-version` for ffmpeg) runs.
pub fn tool_version(program: &str, flag: &str) -> Option<String> {
    let out = quiet_command(program).arg(flag).stdin(Stdio::null()).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    Some(s.lines().next().unwrap_or("").trim().to_string())
}

/// One cancellable background process at a time per `Runner`.
#[derive(Clone, Default)]
pub struct Runner {
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Runner {
    pub fn reset(&self) {
        self.cancel.store(false, Ordering::SeqCst);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }

    /// Runs `program args`, feeding every stdout line to `on_line`. Returns stderr (or the
    /// last stdout lines when stderr is empty) on failure, `CANCELLED` when cancelled.
    pub fn run(&self, program: &str, args: &[String], mut on_line: impl FnMut(&str)) -> Result<(), String> {
        let spawned = quiet_command(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut child = match spawned {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(NOT_FOUND.into()),
            Err(e) => return Err(format!("Could not start {program}: {e}")),
            Ok(c) => c,
        };
        let stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let err_thread = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(e) = stderr.as_mut() {
                let _ = e.read_to_string(&mut s);
            }
            s
        });
        *self.child.lock().unwrap() = Some(child);
        if self.cancelled() {
            if let Some(c) = self.child.lock().unwrap().as_mut() {
                let _ = c.kill();
            }
        }
        let mut tail: Vec<String> = Vec::new();
        if let Some(out) = stdout {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                on_line(&line);
                tail.push(line);
                if tail.len() > 20 {
                    tail.remove(0);
                }
            }
        }
        let status = self.child.lock().unwrap().take().map(|mut c| c.wait());
        let err = err_thread.join().unwrap_or_default();
        if self.cancelled() {
            return Err(CANCELLED.into());
        }
        match status {
            Some(Ok(s)) if s.success() => Ok(()),
            Some(Err(e)) => Err(format!("{program} failed: {e}")),
            _ => {
                let e = err.trim();
                Err(if e.is_empty() { tail.join("\n") } else { e.to_string() })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_tools_win_over_path() {
        let dir = std::env::temp_dir().join(format!("rokit_bin_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        assert_eq!(bundled_in(Some(&dir), "ffmpeg"), None);
        std::fs::write(dir.join(name), b"").unwrap();
        assert_eq!(bundled_in(Some(&dir), "ffmpeg"), Some(dir.join(name)));
        assert_eq!(bundled_in(None, "ffmpeg"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
