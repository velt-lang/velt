//! Change detection for `velt dev` / `velt test --watch`: the exact files the last build read
//! (plus the manifest and lockfile), not a directory tree, so edits to std or path dependencies
//! count and unrelated files don't. A source file (`.velt`, `.ts`, `.tsx`) that appears next to
//! one of them counts too: it may be the module a failed build was missing, which no build has
//! read yet. A file read through a symbolic link counts where it is too (`links`).
//!
//! The operating system reports changes in the watched files' directories (`notify`: inotify,
//! FSEvents, ReadDirectoryChangesW); each report is checked against the file's modification
//! time and length, and where these are as before against the text the last build read (two saves
//! within a tick of the file system's clock), so a report that changed nothing is ignored. Where notifications are not
//! available (or `VELT_DEV_POLL=1`, e.g. on network file systems that don't deliver them), the
//! files' stamps and the directories' source file listings are polled every [`POLL`] instead.
//! A change is reported once the files have been quiet for [`SETTLE`], so an editor's
//! write-rename-touch sequence triggers one rebuild; for a reload into a running program after
//! [`FIRST`], as its host makes sure of what it read before it acts on it (`swap::settled`).
//! A file that holds what the last build read of it is no change, whatever its time says
//! (`contents`). A directory replaced by another under its name (a tool that swaps `src` for a new
//! copy, a branch switch and back) is watched again (`replaced`): the notifications are of the
//! directory, not of its name.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant, SystemTime};

use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher};

mod contents;
mod links;
mod replaced;
mod snapshot;
pub use contents::contents_hash;
pub use snapshot::{Snapshot, SLACK};

use super::handover::ReadFile;

/// Interval between checks.
pub const POLL: Duration = Duration::from_millis(10);
/// Quiet time after the last change before it is reported.
pub const SETTLE: Duration = Duration::from_millis(30);
/// Quiet time before a change is reported for a reload: an editor's truncate and write, or its
/// rename, are over by then nearly always.
pub const FIRST: Duration = Duration::from_millis(2);
/// Set to `1` to poll instead of using the operating system's change notifications.
pub const POLL_ENV: &str = "VELT_DEV_POLL";

/// The watched files and the state each had when last looked at.
pub struct Watcher {
    files: BTreeMap<PathBuf, Option<Stamp>>,
    /// The watched files' directories and the source files each held when last looked at
    /// (polling only; with notifications the operating system reports new files).
    dirs: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// Source files that appeared in a watched directory since the last build, with their stamp
    /// when they appeared (a build that reads one for the first time compares with it).
    appeared: HashMap<PathBuf, Option<Stamp>>,
    /// Change notifications, while they work.
    notifier: Option<Notifier>,
    /// Canonical spellings of the watched files and directories → their keys above
    /// (notifications may name them differently: absolute, through symlinks resolved).
    aliases: HashMap<PathBuf, PathBuf>,
    /// The files the watched ones lead to as symbolic links.
    links: links::Links,
    /// What `aliases` and `links` were made of: most builds read the files the last one did, and to
    /// follow the path of each anew takes longer than a small reload.
    resolved: Option<Resolved>,
    /// Directories whose files are written once, before a build reads them (the package cache:
    /// checksum-verified registry packages), with their canonical spellings. A file there that
    /// the snapshot doesn't cover is compared from the stamp it has when first watched, never
    /// counted as saved during the build because it is recent.
    written_once: Vec<PathBuf>,
    /// What the last build read of the watched files, by hash, where known.
    contents: HashMap<PathBuf, u64>,
    /// The quiet time before a change is reported: [`SETTLE`] or [`FIRST`].
    settle: Duration,
    /// The watched files seen to change since the last build.
    changed: BTreeSet<PathBuf>,
    /// When a change was first seen and not yet reported.
    dirty_since: Option<Instant>,
    /// Last time any file changed (for the settle delay).
    last_change: Option<Instant>,
}

/// The watched files whose paths were followed, and where their directories were ([`canonical`]).
struct Resolved {
    files: Vec<PathBuf>,
    dirs: Vec<Option<PathBuf>>,
}

/// The operating system's change notifications for a set of directories.
struct Notifier {
    watcher: RecommendedWatcher,
    events: Receiver<notify::Result<Event>>,
    /// Taken from `events` by [`Watcher::wait`].
    waiting: Vec<notify::Result<Event>>,
    /// The directories to watch, each with the one that is watched under its name (`None`: there
    /// is none now).
    watched: BTreeMap<PathBuf, Option<replaced::Which>>,
    /// Those of them a notification said were deleted or renamed.
    lost: BTreeSet<PathBuf>,
    /// When they were last looked for under their names, and how long to wait before the next look.
    looked: Instant,
    rest: Duration,
}

