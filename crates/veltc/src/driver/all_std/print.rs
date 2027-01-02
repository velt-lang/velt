//! The print of std's files ([`super::StdFiles::print`]), and the same one made without the list: an
//! unchanged build compares it, and asks for the size and time of some two thousand files for it. Each
//! directory has a print of its own, so several threads make them, and in which order doesn't count. What was
//! listed is kept ([`kept`]), so the next one lists nothing.

mod kept;

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::SystemTime;

use velt_build_cache::KeyHasher;
use vpm::sources;

use super::{is_std_module, Stat};

/// The files of one directory: the print of their names, sizes and times.
struct Dir {
    print: KeyHasher,
    now: SystemTime,
    files: kept::Files,
}

impl Dir {
    fn new(now: SystemTime) -> Dir {
        let print = KeyHasher::new();
        Dir {
            print,
            now,
            files: kept::Files::default(),
        }
    }

    /// The next file by name; `None` where its size and time don't tell its contents.
    fn add(&mut self, name: &[u8], stat: Stat) -> Option<()> {
        let (size, time) = stat.filter(|&(_, t)| vpm::probe::is_settled_at(t, self.now))?;
        let mut of = [0; 24];
        of[..8].copy_from_slice(&size.to_le_bytes());
        of[8..].copy_from_slice(&time.to_le_bytes());
        self.print.part(name).part(&of);
        Some(())
    }
}

/// A directory's path, and its print.
type Made = (PathBuf, [u8; 32]);

fn all(std: &Path, mut dirs: Vec<Made>) -> String {
    dirs.sort_unstable();
    let mut h = KeyHasher::new();
    h.part(std.as_os_str().as_encoded_bytes());
    let above = std.as_os_str().len();
    for (dir, print) in &dirs {
        let below = dir.as_os_str().as_encoded_bytes().get(above..);
        h.part(below.unwrap_or_default()).part(print);
    }
    h.finish().hex()
}

/// The print of `files`, the modules of the standard library at `std`, those of a directory in the order of
/// their names.
pub(super) fn of<'a>(std: &Path, files: impl Iterator<Item = (&'a Path, Stat)>) -> Option<String> {
    let now = SystemTime::now();
    let mut dirs: std::collections::HashMap<&Path, Dir> = Default::default();
    for (file, stat) in files {
        let dir = dirs.entry(file.parent()?).or_insert_with(|| Dir::new(now));
        dir.add(file.file_name()?.as_encoded_bytes(), stat)?;
    }
    let made = (dirs.into_iter()).map(|(path, dir)| (path.to_path_buf(), dir.print.finish().0));
    let print = all(std, made.collect());
    if let Some(at) = kept::path(std) {
        kept::drop_other(&at, &print);
    }
    Some(print)
}

/// More threads than this wait for each other in the file system.
const THREADS: usize = 4;

/// What the threads share: the directories still to be listed, how many are being listed, and what was made.
#[derive(Default)]
struct Work {
    todo: Vec<PathBuf>,
    busy: usize,
    made: Vec<Made>,
    failed: bool,
    list: kept::List,
}

/// The print of the standard library at `std` as it is now: as [`of`] its list.
pub(crate) fn now(std: &Path) -> Option<String> {
    let at = kept::path(std);
    if let Some(print) = at.as_deref().and_then(|at| kept::holds(at, std)) {
        return Some(print);
    }
    let (print, list) = walked(std)?;
    if let Some(at) = at {
        list.keep(&at, std, &print);
    }
    Some(print)
}

/// The same by a walk over its directories, with the list of them.
fn walked(std: &Path) -> Option<(String, kept::List)> {
    walked_at(std, SystemTime::now())
}

/// [`walked`] with the time it is.
fn walked_at(std: &Path, now: SystemTime) -> Option<(String, kept::List)> {
    let work = Mutex::new(Work {
        todo: vec![std.to_path_buf()],
        ..Work::default()
    });
    let more = Condvar::new();
    let lock = || work.lock().unwrap_or_else(PoisonError::into_inner);
    let run = || loop {
        let mut w = lock();
        while w.todo.is_empty() && w.busy > 0 && !w.failed {
            w = more.wait(w).unwrap_or_else(PoisonError::into_inner);
        }
        let Some(dir) = w.todo.pop().filter(|_| !w.failed) else {
            return;
        };
        w.busy += 1;
        drop(w);
        let listed = list(&dir, dir != std, now);
        let mut w = lock();
        w.busy -= 1;
        match listed {
            Some(listed) => {
                w.list.add(&dir, listed.files);
                w.made.extend(listed.print.map(|p| (dir, p)));
                w.todo.extend(listed.below);
            }
            None => w.failed = true,
        }
        drop(w);
        more.notify_all();
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(THREADS));
    std::thread::scope(|s| {
        for _ in 1..threads {
            // Where none can be started, those there are do it all.
            let _ = std::thread::Builder::new()
                .stack_size(256 << 10)
                .spawn_scoped(s, run);
        }
        run();
    });
    let work = work.into_inner().unwrap_or_else(PoisonError::into_inner);
    (!work.failed).then(|| (all(std, work.made), work.list))
}

