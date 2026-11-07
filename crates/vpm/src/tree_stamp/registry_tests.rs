//! A registry package in the cache, checked through its stamp: what each command must still
//! catch, and what it replaces from the registry.

use super::tests::{CLOCK_AHEAD, NO_RACY_WINDOW};
use super::*;
use crate::cache::fetch;
use crate::install::{install, InstallOptions};
use crate::manifest::MANIFEST_FILE;
use semver::Version;

const LIB: &str = "export const v = 1;\n";
const EDITED: &str = "export const v = 2;\n";

struct Published {
    tmp: tempfile::TempDir,
    loc: Locations,
    version: Version,
    checksum: String,
    dir: PathBuf,
}

/// `p` 1.0.0 published to a local registry and not fetched yet.
fn published() -> Published {
    let tmp = tempfile::tempdir().unwrap();
    let loc = Locations::under(&tmp.path().join("home"));
    let pkg = tmp.path().join("p");
    write_package(&pkg, "1.0.0", LIB);
    let entry = crate::registry::publish(&pkg, &loc).unwrap();
    let version = Version::new(1, 0, 0);
    let dir = loc.cached_package("p", &version);
    Published {
        tmp,
        loc,
        version,
        checksum: entry.checksum,
        dir,
    }
}

/// `p` 1.0.0 published and stamped in the cache, past the racy window (these tests make a tree
/// and stamp it at once, with no sleep).
fn cached() -> Published {
    NO_RACY_WINDOW.with(|c| c.set(true));
    let p = published();
    // A new copy isn't stamped when it is placed, whatever the clock says: the next look does it.
    p.fetch(TreeCheck::Files).unwrap();
    p.fetch(TreeCheck::Files).unwrap();
    assert!(stamp_path(&p.loc, &p.dir).exists());
    p
}

fn write_package(pkg: &Path, version: &str, lib: &str) {
    std::fs::create_dir_all(pkg.join("src/sub")).unwrap();
    std::fs::write(
        pkg.join(MANIFEST_FILE),
        format!("export const pkg: Package = {{ name: \"p\", version: \"{version}\" }};\n"),
    )
    .unwrap();
    std::fs::write(pkg.join("src/lib.velt"), lib).unwrap();
    std::fs::write(pkg.join("src/sub/x.velt"), "export const x = 1;\n").unwrap();
}

/// Wait until a change to `dir` can get a later time than it has (Windows's clock ticks about
/// every 15 ms).
fn past_the_clocks_tick(dir: &Path) {
    let made = std::fs::metadata(dir.join("src"))
        .unwrap()
        .modified()
        .unwrap();
    let later = made + std::time::Duration::from_millis(50);
    while std::time::SystemTime::now() < later {
        std::thread::yield_now();
    }
}

fn partial_entries(cache: &Path) -> Vec<String> {
    std::fs::read_dir(cache)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("partial"))
        .collect()
}

impl Published {
    fn fetch(&self, check: TreeCheck) -> Result<PathBuf, String> {
        fetch(&self.loc, ("p", &self.version), &self.checksum, check)
    }

    fn lib(&self) -> PathBuf {
        self.dir.join("src/lib.velt")
    }

    fn lib_text(&self) -> String {
        std::fs::read_to_string(self.lib()).unwrap()
    }

    /// Edit the cached `src/lib.velt` in place, same size, past the clock's tick.
    fn edit(&self) {
        past_the_clocks_tick(&self.dir);
        std::fs::write(self.lib(), EDITED).unwrap();
    }

    /// [`Published::edit`], with a stamp written for the edited tree and naming the lock's
    /// checksum: anything running as the user could write it.
    fn edit_and_forge(&self) {
        self.edit();
        let edited = crate::contents::checksum(&self.dir).unwrap();
        assert_ne!(edited, self.checksum);
        let read = || crate::contents::checksum(&self.dir);
        let want = (None, TreeCheck::Files);
        checksum(&self.loc, &self.dir, want, |_, _| String::new(), read).unwrap();
        let stamp = stamp_path(&self.loc, &self.dir);
        let text = std::fs::read_to_string(&stamp).unwrap();
        std::fs::write(&stamp, text.replacen(&edited, &self.checksum, 1)).unwrap();
    }

    /// See `check` put the package back after a change. Windows updates a directory's times a
    /// moment after an entry changes (`tests::stamp_believed`), so a first look may not see it.
    fn caught(&self, what: &str, check: TreeCheck) {
        let settled = (0..5_000).any(|_| {
            std::thread::yield_now();
            self.fetch(check).unwrap();
            crate::contents::checksum(&self.dir).as_deref() == Ok(self.checksum.as_str())
        });
        assert!(settled, "{what} was not caught by {check:?}");
    }

