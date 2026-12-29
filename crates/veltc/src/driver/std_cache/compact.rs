//! A smaller alternative to the plain executor object. Programs using strings, output and
//! errors often need its ordinary entries but none of its task hooks. Even with section
//! garbage collection the linker reads the whole symbol table and thousands of sections.
//!
//! Only packaging makes the alternative. The plain member of the executor pair then holds
//! (full, (other exports, compact)), covered by the same object hash. No entries change
//! during checking or lowering, and only one copy of any state or function is ever linked.

use std::collections::HashSet;

use object::{Object, ObjectSymbol};
use std::path::PathBuf;
use velt_common::std_hooks::prebuilt;
use velt_vir::vir::{Linkage, Program};
use velt_vir::ENTRY_PREFIX;

use super::prebuilt_pair::{join, split};

pub(super) fn enabled(target: &str) -> bool {
    target == "x86_64-unknown-linux-gnu"
        && std::env::var("VELT_COMPACT_HOOKS").is_ok_and(|s| s == "1")
}

/// A VIR key needs the link inputs before code generation. Use the full object then.
pub(super) fn defer(opts: &crate::driver::BuildOptions, target: &str, catches: bool) -> bool {
    !opts.release
        && !catches
        && opts.emit == crate::driver::Emit::Exe
        && enabled(target)
        && !crate::driver::vir_key::wanted()
}

/// Group by source module. Which of its functions qualify as entries stays with
/// `prebuilt_entries`. A module missing here only costs a build the larger object.
fn ordinary(module: &str) -> bool {
    module.starts_with("std/lang/string/")
        || matches!(
            module,
            "std/lang/intrinsics/bits"
                | "std/prelude/string"
                | "std/lang/hooks/drop_queue"
                | "std/lang/hooks/error"
                | "std/lang/hooks/exit"
                | "std/lang/hooks/heap"
                | "std/lang/hooks/inspect"
                | "std/lang/hooks/inspect_cycles"
                | "std/lang/hooks/number_text"
                | "std/lang/hooks/process"
                | "std/lang/hooks/stdout"
                | "std/lang/hooks/str_key"
                | "std/lang/hooks/thrown_at"
                | "std/lang/hooks/uncaught"
        )
}

/// The same checked, optimized program. Keep the bodies, including everything the remaining
/// entries call or take the address of. LLVM drops what nothing can reach.
pub(super) fn compile(
    mut plain: Program,
    opts: &velt_codegen_cl::CodegenOptions,
    full: &[u8],
) -> Result<Vec<u8>, String> {
    let modules: Vec<_> = prebuilt::ENTRY_MODULES
        .iter()
        .filter(|m| ordinary(m))
        .map(|m| format!("{ENTRY_PREFIX}{}N", velt_vir::mangle::mangle(m)))
        .collect();
    for f in &mut plain.funcs {
        if f.linkage == Linkage::Export && !modules.iter().any(|m| f.symbol.starts_with(m)) {
            f.linkage = Linkage::Internal;
        }
    }
    velt_vir::verify(&plain).map_err(|errs| errs.join("; "))?;
    let small = velt_codegen_llvm::emit_parts_object(&plain, opts)?;
    let other = other_exports(full, &small).ok_or("cannot read executor exports")?;
    Ok(join(&other, &small))
}

/// All ordinary entry names have a reserved prefix. For everything else (hooks,
/// weak definitions, ...), record exactly what only the full object provides.
/// A build then needs the small symbol table alone.
fn other_exports(full: &[u8], small: &[u8]) -> Option<Vec<u8>> {
    let all = exports(full)?;
    let kept = exports(small)?;
    let mut names: Vec<_> = all
        .difference(&kept)
        .copied()
        .filter(|s| !s.starts_with(ENTRY_PREFIX.as_bytes()))
        .collect();
    names.sort_unstable();
    Some(names.join(&0))
}

/// One deferred output under the build's existing output lock. Only the linker has
/// all the inputs: a cached function can call entries the final VIR never mentions.
pub(in crate::driver) struct Pending {
    pub(super) name: String,
    pub(super) file: Vec<u8>,
}

