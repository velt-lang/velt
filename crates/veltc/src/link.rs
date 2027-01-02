//! The link step of `velt build`: program objects → executable. Links them with
//! velt_support's archive and skips the link entirely when its inputs are
//! unchanged since the last link of the same executable (a stamp file beside it), so `velt run`
//! twice in a row links once. The linker writes a temporary file beside the executable, which is
//! then renamed into place: a program started from the executable's path while it is linked
//! again (another `velt test` in the package running the same harness) starts the old program or
//! the new one, never a file the linker is still writing.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// What the link step did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linked {
    /// The linker ran.
    Linked,
    /// The executable was already linked from the same inputs.
    UpToDate,
}

/// Link the program's objects (the first is the main one) into `exe` for `target`; the link's stamp
/// is named after `stamps`.
pub fn link_executable(
    target: &str,
    program_objects: &[PathBuf],
    (exe, stamps): (&Path, &Path),
    strip_debug: bool,
    native: &[velt_link::NativeLink],
    c_libs: &[String],
    library: Option<&[String]>,
) -> Result<Linked, String> {
    let runtime_lib = velt_link::find_runtime_lib(target)?;
    let object = program_objects
        .first()
        .ok_or("ICE: linking a program without objects")?;
    let mut objects = program_objects.to_vec();
    // The C `main`, which calls `velt_main`.
    if !target.starts_with("wasm") && library.is_none() {
        let bytes = velt_codegen_cl::emit_entry_object(target)?;
        let entry = entry_object_path(object);
        write_if_changed(&entry, &bytes)?;
        objects.push(entry);
    }
    let stamp_path = stamp_path(stamps);
    let linker = velt_link::linker_identity(target);
    let key_of = |objects: Objects| {
        let rest = (native, c_libs);
        link_key(target, objects, &runtime_lib, strip_debug, rest, &linker)
    };
    let old = std::fs::read_to_string(&stamp_path).unwrap_or_default();
    // Std's objects are megabytes: read only where their sizes and times don't tell.
    let stats: Vec<_> = objects.iter().map(|o| file_stamp(o)).collect();
    let seen = key_of(Objects::Seen(&objects, &stats));
    if old.ends_with(&stamp(&seen, exe)) && older(&stats, &stamp_path) {
        return Ok(Linked::UpToDate);
    }
    let key = key_of(Objects::Read(&objects));
    let both = || stamp(&key, exe) + &stamp(&seen, exe);
    if old.starts_with(&stamp(&key, exe)) {
        let _ = std::fs::write(&stamp_path, both());
        return Ok(Linked::UpToDate);
    }
    // A link that fails half-way must not leave a stamp that matches the old executable.
    let _ = std::fs::remove_file(&stamp_path);
    let tmp = temporary_output(target, exe);
    let linked = velt_link::link(&velt_link::LinkRequest {
        target,
        objects: &objects,
        runtime_lib: &runtime_lib,
        output: &tmp,
        release: strip_debug,
        native,
        c_libs,
        library,
    })
    .and_then(|()| {
        replace(&tmp, exe).map_err(|e| format!("cannot write `{}`: {e}", exe.display()))
    });
    if linked.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    if let Some(dir) = tmp.parent().filter(|_| target.starts_with("wasm")) {
        let _ = std::fs::remove_dir(dir);
    }
    linked?;
    // Best effort: without a stamp the next build just links again. A library's objects are gone by then.
    if library.is_none() {
        let _ = std::fs::write(&stamp_path, both());
    }
    Ok(Linked::Linked)
}

