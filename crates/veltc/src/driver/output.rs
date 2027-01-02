//! Where `build` puts its outputs, the executable and its objects (one per codegen unit), and
//! writing them: the objects, and the link into the executable.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::{BuildError, BuildOptions, Session};
use crate::cli::Emit;

/// Where `build` puts its outputs (relative paths are relative to the current directory).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputPaths {
    /// Linked executable (empty for `--emit obj`).
    pub executable: PathBuf,
    /// Object file.
    pub object: PathBuf,
}

impl OutputPaths {
    /// Object file of codegen unit `i`: [`Self::object`] for the first, `<stem>.cgu<i>.<ext>`
    /// beside it for the others.
    pub fn unit_object(&self, i: usize) -> PathBuf {
        if i == 0 {
            return self.object.clone();
        }
        let stem = self
            .object
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        match self.object.extension() {
            Some(ext) => self
                .object
                .with_file_name(format!("{stem}.cgu{i}.{}", ext.to_string_lossy())),
            None => self.object.with_file_name(format!("{stem}.cgu{i}")),
        }
    }

    /// Where the build links the std cache's objects from (`std_cache::link` puts them there):
    /// hard links (copies where the file system has none) in `<object stem>.std/`, named like the
    /// program's objects. The cache's files have no extension, which MSVC's linker reads as
    /// `<name>.obj`; and a link is the object the build used, whatever the cache's garbage
    /// collection does later.
    pub(crate) fn std_objects(&self) -> super::std_cache::Place {
        let stem = self
            .object
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        super::std_cache::Place {
            dir: self.object.with_file_name(format!("{stem}.std")),
            ext: (self.object.extension()).map_or("o".into(), |e| e.to_string_lossy().into_owned()),
        }
    }

    /// Removes the objects of codegen units `count` and above, left by an earlier build with more
    /// units (so a directory listing or a manual link doesn't pick up stale code).
    pub fn remove_unit_objects_from(&self, count: usize) {
        for i in count.max(1).. {
            let path = self.unit_object(i);
            if std::fs::remove_file(&path).is_err() {
                break;
            }
        }
    }

    /// The output paths of a build with `opts` for `target`. With [`BuildOptions::objects_away`] the
    /// objects of a program named by `-o` are in a directory of their own where a build without `-o`
    /// has them, told from other programs of the name by where the program is: the folder it goes to
    /// may be one that is sent to a server. Where it can't be made or written to, they are beside it.
    pub(crate) fn of(opts: &BuildOptions, target: &str) -> OutputPaths {
        let paths = Self::new(&opts.input, opts.output.as_deref(), opts.emit, target);
        if !opts.objects_away || opts.output.is_none() || opts.emit != Emit::Exe {
            return paths;
        }
        paths.objects_in(&default_dir(&opts.input))
    }

    /// These paths with the objects in `<dir>/objects/<stem>-<hash of the program's path>`.
    fn objects_in(self, dir: &Path) -> OutputPaths {
        use std::hash::{Hash, Hasher};
        let absolute = |p: &Path| {
            let cwd = std::env::current_dir().unwrap_or_default();
            vpm::relpath::absolute(&cwd.join(p))
        };
        let executable = absolute(&self.executable);
        if executable.parent() == Some(&*absolute(dir)) {
            return self;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        executable.hash(&mut h);
        let stem = self.object.file_stem().unwrap_or_default();
        let name = format!("{}-{:016x}", stem.to_string_lossy(), h.finish());
        let all = dir.join("objects");
        let dir = all.join(name);
        // Which program they are of is written down again while that isn't there: it is being built.
        let of = dir.join(OF);
        let begins = !executable.is_file() || !of.is_file();
        let writes = match begins {
            true => std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(&of, executable.to_string_lossy().as_bytes())),
            // One that another user made, or that came with a `target` from elsewhere, may be read only.
            false => (std::fs::File::options().append(true).open(&of)).map(drop),
        };
        if writes.is_err() {
            return self;
        }
        if begins {
            remove_objects_of_none(&all);
        }
        let object = dir.join(self.object.file_name().unwrap_or_default());
        OutputPaths { object, ..self }
    }

    /// The program's file name where its objects are, which stamps are named after and lie beside.
    pub(crate) fn stamps(&self) -> PathBuf {
        let name = self.executable.file_name().unwrap_or_default();
        self.object.with_file_name(name)
    }

