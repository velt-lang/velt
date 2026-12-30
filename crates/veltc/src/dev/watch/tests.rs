use super::*;

/// How long a change the test made may go unreported before the watcher counts as having lost
/// it: a guard against a hang, never a deadline the test races. Notifications come late on a
/// loaded machine (FSEvents took up to 11 s at a load average of 60, #2765).
const LOST: Duration = Duration::from_secs(120);

/// Poll until a change is reported (or `limit` passes).
pub(super) fn wait(w: &mut Watcher, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if w.poll().is_some() {
            return true;
        }
        std::thread::sleep(POLL);
    }
    false
}

/// Poll until the change the test just made is reported; false if the watcher lost it.
pub(super) fn reported(w: &mut Watcher) -> bool {
    wait(w, LOST)
}

/// Edits, files that appear, saves during the build and new `.velt` files next to watched
/// ones, each reported once after it settles.
fn reports_changes(notify: bool) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("main.velt");
    std::fs::write(&file, "a").unwrap();
    // Saved long before the first build (a recent save may have been made during it).
    touch(&file, SystemTime::now() - Duration::from_secs(60));
    let mut w = Watcher::new(notify);
    assert_eq!(w.notifies(), notify);
    let snap = w.snapshot();
    w.set([file.clone(), dir.path().join("missing.velt")], &snap);
    assert!(!wait(&mut w, SETTLE * 3), "nothing changed");
    std::fs::write(&file, "bb").unwrap();
    assert!(w.poll().is_none(), "not settled yet");
    assert!(reported(&mut w));
    assert!(!wait(&mut w, SETTLE * 3), "reported once");
    // A file that appears counts as a change.
    std::fs::write(dir.path().join("missing.velt"), "x").unwrap();
    assert!(reported(&mut w));
    // So does a new module nothing has read yet; other new files don't.
    std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
    assert!(!wait(&mut w, SETTLE * 5), "not a source file");
    let added = dir.path().join("added.velt");
    std::fs::write(&added, "x").unwrap();
    assert!(reported(&mut w));
    // Deleted and created again (`git stash`, a branch switch): new again.
    std::fs::remove_file(&added).unwrap();
    assert!(!wait(&mut w, SETTLE * 3), "a deletion alone needs no build");
    std::fs::write(&added, "x").unwrap();
    assert!(reported(&mut w), "recreated");
    // An editor's atomic save: write a temporary file, rename it over the original.
    let tmp = dir.path().join("main.velt.tmp");
    std::fs::write(&tmp, "atomic save").unwrap();
    std::fs::rename(&tmp, &file).unwrap();
    assert!(reported(&mut w), "renamed over");
    assert!(!wait(&mut w, SETTLE * 3), "reported once");
    saves_during_builds(&mut w, dir.path());
}

/// A build starts (snapshot), reads its files, and the watcher learns what it read only when it
/// ends: every save in between must lead to another build, none may be lost.
fn saves_during_builds(w: &mut Watcher, dir: &Path) {
    let file = dir.join("main.velt");
    let snap = w.snapshot();
    let read = [
        file.clone(),
        dir.join("added.velt"),
        dir.join("missing.velt"),
    ];
    w.set(read.clone(), &snap);
    assert!(!wait(w, SETTLE * 3), "a build during which nothing changed");
    // A watched file saved again while the build that read it was running.
    let snap = w.snapshot();
    std::fs::write(&file, "saved during the build").unwrap();
    w.set(read.clone(), &snap);
    assert!(reported(w), "saved during a build");
    // A new module the failed build read half-written: its last write came during the build,
    // after the build read it and before the watcher knew the file (#271).
    let late = dir.join("late.velt");
    let snap = w.snapshot();
    std::fs::write(&late, "").unwrap();
    std::fs::write(&late, "export function late() {}").unwrap();
    w.add([late.clone()], &snap);
    assert!(reported(w), "finished during a failed build");
    assert!(!wait(w, SETTLE * 3), "reported once");
    // The same with the module already there, empty, when the build started: its creation
    // started the build, which read it before its content was written.
    let half = dir.join("half.velt");
    std::fs::write(&half, "").unwrap();
    assert!(reported(w), "a new module");
    let snap = w.snapshot();
    std::fs::write(&half, "export function half() {}").unwrap();
    w.add([half.clone()], &snap);
    assert!(reported(w), "completed during a failed build");
    // A module that appeared during a build that didn't read it (the import still failed).
    let snap = w.snapshot();
    std::fs::write(dir.join("other.velt"), "x").unwrap();
    w.add([file.clone()], &snap);
    assert!(reported(w), "appeared during a failed build");
}

