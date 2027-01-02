//! Saves in a directory that was replaced by another under its name (replaced.rs, #8055).

use super::tests::{read_as, reported, touch, wait};
use super::*;

/// How a directory is replaced by another with the same files.
type Replace = fn(&Path);

fn copy(from: &Path, to: &Path) {
    // On Windows the name of a deleted directory is free once the watcher has let go of it.
    let start = Instant::now();
    while let Err(e) = std::fs::create_dir(to) {
        assert!(start.elapsed() < Duration::from_secs(120), "{to:?}: {e}");
        std::thread::sleep(POLL);
    }
    for entry in std::fs::read_dir(from).unwrap() {
        let file = entry.unwrap().path();
        let copy = to.join(file.file_name().unwrap());
        std::fs::copy(&file, &copy).unwrap();
        // As a tool that keeps times leaves it.
        touch(&copy, std::fs::metadata(&file).unwrap().modified().unwrap());
    }
}

/// `mv src old && mv new src`
fn swapped(src: &Path) {
    let (new, old) = (src.with_file_name("new"), src.with_file_name("old"));
    copy(src, &new);
    std::fs::rename(src, &old).unwrap();
    std::fs::rename(&new, src).unwrap();
}

/// Deleted and made again.
fn made_again(src: &Path) {
    let kept = src.with_file_name("kept");
    copy(src, &kept);
    std::fs::remove_dir_all(src).unwrap();
    copy(&kept, src);
}

/// A program of one file in `src` that `replace` replaces, before and after a build that reads it.
fn saves_are_seen(notify: bool, replace: Replace) {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir(&src).unwrap();
    let file = src.join("main.velt");
    std::fs::write(&file, "first").unwrap();
    touch(&file, SystemTime::now() - Duration::from_secs(60));
    let mut w = Watcher::new(notify);
    assert_eq!(w.notifies(), notify);
    let build = |w: &mut Watcher, text: &str| {
        let snap = w.snapshot();
        w.set([read_as(&file, text)], &snap);
        while wait(w, SETTLE * 3) {}
    };
    build(&mut w, "first");

    // With no build in between: the save, then one after it was reported.
    replace(&src);
    std::fs::write(&file, "saved after").unwrap();
    assert!(reported(&mut w), "saved in the new directory");
    std::fs::write(&file, "saved again, longer").unwrap();
    assert!(reported(&mut w), "saved there again");
    // A new module there.
    std::fs::write(src.join("more.velt"), "x").unwrap();
    assert!(reported(&mut w), "a new module in the new directory");

    // With a build in between.
    build(&mut w, "saved again, longer");
    let _ = std::fs::remove_dir_all(src.with_file_name("old"));
    let _ = std::fs::remove_dir_all(src.with_file_name("kept"));
    replace(&src);
    build(&mut w, "saved again, longer");
    std::fs::write(&file, "saved after a build").unwrap();
    assert!(
        reported(&mut w),
        "saved after a build read the new directory"
    );
}

/// The directory is away for a while, during which a build finds nothing.
fn a_directory_comes_back(notify: bool) {
    let dir = tempfile::tempdir().unwrap();
    let (src, away) = (dir.path().join("src"), dir.path().join("away"));
    std::fs::create_dir(&src).unwrap();
    let file = src.join("main.velt");
    std::fs::write(&file, "text").unwrap();
    touch(&file, SystemTime::now() - Duration::from_secs(60));
    let mut w = Watcher::new(notify);
    let snap = w.snapshot();
    w.set([read_as(&file, "text")], &snap);
    std::fs::rename(&src, &away).unwrap();
    assert!(reported(&mut w), "its files are gone");
    let snap = w.snapshot();
    w.add([file.clone()], &snap);
    while wait(&mut w, SETTLE * 3) {}
    std::fs::rename(&away, &src).unwrap();
    assert!(reported(&mut w), "it is back");
    std::fs::write(&file, "saved once it was back").unwrap();
    assert!(reported(&mut w), "saved in it");
}

#[test]
fn saves_after_a_swap_are_seen() {
    saves_are_seen(true, swapped);
}