/// `<dir>/<stem>.link-<pid>-<n>` beside `<dir>/<stem>.<ext>`: where the linker writes `exe`
/// before it is renamed into place. Without a `.` after the stem, the linkers that name a debug
/// file after their output (`link.exe`, `lld-link`: `<stem>.pdb`) name it as for `exe`, so the
/// program finds it.
///
/// A WebAssembly module has the name of the linker's output in it: there it is a directory, which holds
/// the module under its own name, so that every build gives the same bytes.
fn temporary_output(target: &str, exe: &Path) -> PathBuf {
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy();
    let tmp = exe.with_file_name(format!("{stem}.link-{}", unique()));
    match exe.file_name().filter(|_| target.starts_with("wasm")) {
        Some(name) => tmp.join(name),
        None => tmp,
    }
}

/// `<pid>-<n>`: a name no other link, in this process or another, uses at the same time.
fn unique() -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{n}", std::process::id())
}

/// Rename the linked `tmp` to `exe`. Where the executable of a running program cannot be
/// replaced (Windows, on file systems without POSIX rename semantics), it can be renamed: it is
/// moved aside to `<exe>.old-<pid>-<n>`, and removed once nothing runs it, here or by a
/// later link of `exe`. A program started from the path just then does not find it, but never starts a
/// partial file: whoever starts one looks again ([`start`], std/test/timed.velt).
fn replace(tmp: &Path, exe: &Path) -> std::io::Result<()> {
    if !cfg!(windows) {
        return std::fs::rename(tmp, exe);
    }
    let mut replaced = std::fs::rename(tmp, exe);
    if replaced.is_err() && exe.is_file() {
        let name = exe.file_name().unwrap_or_default().to_string_lossy();
        let aside = exe.with_file_name(format!("{name}.old-{}", unique()));
        if std::fs::rename(exe, &aside).is_ok() {
            replaced = std::fs::rename(tmp, exe);
            if replaced.is_err() {
                let _ = std::fs::rename(&aside, exe);
            }
        }
    }
    remove_old(exe);
    replaced
}

/// Starts the program `exe` with `run`, again where it isn't there because a link replaces it just now
/// ([`replace`]): it is there again in a moment, unless that link was ended.
pub fn start<T>(exe: &Path, mut run: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let began = Instant::now();
    let mut found = 0;
    loop {
        let ended = run();
        let is_missing = |e: &std::io::Error| {
            e.kind() == std::io::ErrorKind::NotFound && began.elapsed() < LIMIT
        };
        if !ended.as_ref().is_err_and(is_missing) {
            return ended;
        }
        if exe.is_file() {
            // There it is again, or what it needs to start isn't.
            found += 1;
            if found > 20 {
                return ended;
            }
        } else if !old(exe).is_empty() {
            // The old one is aside until the new one is there.
            std::thread::sleep(Duration::from_millis(5));
        } else if !exe.is_file() {
            return ended;
        }
    }
}

/// So long a program that is being replaced is looked for.
const LIMIT: Duration = Duration::from_secs(10);

/// Remove what [`replace`] moved aside from `exe` (best effort: one still running stays).
fn remove_old(exe: &Path) {
    for aside in old(exe) {
        let _ = std::fs::remove_file(aside);
    }
}

/// What [`replace`] moved aside from `exe` and is there still.
fn old(exe: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else {
        return vec![];
    };
    let prefix = format!("{}.old-", name.to_string_lossy());
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let is_old = |e: &std::fs::DirEntry| e.file_name().to_string_lossy().starts_with(&prefix);
    entries.filter(is_old).map(|e| e.path()).collect()
}

/// `<dir>/<name>.entry.<ext>` beside the program object `<dir>/<name>.<ext>`.
fn entry_object_path(object: &Path) -> PathBuf {
    let stem = object.file_stem().unwrap_or_default().to_string_lossy();
    let ext = object.extension().unwrap_or_default().to_string_lossy();
    object.with_file_name(format!("{stem}.entry.{ext}"))
}

/// `<exe>.link-stamp`.
fn stamp_path(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".link-stamp");
    exe.with_file_name(name)
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    std::fs::write(path, bytes).map_err(|e| format!("cannot write `{}`: {e}", path.display()))
}

