//! The std functions a toolchain carries compiled, for `--release` builds (`no_inline`).
//!
//! ```text
//! <prefix>/lib/std-functions/<target>.bin
//! ```
//!
//! What a release program links must not depend on what this machine's build cache was filled with
//! (#7417), so a release build takes std's `@noInline` functions from this file alone: the same for
//! everyone with the toolchain. It holds each function's object under its key (`key`), which is of its code
//! and of everything compiled into it. So nothing says which std files it was made from: a program whose
//! function is another, by an edited std or by facts of the program that change its code, makes another
//! key, and that function is compiled with the program. In place of this machine's compiler the keys
//! have the compiler's version line ([`super::key::Inputs::carried`]).
//!
//! With each object is what LLVM found out about its function (`vir::ObjectFacts`), which the program's
//! declaration says, so that the code around its calls is as good as with the function compiled there.
//!
//! One file, as there are about a thousand small objects: a header, an index sorted by key, and the
//! objects one after the other. A build reads the index and the objects it links.
//!
//! **Made** ([`pack`]) when a release is packaged, by `velt cache std-functions`: each program of a
//! list is built with [`COLLECT`] set, and compiles every function it looks for into that directory.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use velt_build_cache::Key;
use velt_vir::vir::ObjectFacts;

use super::compile::WithFacts;

/// Names the directory a build writes the objects of its functions to ([`collect`]), for [`pack`].
pub(crate) const COLLECT: &str = "VELT_STD_OBJECT_COLLECT";

/// What a build says of a function it could not collect.
pub(crate) const NOT_COLLECTED: &str = "not collected:";

/// A toolchain's directory of these files.
const DIR: &str = "std-functions";

/// The file's first bytes; another form of it has others.
const MAGIC: &[u8; 16] = b"velt functions 1";
/// How long the first bytes, the number of objects and the index's hash are.
const HEADER: usize = MAGIC.len() + 8 + 32;
/// An object's place in the index: its key, where it starts, how long it is, and its hash.
const ENTRY: usize = 32 + 8 + 8 + 32;

/// A toolchain's file of functions, open.
pub(super) struct Carried {
    file: Mutex<std::fs::File>,
    index: Vec<u8>,
}

/// Where an object is in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct At {
    start: u64,
    len: u64,
    hash: [u8; 32],
}

fn number(bytes: &[u8]) -> u64 {
    bytes.try_into().map_or(0, u64::from_le_bytes)
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    Key::of(&[bytes]).0
}

/// The key a collected object's file is named by.
fn key_named(name: &str) -> Option<[u8; 32]> {
    let mut key = [0; 32];
    for (n, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(name.get(2 * n..2 * n + 2)?, 16).ok()?;
    }
    (name.len() == 64).then_some(key)
}

impl Carried {
    /// The functions this installed `velt` carries for `target`; `None` for a development build, a target
    /// it carries none for, and a file that isn't whole.
    pub fn of_toolchain(target: &str) -> Option<Carried> {
        let exe = std::env::current_exe().ok()?;
        let lib = super::shipped::lib_of(&exe, &velt_loader::std_root()?)?;
        Carried::open(&lib.join(DIR).join(format!("{target}.bin")))
    }

    fn open(path: &Path) -> Option<Carried> {
        let mut file = std::fs::File::open(path).ok()?;
        let mut head = [0; HEADER];
        file.read_exact(&mut head).ok()?;
        let (magic, rest) = head.split_at(MAGIC.len());
        let len = usize::try_from(number(&rest[..8]))
            .ok()?
            .checked_mul(ENTRY)?;
        // (No more than the file has: it may be cut short.)
        if magic != MAGIC || len as u64 > file.metadata().ok()?.len() {
            return None;
        }
        let mut index = vec![0; len];
        file.read_exact(&mut index).ok()?;
        (hash(&index)[..] == rest[8..]).then_some(Carried {
            file: Mutex::new(file),
            index,
        })
    }

    /// Where the object of `key` is, if the file has it.
    pub fn find(&self, key: &Key) -> Option<At> {
        let entry = |n: usize| &self.index[n * ENTRY..(n + 1) * ENTRY];
        let (mut from, mut to) = (0, self.index.len() / ENTRY);
        while from < to {
            let mid = from + (to - from) / 2;
            match entry(mid)[..32].cmp(&key.0[..]) {
                std::cmp::Ordering::Less => from = mid + 1,
                std::cmp::Ordering::Greater => to = mid,
                std::cmp::Ordering::Equal => {
                    let rest = &entry(mid)[32..];
                    return Some(At {
                        start: number(&rest[..8]),
                        len: number(&rest[8..16]),
                        hash: rest[16..].try_into().ok()?,
                    });
                }
            }
        }
        None
    }

    /// The object at `at`; `None` where the file no longer has what its index says.
    pub fn object(&self, at: At) -> Option<WithFacts> {
        let mut file = self.file.lock().ok()?;
        file.seek(SeekFrom::Start(at.start)).ok()?;
        let mut object = vec![];
        (&mut *file).take(at.len).read_to_end(&mut object).ok()?;
        (hash(&object) == at.hash).then(|| apart(object)).flatten()
    }
}

