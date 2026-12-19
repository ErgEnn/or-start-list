//! `journal.jsonl`: a second copy of every local event, one JSON envelope per
//! line, append-only. It is what the log is rebuilt from when the database is
//! lost or damaged.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use or_core::Envelope;

pub(crate) struct Journal {
    file: File,
    /// Length of the file up to the end of the last whole line.
    len: u64,
}

impl Journal {
    /// Opens (or creates) the journal and returns the events it holds.
    ///
    /// A torn tail is cut off: bytes after the last line feed, and a last line
    /// that does not parse. An unreadable line in the middle is skipped and left
    /// in place.
    pub(crate) fn open(path: &Path) -> io::Result<(Journal, Vec<Envelope>)> {
        let mut file = File::options().read(true).write(true).create(true).truncate(false).open(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;

        let mut events = Vec::new();
        let mut keep = 0;
        let mut start = 0;
        while let Some(length) = bytes[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + length + 1;
            match serde_json::from_slice(&bytes[start..end - 1]) {
                Ok(event) => {
                    events.push(event);
                    keep = end;
                }
                Err(error) => log::warn!("journal: unreadable line at byte {start}: {error}"),
            }
            start = end;
        }
        if keep < bytes.len() {
            log::warn!("journal: dropping {} bytes of a torn tail", bytes.len() - keep);
            file.set_len(keep as u64)?;
            file.sync_all()?;
        }
        file.seek(SeekFrom::Start(keep as u64))?;
        Ok((Journal { file, len: keep as u64 }, events))
    }

    #[cfg(test)]
    pub(crate) fn file_mut(&mut self) -> &mut File {
        &mut self.file
    }

    /// Appends one line per event and flushes them to the disk.
    pub(crate) fn append(&mut self, lines: &[String]) -> io::Result<()> {
        let mut bytes = Vec::new();
        for line in lines {
            bytes.extend_from_slice(line.as_bytes());
            bytes.push(b'\n');
        }
        // One write, so a crash can tear only the tail.
        match self.file.write_all(&bytes).and_then(|()| self.file.sync_data()) {
            Ok(()) => {
                self.len += bytes.len() as u64;
                Ok(())
            }
            Err(error) => {
                // Leave no half line for the next append to be glued to.
                let _ = self.file.set_len(self.len);
                let _ = self.file.seek(SeekFrom::Start(self.len));
                Err(error)
            }
        }
    }
}
