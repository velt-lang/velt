use std::time::{Duration, SystemTime};

use super::*;

fn file(root: &Path, rel: &str, text: &str, secs: u64) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(time).unwrap();
}

fn rels(listing: &StdListing) -> Vec<&str> {
    listing.files.iter().map(|f| f.rel.as_str()).collect()
}

fn tree(root: &Path) -> StdTree {
    let listing = StdListing::read(root).unwrap();
    let read = |f: &StdFile| Some(probe::content_hash(&std::fs::read(&f.path).ok()?));
    StdTree {
        times: listing.times(),
        contents: listing.contents(read).unwrap(),
        listing: std::sync::Arc::new(listing),
    }
}

/// The std a stamp was written of at `written` is unchanged.
fn holds(root: &Path, tree: &StdTree, written: u64) -> bool {
    let written = u128::from(written) * 1_000_000_000;
    entry_holds(root, &tree.times, &tree.contents, Some(written))
}

#[test]
fn the_listing_has_the_files_of_the_walk_of_std() {
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let listing = StdListing::read(&std).unwrap();
    let files: Vec<PathBuf> = listing.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(files, crate::driver::all_std::std_files(&std).unwrap());
    assert!(files.len() > 1000);
    for (i, f) in listing.files.iter().enumerate() {
        assert_eq!(listing.position(&f.path), Some(i), "{}", f.rel);
    }
    assert_eq!(listing.position(&std.join("none.velt")), None);
}

#[test]
fn tests_the_import_map_and_other_packages_are_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for rel in [
        "b.velt",
        "a/z.velt",
        "a.velt",
        "a-b/c.velt",
        "a/imports.velt",
        "a/t.test.velt",
        "a/n.md",
        "imports.velt",
        ".hidden/x.velt",
        "target/x.velt",
        "own/x.velt", "own/deep/y.velt",
    ] {
        file(root, rel, "", 1);
    }
    let listing = StdListing::read(root).unwrap();
    let want = [
        "a/imports.velt",
        "a/z.velt",
        "a-b/c.velt",
        "a.velt",
        "b.velt",
    ];
    assert_eq!(rels(&listing), want);
    assert!(StdListing::read(&root.join("none")).is_none());
}

#[test]
fn an_entry_holds_until_a_file_s_contents_change() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    file(root, "a.velt", "a", 10);
    file(root, "d/b.velt", "b", 10);
    let was = tree(root);
    assert!(holds(root, &was, 100));
    // Only another time: the contents say it is the same.
    file(root, "a.velt", "a", 20);
    assert!(holds(root, &was, 100));
    // Another text of the same size, at another time.
    file(root, "a.velt", "c", 30);
    assert!(!holds(root, &was, 100));
    // At the time it had, which is not older than the stamp.
    file(root, "a.velt", "c", 10);
    assert!(!holds(root, &was, 10));
    file(root, "a.velt", "a", 10);
    assert!(holds(root, &was, 100));
    file(root, "d/c.velt", "", 10);
    assert!(!holds(root, &was, 100));
    std::fs::remove_file(root.join("d/c.velt")).unwrap();
    assert!(holds(root, &was, 100));
    std::fs::rename(root.join("d/b.velt"), root.join("b.velt")).unwrap();
    assert!(!holds(root, &was, 100));
}

#[test]
fn the_contents_are_kept_by_the_times() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("units");
    let hash = |n: usize| probe::content_hash(&n.to_le_bytes());
    assert_eq!(kept_contents(&dir, &hash(0)), None);
    for n in 0..TREES_KEPT + 1 {
        keep_contents(&dir, &hash(n), &hash(n + 100));
    }
    assert_eq!(kept_contents(&dir, &hash(0)), None);
    for n in 1..TREES_KEPT + 1 {
        assert_eq!(kept_contents(&dir, &hash(n)), Some(hash(n + 100)));
    }
    keep_contents(&dir, &hash(3), &hash(7));
    assert_eq!(kept_contents(&dir, &hash(3)), Some(hash(7)));
    assert_eq!(kept_contents(&dir, &hash(1)), Some(hash(101)));
    std::fs::write(dir.join(TREES), format!("{} {}", hash(3), &hash(7)[1..])).unwrap();
    assert_eq!(kept_contents(&dir, &hash(3)), None);
}

/// A listing made after the load has the times the load's files had when they were read.
#[test]
fn a_file_read_before_the_listing_is_listed_as_it_was_read() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    file(root, "a.velt", "a", 10);
    file(root, "b.velt", "b", 10);
    let before = StdListing::read(root).unwrap();
    vpm::steady::while_files_stay(|| {
        vpm::steady::stat(&root.join("a.velt"));
        file(root, "a.velt", "changed", 20);
        let now = StdListing::read(root).unwrap();
        assert_ne!(now.times(), before.times());
        assert_eq!(now.into_first_asked().times(), before.times());
    });
    assert!(before.is_settled());
    assert!(before.has(&root.join("a.velt"), (1, 10_000_000_000)));
    assert!(!before.has(&root.join("a.velt"), (1, 20_000_000_000)));
}
