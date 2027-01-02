//! std's prebuilt hook modules under the dev JIT (veltc `std_cache/prebuilt_jit.rs`): their
//! objects linked into a shared library, opened here, whose entry points (`velt_hook_*`) the
//! generated code calls as it calls the runtime's functions. The library calls the runtime
//! inside this process, which exports its symbols for it (veltc `build.rs`; on Windows by name,
//! from `velt.exe`, velt_link `hook_library.rs`); a library whose runtime symbols the loader
//! can't resolve doesn't open.

use std::collections::BTreeMap;
use std::sync::Mutex;

/// What was opened: the library last opened, and its entry points by symbol.
/// The libraries stay open for the life of the host, as the code calling into them does.
struct Loaded {
    file: Option<std::path::PathBuf>,
    entries: BTreeMap<String, usize>,
}

impl Loaded {
    const NONE: Loaded = Loaded {
        file: None,
        entries: BTreeMap::new(),
    };
}

/// The library of [`load_hook_library`], which another may replace.
static LOADED: Mutex<Loaded> = Mutex::new(Loaded::NONE);

/// The library of [`load_lasting_library`], the process's one.
static LASTING: Mutex<Loaded> = Mutex::new(Loaded::NONE);

/// Libraries [`open_hook_library`] opened ahead of their load, by file, with their handles.
static OPENED: Mutex<Vec<(std::path::PathBuf, usize)>> = Mutex::new(Vec::new());

/// The handle of `file` when [`open_hook_library`] opened it.
fn opened(file: &std::path::Path) -> Option<usize> {
    let opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    (opened.iter()).find(|(f, _)| f == file).map(|(_, h)| *h)
}

/// Open the hook library `file` and take the addresses of its entry points `symbols` for the
/// code compiled after it, in place of an earlier library's (a library of another std state
/// is another file). Again for the same file, nothing. A file [`open_hook_library`] opened is not
/// opened again. `Err` (and nothing taken) when it doesn't open, or lacks one of them.
pub fn load_hook_library(file: &std::path::Path, symbols: &[String]) -> Result<(), String> {
    load(&LOADED, file, symbols)
}

/// [`load_hook_library`] of the library whose modules have state, and which stays for the life of the process
/// (veltc `prebuilt_lasting.rs`), beside the other. Its `symbols` are also functions of std it defines, which a
/// program names as its own without a body, and words of state it shares with the program.
pub fn load_lasting_library(file: &std::path::Path, symbols: &[String]) -> Result<(), String> {
    load(&LASTING, file, symbols)
}

fn load(
    into: &'static Mutex<Loaded>,
    file: &std::path::Path,
    symbols: &[String],
) -> Result<(), String> {
    let mut loaded = into.lock().unwrap_or_else(|e| e.into_inner());
    if loaded.file.as_deref() == Some(file) {
        return Ok(());
    }
    let handle = match opened(file) {
        Some(handle) => handle,
        None => platform::open(file)?,
    };
    let mut found = BTreeMap::new();
    for s in symbols {
        let address = platform::symbol(handle, s)
            .ok_or_else(|| format!("`{}` has no `{s}`", file.display()))?;
        found.insert(s.clone(), address as usize);
    }
    loaded.entries = found;
    loaded.file = Some(file.to_path_buf());
    Ok(())
}

/// A hook library's import from an executable other than the running one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignImport {
    /// The executable the library imports from.
    pub other: String,
    /// The running executable's file name (`velt.exe`, or what it was renamed to).
    pub host: String,
}

impl std::fmt::Display for ForeignImport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "imports from `{}`, not from this `{}`",
            self.other, self.host
        )
    }
}

/// The last library [`hook_library_foreign_import`] found clean, by path, length and change
/// time: the check before its load (`open`) takes that verdict instead of reading the whole file
/// again.
#[cfg(windows)]
static CLEAN: Mutex<Option<(std::path::PathBuf, u64, std::time::SystemTime)>> = Mutex::new(None);

/// The executable other than the running one that the hook library `file` imports from, if any:
/// on Windows a library imports from the executable that linked it, by its file name (velt_link
/// `hook_library.rs`), so one copied from another `velt` (a damaged or mixed cache) would load
/// that executable as a second image, whose code its calls then run uninitialized. Elsewhere,
/// or for a file that can't be read, none.
pub fn hook_library_foreign_import(file: &std::path::Path) -> Option<ForeignImport> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().ok()?;
        let host = exe.file_name()?.to_str()?;
        let meta = std::fs::metadata(file).ok()?;
        let stamp = (file.to_path_buf(), meta.len(), meta.modified().ok()?);
        let mut clean = CLEAN.lock().unwrap_or_else(|e| e.into_inner());
        if clean.as_ref() == Some(&stamp) {
            return None;
        }
        let image = std::fs::read(file).ok()?;
        match crate::pe_imports::foreign_executable(&image, host) {
            Some(other) => Some(ForeignImport {
                other,
                host: host.to_string(),
            }),
            None => {
                *clean = Some(stamp);
                None
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        None
    }
}

/// Open the hook library `file` ahead of its load (on macOS the first open of a new file checks
/// its signature), taking none of its entry points: the code compiled meanwhile keeps calling the
/// library [`load_hook_library`] took, and a later load of `file` takes the open handle. It holds
/// no lock while the loader runs, so a compile resolving entry points doesn't wait for it.
pub fn open_hook_library(file: &std::path::Path) -> Result<(), String> {
    if hook_library_open(file) {
        return Ok(());
    }
    let handle = platform::open(file)?;
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    // Another thread may have opened it meanwhile: the loader counts opens, so the handle is
    // the same either way.
    if !opened.iter().any(|(f, _)| f == file) {
        opened.push((file.to_path_buf(), handle));
    }
    Ok(())
}

