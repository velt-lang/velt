//! Libraries of one package that call each other (docs/internals/design/c-ffi.md "Libraries of one
//! package"): which of them a library calls is read from the files, so a package says nothing of
//! it. When the bundle is built, from the symbols an object leaves undefined that no system library
//! it is linked with has, and those another library exports ([`Symbols`], [`order`]); in a finished bundle, wherever it came from, from the
//! libraries its shared library names ([`needed`]). A library of another package is never one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use object::{BinaryFormat, Object, ObjectSymbol, SymbolScope};

/// The names one library gives others and those it asks for, as C writes them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Symbols {
    pub(super) exports: BTreeSet<String>,
    pub(super) undefined: BTreeSet<String>,
}

/// Of the objects compiled for a library of C `sources`.
pub(super) fn of_objects(
    objects: impl Iterator<Item = impl AsRef<Path>>,
) -> Result<Symbols, String> {
    let mut out = Symbols::default();
    for path in objects {
        let path = path.as_ref();
        with_object(path, |file| {
            let format = file.format();
            let coff = format == BinaryFormat::Coff;
            for symbol in file.symbols().filter(|s| s.is_global()) {
                let name = c_name(symbol.name_bytes().unwrap_or_default(), format);
                if symbol.is_undefined() && !symbol.is_weak() {
                    // `__declspec(dllimport)`: the pointer an import library gives for it.
                    let name = name.strip_prefix("__imp_").unwrap_or(&name);
                    out.undefined.insert(name.to_string());
                } else if !symbol.is_undefined() && (coff || symbol.scope() == SymbolScope::Dynamic)
                {
                    out.exports.insert(name);
                }
            }
            Ok(())
        })?;
    }
    out.undefined = &out.undefined - &out.exports;
    Ok(out)
}

/// Of a crate's shared library. What it leaves undefined is known on Linux alone, where it links all
/// the same: a name with a version is another library's (glibc's `memcpy`).
pub(super) fn of_shared(path: &Path) -> Result<Symbols, String> {
    let mut out = Symbols::default();
    with_object(path, |file| {
        for export in file.exports().map_err(|e| e.to_string())? {
            out.exports.insert(c_name(export.name(), file.format()));
        }
        if let object::File::Elf64(elf) = file {
            out.undefined = unversioned(elf).map_err(|e| e.to_string())?;
        }
        Ok(())
    })?;
    Ok(out)
}

/// The C name of symbol `name`: Apple's have a `_` before it.
fn c_name(name: &[u8], format: BinaryFormat) -> String {
    let name = match format {
        BinaryFormat::MachO => name.strip_prefix(b"_").unwrap_or(name),
        _ => name,
    };
    String::from_utf8_lossy(name).into_owned()
}

/// The undefined dynamic symbols of `elf` without a version.
fn unversioned<'d>(
    elf: &object::read::elf::ElfFile64<'d, object::Endianness>,
) -> object::Result<BTreeSet<String>> {
    use object::read::elf::{FileHeader, Sym};
    let (endian, data) = (elf.endian(), elf.data());
    let sections = elf.elf_header().sections(endian, data)?;
    let symbols = sections.symbols(endian, data, object::elf::SHT_DYNSYM)?;
    let versions = sections.versions(endian, data)?;
    let mut out = BTreeSet::new();
    for (index, symbol) in symbols.enumerate() {
        if !symbol.is_undefined(endian) || symbol.st_bind() != object::elf::STB_GLOBAL {
            continue;
        }
        let version = match &versions {
            Some(v) => v.version(v.version_index(endian, index))?,
            None => None,
        };
        if version.is_none() {
            let name = symbols.symbol_name(endian, symbol)?;
            out.insert(String::from_utf8_lossy(name).into_owned());
        }
    }
    Ok(out)
}

fn with_object<'a, T>(
    path: &Path,
    read: impl FnOnce(&object::File) -> Result<T, String> + 'a,
) -> Result<T, String> {
    let failed = |e: String| format!("cannot read `{}`: {e}", path.display());
    let data = std::fs::read(path).map_err(|e| failed(e.to_string()))?;
    let file = object::File::parse(&*data).map_err(|e| failed(e.to_string()))?;
    read(&file).map_err(failed)
}

