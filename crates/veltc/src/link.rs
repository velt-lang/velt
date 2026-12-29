//! The link step of `velt build`: program objects → executable. Links them with
//! velt_support's archive and skips the link entirely when its inputs are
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
    strip_debug: bool,
    native: &[velt_link::NativeLink],
    c_libs: &[String],
) -> Result<Linked, String> {
    link_prepared(
        target,
        program_objects,
        exe,
        Profile::Release { strip_debug },
        native,
        c_libs,
    )
}

/// A release build with debug info keeps symbols but still uses release link settings.
pub(crate) enum Profile {
    Debug,
    Release { strip_debug: bool },
}

impl Profile {
    pub(crate) fn new(release: bool, debug_info: bool) -> Self {
        if release {
            Self::Release {
                strip_debug: !debug_info,
            }
        } else {
            Self::Debug
        }
    }

    fn debug_bytes(&self, size: usize) -> Option<usize> {
        matches!(self, Self::Debug).then_some(size)
    }
}

/// Link with the build profile when the driver knows it.
pub(crate) fn link_prepared(
    target: &str,
    program_objects: &[PathBuf],
    exe: &Path,
    profile: Profile,
    native: &[velt_link::NativeLink],
    c_libs: &[String],
) -> Result<Linked, String> {
    let strip_debug = matches!(profile, Profile::Release { strip_debug: true });
    let runtime_lib = velt_link::find_runtime_lib(target)?;
    let object = program_objects
        .first()
        .ok_or("ICE: linking a program without objects")?;
    let mut objects = program_objects.to_vec();
    // The C `main`, which calls `velt_main`.
    if !target.starts_with("wasm") {
        let bytes = velt_codegen_cl::emit_entry_object(target)?;
        let entry = entry_object_path(object);
        write_if_changed(&entry, &bytes)?;
        objects.push(entry);
    }
    let stamp_path = stamp_path(exe);
    let mut linker = velt_link::linker_identity(target);
    // A release build with debug info otherwise has the same settings as a debug build.
    if matches!(profile, Profile::Debug) && target.ends_with("-linux-gnu") {
        linker.push_str(" --build-id=fast");
    }
    let (key, bytes) = link_key(
        target,
        &objects,
        &runtime_lib,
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
    let linked = velt_link::link_for_build(
        &velt_link::LinkRequest {
            target,
            objects: &objects,
            runtime_lib: &runtime_lib,
            output: &tmp,
            release: strip_debug,
            native,
            c_libs,
        },
        profile.debug_bytes(bytes),
    )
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
/// archive and native libraries (path, size,
/// modification time) and the linker ([`velt_link::linker_identity`]: the bundled lld and kit,
/// or `$VELT_LINKER`).
fn link_key(
    target: &str,
    objects: &[PathBuf],
    runtime_lib: &Path,
    strip_debug: bool,
    (native, c_libs): (&[velt_link::NativeLink], &[String]),
    linker: &str,
) -> (String, usize) {
    let mut total = 0usize;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (target, strip_debug).hash(&mut h);
    let fast = hardware_crc();
    for o in objects {
        let data = std::fs::read(o).ok();
        // Use the bytes we read. On a read error leave the thread count to the linker.
        total = total.saturating_add(data.as_ref().map_or(usize::MAX, Vec::len));
        if fast {
            // As for std source keys in velt_loader::std_ast, cover every byte twice.
            use std::hash::BuildHasher;
            data.as_deref()
                .map(|bytes| {
                    let fold = foldhash::fast::FixedState::with_seed(0x05ee_da57).hash_one(bytes);
                    (bytes.len(), crc32fast::hash(bytes), fold)
                })
                .hash(&mut h);
        } else {
            data.hash(&mut h);
        }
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
    // An old key is exactly 16 hex digits. Even equal digits must miss across formats.
    let prefix = if fast { "2-" } else { "" };
    (format!("{prefix}{:016x}", h.finish()), total)
}

/// Keep the old stamp on machines where crc32fast would take its software path.
fn hardware_crc() -> bool {
    #[cfg(all(any(target_os = "linux", target_os = "macos"), target_arch = "x86_64"))]
    {
        std::is_x86_feature_detected!("pclmulqdq")
            && std::is_x86_feature_detected!("sse4.1")
            && std::is_x86_feature_detected!("ssse3")
    }
    #[cfg(all(any(target_os = "linux", target_os = "macos"), target_arch = "aarch64"))]
    {
        std::arch::is_aarch64_feature_detected!("crc")
    }
    #[cfg(not(all(
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    )))]
    {
        false
    }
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
    fn only_a_debug_build_can_limit_threads() {
        assert_eq!(Profile::new(false, false).debug_bytes(100), Some(100));
        assert_eq!(Profile::new(false, true).debug_bytes(100), Some(100));
        assert_eq!(Profile::new(true, false).debug_bytes(100), None);
        assert_eq!(Profile::new(true, true).debug_bytes(100), None);
    }

    #[test]
    fn object_contents_and_length_change_the_stamp_even_at_the_same_time() {
        let tmp = tempfile::tempdir().unwrap();
        let obj = tmp.path().join("hook.o");
        let runtime = tmp.path().join("runtime.a");
        std::fs::write(&runtime, b"runtime").unwrap();
        let paths = [obj.clone()];
        let key = || link_key("t", &paths, &runtime, false, (&[], &[]), "L");
        let mut bytes = vec![0; 65537];
        std::fs::write(&obj, &bytes).unwrap();
        let time = file_stamp(&obj).unwrap().1;
        let old = key();
        assert_eq!(old.1, bytes.len());
        let rewrite = |contents: &[u8]| {
            std::fs::write(&obj, contents).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&obj)
                .unwrap()
                .set_modified(time)
                .unwrap();
            key()
        };
        for at in [0, 32769, bytes.len() - 1] {
            bytes[at] = 1;
            assert_ne!(old, rewrite(&bytes));
            bytes[at] = 0;
        }
        let short = rewrite(&bytes[1..]);
        assert_ne!(old.0, short.0);
        assert_eq!(short.1, bytes.len() - 1);
        assert_eq!(old, rewrite(&bytes));
    }

    #[test]
    fn a_stamp_with_the_old_format_cannot_match_the_new_hash() {
        if !hardware_crc() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("app");
        std::fs::write(&exe, b"exe").unwrap();
        let key = link_key("t", &[], &exe, false, (&[], &[]), "L");
        let key = key.0;
        let old = key.strip_prefix("2-").unwrap();
        assert_eq!(old.len(), 16);
        assert_ne!(stamp(&key, &exe), stamp(old, &exe));
    }

    #[test]
    fn key_changes_with_the_inputs() {
        let tmp = tempfile::tempdir().unwrap();
        let (obj, rt) = (tmp.path().join("a.o"), tmp.path().join("rt.a"));
        std::fs::write(&obj, b"one").unwrap();
        std::fs::write(&rt, b"runtime").unwrap();
        let objs = [obj.clone()];
        const NONE: (&[velt_link::NativeLink], &[String]) = (&[], &[]);
        let key = link_key("t", &objs, &rt, false, NONE, "L");
        assert_eq!(key, link_key("t", &objs, &rt, false, NONE, "L"));
        assert_ne!(key, link_key("t", &objs, &rt, true, NONE, "L"));
        assert_ne!(key, link_key("u", &objs, &rt, false, NONE, "L"));
        let native = [velt_link::NativeLink {
            shared: rt.clone(),
            import_lib: None,
            static_obj: None,
        }];
        assert_ne!(key, link_key("t", &objs, &rt, false, (&native, &[]), "L"));
        // Another C library (`native.c`) links again.
        let sqlite = ["-lsqlite3".to_string()];
        assert_ne!(key, link_key("t", &objs, &rt, false, (&[], &sqlite), "L"));
        // Another linker (bundled ↔ system, another kit) links again.
        assert_ne!(key, link_key("t", &objs, &rt, false, NONE, "M"));
        std::fs::write(&obj, b"two").unwrap();
        assert_ne!(key, link_key("t", &objs, &rt, false, NONE, "L"));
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