    /// An app with `p` as a registry dependency.
    fn app(&self) -> PathBuf {
        let app = self.tmp.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join(MANIFEST_FILE),
            "export const pkg: Package = { name: \"app\", version: \"1.0.0\", dependencies: { p: \"^1.0.0\" } };\n",
        )
        .unwrap();
        app
    }
}

/// A build doesn't read the package: an edit in place stays there through its check, which is
/// the proof the stamp is used, until a check of every file replaces it.
#[test]
fn a_build_takes_the_stamp_and_every_file_check_sees_an_edit() {
    let p = cached();
    p.edit();
    p.fetch(TreeCheck::Directories).unwrap();
    assert_eq!(p.lib_text(), EDITED);
    p.fetch(TreeCheck::Files).unwrap();
    assert_eq!(p.lib_text(), LIB);
}

/// The stamp holds the content checksum, the kind the lock has: a build compares it with the
/// lock, and a tree hashed another way would never match.
#[test]
fn the_stamp_holds_the_contents_checksum() {
    let p = cached();
    let text = std::fs::read_to_string(stamp_path(&p.loc, &p.dir)).unwrap();
    assert_eq!(text.lines().next(), Some(p.checksum.as_str()));
}

/// On Unix, an edit that restores the size and the modification time still changes the inode
/// change time.
#[cfg(unix)]
#[test]
fn an_edit_that_restores_the_modification_time_is_still_caught() {
    let p = cached();
    let modified = std::fs::metadata(p.lib()).unwrap().modified().unwrap();
    std::fs::write(p.lib(), EDITED).unwrap();
    std::fs::File::options()
        .write(true)
        .open(p.lib())
        .unwrap()
        .set_modified(modified)
        .unwrap();
    p.fetch(TreeCheck::Files).unwrap();
    assert_eq!(p.lib_text(), LIB);
}

/// A forged stamp is believed by every check except the one that promises not to.
#[test]
fn every_byte_ignores_a_forged_stamp() {
    let p = cached();
    p.edit_and_forge();
    for believed in [TreeCheck::Directories, TreeCheck::Files] {
        p.fetch(believed).unwrap();
        assert_eq!(p.lib_text(), EDITED, "{believed:?}");
    }
    p.fetch(TreeCheck::Bytes).unwrap();
    assert_eq!(p.lib_text(), LIB);
}

/// `velt install --locked` asks for every byte, through to the cache.
#[test]
fn an_install_with_locked_reads_a_registry_package_in_full() {
    let p = cached();
    let app = p.app();
    install(&app, &p.loc, InstallOptions::default()).unwrap();
    p.edit_and_forge();
    install(&app, &p.loc, InstallOptions::default()).unwrap();
    assert_eq!(p.lib_text(), EDITED);
    let locked = InstallOptions {
        locked: true,
        ..Default::default()
    };
    install(&app, &p.loc, locked).unwrap();
    assert_eq!(p.lib_text(), LIB);
}

/// A build sees a file added inside the package, removed or renamed, and puts the package back.
#[test]
fn a_build_replaces_a_tree_whose_directories_changed() {
    for change in [
        "add",
        "remove",
        "rename",
        "rename directory",
        "remove directory",
    ] {
        let p = cached();
        past_the_clocks_tick(&p.dir);
        let src = p.dir.join("src");
        match change {
            "add" => std::fs::write(src.join("new.velt"), "").unwrap(),
            "remove" => std::fs::remove_file(p.lib()).unwrap(),
            "rename" => std::fs::rename(p.lib(), src.join("moved.velt")).unwrap(),
            "rename directory" => std::fs::rename(src.join("sub"), src.join("other")).unwrap(),
            _ => std::fs::remove_dir_all(src.join("sub")).unwrap(),
        }
        p.caught(change, TreeCheck::Directories);
        assert!(!src.join("new.velt").exists(), "{change}");
        assert!(!src.join("moved.velt").exists(), "{change}");
        assert_eq!(p.lib_text(), LIB, "{change}");
    }
}

