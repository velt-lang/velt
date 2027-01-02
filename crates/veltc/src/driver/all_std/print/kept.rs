//! The list of std's files that its print was made of, kept in the build cache: while each directory has the
//! time it had, its names are the same, and only the files' sizes and times are asked for. Listing the
//! directories and hashing what they have took twice as long as that.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use vpm::probe;

use super::super::Stat;
use super::THREADS;

/// The build cache's kind for the lists, one for each std.
const KIND: &str = "std-list";

const HEADER: &str = "velt-std-list 1";

/// What a directory's part of the list says: its time and its modules. `None` where the list can't tell
/// whether it is as it was: a time too near, a link, a name the text has no place for.
#[derive(Default)]
pub(super) struct Files(Option<(u128, String)>);

impl Files {
    /// Those of a directory of `time`, if that is settled.
    pub(super) fn of(time: Option<u128>) -> Files {
        Files(time.map(|time| (time, String::new())))
    }

    pub(super) fn untold(&mut self) {
        self.0 = None;
    }

    pub(super) fn add(&mut self, name: &OsStr, stat: Stat) {
        let name = name.to_str().filter(|n| !n.contains('\n'));
        match (&mut self.0, name, stat) {
            (Some((_, text)), Some(name), Some((size, time))) => {
                let _ = writeln!(text, "{size} {time} {name}");
            }
            _ => self.untold(),
        }
    }
}

/// The directories' parts, in any order.
#[derive(Default)]
pub(super) struct List {
    text: String,
    dirs: usize,
    untold: bool,
}

impl List {
    pub(super) fn add(&mut self, dir: &Path, files: Files) {
        let dir = dir.to_str().filter(|d| !d.contains('\n'));
        match (dir, files.0) {
            (Some(dir), Some((time, files))) => {
                let _ = write!(self.text, "/{time} {dir}\n{files}");
                self.dirs += 1;
            }
            _ => self.untold = true,
        }
    }

    /// Keeps it at `at` for the next one, with the `print` made of it. Best effort.
    pub(super) fn keep(&self, at: &Path, std: &Path, print: &str) {
        let Some(std) = std.to_str().filter(|_| !self.untold) else {
            return;
        };
        let text = format!("{HEADER}\n{std}\n{print}\n{}end {}\n", self.text, self.dirs);
        if at
            .parent()
            .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
        {
            let _ = crate::driver::stamp::write(at, &text);
        }
    }
}

/// Where the list of the std at `std` is kept; `None` with the build cache off.
pub(super) fn path(std: &Path) -> Option<PathBuf> {
    let root = crate::build_cache::root()?;
    let dir = velt_build_cache::Cache::new(&root, u64::MAX).own_dir(KIND);
    let mut name = velt_build_cache::KeyHasher::new();
    name.part(std.as_os_str().as_encoded_bytes());
    Some(dir.join(name.finish().hex()))
}

/// The print in the list at `at`, if the std at `std` is as the list says.
pub(super) fn holds(at: &Path, std: &Path) -> Option<String> {
    let text = std::fs::read_to_string(at).ok()?;
    let mut lines = text.lines();
    let same = lines.next()? == HEADER && Some(lines.next()?) == std.to_str();
    let print = lines.next().filter(|_| same)?;
    let (mut dirs, mut entries) = (0, vec![]);
    let end = loop {
        let line = lines.next()?;
        if let Some(n) = line.strip_prefix("end ") {
            break n;
        }
        if let Some(dir) = line.strip_prefix('/') {
            let (time, dir) = dir.split_once(' ')?;
            entries.push((None, time.parse().ok()?, dir, ""));
            dirs += 1;
            continue;
        }
        let mut words = line.splitn(3, ' ');
        let (size, time) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
        let &(_, _, dir, _) = entries.last()?;
        entries.push((Some(size), time, dir, words.next()?));
    };
    (end.parse() == Ok(dirs) && lines.next().is_none()).then_some(())?;
    unchanged(&entries).then(|| print.to_string())
}

/// A file's size and time, its directory and its name; or a directory's time and path.
type Entry<'a> = (Option<u64>, u128, &'a str, &'a str);

/// How many entries a thread takes at a time.
const AT_ONCE: usize = 64;

fn unchanged(entries: &[Entry]) -> bool {
    let (next, changed) = (AtomicUsize::new(0), AtomicBool::new(false));
    let run = || {
        let mut path = String::new();
        while !changed.load(Ordering::Relaxed) {
            let from = next.fetch_add(AT_ONCE, Ordering::Relaxed);
            let Some(some) = entries.get(from..) else {
                return;
            };
            for &(size, time, dir, name) in some.iter().take(AT_ONCE) {
                path.clear();
                path.push_str(dir);
                if size.is_some() {
                    path.push(std::path::MAIN_SEPARATOR);
                    path.push_str(name);
                }
                let now = probe::stat(Path::new(&path));
                if !now.is_some_and(|(s, t)| t == time && size.is_none_or(|size| s == size)) {
                    changed.store(true, Ordering::Relaxed);
                }
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(THREADS));
    std::thread::scope(|s| {
        for _ in 1..threads.min(entries.len().div_ceil(AT_ONCE)) {
            // Where none can be started, those there are do it all.
            let _ = std::thread::Builder::new()
                .stack_size(256 << 10)
                .spawn_scoped(s, run);
        }
        run();
    });
    !changed.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::super::{tests::*, walked};
    use super::*;

    /// A std whose files and directories are an hour old, and the list of it.
    fn listed() -> (tempfile::TempDir, PathBuf) {
        let std = std_of(&FILES);
        let at = std.path().join("target/list");
        aged(std.path());
        let (print, list) = walked(std.path()).expect("settled files");
        list.keep(&at, std.path(), &print);
        assert_eq!(holds(&at, std.path()), Some(print));
        (std, at)
    }

    fn aged(dir: &Path) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            if entry.path().is_dir() {
                aged(&entry.path());
            }
        }
        hour_ago(dir);
    }

    /// Each change a walk would see ends the list: in a file, and by the directory's time of what comes, goes
    /// or gets another name.
    #[test]
    fn the_list_holds_until_a_file_or_a_name_changes() {
        type Change = fn(&Path);
        let changes: [Change; 6] = [
            |std| write(std, "b/c.velt", "longer"),
            |std| std::fs::write(std.join("b/x/index.velt"), "b").unwrap(),
            |std| write(std, "b/new.velt", ""),
            |std| write(std, "n/m.velt", ""),
            |std| std::fs::remove_file(std.join("b-d/e.velt")).unwrap(),
            |std| std::fs::rename(std.join("b/c.velt"), std.join("b/d.velt")).unwrap(),
        ];
        for (k, change) in changes.into_iter().enumerate() {
            let (std, at) = listed();
            change(std.path());
            assert_eq!(holds(&at, std.path()), None, "change {k}");
        }
    }

    /// A list cut short, of another std, or of directories changed just now says nothing.
    #[test]
    fn a_list_that_can_not_tell_is_none() {
        let (std, at) = listed();
        assert_eq!(holds(&at, &std.path().join("b")), None);
        let text = std::fs::read_to_string(&at).unwrap();
        std::fs::write(&at, &text[..text.len() / 2]).unwrap();
        assert_eq!(holds(&at, std.path()), None);
        std::fs::remove_file(&at).unwrap();
        write(std.path(), "b/new.velt", "");
        let (print, list) = walked(std.path()).expect("settled files");
        list.keep(&at, std.path(), &print);
        assert!(!at.exists());
    }
}
