//! A small append-only log file, so a failure on someone else's machine can be
//! diagnosed. Release builds have no console (`windows_subsystem = "windows"`),
//! so anything written only to stderr is lost.
//!
//! Deliberately tiny and dependency-free: one file, rotated once at a size cap.
//! Nothing leaves the machine.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const FILE_NAME: &str = "mentat.log";
const ROTATED_NAME: &str = "mentat.log.1";
/// Rotate once the live file passes this size, keeping one previous file.
const MAX_BYTES: u64 = 1024 * 1024;

pub struct Logger {
    dir: PathBuf,
    max_bytes: u64,
}

impl Logger {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            max_bytes: MAX_BYTES,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    /// Append one timestamped line. Logging must never take the app down, so
    /// every failure here is swallowed by design.
    pub fn write(&self, message: &str) {
        let _ = self.try_write(message);
    }

    fn try_write(&self, message: &str) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.path();
        if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > self.max_bytes {
            let _ = fs::rename(&path, self.dir.join(ROTATED_NAME));
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        let stamp = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        // Keep one entry per line so the file stays greppable.
        let one_line = message.replace(['\r', '\n'], " ");
        writeln!(file, "{stamp} {one_line}")
    }
}

static GLOBAL: OnceLock<Logger> = OnceLock::new();

/// Point the process-wide log at `dir`. The first call wins.
pub fn init(dir: &Path) {
    let _ = GLOBAL.set(Logger::new(dir));
}

/// Where the log file is, once initialised (shown to the user in error dialogs).
pub fn path() -> Option<PathBuf> {
    GLOBAL.get().map(Logger::path)
}

/// Record a message in the log file and on stderr (visible in dev builds).
pub fn log(message: &str) {
    eprintln!("[mentat] {message}");
    if let Some(logger) = GLOBAL.get() {
        logger.write(message);
    }
}

/// Route panics to the log before the process aborts (`panic = "abort"`), so a
/// crash leaves a trace instead of a window that just vanished.
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log(&format!("PANIC: {info}"));
        default(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-logtest-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn appends_timestamped_lines_and_creates_the_folder() {
        let dir = temp_dir("append");
        let logger = Logger::new(&dir);
        logger.write("first");
        logger.write("second");
        let text = fs::read_to_string(logger.path()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with(" first") && lines[0].starts_with("20"));
        assert!(lines[1].ends_with(" second"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_line_messages_stay_on_one_line() {
        let dir = temp_dir("oneline");
        let logger = Logger::new(&dir);
        logger.write("a\nb\r\nc");
        assert_eq!(fs::read_to_string(logger.path()).unwrap().lines().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotates_once_past_the_size_cap_keeping_one_old_file() {
        let dir = temp_dir("rotate");
        let logger = Logger {
            dir: dir.clone(),
            max_bytes: 64,
        };
        for _ in 0..10 {
            logger.write("a line comfortably longer than a few bytes");
        }
        assert!(dir.join(ROTATED_NAME).exists(), "old file is kept");
        let live = fs::metadata(logger.path()).unwrap().len();
        assert!(live < 64 * 3, "live file was restarted, got {live} bytes");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unwritable_location_never_panics() {
        // A path under a regular file can't be created as a directory.
        let dir = temp_dir("unwritable");
        fs::create_dir_all(&dir).unwrap();
        let blocker = dir.join("file");
        fs::write(&blocker, b"x").unwrap();
        Logger::new(blocker.join("sub")).write("ignored");
        let _ = fs::remove_dir_all(&dir);
    }
}