/// A tree gone, or replaced by part of itself, comes back from the registry: its stale stamp
/// can't vouch for what is there now.
#[test]
fn a_missing_or_partial_tree_is_fetched_again() {
    let p = cached();
    std::fs::remove_dir_all(&p.dir).unwrap();
    p.fetch(TreeCheck::Directories).unwrap();
    assert_eq!(p.lib_text(), LIB);

    let p = cached();
    past_the_clocks_tick(&p.dir);
    std::fs::remove_dir_all(&p.dir).unwrap();
    std::fs::create_dir_all(p.dir.join("src")).unwrap();
    std::fs::write(p.dir.join(MANIFEST_FILE), "export const pkg = {};\n").unwrap();
    p.caught("a partial tree", TreeCheck::Directories);
    assert_eq!(p.lib_text(), LIB);
}

/// A tree changed within the times' resolution of now isn't stamped, so a build reads it.
#[test]
fn a_package_fetched_just_now_is_not_stamped() {
    NO_RACY_WINDOW.with(|c| c.set(false));
    let p = published();
    p.fetch(TreeCheck::Directories).unwrap();
    assert!(!stamp_path(&p.loc, &p.dir).exists());
    // Unstamped, a build reads the tree and replaces what changed in the window.
    std::fs::write(p.lib(), EDITED).unwrap();
    p.fetch(TreeCheck::Directories).unwrap();
    assert_eq!(p.lib_text(), LIB);
    // The same tree later is stamped. The clock moves rather than the tree's times.
    CLOCK_AHEAD.with(|c| c.set(std::time::Duration::from_secs(3600)));
    p.fetch(TreeCheck::Directories).unwrap();
    CLOCK_AHEAD.with(|c| c.set(std::time::Duration::ZERO));
    assert!(stamp_path(&p.loc, &p.dir).exists());
}

/// The stamp answers for the tree, the lock for the package: a stamped tree the lock disagrees
/// with doesn't pass, and a registry that can't provide what the lock names is an error that
/// leaves the good tree there.
#[test]
fn a_lock_that_disagrees_with_the_stamp_is_not_satisfied() {
    let p = cached();
    let check = TreeCheck::Directories;
    let err = fetch(&p.loc, ("p", &p.version), "sha256:other", check).unwrap_err();
    assert!(err.contains("checksum mismatch"), "{err}");
    assert_eq!(p.lib_text(), LIB);
    p.fetch(check).unwrap();

    // The registry now has other bytes for the version, and the lock follows them.
    let published = p.loc.registry_package("p", &p.version);
    std::fs::write(published.join("src/lib.velt"), EDITED).unwrap();
    let other = crate::contents::checksum(&published).unwrap();
    fetch(&p.loc, ("p", &p.version), &other, check).unwrap();
    assert_eq!(p.lib_text(), EDITED);
}

/// The hash reads through a link and the stamp looks only at the link: a link leading out, even
/// to equal bytes, would let later edits there through, so it never gets a stamp.
#[cfg(unix)]
#[test]
fn a_link_leading_out_of_a_cached_package_is_replaced() {
    for check in [TreeCheck::Files, TreeCheck::Directories] {
        let p = cached();
        past_the_clocks_tick(&p.dir);
        let outside = p.tmp.path().join("outside.velt");
        std::fs::write(&outside, LIB).unwrap();
        std::fs::remove_file(p.lib()).unwrap();
        std::os::unix::fs::symlink(&outside, p.lib()).unwrap();
        p.fetch(check).unwrap();
        let meta = std::fs::symlink_metadata(p.lib()).unwrap();
        assert!(meta.is_file(), "{check:?}");
    }
    // A package whose own directory is a link is not what an install put there.
    let p = cached();
    let elsewhere = p.tmp.path().join("elsewhere");
    std::fs::rename(&p.dir, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &p.dir).unwrap();
    p.fetch(TreeCheck::Directories).unwrap();
    assert!(std::fs::symlink_metadata(&p.dir).unwrap().is_dir());
}

/// What the lock's checksum doesn't cover isn't a change to the package: it stays, and costs one
/// read.
#[test]
fn a_file_outside_what_a_package_distributes_is_left_alone() {
    let p = cached();
    past_the_clocks_tick(&p.dir);
    let extra = p.dir.join("notes.txt");
    std::fs::write(&extra, "mine").unwrap();
    p.fetch(TreeCheck::Files).unwrap();
    assert!(extra.exists());
}