#[test]
fn reports_changes_by_polling() {
    reports_changes(false);
}

#[test]
fn reports_changes_from_notifications() {
    if Watcher::new(true).notifies() {
        reports_changes(true);
    }
}

/// Set `path`'s modification time.
pub(super) fn touch(path: &Path, time: SystemTime) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

/// The first build: nothing is watched yet, and file times come from a coarser clock than the
/// build's start, so a save during the build can look a few milliseconds older than the start.
fn first_build(notify: bool) {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    let module = dir.path().join("module.velt");
    let old = SystemTime::now() - Duration::from_secs(60);
    for f in [&main, &module] {
        std::fs::write(f, "x").unwrap();
        touch(f, old);
    }
    // Nothing saved recently: no second build.
    let mut w = Watcher::new(notify);
    w.set([main.clone(), module.clone()], &w.snapshot());
    assert!(!wait(&mut w, SETTLE * 3), "nothing changed");

    // A module the first build read, saved during it with a time just before its start.
    let mut w = Watcher::new(notify);
    let before = SystemTime::now();
    let snap = w.snapshot();
    std::fs::write(&module, "saved during the build").unwrap();
    touch(&module, before - Duration::from_millis(5));
    w.set([main.clone(), module.clone()], &snap);
    assert!(reported(&mut w), "read module saved");

    // A module the first build didn't read, created during it.
    let mut w = Watcher::new(notify);
    let before = SystemTime::now();
    let snap = w.snapshot();
    let created = dir.path().join("created.velt");
    std::fs::write(&created, "x").unwrap();
    touch(&created, before - Duration::from_millis(5));
    w.set([main.clone()], &snap);
    assert!(reported(&mut w), "module created");

    // Seeded with the program's directory, the first build is compared with the snapshot:
    // a save with an older time but another length is still a change.
    let mut w = Watcher::new(notify);
    w.seed([dir.path().to_path_buf()]);
    let snap = w.snapshot();
    std::fs::write(&main, "saved during the seeded build").unwrap();
    touch(&main, old);
    w.set([main.clone()], &snap);
    assert!(reported(&mut w), "seeded directory");

    // A lockfile saved just before `velt dev` started (`velt add`, `velt run`) and seeded: it
    // was not saved during the build, so no second build follows the first (#733).
    let lock = dir.path().join("velt.lock.json");
    std::fs::write(&lock, "{}").unwrap();
    touch(&main, old);
    let mut w = Watcher::new(notify);
    w.seed([dir.path().to_path_buf()]);
    w.seed_files([lock.clone()]);
    let snap = w.snapshot();
    w.set([main.clone(), lock.clone()], &snap);
    assert!(!wait(&mut w, SETTLE * 3), "seeded lockfile unchanged");
    // Saved during the build, it still is a change.
    let mut w = Watcher::new(notify);
    w.seed_files([lock.clone()]);
    let snap = w.snapshot();
    std::fs::write(&lock, "{ \"changed\": true }").unwrap();
    w.set([main.clone(), lock.clone()], &snap);
    assert!(reported(&mut w), "seeded lockfile saved");
}

#[test]
fn first_build_by_polling() {
    first_build(false);
}

#[test]
fn first_build_from_notifications() {
    if Watcher::new(true).notifies() {
        first_build(true);
    }
}

/// What a build read of `path`, holding `text`.
pub(super) fn read_as(path: &Path, text: &str) -> ReadFile {
    ReadFile {
        path: path.to_path_buf(),
        contents: Some(contents_hash(text.as_bytes())),
    }
}

