//! A smaller alternative to the plain executor object. Programs using strings, file reads
//! and promises often need only a small part of the executor. Even with section
//! garbage collection the linker reads the whole symbol table and thousands of sections.
//!
//! Only packaging makes the alternative. The plain member of the executor pair then holds
//! (full, (other exports, compact)), covered by the same object hash. No entries change
//! during checking or lowering, and only one copy of any state or function is ever linked.

use std::collections::HashSet;

use crate::link::Inputs;
use object::{Object, ObjectSymbol};
use velt_common::std_hooks::{hook_index, prebuilt, HOOKS};
use velt_vir::vir::{Linkage, Program};
use velt_vir::ENTRY_PREFIX;

use super::prebuilt_pair::{join, lengths, HEADER};

pub(super) fn enabled(target: &str) -> bool {
    target == "x86_64-unknown-linux-gnu"
        && !std::env::var("VELT_COMPACT_HOOKS").is_ok_and(|s| s == "0")
}

/// A VIR key needs the link inputs before code generation. Use the full object then.
pub(super) fn defer(opts: &crate::driver::BuildOptions, target: &str, catches: bool) -> bool {
    !opts.release
        && !catches
        && opts.emit == crate::driver::Emit::Exe
        && enabled(target)
        && !crate::driver::vir_key::wanted()
}

/// Keep module groups for ordinary entries and the scheduler operations for
/// starting, awaiting and finishing tasks. An omitted root only costs the full link.
/// The object itself supplies the actual list of definitions after optimization.
const MODULES: &[&str] = &[
    "std/fs/path_arg",
    "std/fs/whole/ready",
    "std/lang/array/range",
    "std/lang/hooks/array",
    "std/lang/hooks/drop_queue",
    "std/lang/hooks/error",
    "std/lang/hooks/exit",
    "std/lang/hooks/futex_linux",
    "std/lang/hooks/heap",
    "std/lang/hooks/inspect",
    "std/lang/hooks/inspect_cycles",
    "std/lang/hooks/mem_raw",
    "std/lang/hooks/number_float",
    "std/lang/hooks/number_text",
    "std/lang/hooks/process",
    "std/lang/hooks/rw_self",
    "std/lang/hooks/sched_blocking",
    "std/lang/hooks/sched_debug",
    "std/lang/hooks/sched_end",
    "std/lang/hooks/sched_io_wait",
    "std/lang/hooks/sched_mem",
    "std/lang/hooks/sched_task",
    "std/lang/hooks/stdout",
    "std/lang/hooks/str_key",
    "std/lang/hooks/thread_name",
    "std/lang/hooks/thread_posix",
    "std/lang/hooks/thrown_at",
    "std/lang/hooks/transfer",
    "std/lang/hooks/uncaught",
    "std/lang/intrinsics/bits",
    "std/lang/number/integer",
    "std/lang/string/buffer_alloc",
    "std/lang/string/builder_push",
    "std/lang/string/code_units",
    "std/lang/string/concat",
    "std/lang/string/half_pos",
    "std/lang/string/needle_scan",
    "std/lang/string/positions",
    "std/lang/string/search",
    "std/lang/string/split",
    "std/lang/string/text_parts",
    "std/prelude/string",
    "std/sync/hand_off",
    "std/sync/hand_off_waker",
    "std/sync/output",
];

const TASKS: &[usize] = &[
    hook_index::program_thread,
    hook_index::sched_all,
    hook_index::sched_all_tick,
    hook_index::sched_await_ready,
    hook_index::sched_await_tick,
    hook_index::sched_block_on,
    hook_index::sched_box,
    hook_index::sched_box_handled,
    hook_index::sched_converts,
    hook_index::sched_detach,
    hook_index::sched_exit,
    hook_index::sched_finish,
    hook_index::sched_fut_alias,
    hook_index::sched_given_back,
    hook_index::sched_handled,
    hook_index::sched_latch_free,
    hook_index::sched_latch_new,
    hook_index::sched_latch_open,
    hook_index::sched_latch_wait,
    hook_index::sched_microtask,
    hook_index::sched_module_block,
    hook_index::sched_module_ready,
    hook_index::sched_module_state,
    hook_index::sched_quiet,
    hook_index::sched_race,
    hook_index::sched_share,
    hook_index::sched_sleep,
    hook_index::sched_spawn,
    hook_index::sched_start,
    hook_index::sched_task_id,
    hook_index::sched_tla_at,
    hook_index::sched_transfer,
    hook_index::sched_wrapped,
    hook_index::sched_yield,
    hook_index::sched_yield_drop,
    hook_index::sched_yield_ready,
];