#[test]
fn saves_after_a_swap_are_seen_by_polling() {
    saves_are_seen(false, swapped);
}

#[test]
fn saves_in_a_directory_made_again_are_seen() {
    saves_are_seen(true, made_again);
}

#[test]
fn saves_in_a_directory_that_was_away_are_seen() {
    a_directory_comes_back(true);
    a_directory_comes_back(false);
}

/// Directories with the same files as were read are no change, however often they are replaced.
#[test]
fn a_replaced_directory_with_the_same_files_is_no_change() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir(&src).unwrap();
    let file = src.join("main.velt");
    std::fs::write(&file, "text").unwrap();
    touch(&file, SystemTime::now() - Duration::from_secs(60));
    let mut w = Watcher::new(true);
    let snap = w.snapshot();
    w.set([read_as(&file, "text")], &snap);
    swapped(&src);
    assert!(!wait(&mut w, replaced::LOOK * 3), "nothing changed");
}

/// The new directory has a link where the one before had a file, or is one itself: a save where it leads
/// is seen, with a build in between and without.
#[cfg(unix)]
#[test]
fn links_that_come_with_a_directory_are_followed() {
    use std::os::unix::fs::symlink;
    for (whole, builds) in [(false, false), (false, true), (true, false), (true, true)] {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        let (src, file) = (at("src"), at("src").join("main.velt"));
        // The one the link leads to has the time and the length of the one that was read.
        let time = SystemTime::now() - Duration::from_secs(60);
        for d in ["src", "far"] {
            std::fs::create_dir(at(d)).unwrap();
            std::fs::write(at(d).join("main.velt"), "text").unwrap();
            touch(&at(d).join("main.velt"), time);
        }
        let mut w = Watcher::new(true);
        let build = |w: &mut Watcher| {
            let snap = w.snapshot();
            w.set([read_as(&file, "text")], &snap);
            while wait(w, SETTLE * 3) {}
        };
        build(&mut w);
        std::fs::rename(&src, at("old")).unwrap();
        if whole {
            symlink(at("far"), &src).unwrap();
        } else {
            std::fs::create_dir(at("new")).unwrap();
            symlink(at("far/main.velt"), at("new/main.velt")).unwrap();
            std::fs::rename(at("new"), &src).unwrap();
        }
        match builds {
            // The build comes before the next look: it alone finds the directory replaced.
            true => {
                w.notifier.as_mut().unwrap().rest = Duration::from_secs(3600);
                while w.poll().is_some() || wait(&mut w, SETTLE) {}
                build(&mut w);
            }
            // Until the directory was looked for.
            false => assert!(!wait(&mut w, replaced::LOOK * 3), "the same text"),
        }
        std::fs::write(at("far/main.velt"), "saved where it leads").unwrap();
        assert!(reported(&mut w), "whole {whole}, builds {builds}");
    }
}

/// A link to a directory on the way to a file that was read, made to lead to another directory: the file has
/// changed, and saves are seen where it leads now (#7488).
#[cfg(unix)]
#[test]
fn a_link_to_a_directory_that_leads_elsewhere_changes_the_files_behind_it() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let time = SystemTime::now() - Duration::from_secs(60);
    for (d, text) in [("real", "one"), ("other", "two")] {
        std::fs::create_dir(at(d)).unwrap();
        std::fs::write(at(d).join("a.velt"), text).unwrap();
        touch(&at(d).join("a.velt"), time);
    }
    std::fs::create_dir(at("app")).unwrap();
    symlink("../real", at("app/libs")).unwrap();
    let file = at("app/libs/a.velt");
    let mut w = Watcher::new(true);
    let snap = w.snapshot();
    w.set([read_as(&file, "one")], &snap);
    symlink("../other", at("app/new")).unwrap();
    std::fs::rename(at("app/new"), at("app/libs")).unwrap();
    assert!(reported(&mut w), "the link leads elsewhere");
    assert_eq!(w.changed(), std::slice::from_ref(&file));
    let snap = w.snapshot();
    w.set([read_as(&file, "two")], &snap);
    std::fs::write(at("other/a.velt"), "saved there").unwrap();
    assert!(reported(&mut w), "a save where it leads now");
}
