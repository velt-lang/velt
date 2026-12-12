//! The link step of `velt build`: program objects → executable. Picks how the runtime is linked
//! (debug builds: the shared runtime when it is installed, so a link takes milliseconds; release
//! builds and `$VELT_RT_LIB`: the static one) and skips the link entirely when its inputs are
//! unchanged since the last link of the same executable (a stamp file beside it), so `velt run`
//! twice in a row links once. The linker writes a temporary file beside the executable, which is
//! then renamed into place: a program started from the executable's path while it is linked
//! again (another `velt test` in the package running the same harness) starts the old program or
//! the new one, never a file the linker is still writing.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What the link step did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linked {
    /// The linker ran.
    Linked,
    /// The executable was already linked from the same inputs.
    UpToDate,
}

/// Link the program's objects (the first is the main one) into `exe` for `target`.
pub fn link_executable(
    target: &str,
    program_objects: &[PathBuf],
    exe: &Path,
    release: bool,
    strip_debug: bool,
    native: &[velt_link::NativeLink],
    c_libs: &[String],
) -> Result<Linked, String> {
    let shared = if release {
        None
    } else {
        velt_link::find_shared_runtime_lib(target)
    };
    let runtime_lib = match shared {
        Some(lib) => lib,
        None => velt_link::find_runtime_lib(target)?,
    };
    let object = program_objects
        .first()
        .ok_or("ICE: linking a program without objects")?;
    let mut objects = program_objects.to_vec();
    // The C `main`, which calls `velt_main`: in no runtime, static or shared (#2196 M3).
    if !target.starts_with("wasm") {
        let bytes = velt_codegen_cl::emit_entry_object(target)?;
        let entry = entry_object_path(object);
        write_if_changed(&entry, &bytes)?;
        objects.push(entry);
    }
    let helpers = helpers_lib(target, &runtime_lib, || {
        velt_link::find_runtime_lib(target).ok()
    });
    let stamp_path = stamp_path(exe);
    let linker = velt_link::linker_identity(target);
    let key = link_key(
        target,
        &objects,
        (&runtime_lib, helpers.as_deref()),
        strip_debug,
        (native, c_libs),
        &linker,
    );
    if std::fs::read_to_string(&stamp_path).ok() == Some(stamp(&key, exe)) {
        return Ok(Linked::UpToDate);
    }
    // A link that fails half-way must not leave a stamp that matches the old executable.
    let _ = std::fs::remove_file(&stamp_path);
    let tmp = temporary_output(exe);
    let linked = velt_link::link(&velt_link::LinkRequest {
        target,
        objects: &objects,
        runtime_lib: &runtime_lib,
        output: &tmp,
        release: strip_debug,
        native,
        c_libs,
        helpers_lib: helpers.as_deref(),
    })
    .and_then(|()| {
        replace(&tmp, exe).map_err(|e| format!("cannot write `{}`: {e}", exe.display()))
    });
    if linked.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    linked?;
    // Best effort: without a stamp the next build just links again.
    let _ = std::fs::write(&stamp_path, stamp(&key, exe));
    Ok(Linked::Linked)
}

/// The archive a link of `runtime_lib` for `target` takes what the shared runtime keeps to itself
/// from (`velt_link::LinkRequest::helpers_lib`): the static runtime (`static_runtime` finds it),
/// for a link against the shared runtime. Its mimalloc, which std's heap hooks call
/// (std/lang/hooks/heap.velt, every native build: driver/heap_hooks.rs), and on arm64 Linux the
/// outline-atomics helpers LLVM's code calls: the shared runtime exports neither, and the bundled
/// linker's kit has no libgcc archive, so without it a debug build that links LLVM-compiled
/// objects (prebuilt hook modules, the std cache's) fails with undefined `__aarch64_*` symbols
/// (#3315). `None` for a link of the static runtime, and where no static runtime is installed.
fn helpers_lib(
    target: &str,
    runtime_lib: &Path,
    static_runtime: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if velt_link::is_shared_runtime_lib(runtime_lib, target) {
        static_runtime()
    } else {
        None
    }
}

/// `<dir>/<stem>.link-<pid>-<n>` beside `<dir>/<stem>.<ext>`: where the linker writes `exe`
/// before it is renamed into place. Without a `.` after the stem, the linkers that name a debug
/// file after their output (`link.exe`, `lld-link`: `<stem>.pdb`) name it as for `exe`, so the
/// program finds it.
fn temporary_output(exe: &Path) -> PathBuf {
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy();
    exe.with_file_name(format!("{stem}.link-{}", unique()))
}

/// `<pid>-<n>`: a name no other link, in this process or another, uses at the same time.
fn unique() -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{n}", std::process::id())
}

/// Rename the linked `tmp` to `exe`. Where the executable of a running program cannot be
/// replaced (Windows, on file systems without POSIX rename semantics), it can be renamed: it is
/// moved aside to `<exe>.old-<pid>-<n>` (a program started from the path just then does not
/// find it, but never starts a partial file), and removed once nothing runs it, here or by a
/// later link of `exe`.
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

