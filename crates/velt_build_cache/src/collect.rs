//! Keeping the cache under its limit: when a command that stored something looks at the entries, and
//! which go ([`Cache::collect_garbage_if_due`]).

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

use crate::{files, hosts, limit, minutes, pack, Cache, Usage, STALE_TEMP, STAMP};

/// How often [`Cache::collect_garbage_if_due`] looks at the cache's size.
pub(crate) const GC_EVERY: Duration = Duration::from_secs(60 * 60);
/// How long the count of a cache under its limit is believed before every entry is looked at again.
const LOOK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// What [`Cache::survey`] found.
#[derive(Default)]
struct Survey {
    usage: Usage,
    /// Of each entry: the time of its last use (minutes since 1970) and its bytes.
    items: Vec<(u32, u64)>,
}

impl Cache {
    /// [`Self::collect_garbage`] when this process stored anything and the cache is over its limit,
    /// as the processes sharing it count together, or nobody has looked at each entry for a day
    /// ([`LOOK_EVERY`]): a build that is killed leaves entries it didn't count. In between, once an
    /// hour, only the packs are tidied, which costs the same however full the cache is ([`Self::tidy`]).
    /// A collection another process has started is waited for, then looked at again. Where the
    /// count can't be kept, each hourly look is at every entry. A root that isn't marked as a cache is left
    /// alone, its count too: a collection there finds nothing, whatever the root holds.
    pub fn collect_garbage_if_due(&self) -> Option<(Usage, Usage)> {
        let grown = self.grown.swap(0, Ordering::Relaxed) + self.own_grown();
        if grown == 0 && self.written() == 0 {
            return None;
        }
        self.mark();
        if !self.is_cache() {
            return None;
        }
        let stamp = self.dir.join("gc-stamp");
        let collected = || fs::metadata(&stamp).and_then(|m| m.modified()).ok();
        if collected().is_none() {
            // The other layouts' directories go now, and the clock starts.
            self.remove_other_layouts();
            let _ = fs::write(&stamp, STAMP);
        }
        let is_over = |size: &Option<limit::Size>| size.is_some_and(|s| s.is_over(self.limit));
        let due = |size: &Option<limit::Size>| {
            is_over(size) || collected().is_some_and(|t| t.elapsed().unwrap_or_default() > GC_EVERY)
        };
        let size = limit::add(&self.dir, grown);
        // A cache without a count is measured, once: by the process that could start one.
        let measure = size.is_none() && limit::start(&self.dir, false);
        if !measure && !due(&size) {
            return None;
        }
        let _collecting = limit::collecting(&self.dir);
        let size = limit::read(&self.dir);
        if !measure && !due(&size) {
            return None;
        }
        let _ = fs::write(&stamp, STAMP);
        let known = size.is_some_and(|s| s.is_known_under(self.limit, LOOK_EVERY));
        if !measure && !is_over(&size) && known {
            self.tidy();
            return None;
        }
        let (before, after) = self.collect_garbage(self.limit);
        limit::settle(&self.dir, size, before.bytes, after.bytes);
        Some((before, after))
    }

    /// Remove other layout versions and leftover temporary files; then, if the cache takes more
    /// than `limit` bytes, the entries used least recently until it takes at most three quarters
    /// of it, but for the files handed out in the last hour ([`HANDED_OUT`]). Packs that hold much
    /// unreferenced data are rewritten. Returns the usage before and
    /// after.
    pub fn collect_garbage(&self, limit: u64) -> (Usage, Usage) {
        if !self.is_cache() {
            return (Usage::default(), Usage::default());
        }
        self.remove_other_layouts();
        let found = self.survey(true);
        let before = found.usage;
        let mut items = found.items;
        let mut cutoff = 0;
        if before.bytes > limit {
            // What the files take beyond their entries (partly used blocks, index files) stays
            // whatever is removed, so the entries must fit in the rest.
            let mut left: u64 = items.iter().map(|i| i.1).sum();
            let overhead = before.bytes.saturating_sub(left);
            let target = (limit / 4 * 3).saturating_sub(overhead);
            items.sort_unstable();
            for (time, size) in items {
                if left <= target {
                    break;
                }
                left = left.saturating_sub(size);
                cutoff = time + 1;
            }
        }
        let packed = self.tidy_from(cutoff);
        if cutoff == 0 {
            // Nothing else was removed: another look at every entry would find the same.
            let bytes = (before.bytes + packed.1).saturating_sub(packed.0);
            #[cfg(test)]
            crate::limit_tests::others_store();
            return (before, Usage { bytes, ..before });
        }
        for kind in self.kinds() {
            let handed_out = self.files_dir(&kind);
            for path in self.entry_files(&kind) {
                let used = fs::metadata(&path).map(|m| files::used(&path, &m));
                if files::is_sidecar(&path) || !used.is_ok_and(|t| minutes(t) < cutoff) {
                    continue;
                }
                match path.starts_with(&handed_out) {
                    true => files::collect_file(&handed_out, &path),
                    false => drop(fs::remove_file(&path)),
                }
            }
        }
        for host in hosts::all(&self.root) {
            if minutes(host.used) < cutoff {
                hosts::collect(&host.dir);
            }
        }
        #[cfg(test)]
        crate::limit_tests::others_store();
        (before, self.usage())
    }