    /// Output paths for `input` given `-o`, `--emit` and the target.
    pub fn new(input: &Path, output: Option<&Path>, emit: Emit, target: &str) -> OutputPaths {
        let dir = default_dir(input);
        if velt_codegen_llvm::is_wasm(target) {
            return Self::wasm(input, output, emit, &dir);
        }
        let windows = target.contains("windows");
        let obj_ext = if windows { "obj" } else { "o" };
        let stem = input
            .file_stem()
            .map_or_else(|| "main".into(), |s| s.to_string_lossy().into_owned());

        if emit == Emit::Obj {
            let object = match output {
                Some(o) => o.to_path_buf(),
                None => dir.join(format!("{stem}.{obj_ext}")),
            };
            return OutputPaths {
                executable: PathBuf::new(),
                object,
            };
        }

        if emit.library() {
            let executable = output.map_or_else(
                || dir.join(library_name(&stem, target, emit)),
                Path::to_path_buf,
            );
            let object = executable.with_extension(obj_ext);
            return OutputPaths { executable, object };
        }

        let executable = match output {
            // `link.exe /OUT:foo` would produce an unrunnable `foo`; Windows executables need `.exe`.
            Some(o) if windows && o.extension().is_none() => o.with_extension("exe"),
            Some(o) => o.to_path_buf(),
            None => dir.join(if windows { format!("{stem}.exe") } else { stem }),
        };
        // Object next to the executable: `<exe name without .exe>.<obj_ext>`.
        let name = executable
            .file_name()
            .map_or_else(|| "main".into(), |s| s.to_string_lossy().into_owned());
        let base = if windows {
            name.strip_suffix(".exe").unwrap_or(&name)
        } else {
            &name
        };
        let object = executable.with_file_name(format!("{base}.{obj_ext}"));
        OutputPaths { executable, object }
    }

    /// Refuses an output that exists and is no ordinary file, before the build touches anything
    /// beside it: the linker makes the file anew, so a device's or a pipe's place would be taken
    /// by the program.
    pub(super) fn check(&self) -> Result<(), BuildError> {
        let out = match self.executable.as_os_str().is_empty() {
            true => &self.object,
            false => &self.executable,
        };
        // Through links: one to an ordinary file is fine, as is one to nothing.
        let Ok(meta) = std::fs::metadata(out) else {
            return Ok(());
        };
        if meta.is_file() {
            return Ok(());
        }
        let what = match meta.is_dir() {
            true => "a directory; name the file to write in it",
            false => "a device, a pipe or a socket, not a file",
        };
        Err(BuildError::Failed(format!(
            "cannot write the output to `{}`: it is {what}",
            out.display()
        )))
    }

    /// WebAssembly outputs: `<stem>.wasm` (a module, not an executable) and `<stem>.o`.
    fn wasm(input: &Path, output: Option<&Path>, emit: Emit, default_dir: &Path) -> OutputPaths {
        let stem = input
            .file_stem()
            .map_or_else(|| "main".into(), |s| s.to_string_lossy().into_owned());
        if emit == Emit::Obj {
            let object =
                output.map_or_else(|| default_dir.join(format!("{stem}.o")), Path::to_path_buf);
            return OutputPaths {
                executable: PathBuf::new(),
                object,
            };
        }
        let executable = match output {
            Some(o) if o.extension().is_none() => o.with_extension("wasm"),
            Some(o) => o.to_path_buf(),
            None => default_dir.join(format!("{stem}.wasm")),
        };
        let object = executable.with_extension("o");
        OutputPaths { executable, object }
    }
}

/// Where a build without `-o` puts its outputs: `target/velt` of the package `input` belongs to,
/// wherever `velt` runs, so the members of a workspace built from its root keep their programs and
/// build stamps apart (docs/internals/design/workspaces.md). Relative (to the current directory)
/// when that is the package root, or `input` is in no package.
pub fn default_dir(input: &Path) -> PathBuf {
    let relative = Path::new("target").join("velt");
    let Some(root) = input.parent().and_then(vpm::manifest::find_package_root) else {
        return relative;
    };
    let cwd = std::env::current_dir().map(|d| vpm::relpath::absolute(&d));
    if cwd.is_ok_and(|cwd| vpm::relpath::normalize(&cwd) == vpm::relpath::normalize(&root)) {
        return relative;
    }
    root.join(relative)
}