impl Pending {
    pub(in crate::driver) fn place(
        self,
        place: &super::Place,
        objects: &[PathBuf],
        plain: bool,
    ) -> Result<(), String> {
        let (full, alternative) = split(&self.file)
            .and_then(|(choices, _)| split(choices))
            .ok_or("incomplete executor object")?;
        let path = place.dir.join(format!("{}.{}", self.name, place.ext));
        let others = objects.iter().filter(|o| **o != path);
        let start = std::time::Instant::now();
        let compact = split(alternative)
            .filter(|(other, small)| plain && fits(other, small, others).unwrap_or(false))
            .map(|(_, small)| small);
        if super::stats() {
            let which = if compact.is_some() { "compact" } else { "full" };
            eprintln!("velt: executor object: {which} ({:?})", start.elapsed());
        }
        place.put_bytes(&self.name, compact.unwrap_or(full))?;
        Ok(())
    }
}

/// Each object carries its own index: ELF's symbol and string tables. Check all
/// undefined names, even weak references and ones in sections the linker may drop.
/// Unknown objects, extra native libraries and unreadable tables take the full version.
fn fits<'a>(
    other: &[u8],
    small: &[u8],
    objects: impl Iterator<Item = &'a PathBuf>,
) -> Option<bool> {
    let missing: HashSet<_> = other.split(|b| *b == 0).collect();
    let kept = exports(small)?;
    for path in objects {
        let data = std::fs::read(path).ok()?;
        let file = elf(&data)?;
        for symbol in file.symbols().filter(|s| s.is_undefined()) {
            let name = symbol.name_bytes().ok()?;
            let absent = if name.starts_with(ENTRY_PREFIX.as_bytes()) {
                !kept.contains(name)
            } else {
                missing.contains(name)
            };
            if absent {
                return Some(false);
            }
        }
    }
    Some(true)
}

fn elf(bytes: &[u8]) -> Option<object::read::elf::ElfFile64<'_>> {
    let file = object::read::elf::ElfFile64::parse(bytes).ok()?;
    (file.architecture() == object::Architecture::X86_64
        && file.kind() == object::ObjectKind::Relocatable
        && file.symbol_table().is_some())
    .then_some(file)
}

fn exports(data: &[u8]) -> Option<HashSet<&[u8]>> {
    let file = elf(data)?;
    let names = file
        .symbols()
        .filter(|s| s.is_global() && !s.is_undefined());
    let mut exports = HashSet::new();
    for symbol in names {
        exports.insert(symbol.name_bytes().ok()?);
    }
    (!exports.is_empty()).then_some(exports)
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::write::{Object, StandardSection, Symbol, SymbolSection};
    use object::{Architecture, BinaryFormat, Endianness, SymbolFlags, SymbolKind, SymbolScope};

    fn object(defined: bool, names: &[&str]) -> Vec<u8> {
        let mut obj = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
        let section = if defined {
            SymbolSection::Section(obj.section_id(StandardSection::Text))
        } else {
            SymbolSection::Undefined
        };
        for name in names {
            obj.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: 0,
                size: 0,
                kind: SymbolKind::Text,
                scope: SymbolScope::Dynamic,
                weak: name.starts_with("weak"),
                section,
                flags: SymbolFlags::None,
            });
        }
        obj.write().unwrap()
    }

    #[test]
    fn cached_objects_can_need_entries_absent_from_the_program() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = [tmp.path().join("app.o"), tmp.path().join("cached.o")];
        let entry = "velt_obj_digits4";
        let mut names = vec![entry, "velt_obj_text", "weak_unwind"];
        let hooks: Vec<_> = prebuilt::of_object(prebuilt::EXECUTOR, false, false)
            .map(|(_, hook)| prebuilt::symbol(hook))
            .collect();
        assert!(!hooks.is_empty());
        names.extend(hooks.iter().map(String::as_str));
        let full = object(true, &names);
        let small = object(true, &["velt_obj_text"]);
        let other = other_exports(&full, &small).unwrap();
        let fits = || fits(&other, &small, paths.iter()).unwrap_or(false);
        std::fs::write(&paths[0], object(false, &["velt_obj_text"])).unwrap();
        assert!(!fits());
        std::fs::write(&paths[1], b"not ELF").unwrap();
        assert!(!fits());
        for name in names {
            std::fs::write(&paths[1], object(false, &[name])).unwrap();
            assert_eq!(fits(), name == "velt_obj_text", "{name}");
        }
    }
}
