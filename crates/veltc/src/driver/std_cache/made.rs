//! Which of std's functions the build cache has an object of for debug builds: their symbols, a line
//! each in a file of the cache's, written where such objects are stored ([`add`]).
//!
//! A server reaches thousands of std's functions and the warm-up makes objects of the few hundred
//! that are hot. A build works out the key of those alone: the keys of all took longer than
//! everything the objects save it.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use velt_build_cache::{Cache, Key};

const KIND: &str = "stdfn-made";

/// The file for `target` and this compiler (another one's objects have other keys) in the kind's
/// directory `dir`.
fn file(dir: &Path, target: &str) -> PathBuf {
    let compiler = crate::build_cache::compiler_identity();
    let key = Key::of(&[b"velt std functions made 1", &compiler.0, target.as_bytes()]);
    dir.join(key.hex())
}

/// The symbols; none where nothing was stored, or the file has gone from the cache: then every
/// function stays in the program.
pub(super) fn symbols(cache: &Cache, target: &str) -> HashSet<String> {
    let path = file(&cache.own_dir(KIND), target);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return HashSet::new();
    };
    cache.used_own(&path);
    text.lines().map(str::to_string).collect()
}

/// Objects of the functions `more` names are in the cache now. Processes that add at once each append
/// in one write, so none loses the other's; a symbol may be there twice. Whether they are in the file:
/// no build looks for an object it doesn't name.
pub(super) fn add<'a>(cache: &Cache, target: &str, more: impl Iterator<Item = &'a str>) -> bool {
    let known = symbols(cache, target);
    let new: String = more
        .filter(|s| !known.contains(*s))
        .flat_map(|s| [s, "\n"])
        .collect();
    if new.is_empty() {
        return true;
    }
    let append = |dir: PathBuf| {
        let mut open = std::fs::OpenOptions::new();
        let mut f = open.create(true).append(true).open(file(&dir, target))?;
        f.write_all(new.as_bytes())
    };
    cache.own_dir_for_write(KIND).and_then(append).is_ok()
}
