//! A temporary directory of a process's own, for a pinned object or a library being linked.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::Pinned;

/// How many names [`new`] tries: more than killed processes of one id leave.
const TRIES: usize = 1000;

/// A new directory in `temp` that only this user can write to, removed when dropped. Its name is `name` of the
/// next number of `next`.
///
/// Never one that is there already: left by a killed process of the same id (ids come back: Linux counts to
/// 32,768 by default, and Windows gives one again at once), or made by someone else. Then the next number.
pub(super) fn new(
    temp: &Path,
    next: &AtomicUsize,
    name: impl Fn(usize) -> String,
) -> std::io::Result<Pinned> {
    let mut tries = 1;
    loop {
        let dir = temp.join(name(next.fetch_add(1, Ordering::Relaxed)));
        match create(&dir) {
            Ok(()) => return Ok(Pinned(dir)),
            Err(e) if is_taken(&e) && tries < TRIES => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

fn create(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(dir);
    #[cfg(not(unix))]
    std::fs::DirBuilder::new().create(dir)
}

/// Is there something of the name? Windows also refuses one whose directory is being removed, until the
/// last handle to it is closed, and says that access is denied.
fn is_taken(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{AlreadyExists, PermissionDenied};
    e.kind() == AlreadyExists || cfg!(windows) && e.kind() == PermissionDenied
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_is_taken_is_left_for_the_next() {
        let temp = tempfile::tempdir().unwrap();
        let of = |n: usize| temp.path().join(format!("d-{n}"));
        std::fs::create_dir(of(0)).unwrap();
        std::fs::write(of(0).join("object"), "another's").unwrap();
        std::fs::write(of(1), "a file").unwrap();
        let next = AtomicUsize::new(0);
        let dir = new(temp.path(), &next, |n| format!("d-{n}")).unwrap();
        assert_eq!(dir.0, of(2));
        assert_eq!(next.load(Ordering::Relaxed), 3);
        drop(dir);
        assert!(!of(2).exists() && of(0).join("object").exists() && of(1).exists());
    }

    #[test]
    fn another_refusal_is_said() {
        let temp = tempfile::tempdir().unwrap();
        let gone = temp.path().join("gone");
        let refused = new(&gone, &AtomicUsize::new(0), |n| format!("d-{n}"));
        assert_eq!(refused.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }
}