    /// Sort the indexes of the packs and rewrite those that hold much unreferenced data: a few
    /// files per kind, however many entries there are.
    fn tidy(&self) {
        self.remove_other_layouts();
        self.tidy_from(0);
    }

    /// [`Self::tidy`], without the packed entries used before `cutoff` (minutes). The bytes the
    /// packs took before and take now.
    fn tidy_from(&self, cutoff: u32) -> (u64, u64) {
        let mut bytes = (0, 0);
        for kind in self.kinds() {
            let packs = self.packs(&kind);
            bytes.0 += packs.disk_bytes();
            for n in 0..pack::SHARDS {
                let _ = packs.compact(n, cutoff);
            }
            bytes.1 += packs.disk_bytes();
        }
        bytes
    }

    /// Look at every entry once: what they take, and when each was used last. `clean`: temporary
    /// files a stopped process left go.
    fn survey(&self, clean: bool) -> Survey {
        let mut all = Survey::default();
        let now = SystemTime::now();
        let is_stale = |t: SystemTime| now.duration_since(t).unwrap_or_default() > STALE_TEMP;
        for host in hosts::all(&self.root) {
            all.usage.entries += 1;
            all.usage.bytes += host.bytes;
            all.items.push((minutes(host.used), host.bytes));
        }
        for kind in self.kinds() {
            // A shard rewrite that stopped (or whose rename failed) leaves its temporary files.
            let beside_packs = match clean {
                true => files::files_in(&self.dir.join(&kind)),
                false => vec![],
            };
            for path in beside_packs.iter().filter(|p| files::is_temp(p)) {
                let time = fs::metadata(path).and_then(|m| m.modified());
                if time.is_ok_and(is_stale) {
                    let _ = fs::remove_file(path);
                }
            }
            let packs = self.packs(&kind);
            all.usage.bytes += packs.disk_bytes();
            for (_, entries) in packs.scan() {
                all.usage.entries += entries.len() as u64;
                let record = pack::RECORD as u64;
                let sizes = entries
                    .values()
                    .map(|e| (e.time, u64::from(e.len) + record));
                all.items.extend(sizes);
            }
            let paths: HashSet<PathBuf> = self.entry_files(&kind).into_iter().collect();
            for path in &paths {
                // A sidecar is looked at with its file, or by itself when that is gone.
                if files::is_sidecar(path) && paths.contains(&path.with_extension("")) {
                    continue;
                }
                #[cfg(test)]
                self.looked_at.fetch_add(1, Ordering::Relaxed);
                let Ok(meta) = fs::metadata(path) else {
                    continue;
                };
                if files::is_temp(path) {
                    if clean && meta.modified().is_ok_and(is_stale) {
                        let _ = fs::remove_file(path);
                    }
                    continue;
                }
                all.usage.bytes += files::disk_size(&meta);
                if files::is_sidecar(path) {
                    continue;
                }
                all.usage.entries += 1;
                // The sidecar goes with its file, and counts as overhead.
                let side = files::sidecar_of(path);
                all.usage.bytes += side.as_ref().map_or(0, files::disk_size);
                let used = side.unwrap_or_else(|| meta.clone()).modified();
                let used = used.unwrap_or(SystemTime::UNIX_EPOCH);
                all.items.push((minutes(used), files::disk_size(&meta)));
            }
        }
        all
    }

    /// Entries and the disk space of the cache.
    pub fn usage(&self) -> Usage {
        self.survey(false).usage
    }
}