/// What a directory has.
struct Listed {
    /// The print of its modules, if it has any.
    print: Option<[u8; 32]>,
    /// The directories in it that a walk for source files enters.
    below: Vec<PathBuf>,
    files: kept::Files,
}

/// What `dir` has: nothing where it is a package of its own (`below` std). `None` where the print can't be made.
fn list(dir: &Path, below: bool, now: SystemTime) -> Option<Listed> {
    // Before it is listed: what comes into it from here on gives it a later time.
    let time = kept::dir_time(dir).filter(|&t| vpm::probe::is_settled_at(t, now));
    let entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    let mut entries: Vec<_> = (entries.into_iter()).map(|e| (e.file_name(), e)).collect();
    let package = |(name, _): &(std::ffi::OsString, _)| {
        name.to_str().is_some_and(sources::is_manifest_name) && dir.join(name).is_file()
    };
    if below && entries.iter().any(package) {
        return Some(Listed {
            print: None,
            below: vec![],
            files: kept::Files::of(time),
        });
    }
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let (mut print, mut dirs, mut any) = (Dir::new(now), vec![], false);
    print.files = kept::Files::of(time);
    for (name, entry) in entries {
        let link = entry.file_type().map_or(true, |t| t.is_symlink());
        if link {
            print.files.untold();
        }
        let is_dir = match link {
            true => entry.path().is_dir(),
            false => entry.file_type().is_ok_and(|t| t.is_dir()),
        };
        if is_dir {
            if !link && name.to_str().is_some_and(sources::walks_into_name) {
                dirs.push(entry.path());
            }
            continue;
        }
        if !sources::walk_keeps(&name.to_string_lossy()) || !is_std_module(&name) {
            continue;
        }
        let stat = match entry.metadata() {
            Ok(m) if !m.is_symlink() => vpm::probe::stat_of(&m),
            _ => vpm::probe::stat(&entry.path()),
        };
        print.add(name.as_encoded_bytes(), stat)?;
        print.files.add(&name, stat);
        any = true;
    }
    Some(Listed {
        print: any.then(|| print.print.finish().0),
        below: dirs,
        files: print.files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A std whose files are an hour old.
    pub(super) fn std_of(files: &[&str]) -> tempfile::TempDir {
        let std = tempfile::tempdir().unwrap();
        files.iter().for_each(|file| write(std.path(), file, "a"));
        std
    }

    pub(super) fn write(std: &Path, file: &str, text: &str) {
        let path = std.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        hour_ago(&path);
    }

    pub(super) fn hour_ago(path: &Path) {
        set_time(
            path,
            SystemTime::now() - std::time::Duration::from_secs(3600),
        );
    }

    pub(super) fn set_time(path: &Path, time: SystemTime) {
        let mut open = std::fs::File::options();
        // A directory can't be opened for writing.
        #[cfg(unix)]
        open.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const BACKUP_SEMANTICS: u32 = 0x0200_0000;
            open.write(true).custom_flags(BACKUP_SEMANTICS);
        }
        open.open(path).unwrap().set_modified(time).unwrap();
    }

    pub(super) const FILES: [&str; 12] = [
        "imports.velt",
        "a.velt",
        "a.test.velt",
        "a.ts",
        "b/c.velt",
        "b/x.velt",
        "b/x/index.velt",
        "b-d/e.velt",
        "empty/note.txt",
        "target/t.velt",
        ".hidden/h.velt",
        "nested/package.velt",
    ];

    #[test]
    fn the_print_made_without_the_list_is_the_list_s() {
        let std = std_of(&FILES);
        write(std.path(), "nested/n.velt", "a");
        let listed = || super::super::list_std(std.path(), |_| None).unwrap();
        let now = |std: &Path| walked(std).map(|(print, _)| print);
        let print = now(std.path()).expect("settled files");
        assert_eq!(listed().print.as_ref(), Some(&print));
        assert_eq!(listed().files.len(), 5);
        for (file, text) in [
            ("b/x/index.velt", "longer"),
            ("b/new.velt", ""),
            ("n/m.velt", ""),
        ] {
            write(std.path(), file, text);
            let changed = now(std.path()).expect("settled files");
            assert_ne!(changed, print, "{file}");
            assert_eq!(listed().print, Some(changed), "{file}");
        }
        // No module of std.
        let before = now(std.path());
        write(std.path(), "b/more.test.velt", "");
        write(std.path(), "nested/more.velt", "");
        assert_eq!(now(std.path()), before);
        // A file of one directory in another.
        std::fs::rename(std.path().join("b/c.velt"), std.path().join("b-d/c.velt")).unwrap();
        assert_ne!(now(std.path()), before);
    }

    #[test]
    fn a_std_changed_just_now_or_gone_has_no_print() {
        let std = std_of(&FILES);
        std::fs::write(std.path().join("b/c.velt"), "b").unwrap();
        assert_eq!(walked(std.path()).map(|(print, _)| print), None);
        assert_eq!(
            super::super::list_std(std.path(), |_| None).unwrap().print,
            None
        );
        assert!(walked(&std.path().join("none")).is_none());
    }
}
