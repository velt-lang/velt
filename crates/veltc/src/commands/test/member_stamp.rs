//! A member's test stamp (#1855 step 3): `velt test --workspace` with nothing changed starts no
//! `velt` for a member whose last `velt test` passed with every test file's result kept
//! (`cache`: none reaches outside the program).
//!
//! After such a run, `velt test` writes `target/velt/test/member-stamp` in the build stamp's
//! format: a key over the command line after member selection (`velt test -p core` runs as
//! `velt test` in `core`), the `velt` that ran it and the `VELT_*` environment; as `objects`, how
//! many tests passed; and as entries, every entry of its harnesses' build stamps as they were
//! before the runner started (each source file, directory and probe, and the programs
//! themselves: a relink by another run meanwhile is a change) and every directory test discovery
//! listed. The workspace command (`commands::members`) checks it with the build stamp's own
//! check before it would start the member: unchanged, the member passed again.
//!
//! The harnesses' own build-stamp keys aren't checked: the member key covers what they depend
//! on through the command line and the `velt` binary (the `clang` of a release build is the one
//! thing outside both).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use velt_build_cache::{Key, KeyHasher};

use crate::driver::stamp;

/// The member stamp of the package at `root`.
fn path(root: &Path) -> PathBuf {
    root.join("target")
        .join("velt")
        .join("test")
        .join("member-stamp")
}

/// Whether `velt <args>` has a member stamp: not `--watch`, which keeps running (the workspace
/// command must start it), and whose runs leave the stamp of a plain `velt test` as it was.
fn applies(args: &[OsString]) -> bool {
    !args.iter().any(|a| a == "--watch")
}

/// The key of `velt <args>` (the command and its options) run by this `velt` now.
pub(crate) fn key(args: &[OsString]) -> Key {
    let mut h = KeyHasher::new();
    h.part(b"velt-member-stamp 1");
    let exe = std::env::current_exe().ok();
    let stat = exe.as_deref().and_then(vpm::probe::stat);
    h.part(format!("{exe:?} {stat:?}").as_bytes());
    for arg in args {
        h.part(arg.to_string_lossy().as_bytes());
    }
    h.part(format!("{:?}", stamp::velt_env()).as_bytes());
    h.finish()
}

/// Record that `velt <args>` in the package at `root` passed `passed` tests with every result
/// kept, from its harnesses' build stamps as they were before the run (`stamps`; `None`: one
/// had none) and the directories discovery listed, `listed`. Best effort: without it the member
/// just runs.
pub(super) fn write(
    root: &Path,
    args: &[OsString],
    passed: usize,
    stamps: &[Option<&str>],
    listed: &[(PathBuf, String)],
) {
    if !applies(args) {
        return;
    }
    // A directory that changed during the run (a test file added, or the first run making
    // `target/`) makes the stamp untrustworthy: none, and the next run writes one.
    let unchanged = listed
        .iter()
        .all(|(dir, hash)| vpm::probe::listing_hash(dir).as_deref() == Some(hash.as_str()));
    if !unchanged {
        remove(root);
        return;
    }
    let mut entries: Vec<String> = vec![];
    for text in stamps {
        // A harness with no build stamp, or one whose entries aren't known (it never matches),
        // would leave the member stamp recording less than the run read. One that warned has to
        // warn again, which a skipped package doesn't.
        let quiet = text.filter(|t| stamp::said_nothing(t));
        let Some(lines) = quiet.and_then(stamp::entry_lines) else {
            remove(root);
            return;
        };
        entries.extend(lines);
    }
    entries.extend(listed.iter().map(|(dir, hash)| stamp::dir_entry(dir, hash)));
    entries.sort();
    entries.dedup();
    let text = stamp::compose(&key(args), passed, &entries);
    let _ = stamp::write(&path(root), &text);
}

/// Forget the member stamp of the package at `root`: a run that didn't qualify leaves none.
pub(super) fn remove(root: &Path) {
    let _ = std::fs::remove_file(path(root));
}

/// How many tests passed, when the member stamp of the package at `root` is of `velt <args>`
/// and nothing it records changed.
pub(crate) fn up_to_date(root: &Path, args: &[OsString]) -> Option<usize> {
    if !stamp::enabled() || !applies(args) {
        return None;
    }
    stamp::still_valid(&path(root), &key(args))
}

