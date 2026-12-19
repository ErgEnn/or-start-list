//! `{data dir}/log/app.log` (docs/rewrite/design.md 3.3): what the threads
//! log, and panics. Past 1 MB the file becomes `app.log.1` (the one before it
//! is dropped) and a fresh one starts.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::app::{system_clock, tallinn};

const LIMIT: u64 = 1024 * 1024;

pub struct FileLog {
    path: PathBuf,
    limit: u64,
    /// The open file and its size. `None` until the first line, and after a
    /// write failed: the next line tries to open it again.
    file: Mutex<Option<(File, u64)>>,
}

impl FileLog {
    pub fn new(dir: &Path, limit: u64) -> FileLog {
        FileLog {
            path: dir.join("app.log"),
            limit,
            file: Mutex::new(None),
        }
    }

    /// Appends one line (the caller ends it). Never fails and never panics: a
    /// log that cannot be written is not worth stopping the desk for.
    // shortcut: written on the calling thread, a buffered append without a
    // flush to disk (microseconds). Hand lines to a writer thread if a log line
    // ever shows up in a frame time.
    pub fn write(&self, line: &str) {
        let mut slot = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref().is_some_and(|(_, size)| *size >= self.limit) {
            // Closed first: Windows does not rename a file that is open.
            *slot = None;
            if fs::rename(&self.path, self.path.with_extension("log.1")).is_err() {
                let _ = fs::remove_file(&self.path);
            }
        }
        if slot.is_none() {
            *slot = self.open();
        }
        let written = slot.as_mut().map(|(file, size)| {
            *size += line.len() as u64;
            file.write_all(line.as_bytes())
        });
        if !matches!(written, Some(Ok(()))) {
            *slot = None;
        }
    }

    fn open(&self) -> Option<(File, u64)> {
        fs::create_dir_all(self.path.parent()?).ok()?;
        let file = File::options()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok()?;
        let size = file.metadata().ok()?.len();
        Some((file, size))
    }
}

impl log::Log for FileLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let at = tallinn(system_clock());
        let mut line = String::new();
        // `write!` hands a failing Display back as an error; `format!` would panic on it.
        let _ = writeln!(
            line,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {:5} {}: {}",
            at.year(),
            at.month(),
            at.day(),
            at.hour(),
            at.minute(),
            at.second(),
            record.level(),
            record.target(),
            record.args()
        );
        self.write(&line);
    }

    fn flush(&self) {}
}

/// Sends what the app and its threads log to the file, panics included.
/// Once, from `main`: tests leave the process's logger alone.
pub fn install(data_dir: &Path) {
    let log = FileLog::new(&data_dir.join("log"), LIMIT);
    if log::set_boxed_logger(Box::new(log)).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        log::error!("panic in thread {}: {info}", thread.name().unwrap_or("?"));
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_file_is_set_aside_and_only_one_old_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().join("log");
        let line = |n: usize| format!("{n:03} {}\n", "x".repeat(35));
        let lines = |range: std::ops::Range<usize>| range.map(line).collect::<String>();
        let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap_or_default();

        // 40 bytes a line, 100 allowed: the file is full after three.
        let log = FileLog::new(&dir, 100);
        (0..3).for_each(|n| log.write(&line(n)));
        assert_eq!(
            (read("app.log"), dir.join("app.log.1").exists()),
            (lines(0..3), false)
        );
        log.write(&line(3));
        assert_eq!((read("app.log.1"), read("app.log")), (lines(0..3), line(3)));

        // The second time round the first old file is gone.
        (4..7).for_each(|n| log.write(&line(n)));
        assert_eq!((read("app.log.1"), read("app.log")), (lines(3..6), line(6)));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);

        // A restart goes on in the same file and still knows how full it is.
        let log = FileLog::new(&dir, 100);
        (7..10).for_each(|n| log.write(&line(n)));
        assert_eq!((read("app.log.1"), read("app.log")), (lines(6..9), line(9)));
    }

    #[test]
    fn a_directory_that_cannot_be_written_is_survived() {
        let dir = tempfile::tempdir().unwrap();
        // A file where the directory should be.
        let blocked = dir.path().join("log");
        fs::write(&blocked, "").unwrap();
        let log = FileLog::new(&blocked, 100);
        log.write("lost\n");
        log::Log::log(
            &log,
            &log::Record::builder()
                .args(format_args!("also lost"))
                .level(log::Level::Error)
                .build(),
        );
        // Once the directory can exist, lines are written again.
        fs::remove_file(&blocked).unwrap();
        log.write("kept\n");
        assert_eq!(
            fs::read_to_string(blocked.join("app.log")).unwrap(),
            "kept\n"
        );
    }
}