/// What a link's key takes of its objects.
#[derive(Clone, Copy)]
enum Objects<'a> {
    /// What is in them.
    Read(&'a [PathBuf]),
    /// Their paths, and their sizes and times.
    Seen(&'a [PathBuf], &'a [Stat]),
}

/// A file's size and time, if it is there.
type Stat = Option<(u64, SystemTime)>;

/// Are objects with these `stats` older than the stamp at `stamp`? One that isn't may have been written again
/// at the same time as before, as far as the file system keeps it.
fn older(stats: &[Stat], stamp: &Path) -> bool {
    file_stamp(stamp).is_some_and(|(_, stamp)| {
        let older = |o: &Stat| o.is_some_and(|(_, time)| time < stamp);
        stats.iter().all(older)
    })
}

/// Hash of everything the link reads or is configured by: target, settings, the objects, the
/// archive and native libraries (path, size,
/// modification time) and the linker ([`velt_link::linker_identity`]: the bundled lld and kit,
/// or `$VELT_LINKER`).
fn link_key(
    target: &str,
    objects: Objects,
    runtime_lib: &Path,
    strip_debug: bool,
    (native, c_libs): (&[velt_link::NativeLink], &[String]),
    linker: &str,
) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (target, strip_debug).hash(&mut h);
    match objects {
        Objects::Read(objects) => (objects.iter()).for_each(|o| std::fs::read(o).ok().hash(&mut h)),
        Objects::Seen(objects, stats) => (objects, stats).hash(&mut h),
    }
    runtime_lib.hash(&mut h);
    file_stamp(runtime_lib).hash(&mut h);
    for n in native {
        for file in [
            Some(&n.shared),
            n.import_lib.as_ref(),
            n.static_obj.as_ref(),
        ] {
            file.hash(&mut h);
            file.and_then(|f| file_stamp(f)).hash(&mut h);
        }
    }
    c_libs.hash(&mut h);
    linker.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// A line of the stamp file: a link key and the executable it produced (size, modification
/// time), so a replaced or deleted executable is linked again. The file has two, of the objects as they
/// were read and as they were seen (`Objects`).
fn stamp(key: &str, exe: &Path) -> String {
    format!("{key} {:?}\n", file_stamp(exe))
}

