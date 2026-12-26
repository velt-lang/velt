//! The digest of a C header's text, which a record of a check compares ([`file_digest`]). Every
//! check of a program with a C library asks for its headers', and a header may be half a megabyte
//! (sqlite3.h): each is remembered with what the file system says of the file (`$VELT_HOME/cache/
//! header-digests/`), and one that is as it was isn't read again.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The SHA-256 of a file's text, hex, in `\n` line endings: a checkout may have changed them,
/// so an author's record still matches on another machine.
pub(super) fn file_digest(file: &Path) -> Option<String> {
    remembered(store("text").as_deref(), file, &text_digest)
}

/// The hash a build stamp records of a file's contents (`vpm::probe::content_hash`).
pub(super) fn content_hash(file: &Path) -> Option<String> {
    let hash = |bytes: &[u8]| vpm::probe::content_hash(bytes);
    remembered(store("contents").as_deref(), file, &hash)
}

/// Where digests of this `kind` are remembered; a test's are not.
fn store(kind: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let home = vpm::locations::velt_home().ok()?;
    Some(home.join("cache").join("header-digests").join(kind))
}

/// `digest` of the contents of `file`, or what `store` has of them.
fn remembered(
    store: Option<&Path>,
    file: &Path,
    digest: &dyn Fn(&[u8]) -> String,
) -> Option<String> {
    // None for a file changed just now, which is read and not remembered.
    let entry = store.zip(vpm::file_state::of(file));
    let entry = entry.and_then(|(store, state)| {
        let path = std::path::absolute(file).ok()?;
        let name = vpm::probe::content_hash(path.as_os_str().as_encoded_bytes());
        Some((store.join(name), state))
    });
    if let Some((path, state)) = &entry {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let found = text
            .strip_prefix(state.as_str())
            .and_then(|d| d.strip_prefix(' '));
        if let Some(found) = found.and_then(|d| d.strip_suffix('\n')) {
            if found.len() == 64 && found.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(found.to_string());
            }
        }
    }
    let found = digest(&std::fs::read(file).ok()?);
    if let Some((path, state)) = entry {
        // Written since it was looked at: the digest may be of either text.
        if vpm::file_state::of(file).is_some_and(|now| now == state) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // Not written: the file is read again next time.
            let _ = vpm::json_file::write_atomic(&path, &format!("{state} {found}\n"));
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

    /// `path` written with `text`, and changed `ago`.
    fn write(path: &Path, text: &str, ago: Duration) {
        std::fs::write(path, text).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - ago).unwrap();
    }

    const LONG_AGO: Duration = Duration::from_secs(3600);

    /// A header that is as it was is not read again; one that changed is, though it is as long as
    /// before.
    #[test]
    fn an_unchanged_header_is_hashed_once() {
        let dir = tempfile::tempdir().unwrap();
        let (store, header) = (dir.path().join("digests"), dir.path().join("a.h"));
        let hashed = Cell::new(0);
        let count = |bytes: &[u8]| {
            hashed.set(hashed.get() + bytes.len());
            text_digest(bytes)
        };
        let ask = || remembered(Some(&store), &header, &count).unwrap();
        write(&header, "int f(int);\n", LONG_AGO);
        let first = ask();
        assert_eq!(
            (hashed.take(), &first),
            (12, &text_digest(b"int f(int);\n"))
        );
        assert_eq!((ask(), hashed.take()), (first.clone(), 0), "a second check");
        write(&header, "int g(int);\n", LONG_AGO / 2);
        let second = ask();
        assert_eq!(
            (hashed.take(), &second),
            (12, &text_digest(b"int g(int);\n"))
        );
        assert_eq!((ask(), hashed.take()), (second, 0));
        // An entry cut short, or of something else, is none.
        for entry in std::fs::read_dir(&store).unwrap().flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap();
            std::fs::write(entry.path(), &text[..text.len() - 9]).unwrap();
        }
        ask();
        assert_eq!(hashed.take(), 12, "a damaged entry");
        std::fs::remove_file(&header).unwrap();
        assert_eq!(remembered(Some(&store), &header, &count), None);
    }

    /// Two writes in one tick of the clock leave the same size and time (a checkout right after
    /// another): a header changed just now is read each time.
    #[test]
    fn a_header_changed_just_now_is_not_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let (store, header) = (dir.path().join("digests"), dir.path().join("a.h"));
        for text in ["int f(int);\n", "int g(int);\n"] {
            write(&header, text, Duration::ZERO);
            let found = remembered(Some(&store), &header, &text_digest);
            assert_eq!(found, Some(text_digest(text.as_bytes())));
        }
        assert!(!store.exists());
    }

    /// The time of modification set back, as an archive's or `touch -r`'s is: the time of the
    /// change itself tells.
    #[cfg(unix)]
    #[test]
    fn a_time_set_back_hides_no_change() {
        let dir = tempfile::tempdir().unwrap();
        let (store, header) = (dir.path().join("digests"), dir.path().join("a.h"));
        let time = SystemTime::now() - LONG_AGO;
        for text in ["int f(int);\n", "int g(int);\n"] {
            std::fs::write(&header, text).unwrap();
            let file = std::fs::File::options().write(true).open(&header).unwrap();
            file.set_modified(time).unwrap();
            let found = remembered(Some(&store), &header, &text_digest);
            assert_eq!(found, Some(text_digest(text.as_bytes())));
        }
    }
}
