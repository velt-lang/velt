//! Whether everything a stamp records is as it was. Each entry asks the file system something, which is what
//! an unchanged build waits for: several threads ask, and nothing is asked that another entry tells.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use velt_build_cache::Key;
use vpm::probe::{self, Kind};

use super::{dir_table, HEADER};

/// An entry: what it says, and its path, in directory `dir` of the stamp's table or whole.
struct Entry<'a> {
    head: &'a str,
    dir: Option<usize>,
    name: &'a str,
}

/// The fewest entries for more than one thread, how many threads, and how many entries one takes at a time.
const MANY: usize = 64;
const THREADS: usize = 4;
const AT_ONCE: usize = 16;

/// The entries of a stamp that are to be checked, with what they are checked against.
struct Checked<'a> {
    dirs: &'a [&'a str],
    entries: Vec<Entry<'a>>,
    /// When the stamp was written.
    written: Option<u128>,
    output: Option<&'a probe::Output>,
}

/// [`super::check`], with what [`super::read`] needs too: the std cache's objects (the `std` entries) and the
/// system libraries of the program's C functions.
pub(super) fn check_all(
    text: &str,
    key: &Key,
    written: Option<u128>,
    output: Option<&probe::Output>,
) -> Option<(usize, Vec<PathBuf>, Vec<String>)> {
    let mut lines = text.lines();
    (lines.next()? == HEADER).then_some(())?;
    (lines.next()?.strip_prefix("key ")? == key.hex()).then_some(())?;
    let objects = lines.next()?.strip_prefix("objects ")?.parse().ok()?;
    lines.next()?.strip_prefix("outside ")?;
    let c_libs = lines.next()?.strip_prefix("c-libs ")?;
    let c_libs = c_libs.split_whitespace().map(String::from).collect();
    let (dirs, first) = dir_table(&mut lines);
    let mut rest = first.into_iter().chain(lines);
    let mut entries = vec![];
    loop {
        let line = rest.next()?;
        if let Some(n) = line.strip_prefix("end ") {
            // Whole: as many entries as it says, and nothing after.
            (n.parse() == Ok(entries.len()) && rest.next().is_none()).then_some(())?;
            break;
        }
        let (head, path) = line.split_once('\t')?;
        entries.push(match path.strip_prefix('~') {
            Some(short) => {
                let (n, name) = short.split_once('/')?;
                let dir = n.parse().ok().filter(|&n| n < dirs.len())?;
                let dir = Some(dir);
                Entry { head, dir, name }
            }
            None => Entry {
                head,
                dir: None,
                name: path,
            },
        });
    }
    let of = |kind: &'static str| {
        let of = entries.iter().filter(move |e| e.is(kind));
        of.map(|e| e.path(&dirs)).collect::<Vec<_>>()
    };
    let (std, trees) = (of("std"), of("std-tree"));
    leave_out_told(&mut entries, &dirs, &trees);
    let checked = Checked {
        dirs: &dirs,
        entries,
        written,
        output,
    };
    checked.hold().then_some((objects, std, c_libs))
}

/// Take out of `entries` what the others tell: of std at one of `trees`, whose print is of each module's name,
/// size and time, all but its other files; and that a path is a file, where its contents are checked.
fn leave_out_told(entries: &mut Vec<Entry>, dirs: &[&str], trees: &[PathBuf]) {
    let in_tree: Vec<bool> = (dirs.iter())
        .map(|dir| trees.iter().any(|tree| Path::new(dir).starts_with(tree)))
        .collect();
    let files: HashSet<(usize, &str)> = (entries.iter())
        .filter(|e| e.is("file"))
        .filter_map(|e| Some((e.dir?, e.name)))
        .collect();
    entries.retain(|e| {
        let Some(dir) = e.dir else { return true };
        if in_tree[dir] && !e.is("std-tree") {
            return e.is("file") && !crate::driver::all_std::is_std_module(e.name.as_ref());
        }
        e.head != "probe f" || !files.contains(&(dir, e.name))
    });
}