/// What a notification says happened to a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// Created, or renamed to this name.
    Appeared,
    /// Deleted, or renamed away from this name.
    Gone,
    /// Anything else (look at the file).
    Changed,
}

/// What identifies a file version: modification time and length (length catches rewrites
/// within the filesystem's timestamp granularity).
type Stamp = (SystemTime, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn is_source(path: &Path) -> bool {
    vpm::sources::is_source_file(path)
}

/// The directory `file` is in.
fn directory(file: &Path) -> PathBuf {
    match file.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// The source files in `dir`.
fn sources_in(dir: &Path) -> BTreeSet<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| is_source(p))
                .collect()
        })
        .unwrap_or_default()
}

/// `path` with its directory resolved (the file itself may no longer exist).
fn canonical(path: &Path) -> Option<PathBuf> {
    if let Ok(full) = std::fs::canonicalize(path) {
        return Some(full);
    }
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
    let dir = std::fs::canonicalize(dir.unwrap_or(Path::new("."))).ok()?;
    Some(dir.join(path.file_name()?))
}

impl Default for Watcher {
    /// Notifications unless they are unavailable or [`POLL_ENV`] asks for polling.
    fn default() -> Watcher {
        let poll = std::env::var_os(POLL_ENV).is_some_and(|v| v == "1");
        Watcher::new(!poll)
    }
}

impl Watcher {
    /// A watcher that uses change notifications when `notify` is set and they are available.
    pub fn new(notify: bool) -> Watcher {
        let notifier = notify.then(Notifier::new).flatten();
        Watcher {
            files: BTreeMap::new(),
            dirs: BTreeMap::new(),
            appeared: HashMap::new(),
            notifier,
            aliases: HashMap::new(),
            links: links::Links::default(),
            resolved: None,
            written_once: Vec::new(),
            contents: HashMap::new(),
            settle: SETTLE,
            changed: BTreeSet::new(),
            dirty_since: None,
            last_change: None,
        }
    }

    /// Whether changes come from operating system notifications (else polling).
    #[cfg(test)]
    pub fn notifies(&self) -> bool {
        self.notifier.is_some()
    }

    /// Files under `dir` are written once, before any build reads them (see `written_once`).
    pub fn written_once(&mut self, dir: &Path) {
        self.written_once.extend(canonical(dir));
        self.written_once.push(dir.to_path_buf());
    }

    /// Whether `path` is under a directory of files written once.
    fn is_written_once(&self, path: &Path) -> bool {
        if self.written_once.is_empty() {
            return false;
        }
        let under = |p: &Path| self.written_once.iter().any(|d| p.starts_with(d));
        under(path) || canonical(path).is_some_and(|c| under(&c))
    }

    /// Watch exactly `paths` from now on, as read by a build that started at `snap`: a file
    /// saved since (during the build) counts as changed right away.
    pub fn set(&mut self, paths: impl IntoIterator<Item = impl Into<ReadFile>>, snap: &Snapshot) {
        self.files.clear();
        self.dirs.clear();
        self.appeared.clear();
        self.dirty_since = None;
        self.last_change = None;
        self.add(paths, snap);
    }

    /// Also watch `paths`, as read by a build that started at `snap` (after a failed build:
    /// the files it read may differ from the last good build's, e.g. a newly added import).
    pub fn add(&mut self, paths: impl IntoIterator<Item = impl Into<ReadFile>>, snap: &Snapshot) {
        self.changed.clear();
        // Only what this build read counts: a file it missed (deleted, and back with the text an
        // earlier build read) is a change.
        self.contents.clear();
        let mut newer = false;
        for file in paths {
            let ReadFile { path: p, contents } = file.into();
            if let Some(hash) = contents {
                self.contents.insert(p.clone(), hash);
            }
            if self.files.contains_key(&p) {
                continue;
            }
            let s = match snap.stamp_of(&p) {
                Some(s) => s,
                // Not in a directory watched before the build: modified around its start
                // may mean saved during the build, unless it is written only once.
                None => {
                    let s = stamp(&p);
                    let recent = !self.is_written_once(&p) && snap.maybe_saved_since(s);
                    if recent && !self.as_read(&p, s) {
                        self.changed.insert(p.clone());
                        newer = true;
                    }
                    s
                }
            };
            self.files.insert(p, s);
        }
        newer |= self.watch_dirs(snap);
        // Anything saved since the snapshot, including files the build read for the first
        // time and modules that appeared while it ran.
        newer |= self.check_all();
        newer |= self.follow_new_links();
        if newer {
            let now = Instant::now();
            self.dirty_since.get_or_insert(now);
            self.last_change = Some(now);
        }
    }

