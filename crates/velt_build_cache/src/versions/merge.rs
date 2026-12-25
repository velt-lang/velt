//! Making one file of a scope's many, and what is left out then.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;

use super::read::{Kept, VersionId};
use super::write::Writer;
use super::FILES;
use crate::Key;

/// The most versions of one function a merge keeps.
pub(super) const PER_FUNCTION: usize = 16;
/// The most bytes of code a merge keeps of a scope.
pub(super) const CODE: u64 = 128 << 20;

/// What a merge keeps.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub per_function: usize,
    pub code: u64,
}

pub(super) const LIMITS: Limits = Limits {
    per_function: PER_FUNCTION,
    code: CODE,
};

/// Make one file of those in `dir` when there are more than [`FILES`]: whether it did. One build at
/// a time; another goes on without waiting. What is written meanwhile stays a file of its own.
pub(super) fn merge_if_due(dir: &Path, scope: &Key) -> bool {
    super::read::version_files(dir).len() > FILES && merge(dir, scope, LIMITS)
}

pub(super) fn merge(dir: &Path, scope: &Key, limits: Limits) -> bool {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("lock"));
    let Ok(lock) = lock else {
        return false;
    };
    if lock.try_lock().is_err() {
        return false;
    }
    let kept = Kept::open(&[(dir.to_path_buf(), *scope)]);
    let mut used: HashMap<[u8; 16], u32> = HashMap::new();
    for (id, time) in kept.files().iter().flat_map(|f| f.uses()) {
        let last = used.entry(id).or_default();
        *last = time.max(*last);
    }
    // The last used first.
    let mut versions: Vec<(u32, [u8; 16], VersionId)> = (kept.all())
        .filter_map(|v| {
            let (id, time) = kept.identity(v)?;
            let time = time.max(used.get(&id).copied().unwrap_or(0));
            Some((time, id, v))
        })
        .collect();
    versions.sort_by_key(|v| std::cmp::Reverse(v.0));
    // One version's code is in memory at a time: this is the end of a build, whose program still is.
    // First each is checked, as the head, which has the checksums, comes before them.
    let mut writer = Writer::new();
    let mut of_function: HashMap<&[u8], usize> = HashMap::new();
    let mut left = limits.code;
    let mut taken = vec![];
    let mut seen = HashSet::new();
    for (time, name, id) in versions {
        // Another file's copy of one that is in already.
        if seen.contains(&name) {
            continue;
        }
        let (Some(version), Some((sum, code))) = (kept.version(id), kept.code_of(id)) else {
            continue;
        };
        seen.insert(name);
        let count = of_function.entry(version.function).or_default();
        if *count == limits.per_function || code.len() as u64 > left {
            continue;
        }
        *count += 1;
        left -= code.len() as u64;
        if writer.add_known(&version, time, (sum, code.len())) {
            taken.push(id);
        }
    }
    let written = writer.write_with(dir, scope, |f| {
        taken.iter().try_for_each(|&id| {
            let code = kept.code_of(id).map(|(_, code)| code);
            f.write_all(&code.ok_or(std::io::ErrorKind::InvalidData)?)
        })
    });
    let Some(name) = written else {
        return false;
    };
    // Closed first: Windows removes no file that is open. One another build has open stays there,
    // and the next merge takes it.
    let old: Vec<_> = kept.files().iter().map(|f| f.path.clone()).collect();
    drop(kept);
    for path in old {
        if path.file_name() != Some(name.as_ref()) {
            let _ = std::fs::remove_file(path);
        }
    }
    true
}
