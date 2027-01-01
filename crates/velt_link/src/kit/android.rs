//! What an Android kit links against: bionic's libraries on the device, as stub shared libraries
//! made from `kit/android.txt`. `velt-kit lists android` reads that list from bionic's own
//! export maps (`libc/libc.map.txt`, `libm/libm.map.txt`, `libdl/libdl.map.txt` of
//! android.googlesource.com/platform/bionic), which name for every symbol its version, the processors
//! that have it and the API level it came with.

use super::Arch;

/// The lowest Android a program runs on (Android 10): the first whose loader has real thread data
/// (bionic's docs/elf-tls.md); before it each `thread_local` is a call.
pub use velt_common::ndk::API_LEVEL;

/// The stub libraries, in link order.
pub const LIBS: [&str; 4] = ["libm.so", "libdl.so", "libc.so", "liblog.so"];

/// The export map of each of bionic's in a checkout of it.
const MAPS: [(&str, &str); 3] = [
    ("libm.so", "libm/libm.map.txt"),
    ("libdl.so", "libdl/libdl.map.txt"),
    ("libc.so", "libc/libc.map.txt"),
];

/// What std calls of Android's log (std/lang/hooks/log_android.velt), by its documentation
/// (developer.android.com/ndk/reference/group/logging).
const LOG: &str = "liblog.so LIBLOG F 0 __android_log_write\n";

/// The dynamic loader of 64-bit programs.
pub const LOADER: &str = "/system/bin/linker64";

/// The largest page a device has: Android 15 and later run with pages of 16 KB, on which a program
/// aligned to less does not load; it runs on 4 KB as well
/// (developer.android.com/guide/practices/page-sizes).
pub const MAX_PAGE_SIZE: u32 = 16384;

const LIST: &str = include_str!("../../kit/android.txt");