/// Whether `file` is open already: the library [`load_hook_library`] took last, or one
/// [`open_hook_library`] opened.
pub fn hook_library_open(file: &std::path::Path) -> bool {
    let loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    loaded.file.as_deref() == Some(file) || opened(file).is_some()
}

/// The address of hook entry point `name` in an opened hook library, of an accessor of a
/// thread-local value the library defines (`velt_tls_*`, veltc `prebuilt_jit.rs`), or of what else the lasting one
/// has ([`load_lasting_library`]).
pub(crate) fn lookup(name: &str) -> Option<*const u8> {
    // (All it can be: most names are neither, and each is asked for.)
    if !name.starts_with("velt_") {
        return None;
    }
    [&LASTING, &LOADED].iter().find_map(|of| {
        let loaded = of.lock().unwrap_or_else(|e| e.into_inner());
        loaded.entries.get(name).map(|a| *a as *const u8)
    })
}

/// The address of `func` in the lasting library, where the program only names it (it has no body).
pub(crate) fn defines(func: &velt_vir::vir::Function) -> Option<usize> {
    let there = || lookup(&func.symbol).map(|a| a as usize);
    func.blocks.is_empty().then(there).flatten()
}

/// The word of state of static atomic `s`, of the id `id`, where the lasting library has it.
pub(crate) fn word(
    s: &velt_vir::vir::StaticData,
    id: u64,
) -> Option<&'static std::sync::atomic::AtomicU64> {
    let word = lookup(&format!("velt_word_{id:016x}")).or_else(|| lookup(s.symbol.as_deref()?))?;
    // SAFETY: a word the library defines, of 8 bytes aligned to 8 (velt_codegen_llvm `tls_library.rs`); it is
    // never closed.
    Some(unsafe { &*word.cast() })
}

#[cfg(unix)]
mod platform {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};

    extern "C" {
        fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }

    const RTLD_NOW: c_int = 2;

    /// Open `file` with its symbols its own (`RTLD_LOCAL`, the default): each of them is taken
    /// by name. `RTLD_NOW`: an undefined symbol fails here, not at a call.
    pub(super) fn open(file: &std::path::Path) -> Result<usize, String> {
        let name = CString::new(file.as_os_str().as_encoded_bytes())
            .map_err(|_| format!("`{}`: a NUL in the path", file.display()))?;
        // SAFETY: `dlopen` reads the NUL-terminated name. The library has no initializers of
        // its own (std's objects alone, linked with no start-up files).
        let handle = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
        if handle.is_null() {
            // SAFETY: `dlerror` returns the loader's message for the failed `dlopen` on this
            // thread, NUL-terminated, or null.
            let why = unsafe { dlerror() };
            let why = match why.is_null() {
                true => "the loader refused it".to_string(),
                // SAFETY: non-null, NUL-terminated, valid until the next `dl*` call here.
                false => unsafe { CStr::from_ptr(why) }
                    .to_string_lossy()
                    .into_owned(),
            };
            return Err(why);
        }
        Ok(handle as usize)
    }

    /// The address of `name` in the library `handle` opened.
    pub(super) fn symbol(handle: usize, name: &str) -> Option<*const u8> {
        let symbol = CString::new(name).ok()?;
        // SAFETY: `handle` came from `dlopen` and stays open; the address is not called here.
        let address = unsafe { dlsym(handle as *mut c_void, symbol.as_ptr()) };
        (!address.is_null()).then_some(address as *const u8)
    }
}

/// Windows: a DLL whose imports name `velt.exe`, which the loader resolves in the running
/// executable (velt_link `hook_library.rs`), and whose entry points are its exports.
#[cfg(windows)]
mod platform {
    use std::ffi::{c_char, c_void, CString};
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    /// `LoadLibraryExW`: the DLLs the library imports from (beside `velt.exe`, which is loaded,
    /// the C library and kernel32) come from System32 and the library's own directory, never
    /// from the current directory or `PATH`.
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x1000;
    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x100;

    pub(super) fn open(file: &std::path::Path) -> Result<usize, String> {
        // The loader adds `.dll` to a name without an extension, as the build cache's files
        // are, unless it ends in a period.
        let dot = file.extension().is_none().then_some(u16::from(b'.'));
        let name: Vec<u16> = (file.as_os_str().encode_wide())
            .chain(dot)
            .chain([0])
            .collect();
        if name[..name.len() - 1].contains(&0) {
            return Err(format!("`{}`: a NUL in the path", file.display()));
        }
        // A library that imports from another executable: refused before the loader sees it.
        if let Some(foreign) = super::hook_library_foreign_import(file) {
            return Err(format!("it {foreign}"));
        }
        // SAFETY: `LoadLibraryExW` reads the NUL-terminated wide name. The library's start-up
        // (the kit's DLL entry, or the C library's) runs no code of std's objects.
        let module = unsafe {
            LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
            )
        };
        if module.is_null() {
            // SAFETY: reads this thread's last error, which the failed load set.
            let code = unsafe { GetLastError() };
            return Err(format!(
                "the loader refused it ({})",
                std::io::Error::from_raw_os_error(code as i32)
            ));
        }
        Ok(module as usize)
    }

    /// The address of `name` in the library `handle` loaded.
    pub(super) fn symbol(handle: usize, name: &str) -> Option<*const u8> {
        let symbol = CString::new(name).ok()?;
        // SAFETY: `handle` came from `LoadLibraryExW` and stays loaded; the address is not
        // called here.
        let address = unsafe { GetProcAddress(handle as *mut c_void, symbol.as_ptr()) };
        (!address.is_null()).then_some(address as *const u8)
    }
}
