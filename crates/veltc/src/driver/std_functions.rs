//! std's functions compiled ahead, which a toolchain carries for `--release` builds.
//!
//! ```text
//! <prefix>/lib/std-functions/<target>.bin
//! ```
//!
//! After the optimizer most of a small program is std's code, the same in every program. A release build
//! links those functions from this file and clang compiles the rest (velt_codegen_llvm `units/ready.rs`).
//! What a release program links must not depend on what this machine's build cache was filled with
//! (#7417), so it is this file alone that is looked in: the same for everyone with the toolchain. Each object
//! is under a key of everything clang was given to make it. So nothing says which std files it was made
//! from: a program whose function is another, by an edited std or by what the optimizer did with it there,
//! makes another key, and that function is compiled with the program.
//!
//! One file, as there are about a thousand small objects: a header, an index sorted by key, and the
//! objects one after the other. A build reads the index and the objects it links.
//!
//! **Made** ([`pack`]) when a release is packaged, by `velt cache std-functions`: each program of
//! `share/velt/warm/functions` is built with [`COLLECT`] set, and compiles every function it
//! looks for into that directory. What [`PROGRAMS`] of them have is kept. They are
//! small, as that is where the time goes that this saves. With what std's 190 tests share too the download
//! was 4.6 MB larger and other programs found hardly more; with two servers among them, a large program's
//! network code alone is 5 MB.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use velt_build_cache::Key;
use velt_codegen_llvm::ReadyFunctions;

/// Names the directory a build writes the objects of its functions to ([`Collecting`]), for [`pack`].
pub(crate) const COLLECT: &str = "VELT_STD_FUNCTIONS_COLLECT";

/// Names a file to take in place of the toolchain's, or `off` (for tests and measuring).
const FILE: &str = "VELT_STD_FUNCTIONS";

/// A toolchain's directory of these files.
const DIR: &str = "std-functions";

/// The file's first bytes; another form of it has others.
const MAGIC: &[u8; 16] = b"velt functions 1";
/// How long the first bytes, the number of objects and the index's hash are.
const HEADER: usize = MAGIC.len() + 8 + 32;
/// An object's place in the index: its key, where it starts, how long it is, and its hash.
const ENTRY: usize = 32 + 8 + 8 + 32;

/// A toolchain's file of functions, open.
pub(crate) struct Carried {
    file: Mutex<std::fs::File>,
    index: Vec<u8>,
}