/// A file that holds what the last build read is no change: not one saved just before
/// `velt dev` started, nor one saved with the same text.
fn same_contents(notify: bool) {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, "a").unwrap();
    let mut w = Watcher::new(notify);
    w.set([read_as(&main, "a")], &w.snapshot());
    assert!(!wait(&mut w, SETTLE * 3), "saved before the start");
    assert!(w.changed().is_empty());
    std::fs::write(&main, "a").unwrap();
    assert!(!wait(&mut w, SETTLE * 5), "saved with the same text");
    std::fs::write(&main, "b").unwrap();
    assert!(reported(&mut w), "another text of the same length");
    assert_eq!(w.changed(), std::slice::from_ref(&main));
    // The build read it before its last write.
    let mut w = Watcher::new(notify);
    w.set([read_as(&main, "half")], &w.snapshot());
    assert!(reported(&mut w), "read half-written");
    // Back with the text an earlier build read, after a build that failed without it.
    let away = dir.path().join("away");
    let module = dir.path().join("module.velt");
    std::fs::write(&module, "m").unwrap();
    let mut w = Watcher::new(notify);
    w.set([read_as(&main, "b"), read_as(&module, "m")], &w.snapshot());
    std::fs::rename(&module, &away).unwrap();
    assert!(reported(&mut w), "gone");
    let snap = w.snapshot();
    w.add([read_as(&main, "b")], &snap);
    assert!(!wait(&mut w, SETTLE * 3), "the build knew that it was gone");
    std::fs::rename(&away, &module).unwrap();
    assert!(reported(&mut w), "back");
    assert!(read_as(&module, "m").is_current() && !read_as(&module, "n").is_current());
    let mut w = Watcher::new(notify);
    w.set([read_as(&main, "half")], &w.snapshot());
    assert!(reported(&mut w));
    assert_eq!(w.changed(), std::slice::from_ref(&main));
}

#[test]
fn same_contents_by_polling() {
    same_contents(false);
}

#[test]
fn same_contents_from_notifications() {
    if Watcher::new(true).notifies() {
        same_contents(true);
    }
}

/// A second save of the same length within one tick of the file system's clock leaves the file's
/// time and length as they were: a notification of it is a change where the text is another than
/// the last build read, once, also of a file read through a symbolic link.
#[test]
fn a_save_within_the_clock_s_tick() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().canonicalize().unwrap();
    let at = |name: &str| dir.join(name);
    let old = SystemTime::now() - Duration::from_secs(60);
    let save = |name: &str, text: &str| {
        std::fs::write(at(name), text).unwrap();
        touch(&at(name), old);
    };
    let mut read = vec![];
    for name in ["main.velt", "unknown.velt", "linked.velt"] {
        save(name, "a");
        read.push(read_as(&at(name), "a"));
    }
    read[1].contents = None;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("linked.velt", at("link.velt")).unwrap();
        read[2].path = at("link.velt");
    }
    // The links are known to a watcher with notifications only.
    let mut w = Watcher::new(true);
    if !w.notifies() {
        return;
    }
    let named = |name: &str| vec![(Seen::Changed, at(name))];
    let start = |w: &mut Watcher| {
        for name in ["main.velt", "unknown.velt", "linked.velt"] {
            save(name, "a");
        }
        let snap = w.snapshot();
        w.set(read.clone(), &snap);
    };
    start(&mut w);
    assert!(!w.check_paths(named("main.velt")), "the same text");
    save("main.velt", "b");
    assert!(w.check_paths(named("main.velt")), "another text");
    assert_eq!(w.changed(), [at("main.velt")]);
    assert!(!w.check_paths(named("main.velt")), "the same save again");
    // A build has read it.
    let snap = w.snapshot();
    w.set([read_as(&at("main.velt"), "b")], &snap);
    assert!(!w.check_paths(named("main.velt")), "what the build read");
    save("main.velt", "c");
    assert!(w.check_paths(named("main.velt")), "saved after that build");
    start(&mut w);
    save("unknown.velt", "b");
    assert!(!w.check_paths(named("unknown.velt")), "no text to compare");
    save("linked.velt", "b");
    assert!(w.check_paths(named("linked.velt")), "through its link");
    assert_eq!(w.changed(), std::slice::from_ref(&read[2].path));
    std::fs::remove_file(at("main.velt")).unwrap();
    assert!(w.check_paths(named("main.velt")), "gone");
    assert!(!w.check_paths(named("main.velt")), "still gone");
}

/// `wait` returns at the notification, not after its limit.
#[test]
fn a_notification_ends_the_wait() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, "a").unwrap();
    let mut w = Watcher::new(true);
    w.set([read_as(&main, "a")], &w.snapshot());
    w.report_at_once(true);
    if !w.notifies() {
        return;
    }
    std::fs::write(&main, "b").unwrap();
    let start = Instant::now();
    while w.poll().is_none() {
        w.wait(LOST);
        assert!(start.elapsed() < LOST, "waited out its limit");
    }
}