/// Remove what [`replace`] moved aside from `exe` (best effort: one still running stays).
fn remove_old(exe: &Path) {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else {
        return;
    };
    let prefix = format!("{}.old-", name.to_string_lossy());
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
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

/// Hash of everything the link reads or is configured by: target, settings, object contents, the
/// runtime library, its helpers archive ([`helpers_lib`]) and native libraries (path, size,
/// modification time) and the linker ([`velt_link::linker_identity`]: the bundled lld and kit,
/// or `$VELT_LINKER`).
fn link_key(
    target: &str,
    objects: &[PathBuf],
    (runtime_lib, helpers): (&Path, Option<&Path>),
    strip_debug: bool,
    (native, c_libs): (&[velt_link::NativeLink], &[String]),
    linker: &str,
) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (target, strip_debug).hash(&mut h);
    for o in objects {
        std::fs::read(o).ok().hash(&mut h);
    }
    runtime_lib.hash(&mut h);
    file_stamp(runtime_lib).hash(&mut h);
    helpers.hash(&mut h);
    helpers.and_then(file_stamp).hash(&mut h);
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

/// The stamp file's contents: the link key and the executable it produced (size, modification
/// time), so a replaced or deleted executable is linked again.
fn stamp(key: &str, exe: &Path) -> String {
    format!("{key} {:?}\n", file_stamp(exe))
}

fn file_stamp(path: &Path) -> Option<(u64, SystemTime)> {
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
        let linked = temporary_output(&exe);
        // The debug file a linker names after its output (`<stem>.pdb`) is the executable's.
        assert_eq!(linked.with_extension("pdb"), exe.with_extension("pdb"));
        assert_ne!(temporary_output(&exe), linked);
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&linked, b"new").unwrap();
        replace(&linked, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        let names: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().flatten().collect();
        assert_eq!(names.len(), 1);
    }

    #[test]
    fn key_changes_with_the_inputs() {
        let tmp = tempfile::tempdir().unwrap();
        let (obj, rt) = (tmp.path().join("a.o"), tmp.path().join("rt.a"));
        std::fs::write(&obj, b"one").unwrap();
        std::fs::write(&rt, b"runtime").unwrap();
        let objs = [obj.clone()];
        const NONE: (&[velt_link::NativeLink], &[String]) = (&[], &[]);
        let key = link_key("t", &objs, (&rt, None), false, NONE, "L");
        assert_eq!(key, link_key("t", &objs, (&rt, None), false, NONE, "L"));
        assert_ne!(key, link_key("t", &objs, (&rt, None), true, NONE, "L"));
        assert_ne!(key, link_key("u", &objs, (&rt, None), false, NONE, "L"));
        let native = [velt_link::NativeLink {
            shared: rt.clone(),
            import_lib: None,
            static_obj: None,
        }];
        assert_ne!(
            key,
            link_key("t", &objs, (&rt, None), false, (&native, &[]), "L")
        );
        // Another C library (`native.c`) links again.
        let sqlite = ["-lsqlite3".to_string()];
        assert_ne!(
            key,
            link_key("t", &objs, (&rt, None), false, (&[], &sqlite), "L")
        );
        // Another linker (bundled ↔ system, another kit) links again.
        assert_ne!(key, link_key("t", &objs, (&rt, None), false, NONE, "M"));
        // The helpers archive is an input too.
        assert_ne!(
            key,
            link_key("t", &objs, (&rt, Some(&rt)), false, NONE, "L")
        );
        std::fs::write(&obj, b"two").unwrap();
        assert_ne!(key, link_key("t", &objs, (&rt, None), false, NONE, "L"));
    }

    /// A link against the shared runtime gets the static runtime as its helpers archive: for
    /// mimalloc's functions, which std's heap hooks call, on every target, and the outline-atomics
    /// helpers where LLVM's code calls them (arm64 Linux, #3315: such a debug link of a prebuilt
    /// hook object failed with undefined `__aarch64_cas4_acq`).
    #[test]
    fn links_against_the_shared_runtime_get_the_static_one_last() {
        let archive = || Some(PathBuf::from("/t/libvelt_support.a"));
        for (target, shared) in [
            ("aarch64-unknown-linux-gnu", "/t/libvelt_rt_shared.so"),
            ("x86_64-unknown-linux-gnu", "/t/libvelt_rt_shared.so"),
            ("aarch64-apple-darwin", "/t/libvelt_rt_shared.dylib"),
            ("x86_64-pc-windows-msvc", "C:/t/velt_rt_shared.dll.lib"),
        ] {
            assert_eq!(helpers_lib(target, Path::new(shared), archive), archive());
            // No static runtime installed: the link is as before.
            assert_eq!(helpers_lib(target, Path::new(shared), || None), None);
        }
        // The static runtime has mimalloc and the helpers itself.
        let never = || -> Option<PathBuf> { panic!("no archive is looked up") };
        let arm = "aarch64-unknown-linux-gnu";
        assert_eq!(
            helpers_lib(arm, Path::new("/t/libvelt_support.a"), never),
            None
        );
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
