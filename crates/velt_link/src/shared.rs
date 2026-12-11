//! Linking against the shared libraries of packages (`lib<name>.so`, `lib<name>.dylib`, a DLL). The
//! executable finds one through an rpath to its directory (Linux, macOS), or a copy next to the
//! executable (Windows, which has no rpath).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Linker arguments for any shared library `lib` (`lib<name>.so` / `.dylib`): `-L<dir> -l<name>`
/// and an rpath to its directory (native libraries of packages).
pub(crate) fn unix_lib_args(lib: &Path) -> Vec<OsString> {
    let dir = absolute_dir(lib);
    let stem = lib.file_stem().unwrap_or_default().to_string_lossy();
    let name = stem.strip_prefix("lib").unwrap_or(&stem);
    let mut search = OsString::from("-L");
    search.push(&dir);
    let mut rpath = OsString::from("-Wl,-rpath,");
    rpath.push(&dir);
    vec![search, format!("-l{name}").into(), rpath]
}

/// The bundled lld's arguments for any shared library `lib` (`lib<name>.so` / `.dylib`).
pub(crate) fn lld_shared_lib_args(lib: &Path) -> Vec<OsString> {
    let stem = lib.file_stem().unwrap_or_default().to_string_lossy();
    let name = stem.strip_prefix("lib").unwrap_or(&stem);
    let dir = absolute_dir(lib);
    let mut search = OsString::from("-L");
    search.push(&dir);
    vec![
        search,
        format!("-l{name}").into(),
        "-rpath".into(),
        dir.into(),
    ]
}

/// Windows: copy the DLL `file` beside `output` (unless an up-to-date copy is there).
pub(crate) fn place_file(file: &Path, output: &Path) -> Result<(), String> {
    let to_dir = match output.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let to = to_dir.join(file.file_name().unwrap_or_default());
    if to == file || same_file_stamp(file, &to) {
        return Ok(());
    }
    copy_atomically(file, &to).map_err(|e| {
        format!(
            "cannot copy the native library {} next to the executable: {e}",
            file.display()
        )
    })
}

fn absolute_dir(lib: &Path) -> PathBuf {
    let lib = std::fs::canonicalize(lib).unwrap_or_else(|_| lib.to_path_buf());
    lib.parent().map_or_else(PathBuf::new, Path::to_path_buf)
}

/// Copy through a temporary file and a rename, so parallel builds into one directory never see
/// a half-written DLL; losing the race to an identical copy (or to a copy in use by a running
/// program) is fine as long as the result is up to date.
fn copy_atomically(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tmp_name = to.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = to.with_file_name(tmp_name);
    std::fs::copy(from, &tmp)?;
    let renamed = std::fs::rename(&tmp, to);
    let _ = std::fs::remove_file(&tmp);
    match renamed {
        Err(_) if same_file_stamp(from, to) => Ok(()),
        other => other,
    }
}

fn same_file_stamp(a: &Path, b: &Path) -> bool {
    let stamp = |p: &Path| {
        let m = std::fs::metadata(p).ok()?;
        Some((m.len(), m.modified().ok()?))
    };
    // `fs::copy` keeps the modification time on Windows, so an up-to-date copy compares equal.
    matches!((stamp(a), stamp(b)), (Some(x), Some(y)) if x == y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_library_args() {
        let args = unix_lib_args(Path::new("/c/native/libvelt_native_db.so"));
        let args: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args[1], "-lvelt_native_db");
        assert!(args[0].starts_with("-L") && args[2].starts_with("-Wl,-rpath,"));
    }

    #[test]
    fn dll_is_copied_once() {
        let tmp = std::env::temp_dir().join(format!("velt_link_dll_{}", std::process::id()));
        let (lib, out) = (tmp.join("lib"), tmp.join("out"));
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let dll = lib.join("db.dll");
        std::fs::write(&dll, b"dll").unwrap();
        for _ in 0..2 {
            place_file(&dll, &out.join("app.exe")).unwrap();
            assert_eq!(std::fs::read(out.join("db.dll")).unwrap(), b"dll");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