/// Saves of a file that is read through a symbolic link, in place and renamed over, are changes of
/// the link, also through a second link; so is a link on the way that leads elsewhere.
/// `relative`: the files are named from the working directory, as `velt dev main.velt` names them.
#[cfg(unix)]
fn linked_files(notify: bool, relative: bool) {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let old = SystemTime::now() - Duration::from_secs(60);
    let root = match relative {
        true => {
            let cwd = std::env::current_dir().unwrap();
            let up: PathBuf = cwd.components().skip(1).map(|_| "..").collect();
            up.join(
                dir.path()
                    .canonicalize()
                    .unwrap()
                    .strip_prefix("/")
                    .unwrap(),
            )
        }
        false => dir.path().to_path_buf(),
    };
    let at = |p: &str| root.join(p);
    for d in ["app", "lib", "mid", "other"] {
        std::fs::create_dir(at(d)).unwrap();
    }
    for f in ["lib/a.velt", "lib/b.velt", "other/b.velt"] {
        std::fs::write(at(f), "a").unwrap();
        touch(&at(f), old);
    }
    symlink("../lib/a.velt", at("app/one.velt")).unwrap();
    symlink(dir.path().join("lib/a.velt"), at("app/two.velt")).unwrap();
    symlink("../mid/b.velt", at("app/far.velt")).unwrap();
    symlink("../lib/b.velt", at("mid/b.velt")).unwrap();
    let (one, two, far) = (at("app/one.velt"), at("app/two.velt"), at("app/far.velt"));
    let mut w = Watcher::new(notify);
    let read = [one.clone(), two.clone(), far.clone()];
    let start = |w: &mut Watcher| {
        let snap = w.snapshot();
        w.set(read.clone(), &snap);
        assert!(!wait(w, SETTLE * 3), "nothing changed");
    };
    start(&mut w);
    std::fs::write(at("lib/a.velt"), "in place").unwrap();
    assert!(reported(&mut w), "written in place");
    assert_eq!(w.changed(), [one.clone(), two.clone()]);
    start(&mut w);
    std::fs::write(at("lib/a.tmp"), "renamed over it").unwrap();
    std::fs::rename(at("lib/a.tmp"), at("lib/a.velt")).unwrap();
    assert!(reported(&mut w), "renamed over");
    assert_eq!(w.changed(), [one, two]);
    start(&mut w);
    std::fs::write(at("lib/b.velt"), "behind two links").unwrap();
    assert!(reported(&mut w), "behind two links");
    assert_eq!(w.changed(), std::slice::from_ref(&far));
    start(&mut w);
    symlink("../other/b.velt", at("mid/new")).unwrap();
    std::fs::rename(at("mid/new"), at("mid/b.velt")).unwrap();
    assert!(reported(&mut w), "a link on the way leads elsewhere");
    assert_eq!(w.changed(), std::slice::from_ref(&far));
    start(&mut w);
    std::fs::write(at("other/b.velt"), "where it leads now").unwrap();
    assert!(reported(&mut w), "the file it leads to now");
    assert_eq!(w.changed(), [far]);
    // The link the program names, made to lead elsewhere.
    start(&mut w);
    symlink("../other/b.velt", at("app/new")).unwrap();
    std::fs::rename(at("app/new"), at("app/one.velt")).unwrap();
    assert!(reported(&mut w), "a link leads elsewhere");
    assert_eq!(w.changed(), [at("app/one.velt")]);
    // A file beside the linked one that nothing read is none of the program's.
    start(&mut w);
    std::fs::write(at("lib/new.velt"), "x").unwrap();
    assert!(
        !wait(&mut w, SETTLE * 5),
        "not next to a file the build read"
    );
    // A directory on a link's way that leads elsewhere, to a file that is the same: no change, but the
    // file to look at from the next build on.
    for d in ["was", "is"] {
        std::fs::create_dir(at(d)).unwrap();
        std::fs::write(at(d).join("c.velt"), "a").unwrap();
        touch(&at(d).join("c.velt"), old);
    }
    symlink("was", at("way")).unwrap();
    symlink("../way/c.velt", at("app/by.velt")).unwrap();
    let by = at("app/by.velt");
    let start_by = |w: &mut Watcher| {
        let snap = w.snapshot();
        w.set([by.clone()], &snap);
        assert!(!wait(w, SETTLE * 3), "nothing changed");
    };
    start_by(&mut w);
    symlink("is", at("new")).unwrap();
    std::fs::rename(at("new"), at("way")).unwrap();
    start_by(&mut w);
    std::fs::write(at("is/c.velt"), "where the directory leads").unwrap();
    assert!(reported(&mut w), "the file behind the directory");
    assert_eq!(w.changed(), std::slice::from_ref(&by));
}