/// The same checked, optimized program. Keep the bodies, including everything the remaining
/// entries call or take the address of. LLVM drops what nothing can reach.
pub(super) fn compile(
    mut plain: Program,
    opts: &velt_codegen_cl::CodegenOptions,
    full: &[u8],
) -> Result<Vec<u8>, String> {
    let hooks: HashSet<_> = TASKS.iter().map(|&i| prebuilt::symbol(&HOOKS[i])).collect();
    let modules: Vec<_> = MODULES
        .iter()
        .map(|m| format!("{ENTRY_PREFIX}{}N", velt_vir::mangle::mangle(m)))
        .collect();
    for f in &mut plain.funcs {
        if f.linkage == Linkage::Export
            && !hooks.contains(&f.symbol)
            && !modules.iter().any(|m| f.symbol.starts_with(m))
        {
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
    pub(super) file: std::fs::File,
    pub(super) full: u64,
    pub(super) extra: u64,
}

impl Pending {
    /// The open file is at the full object. Skip its body and read the alternative
    /// once, including its index. Neither choice needs to read the cleanup pads.
    fn alternative<'a>(&mut self, bytes: &'a mut Vec<u8>) -> Option<(&'a [u8], &'a [u8])> {
        use std::io::{Read, Seek};
        self.file
            .seek_relative(i64::try_from(self.full).ok()?)
            .ok()?;
        let n = (&mut self.file).take(self.extra).read_to_end(bytes).ok()?;
        if n as u64 != self.extra {
            return None;
        }
        let (header, data) = bytes.split_first_chunk::<HEADER>()?;
        let (index, _) = lengths(header, self.extra).ok()?;
        data.split_at_checked(usize::try_from(index).ok()?)
    }

    pub(in crate::driver) fn place(
        mut self,
        place: &super::Place,
        inputs: &mut Inputs<'_>,
        plain: bool,
    ) -> Result<(), String> {
        use std::io::{Seek, SeekFrom};
        let path = place.dir.join(format!("{}.{}", self.name, place.ext));
        let start = std::time::Instant::now();
        let mut bytes = vec![];
        let compact = if plain {
            self.alternative(&mut bytes)
                .filter(|(other, small)| fits(other, small, inputs, &path).unwrap_or(false))
                .map(|(_, small)| small)
        } else {
            None
        };
        if super::stats() {
            let which = if compact.is_some() { "compact" } else { "full" };
            eprintln!("velt: executor object: {which} ({:?})", start.elapsed());
        }
        if let Some(small) = compact {
            place.put_part(&self.name, small, small.len() as u64)?;
        } else {
            self.file
                .seek(SeekFrom::Start(2 * HEADER as u64))
                .map_err(|e| e.to_string())?;
            place.put_part(&self.name, self.file, self.full)?;
        }
        Ok(())
    }
}

/// Each object carries its own index: ELF's symbol and string tables. Check all
/// undefined names, even weak references and ones in sections the linker may drop.
/// Unknown objects, extra native libraries and unreadable tables take the full version.
fn fits(
    other: &[u8],
    small: &[u8],
    inputs: &mut Inputs<'_>,
    path: &std::path::Path,
) -> Option<bool> {
    let missing: HashSet<_> = other.split(|b| *b == 0).collect();
    let kept = exports(small)?;
    let accepts = |data: &[u8]| {
        let file = elf(data)?;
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
        Some(true)
    };
    Some(inputs.inspect_except(path, |data| accepts(data).unwrap_or(false)))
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
        let paths = ["app.o", "cached.o", "executor.o"].map(|p| tmp.path().join(p));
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
        let fits = || fits(&other, &small, &mut Inputs::new(&paths), &paths[2]).unwrap_or(false);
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