/// An object and its facts as the file has them: how long the facts are, a line for the function and one for
/// each of its parameters, and the object.
fn together((object, facts): &WithFacts) -> Vec<u8> {
    let text = facts.as_ref().map_or(String::new(), |f| {
        let params = f.params.iter().flat_map(|p| ["\n", p]);
        std::iter::once(f.function.as_str()).chain(params).collect()
    });
    let mut out = (text.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(object);
    out
}

/// What [`together`] put together.
fn apart(mut both: Vec<u8>) -> Option<WithFacts> {
    let len = usize::try_from(number(both.get(..8)?)).ok()?;
    let object = both.split_off(len.checked_add(8).filter(|&n| n <= both.len())?);
    let mut lines = std::str::from_utf8(&both[8..])
        .ok()?
        .split('\n')
        .map(String::from);
    let facts = (len > 0).then(|| ObjectFacts {
        function: lines.next().unwrap_or_default(),
        params: lines.collect(),
    });
    Some((object, facts))
}

/// The directory this build collects into, if it does.
pub(super) fn collecting() -> Option<PathBuf> {
    std::env::var_os(COLLECT)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// Is the object of `key` in directory `dir`? Builds of one collection share it.
pub(super) fn collected(dir: &Path, key: &Key) -> bool {
    dir.join(key.hex()).is_file()
}

/// Write the object of `key` into `dir`.
pub(super) fn collect(dir: &Path, key: &Key, object: &WithFacts) -> std::io::Result<()> {
    // Another build may write it too: each its own file, renamed into place.
    let part = dir.join(format!("{}.{}", key.hex(), std::process::id()));
    std::fs::write(&part, together(object))?;
    std::fs::rename(&part, dir.join(key.hex()))
}

/// Write the objects collected in `from` as the file for `target` in `out`, a toolchain's
/// `lib/std-functions`: how many there are, and the file's size.
pub(crate) fn pack(from: &Path, out: &Path, target: &str) -> std::io::Result<(usize, usize)> {
    let mut objects: Vec<([u8; 32], Vec<u8>)> = vec![];
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some(key) = key_named(&name) {
            objects.push((key, std::fs::read(&path)?));
        }
    }
    objects.sort_unstable();
    let mut index = Vec::with_capacity(objects.len() * ENTRY);
    let mut start = HEADER + objects.len() * ENTRY;
    for (key, object) in &objects {
        index.extend_from_slice(key);
        index.extend_from_slice(&(start as u64).to_le_bytes());
        index.extend_from_slice(&(object.len() as u64).to_le_bytes());
        index.extend_from_slice(&hash(object));
        start += object.len();
    }
    let mut file = Vec::with_capacity(start);
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&(objects.len() as u64).to_le_bytes());
    file.extend_from_slice(&hash(&index));
    file.extend_from_slice(&index);
    objects.iter().for_each(|(_, o)| file.extend_from_slice(o));
    std::fs::create_dir_all(out)?;
    std::fs::write(out.join(format!("{target}.bin")), &file)?;
    Ok((objects.len(), file.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> Key {
        Key([n; 32])
    }

    /// The file of two functions, one with facts, in a directory of its own.
    fn packed() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("collected");
        std::fs::create_dir(&from).unwrap();
        let facts = ObjectFacts {
            function: "nounwind memory(read)".into(),
            params: vec![" nocapture".into(), String::new()],
        };
        collect(&from, &key(9), &(b"the ninth".to_vec(), None)).unwrap();
        collect(&from, &key(2), &(b"a\nsecond".to_vec(), Some(facts))).unwrap();
        // What a build that was stopped left.
        std::fs::write(from.join("half.123"), "x").unwrap();
        let out = tmp.path().join("out");
        assert_eq!(pack(&from, &out, "t").unwrap().0, 2);
        (tmp, out.join("t.bin"))
    }

    #[test]
    fn a_function_is_found_by_its_key_with_its_facts() {
        let (_tmp, file) = packed();
        let carried = Carried::open(&file).unwrap();
        let object = |n| carried.find(&key(n)).and_then(|at| carried.object(at));
        assert_eq!(object(9), Some((b"the ninth".to_vec(), None)));
        let (second, facts) = object(2).unwrap();
        assert_eq!(second, b"a\nsecond");
        let facts = facts.unwrap();
        assert_eq!(facts.function, "nounwind memory(read)");
        assert_eq!(facts.params, [" nocapture", ""]);
        for other in [0, 3, 255] {
            assert_eq!(object(other), None);
        }
    }

    /// A file cut short or changed gives no object that isn't what was packed.
    #[test]
    fn a_damaged_file_gives_nothing_wrong() {
        let (_tmp, file) = packed();
        let whole = std::fs::read(&file).unwrap();
        for at in 0..whole.len() {
            std::fs::write(&file, &whole[..at]).unwrap();
            if let Some(carried) = Carried::open(&file) {
                let last = carried.find(&key(9)).unwrap();
                assert_eq!(carried.object(last), None, "cut at {at}");
            }
            let mut changed = whole.clone();
            changed[at] ^= 1;
            std::fs::write(&file, &changed).unwrap();
            if let Some(carried) = Carried::open(&file) {
                let right = |n, object: &[u8]| {
                    let found = carried.find(&key(n)).and_then(|at| carried.object(at));
                    found.is_none_or(|(o, _)| o == object)
                };
                assert!(
                    right(9, b"the ninth") && right(2, b"a\nsecond"),
                    "changed at {at}"
                );
            }
        }
    }
}