#[cfg(unix)]
#[test]
fn linked_files_by_polling() {
    linked_files(false, false);
    linked_files(false, true);
}

#[cfg(unix)]
#[test]
fn linked_files_from_notifications() {
    linked_files(true, false);
}

#[cfg(unix)]
#[test]
fn linked_files_named_from_the_working_directory() {
    linked_files(true, true);
}

/// Builds that read the same files follow their paths once; a file that is now a link to one with the
/// same text, which is no change, is followed all the same. `building`: made one while a build runs.
#[cfg(unix)]
fn a_file_made_a_link(notify: bool, building: bool) {
    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    let old = SystemTime::now() - Duration::from_secs(60);
    for d in ["app", "lib"] {
        std::fs::create_dir(at(d)).unwrap();
    }
    for f in ["app/a.velt", "lib/a.velt"] {
        std::fs::write(at(f), "a").unwrap();
        touch(&at(f), old);
    }
    let mut w = Watcher::new(notify);
    let start = |w: &mut Watcher| {
        let snap = w.snapshot();
        w.set([read_as(&at("app/a.velt"), "a")], &snap);
        assert!(!wait(w, SETTLE * 3), "nothing changed");
    };
    start(&mut w);
    let followed = w.resolved.as_ref().unwrap().files.as_ptr();
    start(&mut w);
    let again = w.resolved.as_ref().unwrap().files.as_ptr();
    assert_eq!(followed, again, "the same files");
    touch(&at("lib/a.velt"), old + Duration::from_secs(5));
    let snap = w.snapshot();
    std::os::unix::fs::symlink("../lib/a.velt", at("app/new")).unwrap();
    std::fs::rename(at("app/new"), at("app/a.velt")).unwrap();
    if building {
        w.set([read_as(&at("app/a.velt"), "a")], &snap);
    }
    // (Until the next build, too.)
    assert!(!wait(&mut w, SETTLE * 5), "the same text");
    std::fs::write(at("lib/a.velt"), "saved where it leads").unwrap();
    assert!(reported(&mut w), "the file it leads to");
    assert_eq!(w.changed(), [at("app/a.velt")]);
}

#[cfg(unix)]
#[test]
fn a_file_made_a_link_by_polling() {
    a_file_made_a_link(false, false);
    a_file_made_a_link(false, true);
}

#[cfg(unix)]
#[test]
fn a_file_made_a_link_from_notifications() {
    a_file_made_a_link(true, false);
    a_file_made_a_link(true, true);
}

/// A notification may name a file by its directory's resolved path (FSEvents does). One that is a link
/// since then is still the watched one, not the file it leads to.
#[cfg(unix)]
#[test]
fn a_file_made_a_link_is_known_by_another_name_of_its_directory() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let real = std::fs::canonicalize(tmp.path()).unwrap();
    for d in ["is/app", "lib"] {
        std::fs::create_dir_all(real.join(d)).unwrap();
    }
    for f in ["is/app/a.velt", "lib/a.velt"] {
        std::fs::write(real.join(f), "a").unwrap();
    }
    symlink("is", real.join("by")).unwrap();
    let file = real.join("by/app/a.velt");
    let mut w = Watcher::new(false);
    let snap = w.snapshot();
    w.set([read_as(&file, "a")], &snap);
    assert!(!w.links.has(&file), "no link yet");
    let named = real.join("is/app/a.velt");
    std::fs::remove_file(&named).unwrap();
    symlink("../../lib/a.velt", &named).unwrap();
    w.check_paths(vec![(Seen::Appeared, named)]);
    w.follow_new_links();
    assert!(w.links.has(&file), "followed as the link it is now");
}
