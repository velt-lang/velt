//! What a stamp says of a directory that was listed: a hash of its entries' names, compared with those
//! there now. What velt itself wrote there is no change of the program: the files of the build that the
//! stamp is of ([`Output`]), and the `target` a build makes beside a package.

use std::fs::DirEntry;
use std::path::{Path, PathBuf};

use super::content_hash;

/// A name, and whether it is a directory's.
type Entry = (String, bool);

/// The files a build writes beside its executable, all named after it. `velt build a.velt -o a` writes them
/// among the sources: a build removes its stamp before it lists a directory and leaves one after, so with them
/// in the listing no build found the program as the last one had left it.
#[derive(Clone, Debug)]
pub struct Output {
    dir: PathBuf,
    stem: String,
}

/// What comes after the executable's name without its extension, and after that with it.
const OUTPUTS: [&str; 13] = [
    "",
    ".build-stamp",
    ".link-stamp",
    ".test-results.json",
    ".o",
    ".obj",
    ".entry.o",
    ".entry.obj",
    ".std",
    ".std.lock",
    ".pdb",
    ".dSYM",
    ".wasm",
];

impl Output {
    pub fn of(executable: &Path) -> Output {
        let executable = crate::relpath::absolute(executable);
        let name = executable.file_name().unwrap_or_default().to_string_lossy();
        let stem = [".exe", ".wasm"].iter().find_map(|e| name.strip_suffix(e));
        Output {
            stem: stem.unwrap_or(&name).to_string(),
            dir: executable.parent().unwrap_or(Path::new("")).to_path_buf(),
        }
    }

    fn has(&self, name: &str) -> bool {
        // On Windows the DLLs of the packages' C libraries are copied beside the executable.
        if crate::native::is_c_library_dll(name) {
            return true;
        }
        let Some(rest) = name.strip_prefix(&self.stem) else {
            return false;
        };
        let rest = rest.strip_prefix(".exe").unwrap_or(rest);
        // The object of another codegen unit: `<stem>.cgu3.o`.
        let unit = || {
            let (n, extension) = rest.strip_prefix(".cgu")?.split_once('.')?;
            let number = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
            (number && ["o", "obj"].contains(&extension)).then_some(())
        };
        // While it is linked, and the one before it where that still runs: `<stem>.link-<process>-<n>`,
        // `<executable>.old-<process>-<n>` (veltc `link.rs`).
        let linking = || {
            let numbers = [".link-", ".old-"]
                .iter()
                .find_map(|p| rest.strip_prefix(p));
            let (process, n) = numbers?.split_once('-')?;
            let number = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
            (number(process) && number(n)).then_some(())
        };
        let is_own = OUTPUTS.contains(&rest) || unit().is_some() || linking().is_some();
        !self.stem.is_empty() && is_own
    }

    /// `entries`, those of `dir`, but for what the build writes.
    fn leave_out(&self, dir: &Path, mut entries: Vec<Entry>) -> Vec<Entry> {
        if crate::relpath::absolute(dir) == self.dir {
            entries.retain(|(name, _)| !self.has(name));
        }
        entries
    }
}

/// The hash a [`super::Seen::listed`] directory records of its entries, but for the files of the build that
/// lists it.
pub(super) fn noted(dir: &Path, entries: Vec<Entry>, output: Option<&Output>) -> String {
    hash_names(match output {
        Some(output) => output.leave_out(dir, entries),
        None => entries,
    })
}

/// [`noted`] of `dir` as it is now, by no build; `None` when it cannot be listed. [`listing_holds`] compares
/// one.
pub fn listing_hash(dir: &Path) -> Option<String> {
    Some(hash_names(names(dir)?))
}

/// Has `dir` the entries whose hash is `hash`, noted by the build of `output`, or these and the directory velt
/// writes to beside a package? A build makes that one after it listed the package's directory: the second
/// build of a program whose member package has C sources was made again whole for it.
pub fn listing_holds(dir: &Path, hash: &str, output: Option<&Output>) -> bool {
    let Some(now) = names(dir) else {
        return false;
    };
    let but_target: Vec<Entry> = (now.iter())
        .filter(|e| !is_velts_target(dir, e))
        .cloned()
        .collect();
    let more = but_target.len() < now.len();
    noted(dir, now, output) == hash || more && noted(dir, but_target, output) == hash
}

/// What `hash`, noted of `dir`, is where velt has written nothing yet; `None` when `dir` isn't as it was noted.
pub fn listing_before_velt(dir: &Path, hash: &str) -> Option<String> {
    let mut now = names(dir)?;
    now.retain(|e| !is_velts_target(dir, e));
    listing_holds(dir, hash, None).then(|| hash_names(now))
}

fn names(dir: &Path) -> Option<Vec<Entry>> {
    let entries = std::fs::read_dir(dir).ok()?;
    Some(entries.flatten().map(|e| entry_name(&e)).collect())
}

/// Is the entry of `dir` a directory `target` with velt's output in it, `target/velt` or
/// `target/velt-native`? What is in it is no source.
fn is_velts_target(dir: &Path, (name, is_dir): &Entry) -> bool {
    *is_dir && is_velts_output(&dir.join(name))
}

/// Is `path` a `target` that velt wrote its output in?
pub fn is_velts_output(path: &Path) -> bool {
    let has = |output: &str| path.join(output).is_dir();
    path.ends_with("target") && ["velt", "velt-native"].into_iter().any(has)
}

