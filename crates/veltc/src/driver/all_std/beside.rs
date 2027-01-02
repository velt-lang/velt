//! The listing of std beside the load. A program checked from std's unit needs the unit's key, which is
//! of every file of std: asking for the size and time of each takes a third of the time of the load,
//! which needs one processor. So it begins before the load, on a thread of its own, and is taken after
//! it only if std is still what was listed (#7066).

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{is_std_module, list_std, list_std_told, Stat, StdFiles};
use crate::driver::BuildError;

/// The files of std of a session: listed ([`std_files_once`]), or being listed beside its load
/// ([`StdList::begin`]).
#[derive(Default)]
pub struct StdList {
    known: Option<std::sync::Arc<StdFiles>>,
    begun: Option<Begun>,
}

/// A listing on a thread of its own: `None` where it failed.
type Begun = std::thread::JoinHandle<Option<Beside>>;

/// A listing made beside the load, with what tells whether std was the same when the load was through.
struct Beside {
    files: StdFiles,
    /// The import map, and each directory as it was before it was listed: a file added to one, taken
    /// away or renamed gives it another time.
    stats: Vec<(PathBuf, Stat)>,
    /// What it looked at, for the build's recording (`vpm::probe::record`).
    seen: vpm::probe::Seen,
}

impl Beside {
    /// The listing of `std`, begun at `now`.
    fn of(std: &Path, now: SystemTime) -> Option<Self> {
        let imports = std.join(vpm::imports::STD_IMPORTS_FILE);
        let mut stats = vec![(imports.clone(), vpm::probe::stat(&imports))];
        let entering = &mut |dir: &Path| stats.push((dir.to_path_buf(), vpm::probe::stat(dir)));
        let files = list_std_told(std, |_| None, entering).ok()?;
        // One changed so shortly before `now` may be changed again without its time telling, and a file system that
        // keeps no time for a directory gives none, or 1970.
        let tells = |stat: &Stat| {
            stat.is_some_and(|(_, time)| time > 0 && vpm::probe::is_settled_at(time, now))
        };
        let seen = Default::default();
        (stats.iter().all(|(_, stat)| tells(stat))).then_some(Beside { files, stats, seen })
    }

    /// Is the listing still of `std`, and as the load found it?
    fn holds(&self, std: &Path) -> bool {
        // (Where nothing is kept of what the load asked, it can't be compared.)
        let as_asked = vpm::steady::asked(|found, missed| self.as_asked(std, found, missed));
        self.files.root == std
            && as_asked == Some(true)
            && (self.stats.iter()).all(|(path, stat)| vpm::probe::stat(path) == *stat)
    }

    /// The load asked for some of the files of std: each it found has to be the one listed, and none it
    /// didn't find may be listed. (The folders' times say so too, where the file system keeps them.)
    fn as_asked(
        &self,
        std: &Path,
        found: &HashMap<OsString, (u64, u128)>,
        missed: &HashSet<OsString>,
    ) -> bool {
        let (std, imports) = (
            std.as_os_str().as_encoded_bytes(),
            self.stats[0].0.as_os_str(),
        );
        let of_std = |file: &&OsString| {
            let below = file.as_encoded_bytes().strip_prefix(std);
            below.is_some_and(|rest| {
                rest.first()
                    .is_some_and(|&b| std::path::is_separator(b.into()))
            }) && is_std_module(file)
                && file.as_os_str() != imports
        };
        let mut listed = 0;
        for (file, stat) in &self.files.files {
            let file = file.as_os_str();
            // (One missed first and found later, too: the load took another file for it.)
            if missed.contains(file) {
                return false;
            }
            match found.get(file) {
                Some(asked) if Some(*asked) != *stat => return false,
                Some(_) => listed += 1,
                None => {}
            }
        }
        listed == found.keys().filter(of_std).count()
    }
}

/// The fewest processors for a listing beside the load: with fewer it would only take the load's time.
const LISTS_BESIDE: usize = 3;

impl StdList {
    /// The list, made now if it wasn't: the one begun beside the load, where it holds.
    pub(in crate::driver) fn once(
        &mut self,
        std: &Path,
    ) -> Result<std::sync::Arc<StdFiles>, BuildError> {
        if let Some(known) = self.known.as_ref().filter(|f| f.root == std) {
            return Ok(known.clone());
        }
        let files = match self.begun(std) {
            Some(files) => files,
            None => list_std(std, vpm::steady::known_stat)?,
        };
        let files = std::sync::Arc::new(files);
        self.known = Some(files.clone());
        Ok(files)
    }