fn file_stamp(path: &Path) -> Stat {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_files() {
        let dir = Path::new("target").join("velt");
        assert_eq!(
            entry_object_path(&dir.join("app.o")),
            dir.join("app.entry.o")
        );
        assert_eq!(
            stamp_path(&dir.join("app.exe")),
            dir.join("app.exe.link-stamp")
        );
    }

    #[test]
    fn links_beside_the_executable_and_renames() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("my.app.exe");
        let linked = temporary_output("x86_64-pc-windows-msvc", &exe);
        // The debug file a linker names after its output (`<stem>.pdb`) is the executable's.
        assert_eq!(linked.with_extension("pdb"), exe.with_extension("pdb"));
        assert_ne!(temporary_output("x86_64-pc-windows-msvc", &exe), linked);
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&linked, b"new").unwrap();
        replace(&linked, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        let names: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().flatten().collect();
        assert_eq!(names.len(), 1);
    }

    #[test]
    fn a_program_moved_aside_is_looked_for_again() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("app.exe");
        let (aside, new) = (tmp.path().join("app.exe.old-1-0"), tmp.path().join("new"));
        let read = || std::fs::read(&exe);
        // In no link's hands it is missing at once.
        let began = Instant::now();
        assert!(start(&exe, read).is_err());
        assert!(began.elapsed() < LIMIT / 2);
        std::fs::write(&aside, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();
        let mut asked = 0;
        let found = start(&exe, || {
            asked += 1;
            if asked == 3 {
                std::fs::rename(&new, &exe).unwrap();
            }
            read()
        });
        assert_eq!((found.unwrap(), asked), (b"new".to_vec(), 3));
        // There, but something it needs isn't, whether the old one still runs or not.
        let missing = || Err::<(), _>(std::io::ErrorKind::NotFound.into());
        let began = Instant::now();
        assert!(start(&exe, missing).is_err());
        std::fs::remove_file(&aside).unwrap();
        assert!(start(&exe, missing).is_err());
        assert!(began.elapsed() < LIMIT / 2);
    }

    #[test]
    fn key_changes_with_the_inputs() {
        let tmp = tempfile::tempdir().unwrap();
        let (obj, rt) = (tmp.path().join("a.o"), tmp.path().join("rt.a"));
        std::fs::write(&obj, b"one").unwrap();
        std::fs::write(&rt, b"runtime").unwrap();
        let objs = [obj.clone()];
        const NONE: (&[velt_link::NativeLink], &[String]) = (&[], &[]);
        let key = link_key("t", Objects::Read(&objs), &rt, false, NONE, "L");
        assert_eq!(
            key,
            link_key("t", Objects::Read(&objs), &rt, false, NONE, "L")
        );
        assert_ne!(
            key,
            link_key("t", Objects::Read(&objs), &rt, true, NONE, "L")
        );
        assert_ne!(
            key,
            link_key("u", Objects::Read(&objs), &rt, false, NONE, "L")
        );
        let native = [velt_link::NativeLink {
            shared: rt.clone(),
            import_lib: None,
            static_obj: None,
        }];
        assert_ne!(
            key,
            link_key("t", Objects::Read(&objs), &rt, false, (&native, &[]), "L")
        );
        // Another C library (`native.c`) links again.
        let sqlite = ["-lsqlite3".to_string()];
        assert_ne!(
            key,
            link_key("t", Objects::Read(&objs), &rt, false, (&[], &sqlite), "L")
        );
        // Another linker (bundled ↔ system, another kit) links again.
        assert_ne!(
            key,
            link_key("t", Objects::Read(&objs), &rt, false, NONE, "M")
        );
        std::fs::write(&obj, b"two").unwrap();
        assert_ne!(
            key,
            link_key("t", Objects::Read(&objs), &rt, false, NONE, "L")
        );
    }

    /// An object is read where its size and time don't say that it is the one linked.
    #[test]
    fn an_object_written_again_is_seen() {
        let tmp = tempfile::tempdir().unwrap();
        let (obj, at) = (tmp.path().join("a.o"), tmp.path().join("stamp"));
        let time = |path: &Path, secs: u64| {
            let file = std::fs::File::options().write(true).open(path).unwrap();
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000 + secs);
            file.set_modified(time).unwrap();
        };
        let write = |path: &Path, text: &str, secs: u64| {
            std::fs::write(path, text).unwrap();
            time(path, secs);
        };
        let objs = [obj.clone()];
        let stats = || [file_stamp(&obj)];
        let seen = || {
            let objects = Objects::Seen(&objs, &stats());
            link_key("t", objects, &at, false, (&[], &[]), "L")
        };
        write(&at, "", 10);
        write(&obj, "one", 5);
        let first = seen();
        assert!(older(&stats(), &at));
        write(&obj, "two", 6);
        assert_ne!(seen(), first);
        write(&obj, "longer", 5);
        assert_ne!(seen(), first);
        // At the time of the stamp: another of the same size may come at that time.
        write(&obj, "one", 10);
        assert!(!older(&stats(), &at));
        std::fs::remove_file(&obj).unwrap();
        assert!(!older(&stats(), &at));
    }

    #[test]
    fn link_and_codegen_agree_on_the_host() {
        // The runtime lookup tells the host target from others with velt_link's copy.
        assert_eq!(velt_link::host_triple(), velt_codegen_cl::host_triple());
    }

    #[test]
    fn stamp_tracks_the_executable() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("app");
        let missing = stamp("k", &exe);
        std::fs::write(&exe, b"exe").unwrap();
        assert_ne!(stamp("k", &exe), missing);
        assert_eq!(stamp("k", &exe), stamp("k", &exe));
    }
}