/// Where `velt run <file>` without `-o` puts the program of a file that is in no package and in
/// another directory than the current one: `target/velt/run-<hash of its directory>/<stem>`. Every
/// such file builds below the current directory, and two `main.velt` of two directories, run one
/// after the other or at once, are two programs. `None` for any other file: [`default_dir`] keeps
/// those apart.
pub fn run_output(input: &Path, target: &str) -> Option<PathBuf> {
    let dir = input.parent().filter(|d| !d.as_os_str().is_empty())?;
    if vpm::manifest::find_package_root(dir).is_some() {
        return None;
    }
    // By the real paths: one of the two may go through a link (macOS's `/var` is `/private/var`).
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| vpm::relpath::absolute(p));
    let dir = real(dir);
    if dir == real(Path::new(".")) {
        return None;
    }
    let mut hash = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&dir, &mut hash);
    let of_dir = format!("run-{:016x}", std::hash::Hasher::finish(&hash));
    let plain = OutputPaths::new(input, None, Emit::Exe, target).executable;
    let name = plain.file_name()?;
    Some(plain.with_file_name(of_dir).join(name))
}

/// Link `objects` into `paths.executable` (nothing to do when its link stamp matches).
pub(super) fn link_stage(
    sess: &mut Session,
    opts: &BuildOptions,
    target: &str,
    objects: &[PathBuf],
    paths: &OutputPaths,
) -> Result<(), BuildError> {
    let t = Instant::now();
    let packages = opts.packages.as_ref();
    let libraries = crate::native::program_links(packages, &sess.c_libs, opts.release, target);
    super::c_sources::record(sess, t);
    let libraries = libraries.map_err(BuildError::Failed)?;
    let t = Instant::now();
    if opts.emit == Emit::StaticLib {
        // No stamp: the linker that reads it is the host's.
        velt_link::find_runtime_lib(target)
            .and_then(|runtime| {
                let to = &paths.executable;
                velt_link::write_archive(target, objects, &runtime, &libraries.native, to)
            })
            .map_err(BuildError::Failed)?;
        sess.record("archive", t);
        return Ok(());
    }
    let linked = crate::link::link_executable(
        target,
        objects,
        (&paths.executable, &paths.stamps()),
        // Release settings strip debug info (and PDB generation on Windows).
        opts.release && !opts.debug_info,
        &libraries.native,
        &crate::native::c_link_args(&libraries.c_libs, target),
        sess.library.as_deref(),
    )
    .map_err(|e| crate::native::explain_missing_libraries(e, packages, &libraries.c_libs, target))
    .map_err(BuildError::Failed)?;
    sess.record("link", t);
    if linked == crate::link::Linked::UpToDate {
        sess.record_details("link", &[("up to date", t.elapsed())]);
    }
    Ok(())
}

/// The file in a directory of objects that says which program they are of ([`OutputPaths::of`]).
const OF: &str = "program";

/// Removes the directories in `all` whose program is gone. One
/// whose program went missing a short time ago stays: a build may be at it.
fn remove_objects_of_none(all: &Path) {
    const A_BUILD: std::time::Duration = std::time::Duration::from_secs(60 * 60);
    for dir in std::fs::read_dir(all).into_iter().flatten().flatten() {
        let of = dir.path().join(OF);
        let Ok(program) = std::fs::read_to_string(&of) else {
            continue;
        };
        let begun = std::fs::metadata(&of).and_then(|m| m.modified());
        let long_ago = begun.is_ok_and(|t| t.elapsed().is_ok_and(|e| e > A_BUILD));
        if long_ago && !Path::new(&program).is_file() {
            let _ = std::fs::remove_dir_all(dir.path());
        }
    }
}

/// The file name of library `name` on `target`.
pub(crate) fn library_name(name: &str, target: &str, emit: Emit) -> String {
    if emit == Emit::StaticLib {
        return format!("lib{name}.a");
    }
    match velt_link::TargetOs::from_triple(target) {
        Some(velt_link::TargetOs::Windows) => format!("{name}.dll"),
        Some(velt_link::TargetOs::MacOs) => format!("lib{name}.dylib"),
        _ => format!("lib{name}.so"),
    }
}

