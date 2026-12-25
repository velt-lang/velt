//! Making one file of a scope's many, and what is left out then.

use std::collections::{HashMap, HashSet};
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
    // The first of each identity (from the newest file), the last used first.
    let mut seen = HashSet::new();
    let mut versions: Vec<(u32, VersionId)> = (kept.all())
        .filter_map(|v| {
            let (id, time) = kept.identity(v)?;
            let time = time.max(used.get(&id).copied().unwrap_or(0));
            seen.insert(id).then_some((time, v))
        })
        .collect();
    versions.sort_by_key(|v| std::cmp::Reverse(v.0));
    let codes = kept.codes(&versions.iter().map(|v| v.1).collect::<Vec<_>>());
    let mut writer = Writer::new();
    let mut of_function: HashMap<&[u8], usize> = HashMap::new();
    let mut left = limits.code;
    for (i, (time, id)) in versions.iter().enumerate() {
        let (Some(mut version), Some(code)) = (kept.version(*id), codes.get(i)) else {
            continue;
        };
        let count = of_function.entry(version.function).or_default();
        if *count == limits.per_function || code.len() as u64 > left {
            continue;
        }
        *count += 1;
        left -= code.len() as u64;
        version.code = code;
        writer.add_used(&version, *time);
    }
    let Some(name) = writer.write_into(dir, scope) else {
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