pub(super) fn entry_name(e: &DirEntry) -> Entry {
    // `.git` is a file in a worktree of git's and a directory in its repository. Who looks into it lists it.
    let is_dir = e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != ".git";
    (e.file_name().to_string_lossy().into_owned(), is_dir)
}

fn hash_names(mut names: Vec<Entry>) -> String {
    names.sort();
    let mut text = String::new();
    for (name, is_dir) in names {
        text.push_str(&name);
        text.push(if is_dir { '/' } else { '\0' });
    }
    content_hash(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::super::{read_dir, record, record_build};
    use super::*;

    /// A build that writes `target/velt` or `target/velt-native` beside a package changed no source,
    /// whether `target` was there before (cargo's, say) or not. Any other new entry is a change.
    #[test]
    fn a_listing_holds_when_velt_s_own_output_is_new() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("a.ts"), "a").unwrap();
        let ((), seen) = record(|| drop(read_dir(dir).unwrap()));
        let before = listing_hash(dir).unwrap();
        assert_eq!(seen.listed.values().collect::<Vec<_>>(), [&before]);
        assert!(listing_holds(dir, &before, None));
        for output in ["velt", "velt-native"] {
            std::fs::create_dir_all(dir.join("target").join(output)).unwrap();
            assert!(listing_holds(dir, &before, None), "{output}");
            // Gone again, it is as it was; noted with it, that is a change.
            let with = listing_hash(dir).unwrap();
            assert!(listing_holds(dir, &with, None), "{output}");
            std::fs::remove_dir_all(dir.join("target")).unwrap();
            assert!(listing_holds(dir, &before, None) && !listing_holds(dir, &with, None));
        }
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        assert!(
            !listing_holds(dir, &before, None),
            "a `target` of somebody else's"
        );
        let with_target = listing_hash(dir).unwrap();
        std::fs::create_dir_all(dir.join("target/velt-native")).unwrap();
        assert!(
            listing_holds(dir, &with_target, None),
            "it was there before"
        );
        std::fs::write(dir.join("b.ts"), "").unwrap();
        assert!(!listing_holds(dir, &before, None) && !listing_holds(dir, &with_target, None));
        std::fs::remove_file(dir.join("b.ts")).unwrap();
        std::fs::remove_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("target"), "").unwrap();
        assert!(!listing_holds(dir, &before, None));
        assert!(!listing_holds(&dir.join("none"), &before, None));
    }

    /// A worktree of git's lists as the repository does, and a checkout nobody built in as one with a `target`.
    #[test]
    fn another_checkout_lists_alike() {
        let tmp = tempfile::tempdir().unwrap();
        let (first, second) = (tmp.path().join("first"), tmp.path().join("second"));
        std::fs::create_dir_all(first.join(".git")).unwrap();
        std::fs::create_dir_all(first.join("target/velt")).unwrap();
        std::fs::create_dir(&second).unwrap();
        std::fs::write(second.join(".git"), "gitdir: first").unwrap();
        let noted = listing_hash(&first).unwrap();
        assert!(!listing_holds(&second, &noted, None));
        let before = listing_before_velt(&first, &noted).unwrap();
        assert!(listing_holds(&second, &before, None));
        assert!(listing_holds(&first, &before, None));
        std::fs::write(second.join("a.ts"), "").unwrap();
        assert!(!listing_holds(&second, &before, None));
        std::fs::write(first.join("a.ts"), "").unwrap();
        assert_eq!(listing_before_velt(&first, &noted), None, "another now");
    }

    /// The files of the build itself are in neither listing; a source beside them that is called alike is.
    #[test]
    fn a_build_s_own_files_are_no_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("app.velt"), "").unwrap();
        for exe in ["app", "app.exe"] {
            let output = || Output::of(&dir.join(exe));
            let list = || {
                record_build(output(), Default::default(), || {
                    drop(read_dir(dir).unwrap())
                })
            };
            let ((), seen) = list();
            let first = seen.listed.values().next().unwrap().clone();
            let dll =
                crate::native::c_library_files("acme/tiny", "z", "x86_64-pc-windows-msvc").shared;
            let dll = dll.strip_prefix("shared/").unwrap();
            let own = [
                "app.build-stamp",
                "app.exe.link-stamp",
                "app.o",
                "app.cgu12.obj",
                "app.std",
                "app.link-4711-0",
                "app.exe.old-4711-12",
                dll,
            ];
            let made = [&[exe][..], &own].concat();
            for name in &made {
                std::fs::write(dir.join(name), "").unwrap();
            }
            assert!(listing_holds(dir, &first, Some(&output())));
            assert!(!listing_holds(dir, &first, None), "another build's stamp");
            assert_eq!(list().1.listed.values().next().unwrap(), &first);
            for other in [
                "app.ts",
                "app.cgu.o",
                "application",
                "app.d.ts",
                "app.old-1",
                "app.link-a-1",
                "b.o",
                "b.dll",
            ] {
                std::fs::write(dir.join(other), "").unwrap();
                assert!(!listing_holds(dir, &first, Some(&output())), "{other}");
                std::fs::remove_file(dir.join(other)).unwrap();
            }
            for name in &made {
                std::fs::remove_file(dir.join(name)).unwrap();
            }
        }
    }
}