/// The names that library `from` leaves undefined and another of the package exports.
pub(super) fn given_by_others(
    libraries: &BTreeMap<String, Symbols>,
    from: &str,
) -> BTreeSet<String> {
    let Some(symbols) = libraries.get(from) else {
        return BTreeSet::new();
    };
    let others = || libraries.iter().filter(|(l, _)| *l != from);
    let given = |name: &&String| others().any(|(_, s)| s.exports.contains(*name));
    symbols.undefined.iter().filter(given).cloned().collect()
}

/// What library `from` calls of each other library of the package: a function of it.
fn calls<'a>(
    libraries: &'a BTreeMap<String, Symbols>,
    from: &str,
) -> Result<BTreeMap<&'a str, &'a str>, String> {
    let mut out: BTreeMap<&str, &str> = BTreeMap::new();
    let Some(symbols) = libraries.get(from) else {
        return Ok(out);
    };
    for name in &symbols.undefined {
        let mut having = (libraries.iter()).filter(|(l, s)| *l != from && s.exports.contains(name));
        let Some((library, _)) = having.next() else {
            continue;
        };
        if let Some((other, _)) = having.next() {
            return Err(format!(
                "C library `{from}` calls `{}`, which the package's C libraries `{library}` and `{other}` both define: rename one, or make it `static` where nothing else calls it",
                name
            ));
        }
        out.entry(library).or_insert(name);
    }
    Ok(out)
}

/// The order to link `libraries` in, each after those it calls, with the ones it calls. `crates` of them
/// are linked already. Two that call each other can't be linked: a shared library names the
/// ones it calls, which are there before it.
pub(super) fn order(
    libraries: &BTreeMap<String, Symbols>,
    crates: &BTreeSet<String>,
) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut called = BTreeMap::new();
    for library in libraries.keys() {
        called.insert(library.as_str(), calls(libraries, library)?);
    }
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut left: Vec<&str> = called.keys().copied().collect();
    while !left.is_empty() {
        let ready = |l: &&str| called[*l].keys().all(|c| !left.contains(c));
        let Some(next) = left.iter().copied().find(ready) else {
            return Err(circle(&called, left[0]));
        };
        left.retain(|l| *l != next);
        let calls = &called[next];
        if let Some((other, name)) = calls.first_key_value().filter(|_| crates.contains(next)) {
            return Err(crate_calls(next, name, other));
        }
        let calls = calls.keys().map(|c| c.to_string()).collect();
        out.push((next.to_string(), calls));
    }
    Ok(out)
}

/// The error for libraries that call each other, found by going from `start`, which is in a circle or
/// calls one that is.
fn circle(called: &BTreeMap<&str, BTreeMap<&str, &str>>, start: &str) -> String {
    let in_circle = |from: &str| {
        let mut seen: Vec<&str> = Vec::new();
        let mut next: Vec<&str> = called[from].keys().copied().collect();
        while let Some(l) = next.pop() {
            if !seen.contains(&l) {
                seen.push(l);
                next.extend(called[l].keys());
            }
        }
        seen
    };
    let reached = in_circle(start);
    let first = (reached.iter().copied().filter(|l| in_circle(l).contains(l))).min();
    let first = first.unwrap_or(start);
    // The shortest way from it back to it.
    let mut ways: Vec<Vec<&str>> = vec![vec![first]];
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let way = 'found: loop {
        let mut longer = Vec::new();
        for way in &ways {
            for next in called[way[way.len() - 1]].keys() {
                if *next == first {
                    break 'found way.clone();
                }
                if seen.insert(next) {
                    longer.push([way.as_slice(), &[*next]].concat());
                }
            }
        }
        if longer.is_empty() {
            break vec![first];
        }
        ways = longer;
    };
    let calls: Vec<String> = (way.iter().enumerate())
        .map(|(n, from)| {
            let to = way[(n + 1) % way.len()];
            let name = called[from].get(to).copied().unwrap_or_default();
            format!("`{from}` calls `{}` of `{to}`", name)
        })
        .collect();
    let names: Vec<String> = way.iter().map(|l| format!("`{l}`")).collect();
    format!(
        "C libraries {} need each other ({}): a library is linked after the ones it calls, so make them one library, or give one the other's function as a pointer",
        names.join(" and "),
        calls.join(", ")
    )
}

