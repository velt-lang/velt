//! A std file's hash from std's snapshot without reading the file ([`StdSnapshot::unchanged_hash`]):
//! the key of std's sources a check by units keeps std's unit under covers every std file, those
//! the load does not read too.

use std::path::Path;

use super::StdSnapshot;

impl StdSnapshot {
    /// The hash of std file `path`'s contents when the cache's own entry for it is of the file as
    /// it is on disk (same size and time), without reading the file; `None` for a file it lacks,
    /// that changed, or a shipped entry (compared by bytes). Noted as read for the build stamp.
    pub(crate) fn unchanged_hash(&self, path: &Path) -> Option<String> {
        let rel = self.rel(path)?;
        let entry = self.entries.get(&rel).filter(|e| !e.shipped)?;
        let now = vpm::steady::stat(path)?;
        if now != (entry.size, entry.time) {
            return None;
        }
        let settled = Some(now).filter(|&(_, time)| vpm::probe::is_settled(time));
        vpm::probe::note_read(path, settled, entry.hash.clone());
        Some(entry.hash.clone())
    }

    /// [`Self::unchanged_hash`] of a file whose size and time the caller has asked, not noted.
    pub(crate) fn hash_at(&self, path: &Path, stat: (u64, u128)) -> Option<String> {
        let entry = self.entries.get(&self.rel(path)?);
        let entry = entry.filter(|e| !e.shipped && (e.size, e.time) == stat)?;
        Some(entry.hash.clone())
    }
}