/// The kit's list for `arch`, in the form of the Linux kits': a line that ends with the name of a
/// processor is a symbol only that one has.
pub(crate) fn list(arch: Arch) -> String {
    let mut out = String::new();
    for line in LIST.lines().filter(|l| !l.starts_with('#')) {
        let line = match line.rsplit_once(' ') {
            Some((rest, name)) if name == arch.name() && rest.split(' ').count() == 5 => rest,
            _ if line.split(' ').count() == 5 => line,
            _ => continue,
        };
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// `kit/android.txt`'s lines: what both processors have, and what one has with its name behind it.
pub fn list_of(mut map: impl FnMut(&str) -> Result<String, String>) -> Result<String, String> {
    let mut out = String::new();
    for (soname, path) in MAPS {
        let map = map(path)?;
        let x64 = symbols(&map, soname, Arch::X86_64)?;
        let arm64 = symbols(&map, soname, Arch::Aarch64)?;
        for line in &x64 {
            match arm64.contains(line) {
                true => out.push_str(&format!("{line}\n")),
                false => out.push_str(&format!("{line} x86_64\n")),
            }
        }
        for line in arm64.iter().filter(|l| !x64.contains(l)) {
            out.push_str(&format!("{line} aarch64\n"));
        }
    }
    out.push_str(LOG);
    Ok(out)
}

/// The lines of a kit's list (`<soname> <version> <F|O> <size> <name>`) for the export map `map` of
/// `soname`: what a program for `arch` and [`API_LEVEL`] may call. Left out are the platform's own
/// symbols (`LIBC_PRIVATE`, `LIBC_PLATFORM`, the tags `platform-only`, `llndk` and `apex`), which an
/// app's loader does not give it, and those of other processors or of later levels. A map has no
/// sizes: the program reads bionic's data through its global offset table, never as a copy, so the
/// size written (0) is not used.
fn symbols(map: &str, soname: &str, arch: Arch) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let mut open: Option<(&str, Tags)> = None;
    for (n, line) in map.lines().enumerate() {
        let (code, comment) = line.split_once('#').unwrap_or((line, ""));
        let code = code.trim();
        let bad = |why: &str| format!("{soname}'s export map, line {}: {why}", n + 1);
        if code.is_empty() {
            continue;
        }
        if let Some(name) = code.strip_suffix('{') {
            open = Some((name.trim(), Tags::read(comment, arch).map_err(|e| bad(&e))?));
        } else if code.starts_with('}') {
            open = None;
        } else if let Some(name) = code.strip_suffix(';') {
            let (version, whole) = open.as_ref().ok_or_else(|| bad("a symbol in no version"))?;
            let own = Tags::read(comment, arch).map_err(|e| bad(&e))?;
            let private = version.ends_with("_PRIVATE") || version.ends_with("_PLATFORM");
            // `local: *;`, and a version's symbols without a tag of their own have the version's.
            let since = own.since.or(whole.since).unwrap_or(1);
            if name == "*" || private || !own.public || !whole.public || since > API_LEVEL {
                continue;
            }
            if !(own.has_arch && whole.has_arch) {
                continue;
            }
            let kind = if own.data { "O" } else { "F" };
            out.push(format!("{soname} {version} {kind} 0 {name}"));
        } else if !matches!(code, "global:" | "local:") {
            return Err(bad(&format!("`{code}` is not understood")));
        }
    }
    Ok(out)
}

/// The tags behind a `#`.
struct Tags {
    /// The API level it came with on this processor.
    since: Option<u32>,
    /// This processor has it: no processor is named, or this one is.
    has_arch: bool,
    /// An app may call it.
    public: bool,
    /// Data, not a function.
    data: bool,
}

impl Tags {
    fn read(comment: &str, arch: Arch) -> Result<Tags, String> {
        let (this, mine) = match arch {
            Arch::X86_64 => ("x86_64", "introduced-x86_64="),
            Arch::Aarch64 => ("arm64", "introduced-arm64="),
        };
        let words: Vec<&str> = comment.split_whitespace().collect();
        let level = |prefix: &str| -> Result<Option<u32>, String> {
            let Some(text) = words.iter().find_map(|w| w.strip_prefix(prefix)) else {
                return Ok(None);
            };
            let number = text.parse();
            Ok(Some(number.map_err(|_| {
                format!("`{prefix}{text}` names no API level")
            })?))
        };
        let named = ["arm", "arm64", "x86", "x86_64", "riscv64"];
        let hidden = ["platform-only", "llndk", "apex", "systemapi"];
        Ok(Tags {
            since: level(mine)?.or(level("introduced=")?),
            has_arch: words.contains(&this) || !words.iter().any(|w| named.contains(w)),
            public: !words.iter().any(|w| hidden.contains(w)),
            data: words.contains(&"var"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = "\
# A licence.
LIBC {
  global:
    __errno;
    __sF; # var
    __swap; # arm x86
    only_x64; # x86_64
    getrandom; # introduced=28
    late; # introduced=30
    sooner_here; # introduced=31 introduced-arm64=29
  local:
    *;
};

LIBC_R { # introduced=30
  global:
    _Unwind_Resume;
} LIBC;

LIBC_OLD { # arm platform-only
  global:
    __old;
} LIBC;

LIBC_PRIVATE {
  global:
    __hidden;
    __system; # llndk
} LIBC_R;
";

    #[test]
    fn a_map_gives_what_an_app_may_call() {
        let list = |arch| symbols(MAP, "libc.so", arch).unwrap();
        let both = [
            "libc.so LIBC F 0 __errno",
            "libc.so LIBC O 0 __sF",
            "libc.so LIBC F 0 getrandom",
        ];
        let x64 = list(Arch::X86_64);
        assert!(both.iter().all(|l| x64.contains(&l.to_string())), "{x64:?}");
        assert!(x64.contains(&"libc.so LIBC F 0 only_x64".to_string()));
        assert_eq!(x64.len(), 4, "{x64:?}");
        let arm64 = list(Arch::Aarch64);
        assert!(both.iter().all(|l| arm64.contains(&l.to_string())));
        assert!(arm64.contains(&"libc.so LIBC F 0 sooner_here".to_string()));
        assert_eq!(arm64.len(), 4, "{arm64:?}");
    }

    #[test]
    fn a_list_names_the_processor_of_what_one_has() {
        let text = list_of(|_| Ok(MAP.to_string())).unwrap();
        assert!(
            text.contains("libc.so LIBC F 0 only_x64 x86_64\n"),
            "{text}"
        );
        assert!(text.contains("libc.so LIBC F 0 sooner_here aarch64\n"));
        assert!(text.contains("libc.so LIBC F 0 __errno\n"));
        // The checked-in one: the loader's entry for thread data is there on x86-64 at this level.
        let entry = "libc.so LIBC_Q F 0 __tls_get_addr\n";
        assert!(list(Arch::X86_64).contains(entry) && !list(Arch::Aarch64).contains(entry));
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let list = list(arch);
            assert!(list.contains("libc.so LIBC F 0 __errno\n"));
            assert!(!list.contains("_Unwind_Resume") && !list.contains("x86_64"));
        }
    }

    #[test]
    fn a_map_it_does_not_understand_is_an_error() {
        let err = |map| symbols(map, "libm.so", Arch::X86_64).unwrap_err();
        assert!(err("sin;\n").contains("line 1"));
        assert!(err("LIBC {\n  sin; # introduced=Later\n};\n").contains("no API level"));
        assert!(err("LIBC {\n  extern \"C++\"\n};\n").contains("not understood"));
    }
}
