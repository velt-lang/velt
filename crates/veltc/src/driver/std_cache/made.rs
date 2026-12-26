//! Which of std's functions the build cache has an object of for debug builds: their symbols, as one
//! entry of it, written where such objects are stored ([`add`]).
//!
//! A server reaches thousands of std's functions and the warm-up makes objects of the few hundred
//! that are hot. A build works out the key of those alone: the keys of all took longer than
//! everything the objects save it.

use std::collections::BTreeSet;

use velt_build_cache::{Cache, Key};

const KIND: &str = "stdfn-made";

/// For `target` and this compiler: another one's objects have other keys.
fn key(target: &str) -> Key {
    let compiler = crate::build_cache::compiler_identity();
    Key::of(&[b"velt std functions made 1", &compiler.0, target.as_bytes()])
}

/// The symbols; none where nothing was stored, or the entry has gone from the cache: then every
/// function stays in the program.
pub(super) fn symbols(cache: &Cache, target: &str) -> BTreeSet<String> {
    let text = cache.get_key(KIND, &key(target)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    text.lines().map(str::to_string).collect()
}

/// Objects of the functions `more` names are in the cache now. Of two processes that add at once one
/// may win; `velt cache warm`, which stores them, runs once at a time.
pub(super) fn add<'a>(cache: &Cache, target: &str, more: impl Iterator<Item = &'a str>) {
    let mut all = symbols(cache, target);
    let before = all.len();
    all.extend(more.map(str::to_string));
    if all.len() > before {
        let text: Vec<&str> = all.iter().map(String::as_str).collect();
        cache.replace_key(KIND, &key(target), text.join("\n").as_bytes());
    }
}