    /// The list, if it was made.
    pub(in crate::driver) fn known(&self) -> Option<&StdFiles> {
        self.known.as_deref()
    }

    /// Begins to list std for a program that is about to be loaded for std's unit, whose key is of every
    /// file of std: the load takes several times as long as the listing, and needs one processor.
    pub(in crate::driver) fn begin(&mut self) {
        let processors = std::thread::available_parallelism().map_or(1, |n| n.get());
        if let Some(std) = crate::driver::loader::std_root().filter(|_| processors >= LISTS_BESIDE)
        {
            self.begin_at(std);
        }
    }

    fn begin_at(&mut self, std: PathBuf) {
        if self.known.is_some() || self.begun.is_some() {
            return;
        }
        let mut carried = vpm::probe::carry();
        let list = move || {
            let Some(carried) = &mut carried else {
                return Beside::of(&std, SystemTime::now());
            };
            let (beside, seen) = carried.record(|| Beside::of(&std, SystemTime::now()));
            Some(Beside { seen, ..beside? })
        };
        let thread = std::thread::Builder::new().stack_size(256 << 10);
        self.begun = thread.spawn(list).ok();
    }

    /// The files of the listing begun, if it holds after the load ([`Beside::holds`]); else std is to be
    /// listed again.
    fn begun(&mut self, std: &Path) -> Option<StdFiles> {
        let beside = self.begun.take()?.join().ok()??;
        if !beside.holds(std) {
            return None;
        }
        vpm::probe::merge(beside.seen);
        Some(beside.files)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A std of a few files, all of them and its directories from an hour ago, and what a listing begun
    /// before `load` gives after it.
    struct Listed(tempfile::TempDir);

    impl Listed {
        fn new(files: &[&str]) -> Self {
            let std = Listed(tempfile::tempdir().unwrap());
            for file in files {
                let path = std.0.path().join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "a").unwrap();
            }
            std.age(std.0.path());
            std
        }

        fn age(&self, path: &Path) {
            let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
            let below: Vec<PathBuf> = entries.map(|e| e.path()).collect();
            below.iter().for_each(|path| self.age(path));
            let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
            let file = std::fs::File::open(path).unwrap();
            file.set_modified(hour_ago).unwrap();
        }

        fn beside(&self, load: impl FnOnce(&Path)) -> Option<StdFiles> {
            let root = self.0.path();
            let mut list = StdList::default();
            list.begin_at(root.to_path_buf());
            while !list.begun.as_ref().unwrap().is_finished() {
                std::thread::yield_now();
            }
            vpm::steady::while_files_stay(|| {
                load(root);
                list.begun(root)
            })
        }
    }

    const FEW: [&str; 5] = [
        "imports.velt",
        "a.velt",
        "b/c.velt",
        "b/x.velt",
        "b/x/index.velt",
    ];

    #[test]
    fn a_listing_beside_the_load_is_the_one_after_it() {
        let std = Listed::new(&FEW);
        let listed = std.beside(|root| assert!(vpm::steady::is_file(&root.join("a.velt"))));
        let after = list_std(std.0.path(), |_| None).unwrap();
        let listed = listed.expect("nothing changed");
        assert_eq!((&listed.files, &listed.print), (&after.files, &after.print));
        assert_eq!(listed.files.len(), 4);
    }

    /// What changes while the program is loaded: the listing isn't taken.
    #[test]
    fn a_listing_beside_the_load_is_not_taken_for_another_std() {
        let is_file = |path: &Path| vpm::steady::is_file(path);
        let taken = |load: &dyn Fn(&Path)| Listed::new(&FEW).beside(load).is_some();
        assert!(taken(&|_| ()));
        assert!(!taken(&|std| {
            std::fs::write(std.join("b/c.velt"), "longer").unwrap();
            assert!(is_file(&std.join("b/c.velt")));
        }));
        // The import the load took another file for: it was listed, and is no more.
        assert!(!taken(&|std| {
            std::fs::remove_file(std.join("b/x.velt")).unwrap();
            assert!(!is_file(&std.join("b/x.velt")));
            assert!(is_file(&std.join("b/x/index.velt")));
        }));
        assert!(!taken(&|std| {
            std::fs::rename(std.join("b/x.velt"), std.join("b/y.velt")).unwrap();
        }));
        assert!(!taken(
            &|std| std::fs::write(std.join("b/x/new.velt"), "").unwrap()
        ));
        assert!(!taken(
            &|std| std::fs::create_dir(std.join("b/x/y")).unwrap()
        ));
        assert!(!taken(&|std| {
            std::fs::write(std.join("imports.velt"), "other").unwrap();
        }));
    }