#[cfg(test)]
mod tests {
    use super::{up_to_date, write};
    use crate::driver::stamp;
    use std::ffi::OsString;
    use std::path::Path;

    /// A build stamp of the harness `exe` as linked now.
    fn build_stamp(exe: &Path) -> String {
        let (size, time) = vpm::probe::stat(exe).unwrap();
        let link = format!("link {size} {time}\t{}", exe.display());
        stamp::compose(&super::key(&[]), 0, &[link])
    }

    /// The member stamp is made of the harnesses' build stamps as they were before the run: a
    /// second run that relinks a harness meanwhile, and writes its own build stamp, leaves the
    /// member stamp stale instead of lending it the other run's sources.
    #[test]
    fn a_harness_relinked_during_the_run_leaves_the_member_stamp_stale() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let exe = root.join("target").join("velt").join("test").join("h");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        let args = [OsString::from("test")];

        std::fs::write(&exe, "one").unwrap();
        let before = build_stamp(&exe);
        write(root, &args, 3, &[Some(&before)], &[]);
        assert_eq!(up_to_date(root, &args), Some(3));

        // Another run relinks the harness (other sources) before this one writes its stamp.
        std::fs::write(&exe, "the other program").unwrap();
        std::fs::write(stamp::path(&exe), build_stamp(&exe)).unwrap();
        write(root, &args, 3, &[Some(&before)], &[]);
        assert_eq!(up_to_date(root, &args), None);

        // A harness without a build stamp leaves no member stamp, not an older one.
        write(root, &args, 3, &[Some(&build_stamp(&exe))], &[]);
        assert_eq!(up_to_date(root, &args), Some(3));
        write(root, &args, 3, &[None], &[]);
        assert_eq!(up_to_date(root, &args), None);
    }

    /// The workspace command skips a package with a member stamp, and its warnings with it.
    #[test]
    fn a_harness_that_warned_leaves_no_member_stamp() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let exe = root.join("target").join("velt").join("test").join("h");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "one").unwrap();
        let args = [OsString::from("test")];
        let quiet = build_stamp(&exe);
        write(root, &args, 1, &[Some(&quiet)], &[]);
        assert_eq!(up_to_date(root, &args), Some(1));
        let warned = quiet.replacen("\nsaid -\n", "\nsaid {}\n", 1);
        assert_ne!(warned, quiet);
        write(root, &args, 1, &[Some(&quiet), Some(&warned)], &[]);
        assert_eq!(up_to_date(root, &args), None);
    }

    /// A harness whose build stamp never matches (a path with a line break) records nothing
    /// that could change: a member stamp of the listing alone would report a stale pass.
    #[test]
    fn a_harness_stamp_that_never_matches_leaves_no_member_stamp() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let exe = root.join("target").join("velt").join("test").join("h");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "one").unwrap();
        let args = [OsString::from("test")];
        write(root, &args, 1, &[Some(&build_stamp(&exe))], &[]);
        assert_eq!(up_to_date(root, &args), Some(1));
        let lib = root.join("li\nb").join("lib.velt");
        let odd = stamp::compose(
            &super::key(&[]),
            0,
            &[format!("file h 1 1\t{}", lib.display())],
        );
        assert_eq!(stamp::entry_lines(&odd), None);
        write(root, &args, 1, &[Some(&odd)], &[]);
        assert_eq!(up_to_date(root, &args), None);
        // Nor one whose entries are cut short.
        let whole = build_stamp(&exe);
        let cut = whole.rsplit_once("end ").unwrap().0;
        write(root, &args, 1, &[Some(&build_stamp(&exe))], &[]);
        write(root, &args, 1, &[Some(cut)], &[]);
        assert_eq!(up_to_date(root, &args), None);
    }

    /// `velt test --watch` keeps running: no stamp may stand for it (the workspace command would
    /// report the member unchanged and exit), and its runs leave a plain run's stamp alone.
    #[test]
    fn a_watch_run_has_no_member_stamp() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let exe = root.join("target").join("velt").join("test").join("h");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "one").unwrap();
        let plain = [OsString::from("test")];
        let watch = [OsString::from("test"), OsString::from("--watch")];

        write(root, &plain, 2, &[Some(&build_stamp(&exe))], &[]);
        write(root, &watch, 5, &[Some(&build_stamp(&exe))], &[]);
        assert_eq!(up_to_date(root, &watch), None);
        assert_eq!(up_to_date(root, &plain), Some(2));
    }
}