    /// Start watching the directories of the watched files (and stop watching others), with
    /// the source files they held at `snap`. A directory the notifier cannot watch switches the
    /// watcher to polling. Whether a directory the snapshot doesn't cover holds a source file
    /// that may have been saved during the build.
    fn watch_dirs(&mut self, snap: &Snapshot) -> bool {
        let mut newer = false;
        let wanted: BTreeSet<PathBuf> = self.files.keys().map(|f| directory(f)).collect();
        for dir in &wanted {
            if !self.dirs.contains_key(dir) {
                let exempt = self.is_written_once(dir);
                let known = snap.listing(dir).unwrap_or_else(|| {
                    let now = sources_in(dir);
                    newer |= !exempt
                        && (now.iter()).any(|f| {
                            let s = stamp(f);
                            snap.maybe_saved_since(s) && !self.as_read(f, s)
                        });
                    now
                });
                self.dirs.insert(dir.clone(), known);
            }
        }
        self.dirs.retain(|d, _| wanted.contains(d));
        self.follow();
        newer
    }

    /// Follows the paths of the watched files, unless they lead where they did, and has the notifier watch
    /// the directories they are in.
    fn follow(&mut self) {
        let dirs: Vec<Option<PathBuf>> = self.dirs.keys().map(|d| canonical(d)).collect();
        // (A link may lead elsewhere by a directory on its way, which nothing here is told of.)
        let same = self.links.is_empty()
            && (self.resolved.as_ref())
                .is_some_and(|r| r.dirs == dirs && r.files.iter().eq(self.files.keys()));
        if !same {
            self.aliases = self
                .files
                .keys()
                .chain(self.dirs.keys())
                .filter_map(|p| Some((canonical(p)?, p.clone())))
                .filter(|(canon, p)| canon != p)
                .collect();
            self.links = links::Links::of(self.files.keys());
            let files = self.files.keys().cloned().collect();
            self.resolved = Some(Resolved { files, dirs });
        }
        if let Some(notifier) = &mut self.notifier {
            let wanted = self.dirs.keys().cloned().collect();
            let linked = self.links.dirs(&wanted);
            let all = wanted.into_iter().chain(linked).collect();
            match notifier.watch(&all) {
                // What was followed through the ones before may lead elsewhere through these.
                Ok(replaced) if replaced && same => {
                    self.resolved = None;
                    self.follow();
                }
                Ok(_) => {}
                Err(_) => self.notifier = None,
            }
        }
    }

    /// A watched file that is a link since it was last looked at leads elsewhere, whether or not it holds
    /// another text there. Whether a file was saved before that place was watched.
    fn follow_new_links(&mut self) -> bool {
        if self.resolved.is_some() || self.files.is_empty() {
            return false;
        }
        self.follow();
        self.check_all()
    }

    /// Check once; `Some(first change time)` when changes have settled.
    pub fn poll(&mut self) -> Option<Instant> {
        let mut changed = match self.notifier.as_mut().map(Notifier::changed_paths) {
            Some(Ok(paths)) => self.check_paths(paths),
            Some(Err(())) => {
                // Notifications failed (e.g. too many watches): poll from now on.
                self.notifier = None;
                self.check_all()
            }
            None => self.check_all(),
        };
        changed |= self.follow_new_links() | self.check_replaced();
        let now = Instant::now();
        if changed {
            self.dirty_since.get_or_insert(now);
            self.last_change = Some(now);
        }
        match (self.dirty_since, self.last_change) {
            (Some(first), Some(last)) if now.duration_since(last) >= self.settle => {
                self.dirty_since = None;
                Some(first)
            }
            _ => None,
        }
    }

    /// Whether the watched file `path`, last seen with stamp `old`, changed since. `named`: a
    /// notification names it, so one with the same stamp is compared by its text where that is
    /// known, once: a change already seen is not another for the notifications after it.
    fn look(&mut self, path: &Path, old: Option<Stamp>, named: bool) -> bool {
        let new = stamp(path);
        // (One known to be a link is followed by every build.)
        if (named || new != old) && !self.links.has(path) && links::is_link(path) {
            self.resolved = None;
        }
        if new == old {
            let ask = named && new.is_some() && self.contents.contains_key(path);
            if !ask || self.changed.contains(path) || self.as_read(path, new) {
                return false;
            }
            self.changed.insert(path.to_path_buf());
            return true;
        }
        self.files.insert(path.to_path_buf(), new);
        if self.as_read(path, new) {
            self.changed.remove(path);
            return false;
        }
        self.changed.insert(path.to_path_buf());
        true
    }

    /// How long a change must have been quiet before it is reported: [`FIRST`] with `at_once`,
    /// else [`SETTLE`].
    pub fn report_at_once(&mut self, at_once: bool) {
        self.settle = if at_once { FIRST } else { SETTLE };
    }