    /// What the load found and missed is compared by itself too: not every file system keeps the time a
    /// directory was changed.
    #[test]
    fn a_listing_beside_the_load_is_compared_with_what_the_load_asked() {
        let std = Listed::new(&FEW);
        let root = std.0.path();
        let beside = Beside::of(root, SystemTime::now()).expect("a listing");
        let stat = |file: &str| {
            let path = root.join(file);
            (
                path.clone().into_os_string(),
                vpm::probe::stat(&path).unwrap(),
            )
        };
        let holds = |found: Vec<(OsString, (u64, u128))>, missed: &[&str]| {
            let missed = missed.iter().map(|file| root.join(file).into_os_string());
            beside.as_asked(root, &found.into_iter().collect(), &missed.collect())
        };
        assert!(holds(vec![], &[]));
        assert!(holds(
            vec![stat("a.velt"), stat("imports.velt")],
            &["b/none.velt"]
        ));
        assert!(
            !holds(vec![stat("b/x/index.velt")], &["b/x.velt"]),
            "listed, not found"
        );
        let both = vec![stat("b/x.velt"), stat("b/x/index.velt")];
        assert!(!holds(both, &["b/x.velt"]), "missed, then found");
        assert!(!holds(vec![(stat("a.velt").0, (7, 7))], &[]), "another one");
        let new = (root.join("new.velt").into_os_string(), (1, 1));
        assert!(!holds(vec![new], &[]), "found, not listed");
        let beside_std = (
            OsString::from(format!("{}x/a.velt", root.display())),
            (1, 1),
        );
        assert!(holds(vec![beside_std], &[]), "no file of std");
    }

    /// A directory changed just before the listing began isn't trusted, however long the listing takes.
    #[test]
    fn a_listing_beside_the_load_trusts_times_as_of_its_beginning() {
        let std = Listed::new(&FEW);
        let root = std.0.path();
        let (_, changed) = vpm::probe::stat(&root.join("b")).unwrap();
        let after = |millis: u64| {
            let now = std::time::Duration::from_nanos(changed as u64);
            SystemTime::UNIX_EPOCH + now + std::time::Duration::from_millis(millis)
        };
        assert!(Beside::of(root, after(100)).is_none());
        assert!(Beside::of(root, after(60_000)).is_some());
    }

    #[test]
    fn a_std_whose_directories_have_no_time_is_not_listed_beside_the_load() {
        let std = Listed::new(&FEW);
        let dir = std::fs::File::open(std.0.path().join("b")).unwrap();
        dir.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
        assert!(std.beside(|_| ()).is_none());
    }

    #[test]
    fn a_listing_beside_the_load_needs_what_the_load_asked_and_settled_times() {
        let std = Listed::new(&FEW);
        let root = std.0.path();
        let begun = |root: &Path| {
            let mut list = StdList::default();
            list.begin_at(root.to_path_buf());
            list
        };
        // Nothing is kept of what is asked.
        assert!(begun(root).begun(root).is_none());
        let other = tempfile::tempdir().unwrap();
        vpm::steady::while_files_stay(|| {
            assert!(begun(root).begun(other.path()).is_none(), "another std");
            // Changed a moment ago: another change might not show.
            std::fs::write(root.join("b/new.velt"), "").unwrap();
            assert!(begun(root).begun(root).is_none());
        });
    }

    /// The thread's stack is small, and how deep directories lie is the user's. macOS takes 1,024 bytes in a
    /// path, with the temporary directory's own. A listing that goes down by calls has room for so few
    /// directories, so they are listed on a smaller stack too: first, and one so small that it gets no stack of
    /// a thread that ended.
    #[test]
    fn a_listing_beside_the_load_goes_down_a_deep_std() {
        let depth = if cfg!(target_os = "macos") { 400 } else { 900 };
        let deep = format!("{}z.velt", "d/".repeat(depth));
        let std = Listed::new(&["imports.velt", &deep]);
        let root = std.0.path().to_path_buf();
        let thread = std::thread::Builder::new().stack_size(48 << 10);
        let list = move || Beside::of(&root, SystemTime::now()).map(|b| b.files.files.len());
        assert_eq!(thread.spawn(list).unwrap().join().unwrap(), Some(1));
        let listed = std.beside(|_| ()).expect("nothing changed");
        assert_eq!(listed.files.len(), 1);
    }
}
