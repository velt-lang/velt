//! The digest of a C header's text, which a record of a check compares ([`file_digest`]). Every
//! check of a program with a C library asks for its headers', and a header may be half a megabyte
//! (sqlite3.h): each is in the build cache under what the file system says of the file
//! (`vpm::file_state`), and one that is as it was isn't read again.

use std::path::Path;

use sha2::{Digest, Sha256};
use velt_build_cache::{Cache, Key};

const KIND: &str = "header-digest";

/// The SHA-256 of a file's text, hex, in `\n` line endings: a checkout may have changed them,
/// so an author's record still matches on another machine.
pub(super) fn file_digest(file: &Path) -> Option<String> {
    remembered(store(), file, "text", &text_digest)
}

/// The hash a build stamp records of a file's contents (`vpm::probe::content_hash`).
pub(super) fn content_hash(file: &Path) -> Option<String> {
    let hash = |bytes: &[u8]| vpm::probe::content_hash(bytes);
    remembered(store(), file, "contents", &hash)
}

/// Where digests are remembered; a test's are not.
fn store() -> Option<&'static Cache> {
    match cfg!(test) {
        true => None,
        false => crate::build_cache::cache(),
    }
}

/// `digest`, called `name`, of the contents of `file`, or what `store` has of them.
fn remembered(
    store: Option<&Cache>,
    file: &Path,
    name: &str,
    digest: &dyn Fn(&[u8]) -> String,
) -> Option<String> {
    // None for a file changed just now, which is read and not remembered.
    let entry = store.zip(vpm::file_state::of(file));
    let entry = entry.and_then(|(store, state)| {
        let path = std::path::absolute(file).ok()?;
        let path = path.as_os_str().as_encoded_bytes();
        let key = Key::of(&[name.as_bytes(), path, state.as_bytes()]);
        Some((store, state, key))
    });
    if let Some((store, _, key)) = &entry {
        let found = store.get_key(KIND, key);
        if let Some(found) = found.and_then(|d| String::from_utf8(d).ok()) {
            return Some(found);
        }
    }
    let found = digest(&std::fs::read(file).ok()?);
    if let Some((store, state, key)) = entry {
        // Written since it was looked at: the digest may be of either text.
        if vpm::file_state::of(file).is_some_and(|now| now == state) {
            store.put_key(KIND, &key, found.as_bytes());
        }
    }
    Some(found)
}

fn text_digest(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    match bytes.contains(&b'\r') {
        false => h.update(bytes),
        true => {
            for line in bytes.split_inclusive(|b| *b == b'\n') {
                match line.strip_suffix(b"\r\n") {
                    Some(text) => {
                        h.update(text);
                        h.update(b"\n");
                    }
                    None => h.update(line),
                }
            }
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::{Duration, SystemTime};

    /// `path` written with `text`, its time set to `ago`, and left until its state is settled.
    fn write(path: &Path, text: &str, ago: u64) {
        std::fs::write(path, text).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        let time = SystemTime::now() - Duration::from_secs(ago);
        file.set_modified(time).unwrap();
        drop(file);
        while vpm::file_state::of(path).is_none() {
            std::thread::sleep(Duration::from_millis(50)); // timing: the file system's clock.
        }
    }

    /// A header that is as it was is not read again; one that changed is, though it is as long as
    /// before and its time was set back to what it was, as `cp -p` and an unpacked archive do.
    #[test]
    fn an_unchanged_header_is_hashed_once() {
        let dir = tempfile::tempdir().unwrap();
        let header = dir.path().join("a.h");
        let hashed = Cell::new(0);
        let count = |bytes: &[u8]| {
            hashed.set(hashed.get() + bytes.len());
            text_digest(bytes)
        };
        // Each time as another process does.
        let ask = |name: &str| {
            let store = Cache::new(&dir.path().join("cache"), u64::MAX);
            let found = remembered(Some(&store), &header, name, &count).unwrap();
            (found, hashed.take())
        };
        for text in ["int f(int);\n", "int g(int);\n"] {
            write(&header, text, 3600);
            let digest = text_digest(text.as_bytes());
            assert_eq!(ask("text"), (digest.clone(), 12));
            assert_eq!(ask("text"), (digest.clone(), 0), "a second check");
            assert_eq!(ask("contents"), (digest, 12), "another digest");
        }
        // Changed just now, whatever its time says.
        std::fs::write(&header, "int h(int);\n").unwrap();
        let digest = text_digest(b"int h(int);\n");
        assert_eq!(ask("text"), (digest.clone(), 12));
        assert_eq!(ask("text"), (digest, 12));
        std::fs::remove_file(&header).unwrap();
        let store = Cache::new(&dir.path().join("cache"), u64::MAX);
        assert_eq!(remembered(Some(&store), &header, "text", &count), None);
    }
}