/// Each version has its tree and its stamp, and `velt update` moves to a new one without
/// touching the old.
#[test]
fn an_update_fetches_the_new_version_under_its_own_stamp() {
    let p = cached();
    let app = p.app();
    let installed = install(&app, &p.loc, InstallOptions::default()).unwrap();
    installed.graph.verify_fetched().unwrap();
    let pkg = p.tmp.path().join("p");
    write_package(&pkg, "1.0.1", EDITED);
    crate::registry::publish(&pkg, &p.loc).unwrap();
    let update = InstallOptions {
        update: true,
        ..Default::default()
    };
    let updated = install(&app, &p.loc, update).unwrap();
    updated.graph.verify_fetched().unwrap();
    let new = p.loc.cached_package("p", &Version::new(1, 0, 1));
    assert_eq!(
        std::fs::read_to_string(new.join("src/lib.velt")).unwrap(),
        EDITED
    );
    assert!(stamp_path(&p.loc, &new).exists());
    assert_ne!(stamp_path(&p.loc, &new), stamp_path(&p.loc, &p.dir));
    assert_eq!(p.lib_text(), LIB);
}

/// What the driver runs before compiling: an edit in place, which a build's directory check
/// doesn't see, is caught, with what to delete; deleting it and installing gets the package back.
#[test]
fn a_build_that_is_no_longer_a_no_op_checks_registry_files() {
    let p = cached();
    let app = p.app();
    let build = || InstallOptions {
        tree_check: TreeCheck::Directories,
        ..Default::default()
    };
    let installed = install(&app, &p.loc, build()).unwrap();
    installed.graph.verify_fetched().unwrap();
    // With no stamp to go by it hashes the package the way the lock did.
    std::fs::remove_file(stamp_path(&p.loc, &p.dir)).unwrap();
    installed.graph.verify_fetched().unwrap();
    p.edit();
    let installed = install(&app, &p.loc, build()).unwrap();
    assert_eq!(p.lib_text(), EDITED);
    let err = installed.graph.verify_fetched().unwrap_err();
    assert!(err.contains("changed since it was fetched"), "{err}");
    assert!(
        err.contains(&format!("delete `{}` to fetch it again", p.dir.display())),
        "{err}"
    );
    std::fs::remove_dir_all(&p.dir).unwrap();
    let installed = install(&app, &p.loc, build()).unwrap();
    installed.graph.verify_fetched().unwrap();
    assert_eq!(p.lib_text(), LIB);
}

/// A link out is refused by the check before compiling too, whatever bytes it leads to.
#[cfg(unix)]
#[test]
fn the_check_before_compiling_refuses_a_link_out() {
    let p = cached();
    let installed = install(&p.app(), &p.loc, InstallOptions::default()).unwrap();
    past_the_clocks_tick(&p.dir);
    let outside = p.tmp.path().join("outside.velt");
    std::fs::write(&outside, LIB).unwrap();
    std::fs::remove_file(p.lib()).unwrap();
    std::os::unix::fs::symlink(&outside, p.lib()).unwrap();
    let err = installed.graph.verify_fetched().unwrap_err();
    assert!(err.contains("symbolic link"), "{err}");
    assert!(err.contains(&p.dir.display().to_string()), "{err}");
}

/// A package that isn't cached, fetched by several installs at once: each gets a whole package,
/// and none finds another's half-written tree in its way.
#[test]
fn concurrent_fetches_each_get_the_whole_package() {
    let p = published();
    let pkg = p.loc.registry_package("p", &p.version);
    for i in 0..200 {
        std::fs::write(pkg.join(format!("src/f{i}.velt")), "export const f = 1;\n").unwrap();
    }
    let checksum = crate::contents::checksum(&pkg).unwrap();
    for round in 0..5 {
        let _ = std::fs::remove_dir_all(&p.dir);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    fetch(&p.loc, ("p", &p.version), &checksum, TreeCheck::Files)
                        .unwrap_or_else(|e| panic!("round {round}: {e}"));
                });
            }
        });
        assert_eq!(crate::contents::checksum(&p.dir).unwrap(), checksum);
    }
    let left = partial_entries(&p.loc.cache);
    assert!(left.is_empty(), "{left:?}");
}

/// A failed fetch leaves what was there, and no staging directory.
#[test]
fn a_failed_fetch_keeps_the_cached_tree() {
    let p = cached();
    p.edit();
    let published = p.loc.registry_package("p", &p.version);
    std::fs::write(published.join("src/lib.velt"), "corrupted").unwrap();
    let err = p.fetch(TreeCheck::Files).unwrap_err();
    assert!(err.contains("checksum mismatch"), "{err}");
    assert_eq!(p.lib_text(), EDITED);
    let left = partial_entries(&p.loc.cache);
    assert!(left.is_empty(), "{left:?}");
}