/// `$VELT_CODEGEN_UNITS`: how many codegen units the LLVM backend splits a program into, at most
/// the core count (unset or not a positive number: `None`, the backend picks the count from the
/// program's size).
pub(super) fn codegen_units() -> Option<usize> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::env::var("VELT_CODEGEN_UNITS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|&n: &usize| n > 0)
        .map(|n: usize| n.min(cores))
}

/// Write `bytes` to `path`, making its directory first.
pub(super) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), BuildError> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| BuildError::Failed(format!("cannot create `{}`: {e}", dir.display())))?;
    }
    std::fs::write(path, bytes)
        .map_err(|e| BuildError::Failed(format!("cannot write `{}`: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: &str = "x86_64-pc-windows-msvc";
    const LINUX: &str = "x86_64-unknown-linux-gnu";

    fn paths(input: &str, out: Option<&str>, emit: Emit, target: &str) -> (PathBuf, PathBuf) {
        let p = OutputPaths::new(Path::new(input), out.map(Path::new), emit, target);
        (p.executable, p.object)
    }

    #[test]
    fn objects_go_when_their_program_has() {
        let tmp = tempfile::tempdir().unwrap();
        let (to, all) = (tmp.path().join("out"), tmp.path().join("t/objects"));
        std::fs::create_dir(&to).unwrap();
        let of = |name: &str| {
            let out = to.join(name);
            OutputPaths::new(Path::new("app.velt"), Some(&out), Emit::Exe, LINUX)
                .objects_in(&tmp.path().join("t"))
        };
        let (kept, gone, begun) = (of("kept"), of("gone"), of("begun"));
        std::fs::write(&kept.executable, "").unwrap();
        let ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        for p in [&kept, &gone] {
            let file = std::fs::File::options()
                .write(true)
                .open(p.object.with_file_name(OF))
                .unwrap();
            file.set_modified(ago).unwrap();
        }
        let new = of("new");
        let there = |p: &OutputPaths| p.object.parent().unwrap().is_dir();
        assert!(there(&kept) && there(&begun) && there(&new) && !there(&gone));
        assert_eq!(std::fs::read_dir(all).unwrap().count(), 3);
        // The stamps are named after the program, with its objects.
        assert_eq!(new.stamps(), new.object.with_file_name("new"));
    }

    #[test]
    fn codegen_unit_objects_sit_beside_the_first() {
        let p = OutputPaths::new(
            Path::new("app.velt"),
            Some(Path::new("out/app")),
            Emit::Exe,
            LINUX,
        );
        assert_eq!(p.unit_object(0), PathBuf::from("out/app.o"));
        assert_eq!(p.unit_object(2), PathBuf::from("out/app.cgu2.o"));
        let p = OutputPaths::new(Path::new("app.velt"), None, Emit::Exe, WIN);
        let dir = Path::new("target").join("velt");
        assert_eq!(p.unit_object(1), dir.join("app.cgu1.obj"));
    }

    #[test]
    fn fewer_codegen_units_remove_stale_objects() {
        let dir = tempfile::tempdir().unwrap();
        let p = OutputPaths::new(
            Path::new("app.velt"),
            Some(&dir.path().join("app")),
            Emit::Exe,
            LINUX,
        );
        for i in 0..4 {
            std::fs::write(p.unit_object(i), b"obj").unwrap();
        }
        p.remove_unit_objects_from(2);
        let exists: Vec<bool> = (0..4).map(|i| p.unit_object(i).exists()).collect();
        assert_eq!(exists, [true, true, false, false]);
        p.remove_unit_objects_from(1);
        assert!(p.unit_object(0).exists() && !p.unit_object(1).exists());
    }

    #[test]
    fn default_output_paths() {
        let dir = Path::new("target").join("velt");
        assert_eq!(
            paths("tests/hello.velt", None, Emit::Exe, WIN),
            (dir.join("hello.exe"), dir.join("hello.obj"))
        );
        assert_eq!(
            paths("hello.velt", None, Emit::Exe, LINUX),
            (dir.join("hello"), dir.join("hello.o"))
        );
        assert_eq!(
            paths("a.b.velt", None, Emit::Exe, LINUX),
            (dir.join("a.b"), dir.join("a.b.o"))
        );
        assert_eq!(
            paths("hello.velt", None, Emit::Obj, LINUX).1,
            dir.join("hello.o")
        );
    }

    #[test]
    fn files_of_two_directories_run_as_two_programs() {
        let dir = tempfile::tempdir().unwrap();
        let of = |d: &str, file: &str, target: &str| {
            let dir = dir.path().join(d);
            std::fs::create_dir_all(&dir).unwrap();
            run_output(&dir.join(file), target)
        };
        let a = of("a", "main.velt", LINUX).unwrap();
        assert_eq!(a.file_name().unwrap(), "main");
        assert!(a.starts_with("target/velt"));
        assert_ne!(Some(&a), of("b", "main.velt", LINUX).as_ref());
        assert_eq!(Some(&a), of("a", "main.velt", LINUX).as_ref());
        assert_eq!(a.parent(), of("a", "x.velt", LINUX).unwrap().parent());
        let wasm = of("a", "main.velt", "wasm32-wasip1").unwrap();
        assert_eq!(wasm, a.with_extension("wasm"));
        assert_eq!(
            of("a", "a.b.velt", WIN).unwrap().file_name().unwrap(),
            "a.b.exe"
        );
        // One in the current directory, or in a package, has a place of its own already.
        assert_eq!(run_output(Path::new("main.velt"), LINUX), None);
        assert_eq!(run_output(Path::new("./main.velt"), LINUX), None);
        std::fs::write(dir.path().join("package.velt"), "").unwrap();
        assert_eq!(of("a", "main.velt", LINUX), None);
    }

    /// A temporary directory on macOS is named `/var/…`, and the current one is `/private/var/…` then.
    #[cfg(unix)]
    #[test]
    fn a_link_to_the_current_directory_is_the_current_directory() {
        let dir = tempfile::tempdir().unwrap();
        let link = |name: &str, to: &Path| {
            let at = dir.path().join(name);
            std::os::unix::fs::symlink(to, &at).unwrap();
            run_output(&at.join("main.velt"), LINUX)
        };
        std::fs::create_dir(dir.path().join("a")).unwrap();
        let a = run_output(&dir.path().join("a/main.velt"), LINUX);
        assert!(a.is_some());
        assert_eq!(link("other", &dir.path().join("a")), a);
        // (The tests run in a package, whose files have another place.)
        let package = vpm::manifest::find_package_root(Path::new(".")).is_some();
        assert!(!package, "the test needs a directory in no package");
        assert_eq!(link("here", &std::env::current_dir().unwrap()), None);
    }

    #[test]
    fn explicit_output_paths() {
        assert_eq!(
            paths("h.velt", Some("out/app"), Emit::Exe, WIN),
            (PathBuf::from("out/app.exe"), PathBuf::from("out/app.obj"))
        );
        assert_eq!(
            paths("h.velt", Some("out/app.exe"), Emit::Exe, WIN).1,
            PathBuf::from("out/app.obj")
        );
        assert_eq!(
            paths("h.velt", Some("out/app"), Emit::Exe, LINUX),
            (PathBuf::from("out/app"), PathBuf::from("out/app.o"))
        );
        assert_eq!(
            paths("h.velt", Some("x.o"), Emit::Obj, LINUX).1,
            PathBuf::from("x.o")
        );
    }

    #[test]
    fn a_package_s_outputs_go_to_its_own_target() {
        let tmp = tempfile::tempdir().unwrap();
        let member = vpm::relpath::absolute(tmp.path()).join("apps/server");
        std::fs::create_dir_all(member.join("src")).unwrap();
        std::fs::write(member.join("package.velt"), "").unwrap();
        let p = OutputPaths::new(&member.join("src/main.velt"), None, Emit::Exe, LINUX);
        assert_eq!(p.executable, member.join("target/velt/main"));
        assert_eq!(p.object, member.join("target/velt/main.o"));
    }

    #[test]
    fn wasm_output_paths() {
        let dir = Path::new("target").join("velt");
        assert_eq!(
            paths("hi.velt", None, Emit::Exe, "wasm32-wasip1"),
            (dir.join("hi.wasm"), dir.join("hi.o"))
        );
        assert_eq!(
            paths(
                "hi.velt",
                Some("out/app"),
                Emit::Exe,
                "wasm32-unknown-unknown"
            ),
            (PathBuf::from("out/app.wasm"), PathBuf::from("out/app.o"))
        );
        assert_eq!(
            paths("hi.velt", None, Emit::Obj, "wasm32-wasip1").1,
            dir.join("hi.o")
        );
    }
}