/// Where an object is in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct At {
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
    fn find(&self, key: &[u8; 32]) -> Option<At> {
        let entry = |n: usize| &self.index[n * ENTRY..(n + 1) * ENTRY];
        let (mut from, mut to) = (0, self.index.len() / ENTRY);
        while from < to {
            let mid = from + (to - from) / 2;
            match entry(mid)[..32].cmp(&key[..]) {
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
    fn object(&self, at: At) -> Option<Vec<u8>> {
        let mut file = self.file.lock().ok()?;
        file.seek(SeekFrom::Start(at.start)).ok()?;
        let mut object = vec![];
        (&mut *file).take(at.len).read_to_end(&mut object).ok()?;
        (hash(&object) == at.hash).then_some(object)
    }
}

impl ReadyFunctions for Carried {
    fn get(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        self.find(key).and_then(|at| self.object(at))
    }
}

/// The directory a build collects into ([`COLLECT`]): what it looks for and doesn't find there it makes.
pub(crate) struct Collecting {
    dir: PathBuf,
}

impl ReadyFunctions for Collecting {
    fn get(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        let key = Key(*key).hex();
        // That this program has the function, for `pack` to count.
        let mut used = (std::fs::OpenOptions::new().create(true).append(true))
            .open(self.dir.join(format!("used.{}", std::process::id())))
            .ok()?;
        std::io::Write::write_all(&mut used, format!("{key}\n").as_bytes()).ok()?;
        std::fs::read(self.dir.join(key)).ok()
    }

    fn makes(&self) -> bool {
        true
    }

    fn put(&self, key: &[u8; 32], object: &[u8]) -> Result<(), String> {
        // Another build may write it too: each its own file, renamed into place.
        let name = Key(*key).hex();
        let part = self.dir.join(format!("{name}.{}", std::process::id()));
        (std::fs::write(&part, object))
            .and_then(|()| std::fs::rename(&part, self.dir.join(name)))
            .map_err(|e| format!("{}: {e}", part.display()))
    }
}

/// Where a release build for `target` looks for std's functions, if anywhere.
pub(crate) fn of_build(target: &str) -> Option<Box<dyn ReadyFunctions>> {
    if let Some(dir) = std::env::var_os(COLLECT).filter(|d| !d.is_empty()) {
        return Some(Box::new(Collecting { dir: dir.into() }));
    }
    if let Some(file) = std::env::var_os(FILE).filter(|f| !f.is_empty()) {
        let carried = Carried::open(Path::new(&file));
        if carried.is_none() && file != "off" {
            crate::style::warning(&format!("{FILE}: {} can't be used", file.display()));
        }
        return carried.map(|c| Box::new(c) as Box<dyn ReadyFunctions>);
    }
    let exe = std::env::current_exe().ok()?;
    let file = lib_of(&exe, &velt_loader::std_root()?)?
        .join(DIR)
        .join(format!("{target}.bin"));
    let carried = Carried::open(&file);
    // (A toolchain carries those of its own machine's target.)
    if carried.is_none() && target == velt_codegen_llvm::host_triple() {
        crate::style::warning(&format!(
            "the toolchain's compiled standard library can't be used ({}), so the program is built \
             without it, which takes longer, and may differ in its bytes from one another machine \
             builds; install the toolchain again",
            file.display()
        ));
    }
    carried.map(|c| Box::new(c) as Box<dyn ReadyFunctions>)
}

/// `<prefix>/lib` of the installed `velt` at `exe`, whose std is at `std_root` (`std_cache::shipped`).
fn lib_of(exe: &Path, std_root: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    let prefix = (bin.file_name()? == "bin").then(|| bin.parent())??;
    (prefix.join("std") == std_root).then(|| prefix.join("lib"))
}

/// How many of a list's programs have a function that is worth its room in a toolchain.
const PROGRAMS: usize = 2;

/// Write the objects collected in `from` as the file for `target` in `out`, a toolchain's
/// `lib/std-functions`: how many there are, and the file's size.
pub(crate) fn pack(from: &Path, out: &Path, target: &str) -> std::io::Result<(usize, usize)> {
    let mut users: HashMap<[u8; 32], usize> = HashMap::new();
    let mut found: Vec<([u8; 32], PathBuf)> = vec![];
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("used.") {
            let mut keys: Vec<_> = (std::fs::read_to_string(&path)?.lines())
                .filter_map(key_named)
                .collect();
            keys.sort_unstable();
            keys.dedup();
            keys.into_iter()
                .for_each(|k| *users.entry(k).or_default() += 1);
        } else if let Some(key) = key_named(&name) {
            found.push((key, path.clone()));
        }
    }
    found.retain(|(key, _)| users.get(key).is_some_and(|&n| n >= PROGRAMS));
    let mut objects: Vec<([u8; 32], Vec<u8>)> = vec![];
    for (key, path) in found {
        objects.push((key, std::fs::read(&path)?));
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

    fn key(n: u8) -> [u8; 32] {
        [n; 32]
    }

    /// The file of two functions that two programs have, in a directory of its own. A third, which one
    /// program has, is left out.
    fn packed() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("collected");
        std::fs::create_dir(&from).unwrap();
        let collecting = Collecting { dir: from.clone() };
        assert_eq!(collecting.get(&key(9)), None);
        collecting.put(&key(9), b"the ninth").unwrap();
        collecting.put(&key(2), b"a\nsecond").unwrap();
        collecting.put(&key(3), b"a third").unwrap();
        assert_eq!(collecting.get(&key(9)).unwrap(), b"the ninth");
        let hex = |n: u8| Key(key(n)).hex();
        let all = format!("{}\n{}\n{}\n", hex(2), hex(3), hex(9));
        std::fs::write(from.join("used.other"), all).unwrap();
        std::fs::write(from.join("used.third"), hex(2)).unwrap();
        // What a build that was stopped left.
        std::fs::write(from.join("half.123"), "x").unwrap();
        let out = tmp.path().join("out");
        assert_eq!(pack(&from, &out, "t").unwrap().0, 2);
        (tmp, out.join("t.bin"))
    }

    #[test]
    fn a_function_is_found_by_its_key() {
        let (_tmp, file) = packed();
        let carried = Carried::open(&file).unwrap();
        assert_eq!(carried.get(&key(9)).unwrap(), b"the ninth");
        assert_eq!(carried.get(&key(2)).unwrap(), b"a\nsecond");
        for other in [0, 3, 255] {
            assert_eq!(carried.get(&key(other)), None);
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
                assert_eq!(carried.get(&key(9)), None, "cut at {at}");
            }
            let mut changed = whole.clone();
            changed[at] ^= 1;
            std::fs::write(&file, &changed).unwrap();
            if let Some(carried) = Carried::open(&file) {
                let right = |n, object: &[u8]| carried.get(&key(n)).is_none_or(|o| o == object);
                assert!(
                    right(9, b"the ninth") && right(2, b"a\nsecond"),
                    "changed at {at}"
                );
            }
        }
    }
}