impl Entry<'_> {
    fn is(&self, kind: &str) -> bool {
        (self.head.strip_prefix(kind)).is_some_and(|rest| rest.starts_with(' '))
    }

    fn path(&self, dirs: &[&str]) -> PathBuf {
        match self.dir {
            Some(n) => Path::new(dirs[n]).join(self.name),
            None => PathBuf::from(self.name),
        }
    }
}

impl Checked<'_> {
    /// Is every entry as it was?
    fn hold(&self) -> bool {
        let (next, changed) = (AtomicUsize::new(0), AtomicBool::new(false));
        let run = || {
            // One buffer for every path: this runs over every entry of every unchanged build. Entries come in
            // runs from one directory, so its text stays while the next is in the same (`last`: its number,
            // and where the name starts).
            let (mut buf, mut last) = (String::new(), None);
            while !changed.load(Ordering::Relaxed) {
                let from = next.fetch_add(AT_ONCE, Ordering::Relaxed);
                let Some(some) = self.entries.get(from..) else {
                    return;
                };
                for e in some.iter().take(AT_ONCE) {
                    let path = match e.dir {
                        Some(n) => {
                            match last {
                                Some((at, len)) if at == n => buf.truncate(len),
                                _ => {
                                    buf.clear();
                                    buf.push_str(self.dirs[n]);
                                    buf.push(std::path::MAIN_SEPARATOR);
                                    last = Some((n, buf.len()));
                                }
                            }
                            buf.push_str(e.name);
                            Path::new(buf.as_str())
                        }
                        None => Path::new(e.name),
                    };
                    if self.holds(e.head, path) != Some(true) {
                        changed.store(true, Ordering::Relaxed);
                        return;
                    }
                }
            }
        };
        let threads = match self.entries.len() < MANY {
            true => 1,
            false => std::thread::available_parallelism().map_or(1, |n| n.get().min(THREADS)),
        };
        std::thread::scope(|s| {
            for _ in 1..threads {
                // Where none can be started, those there are do it all.
                let _ = std::thread::Builder::new().spawn_scoped(s, run);
            }
            run();
        });
        !changed.load(Ordering::Relaxed)
    }

    /// Is what `head` says of `path` still so?
    fn holds(&self, head: &str, path: &Path) -> Option<bool> {
        let mut fields = head.split(' ');
        Some(match fields.next()? {
            "file" => {
                let hash = fields.next()?;
                let recorded = fields.next().zip(fields.next());
                file_unchanged(path, hash, recorded, self.written)
            }
            "c-file" => crate::native::c_stamp_entry_holds(path, fields.next()?),
            "dir" => probe::listing_holds(path, fields.next()?, self.output),
            "probe" => {
                let mut letter = fields.next()?.chars();
                Some(Kind::of(path)) == letter.next().and_then(Kind::from_letter)
            }
            "real" => probe::resolved_hash(path) == fields.next()?,
            "std-tree" => {
                crate::driver::all_std::std_print(path).as_deref() == Some(fields.next()?)
            }
            "link" | "std" => {
                let rest: Vec<&str> = fields.collect();
                let now = probe::stat(path).map(|(n, t)| format!("{n} {t}"));
                now.as_deref().unwrap_or("-") == rest.join(" ")
            }
            _ => false,
        })
    }
}

/// Whether file `path` still has contents of hash `hash`: without hashing it when it has the
/// size and time `recorded` when it was read, and that time is older than the stamp's.
fn file_unchanged(
    path: &Path,
    hash: &str,
    recorded: Option<(&str, &str)>,
    written: Option<u128>,
) -> bool {
    let Some(now) = probe::stat(path) else {
        return false;
    };
    let same = recorded.is_some_and(|(size, time)| {
        (size.parse(), time.parse()) == (Ok(now.0), Ok(now.1)) && written.is_some_and(|w| now.1 < w)
    });
    same || std::fs::read(path).is_ok_and(|bytes| probe::content_hash(&bytes) == hash)
}