/// The error for a crate that calls C library `other` of its package.
fn crate_calls(library: &str, name: &str, other: &str) -> String {
    format!(
        "C library `{library}` is a Rust crate and calls `{name}` of C library `{other}`: crates are built first, so other libraries of the package can call a crate, not the other way round (compile the C files in the crate's build script, or give the crate the function as a pointer)"
    )
}

/// What cargo's failed build of crate library `library` had to say about a function of another library
/// of the package, `symbols` of the ones compiled so far, if that is why.
pub(super) fn explain_crate(
    error: &str,
    library: &str,
    symbols: &BTreeMap<String, Symbols>,
) -> Option<String> {
    let words: BTreeSet<&str> = (error.lines())
        .filter(|l| {
            let l = l.to_ascii_lowercase();
            ["undefined", "unresolved", "referenced from"]
                .iter()
                .any(|w| l.contains(w))
        })
        .flat_map(|l| l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$')))
        .collect();
    symbols.iter().find_map(|(other, s)| {
        let name = s
            .exports
            .iter()
            .find(|e| words.contains(e.as_str()) || words.contains(format!("_{e}").as_str()))?;
        Some(crate_calls(library, name, other))
    })
}

/// The libraries that the shared library `path` says it is linked with, as it names them
/// (`libm.so.6`, `@rpath/libx.dylib`, `KERNEL32.dll`), in its order.
pub(super) fn needed(path: &Path) -> Result<Vec<String>, String> {
    with_object(path, |file| {
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let read = || -> object::Result<Vec<String>> {
            let mut out = Vec::new();
            match file {
                object::File::Elf64(elf) => {
                    use object::read::elf::{Dyn, FileHeader};
                    let (endian, data) = (elf.endian(), elf.data());
                    let sections = elf.elf_header().sections(endian, data)?;
                    let Some((entries, link)) = sections.dynamic(endian, data)? else {
                        return Ok(out);
                    };
                    let strings = sections.strings(endian, data, link)?;
                    for entry in entries {
                        if entry.tag32(endian) == Some(object::elf::DT_NEEDED as _) {
                            out.push(text(entry.string(endian, strings)?));
                        }
                    }
                }
                object::File::MachO64(macho) => {
                    use object::read::macho::LoadCommandVariant::Dylib;
                    let mut commands = macho.macho_load_commands()?;
                    while let Some(command) = commands.next()? {
                        if let Dylib(d) = command.variant()? {
                            out.push(text(command.string(macho.endian(), d.dylib.name)?));
                        }
                    }
                }
                _ => {
                    for import in file.imports()? {
                        let library = text(import.library());
                        if !out.contains(&library) {
                            out.push(library);
                        }
                    }
                }
            }
            Ok(out)
        };
        read().map_err(|e| e.to_string())
    })
}

/// The system library `needed` names, as `native.c` does (`X11`, `framework:Metal`), for the link of a
/// static library that a shared one was made with; `None` for those every program links.
pub(super) fn system_library(needed: &str) -> Option<String> {
    if let Some((_, rest)) = needed.split_once("/System/Library/Frameworks/") {
        let (name, _) = rest.split_once(".framework")?;
        return Some(format!("framework:{name}"));
    }
    let apple = needed.ends_with(".dylib");
    if apple && !needed.starts_with("/usr/lib/") {
        return None;
    }
    let file = needed.rsplit('/').next()?;
    let (name, _) = file
        .strip_prefix("lib")?
        .split_once(if apple { "." } else { ".so" })?;
    let everywhere: &[&str] = match apple {
        true => &["System", "c", "m"],
        false => &["c", "m", "dl", "pthread", "rt", "util", "gcc_s"],
    };
    (!everywhere.contains(&name)).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn libraries(list: &[(&str, &[&str], &[&str])]) -> BTreeMap<String, Symbols> {
        let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        (list.iter())
            .map(|(name, exports, undefined)| {
                let symbols = Symbols {
                    exports: set(exports),
                    undefined: set(undefined),
                };
                (name.to_string(), symbols)
            })
            .collect()
    }

    fn ordered(list: &[(&str, &[&str], &[&str])], crates: &[&str]) -> Result<String, String> {
        let crates = crates.iter().map(|c| c.to_string()).collect();
        let order = order(&libraries(list), &crates)?;
        let text = order.iter().map(|(l, c)| format!("{l}({})", c.join(" ")));
        Ok(text.collect::<Vec<_>>().join(" "))
    }

    #[test]
    fn a_library_is_linked_after_those_it_calls() {
        let all: &[(&str, &[&str], &[&str])] = &[
            ("app", &["run"], &["draw", "add", "printf"]),
            ("draw", &["draw"], &["add"]),
            ("math", &["add"], &["memcpy"]),
            ("other", &["o"], &[]),
        ];
        let order = ordered(all, &["math"]).unwrap();
        assert_eq!(order, "math() draw(math) app(draw math) other()");
    }

    #[test]
    fn libraries_that_need_each_other_are_named() {
        let e = ordered(&[("a", &["f"], &["g"]), ("b", &["g"], &["f"])], &[]).unwrap_err();
        assert!(e.starts_with("C libraries `a` and `b` need each other (`a` calls `g` of `b`, `b` calls `f` of `a`)"), "{e}");
        // `a` only calls into the circle.
        let e = ordered(
            &[
                ("a", &[], &["f"]),
                ("b", &["f"], &["g"]),
                ("c", &["g"], &["f"]),
            ],
            &[],
        )
        .unwrap_err();
        assert!(e.starts_with("C libraries `b` and `c` need"), "{e}");
    }

    #[test]
    fn a_crate_can_t_call_the_package_s_c() {
        let e = ordered(&[("a", &["f"], &["g"]), ("b", &["g"], &[])], &["a"]).unwrap_err();
        assert!(
            e.contains("`a` is a Rust crate and calls `g` of C library `b`"),
            "{e}"
        );
        let symbols = libraries(&[("b", &["g_x", "go"], &[])]);
        let said = "rust-lld: error: undefined symbol: g_x\n>>> referenced by go.rs";
        let e = explain_crate(said, "a", &symbols).unwrap();
        assert!(e.contains("calls `g_x` of C library `b`"), "{e}");
        assert_eq!(explain_crate("error: go undone", "a", &symbols), None);
    }

    #[test]
    fn a_function_two_libraries_define_is_an_error() {
        let all: &[(&str, &[&str], &[&str])] =
            &[("a", &[], &["f"]), ("b", &["f"], &[]), ("c", &["f"], &[])];
        let e = ordered(all, &[]).unwrap_err();
        assert!(
            e.contains("`a` calls `f`, which the package's C libraries `b` and `c` both define"),
            "{e}"
        );
    }

    #[test]
    fn system_libraries_are_named_as_in_a_manifest() {
        let named = |n: &str| system_library(n);
        assert_eq!(named("libX11.so.6").as_deref(), Some("X11"));
        assert_eq!(named("libglib-2.0.so.0").as_deref(), Some("glib-2.0"));
        assert_eq!(named("/usr/lib/libobjc.A.dylib").as_deref(), Some("objc"));
        let metal = "/System/Library/Frameworks/Metal.framework/Versions/A/Metal";
        assert_eq!(named(metal).as_deref(), Some("framework:Metal"));
        for none in [
            "libc.so.6",
            "libgcc_s.so.1",
            "ld-linux-x86-64.so.2",
            "/usr/lib/libSystem.B.dylib",
            "@rpath/libvelt_c_p__x.dylib",
            "KERNEL32.dll",
        ] {
            assert_eq!(named(none), None, "{none}");
        }
    }
}
