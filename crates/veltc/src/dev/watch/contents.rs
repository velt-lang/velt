//! What the last build read of each file, by a hash: a file saved with the same text, or whose
//! time alone changed, is no change, and one that a build read while it was being written is.

use std::hash::Hasher;
use std::path::Path;

use super::{Notifier, ReadFile, Stamp, Watcher};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

/// The hash of a file's text, for [`crate::dev::handover::ReadFile`].
pub fn contents_hash(text: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(text);
    h.write_usize(text.len());
    h.finish()
}

impl ReadFile {
    /// Does the file hold what the build read of it, where that is known?
    pub fn is_current(&self) -> bool {
        self.contents.is_none_or(|read| {
            std::fs::read(&self.path).is_ok_and(|text| contents_hash(&text) == read)
        })
    }
}

impl Watcher {
    /// Does `path`, now with stamp `s`, hold what the last build read of it?
    pub(super) fn as_read(&self, path: &Path, s: Option<Stamp>) -> bool {
        let Some(&read) = self.contents.get(path) else {
            return false;
        };
        s.is_some() && std::fs::read(path).is_ok_and(|text| contents_hash(&text) == read)
    }

    /// Wait for the next notification, or for `limit` to pass: the next [`Watcher::poll`] takes
    /// it. Without notifications, `limit`.
    pub fn wait(&mut self, limit: Duration) {
        let Some(Notifier {
            events, waiting, ..
        }) = &mut self.notifier
        else {
            return std::thread::sleep(limit);
        };
        // A change seen and not yet reported is due once it has been quiet.
        let limit = match (self.dirty_since, self.last_change) {
            (Some(_), Some(last)) => limit.min(self.settle.saturating_sub(last.elapsed())),
            _ => limit,
        };
        match events.recv_timeout(limit) {
            Ok(event) => waiting.push(event),
            Err(RecvTimeoutError::Timeout) => {}
            // The watcher holds the sender: it can't go away.
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(limit),
        }
    }
}
