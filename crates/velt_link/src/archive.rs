//! `velt build --emit staticlib`: the program's objects and velt_support's in one archive, which a
//! host links into itself (an app for a phone, whose tools make one executable). Every function
//! of the program and of std is a global name there, as in any archive: one Velt library to a
//! program. Written here, as no `ar` comes with a toolchain: GNU's layout for ELF, BSD's for
//! Mach-O, each with the index of names that the system's linker asks for.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use object::read::archive::ArchiveFile;
use object::{Object, ObjectSymbol};

use crate::{NativeLink, TargetOs};

const MAGIC: &[u8] = b"!<arch>\n";

/// One object of the archive and the names it defines.
struct Member {
    name: String,
    bytes: Vec<u8>,
    defines: Vec<String>,
}

impl Member {
    fn new(name: String, bytes: Vec<u8>) -> Result<Member, String> {
        let file = object::File::parse(&*bytes).map_err(|e| format!("`{name}`: {e}"))?;
        let defines = file
            .symbols()
            .filter(|s| s.is_global() && !s.is_undefined())
            .filter_map(|s| s.name().ok().map(str::to_string))
            .collect();
        Ok(Member {
            name,
            bytes,
            defines,
        })
    }
}

/// Writes `objects` (the program's) and the members of `runtime_lib` and of the packages' C
/// libraries into the archive `output`.
pub fn write_archive(
    target: &str,
    objects: &[PathBuf],
    runtime_lib: &Path,
    native: &[NativeLink],
    output: &Path,
) -> Result<(), String> {
    let os = TargetOs::from_triple(target).filter(|os| *os != TargetOs::Windows);
    let os = os.ok_or_else(|| format!("`--emit staticlib` has no archive for `{target}` yet"))?;
    let mut members = vec![];
    for path in objects {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        members.push(Member::new(name.into_owned(), read(path)?)?);
    }
    for lib in native {
        let Some(path) = &lib.static_obj else {
            let shared = lib.shared.display();
            return Err(format!(
                "`--emit staticlib` needs a static library of {shared}: build with `--release`"
            ));
        };
        members_of(path, &mut members)?;
    }
    members_of(runtime_lib, &mut members)?;
    let bytes = match os {
        TargetOs::MacOs | TargetOs::Ios => bsd(&members),
        _ => gnu(&members),
    }?;
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    std::fs::write(output, bytes).map_err(|e| format!("cannot write {}: {e}", output.display()))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Adds the objects of the archive at `path`.
fn members_of(path: &Path, members: &mut Vec<Member>) -> Result<(), String> {
    let data = read(path)?;
    let wrong = |e: object::Error| format!("{}: {e}", path.display());
    for m in ArchiveFile::parse(&*data).map_err(wrong)?.members() {
        let m = m.map_err(wrong)?;
        let name = String::from_utf8_lossy(m.name()).into_owned();
        let bytes = m.data(&*data).map_err(wrong)?.to_vec();
        // Rust's own members (its metadata) are no objects.
        if object::FileKind::parse(&*bytes).is_ok() {
            members.push(Member::new(name, bytes)?);
        }
    }
    Ok(())
}

/// The 60 bytes before a member of `size` bytes: no time and no owner, so that the same build
/// gives the same archive.
fn header(name: &str, size: usize) -> Vec<u8> {
    format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`\n", 0, 0, 0, 644).into_bytes()
}

/// An offset or a count of the index: 32 bits, in both layouts.
fn word(n: usize) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| "the archive is larger than 4 GB".to_string())
}

/// GNU's layout: the index (`/`), the names longer than 15 bytes (`//`), the members at even
/// offsets.
fn gnu(members: &[Member]) -> Result<Vec<u8>, String> {
    let mut long = String::new();
    let mut named = vec![];
    for m in members {
        if m.name.len() < 16 && !m.name.contains(' ') {
            named.push(format!("{}/", m.name));
        } else {
            named.push(format!("/{}", long.len()));
            long.push_str(&m.name);
            long.push_str("/\n");
        }
    }
    let count: usize = members.iter().map(|m| m.defines.len()).sum();
    let names: usize = members
        .iter()
        .flat_map(|m| &m.defines)
        .map(|n| n.len() + 1)
        .sum();
    let even = |n: usize| n + n % 2;
    let index_len = even(4 + 4 * count + names);
    let mut at = MAGIC.len() + 60 + index_len;
    if !long.is_empty() {
        at += 60 + even(long.len());
    }
    let mut offsets = word(count)?.to_be_bytes().to_vec();
    let mut strings = vec![];
    for m in members {
        for name in &m.defines {
            offsets.extend(word(at)?.to_be_bytes());
            strings.extend(name.as_bytes());
            strings.push(0);
        }
        at += 60 + even(m.bytes.len());
    }
    offsets.extend(strings);
    offsets.resize(index_len, 0);
    let mut out = MAGIC.to_vec();
    out.extend(header("/", index_len));
    out.extend(offsets);
    let mut add = |name: &str, bytes: &[u8]| {
        out.extend(header(name, bytes.len()));
        out.extend(bytes);
        if bytes.len() % 2 == 1 {
            out.push(b'\n');
        }
    };
    if !long.is_empty() {
        add("//", long.as_bytes());
    }
    for (name, m) in named.iter().zip(members) {
        add(name, &m.bytes);
    }
    Ok(out)
}

/// BSD's layout, as Apple's tools write it: the names after the headers (`#1/<length>`), objects at
/// offsets of 8, and the index (`__.SYMDEF`) as pairs of a name's place and its member's.
fn bsd(members: &[Member]) -> Result<Vec<u8>, String> {
    let up = |n: usize| n.div_ceil(8) * 8;
    // A name's length, with what makes the object after it start at an offset of 8.
    let named = |at: usize, name: &str| up(at + 60 + name.len() + 1) - at - 60;
    let count: usize = members.iter().map(|m| m.defines.len()).sum();
    let names: usize = members
        .iter()
        .flat_map(|m| &m.defines)
        .map(|n| n.len() + 1)
        .sum();
    let index_name = named(MAGIC.len(), "__.SYMDEF");
    let index_len = 4 + 8 * count + 4 + up(names);
    let mut at = up(MAGIC.len() + 60 + index_name + index_len);
    let index_len = at - MAGIC.len() - 60 - index_name;
    let mut index = word(8 * count)?.to_le_bytes().to_vec();
    let mut strings: Vec<u8> = vec![];
    for m in members {
        for name in &m.defines {
            index.extend(word(strings.len())?.to_le_bytes());
            index.extend(word(at)?.to_le_bytes());
            strings.extend(name.as_bytes());
            strings.push(0);
        }
        at = up(at + 60 + named(at, &m.name) + m.bytes.len());
    }
    index.extend(word(index_len - 8 - 8 * count)?.to_le_bytes());
    index.extend(strings);
    index.resize(index_len, 0);
    let mut out = MAGIC.to_vec();
    let mut add = |name: &str, bytes: &[u8]| {
        let long = named(out.len(), name);
        let size = up(bytes.len());
        out.extend(header(&format!("#1/{long}"), long + size));
        let start = out.len();
        out.extend(name.as_bytes());
        out.resize(start + long, 0);
        out.extend(bytes);
        out.resize(start + long + size, 0);
    };
    add("__.SYMDEF", &index);
    for m in members {
        add(&m.name, &m.bytes);
    }
    Ok(out)
}

/// The names `archive` gives, by its index (tests, and what a build says of its library).
pub fn archive_index(archive: &[u8]) -> Result<BTreeSet<String>, String> {
    let file = ArchiveFile::parse(archive).map_err(|e| e.to_string())?;
    let symbols = file.symbols().map_err(|e| e.to_string())?;
    let mut names = BTreeSet::new();
    for s in symbols.into_iter().flatten() {
        let s = s.map_err(|e| e.to_string())?;
        file.member(s.offset()).map_err(|e| e.to_string())?;
        names.insert(String::from_utf8_lossy(s.name()).into_owned());
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program's object that defines `name`, as the format of `target`.
    fn object(format: object::BinaryFormat, name: &str) -> Vec<u8> {
        use object::write::{Object, Symbol, SymbolSection};
        let arch = object::Architecture::Aarch64;
        let mut o = Object::new(format, arch, object::Endianness::Little);
        let text = o.section_id(object::write::StandardSection::Text);
        let value = o.append_section_data(text, &[0xc0, 0x03, 0x5f, 0xd6], 4);
        o.add_symbol(Symbol {
            name: name.as_bytes().to_vec(),
            value,
            size: 4,
            kind: object::SymbolKind::Text,
            scope: object::SymbolScope::Linkage,
            weak: false,
            section: SymbolSection::Section(text),
            flags: object::SymbolFlags::None,
        });
        o.write().unwrap()
    }

    #[test]
    fn an_archive_reads_back_with_its_names_and_its_members_in_place() {
        for (target, format, prefix) in [
            ("aarch64-linux-gnu", object::BinaryFormat::Elf, ""),
            ("aarch64-apple-darwin", object::BinaryFormat::MachO, "_"),
            ("aarch64-apple-ios-sim", object::BinaryFormat::MachO, "_"),
        ] {
            let dir = std::env::temp_dir().join(format!("velt-archive-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let long = dir.join("a_name_of_more_than_sixteen_bytes.o");
            std::fs::write(&long, object(format, "velt_start")).unwrap();
            let support = dir.join("support.a");
            // Rust's archives hold members that are no objects.
            let inner = [
                Member::new("velt.o".into(), object(format, "mi_malloc")).unwrap(),
                Member {
                    name: "lib.rmeta".into(),
                    bytes: b"meta!".to_vec(),
                    defines: vec![],
                },
            ];
            std::fs::write(&support, gnu(&inner).unwrap()).unwrap();
            let out = dir.join("libapp.a");
            write_archive(target, &[long], &support, &[], &out).unwrap();
            let bytes = std::fs::read(&out).unwrap();
            let want = ["mi_malloc", "velt_start"].map(|n| format!("{prefix}{n}"));
            assert_eq!(archive_index(&bytes).unwrap(), want.into(), "{target}");
            let file = ArchiveFile::parse(&*bytes).unwrap();
            for s in file.symbols().unwrap().unwrap() {
                let s = s.unwrap();
                let m = file.member(s.offset()).unwrap();
                let (at, _) = m.file_range();
                assert!(target.contains("linux") || at % 8 == 0, "{target}: {at}");
                let o = object::File::parse(m.data(&*bytes).unwrap()).unwrap();
                let name = std::str::from_utf8(s.name()).unwrap();
                assert!(
                    o.symbols().any(|x| x.name() == Ok(name)),
                    "{target}: {name}"
                );
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