    /// The watched files seen to change since the last build.
    pub fn changed(&self) -> Vec<PathBuf> {
        self.changed.iter().cloned().collect()
    }

    /// Notifications: whether any of `paths` is a watched file that changed (`look`), or a new
    /// source file in a watched directory.
    /// A file that was deleted and created again (`git stash`, a branch switch) is new again.
    fn check_paths(&mut self, paths: Vec<(Seen, PathBuf)>) -> bool {
        let mut changed = false;
        for (seen, path) in paths {
            for link in self.links.to(&path) {
                if let Some(&old) = self.files.get(&link) {
                    changed |= self.look(&link, old, true);
                }
            }
            let path = self.key(path);
            if let Some(&old) = self.files.get(&path) {
                changed |= self.look(&path, old, true);
                continue;
            }
            if !is_source(&path) {
                continue;
            }
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
            let dir = self.key(dir);
            let (Some(known), Some(name)) = (self.dirs.get_mut(&dir), path.file_name()) else {
                continue;
            };
            let entry = dir.join(name);
            let present = match seen {
                Seen::Appeared => true,
                Seen::Gone => false,
                Seen::Changed => path.exists(),
            };
            if present {
                let new = known.insert(entry.clone());
                changed |= new;
                // Keep its last state, for a build that reads it for the first time.
                if new || self.appeared.contains_key(&entry) {
                    self.appeared.insert(entry.clone(), stamp(&entry));
                }
            } else {
                known.remove(&entry);
            }
        }
        changed
    }

    /// The watched path that `path` (as a notification names it) is.
    fn key(&self, path: PathBuf) -> PathBuf {
        if self.files.contains_key(&path) || self.dirs.contains_key(&path) {
            return path;
        }
        // By its directory first: where the file is a link now, its own path leads to another.
        if let (Some(dir), Some(name)) = (path.parent().and_then(canonical), path.file_name()) {
            let dir = self.aliases.get(&dir).unwrap_or(&dir);
            let file = match dir == Path::new(".") {
                true => PathBuf::from(name),
                false => dir.join(name),
            };
            if self.files.contains_key(&file) {
                return file;
            }
        }
        canonical(&path)
            .and_then(|c| self.aliases.get(&c).cloned())
            .unwrap_or(path)
    }

    /// Polling: every watched file's stamp and every watched directory's source files.
    fn check_all(&mut self) -> bool {
        let mut changed = false;
        // Modules nothing has read yet: their last state, for a build that reads them.
        for (path, last) in self.appeared.iter_mut() {
            *last = stamp(path);
        }
        let files: Vec<_> = self.files.iter().map(|(p, s)| (p.clone(), *s)).collect();
        for (path, old) in files {
            changed |= self.look(&path, old, false);
        }
        // A watched file that appears was counted above (notifications don't list it).
        let files = &self.files;
        for (dir, known) in self.dirs.iter_mut() {
            let now = sources_in(dir);
            let new = now
                .iter()
                .filter(|f| !known.contains(*f) && !files.contains_key(*f));
            for new in new {
                self.appeared.insert(new.clone(), stamp(new));
                changed = true;
            }
            *known = now;
        }
        changed
    }
}

impl Notifier {
    fn new() -> Option<Notifier> {
        let (tx, events) = channel();
        let watcher = notify::recommended_watcher(tx).ok()?;
        Some(Notifier {
            watcher,
            events,
            waiting: vec![],
            watched: BTreeMap::new(),
            lost: BTreeSet::new(),
            looked: Instant::now(),
            rest: replaced::LOOK,
        })
    }

    /// The paths reported since the last call, in order, with what happened to them (reads
    /// are not changes); `Err` when the notifier reported an error and can no longer be
    /// trusted.
    fn changed_paths(&mut self) -> Result<Vec<(Seen, PathBuf)>, ()> {
        let mut paths: Vec<(Seen, PathBuf)> = vec![];
        for event in self.waiting.drain(..).chain(self.events.try_iter()) {
            let event = event.map_err(|_| ())?;
            let seen = match event.kind {
                EventKind::Access(_) => continue,
                EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
                    Seen::Appeared
                }
                EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
                    Seen::Gone
                }
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => {
                    // `paths` is [from, to].
                    let mut it = event.paths.into_iter();
                    paths.extend(it.next().map(|from| (Seen::Gone, from)));
                    paths.extend(it.map(|to| (Seen::Appeared, to)));
                    continue;
                }
                _ => Seen::Changed,
            };
            paths.extend(event.paths.into_iter().map(|p| (seen, p)));
        }
        let gone = paths.iter().filter(|(seen, _)| *seen == Seen::Gone);
        self.lost(gone.map(|(_, path)| path));
        Ok(paths)
    }
}

#[cfg(test)]
mod replaced_tests;
#[cfg(test)]
mod tests;
