//! The process statics' table (rt_abi.md "Process statics"): a linked native program makes no
//! `velt_rt_statics` call; with std's checking allocator its table, holding the release of its
//! static atomics, is `heapEnd`'s argument. The JIT's `velt_main` still hands it to the runtime,
//! whose host keeps leak counters.

use std::path::Path;

use crate::vir::{self, Callee, Const, Operand, Terminator};
use crate::LowerOptions;

const LINUX: &str = "x86_64-unknown-linux-gnu";

/// A program with a static atomic holding a reference, which it uses.
const HOLDS: &str = "interface Config {\n  name: string;\n}\n\n\
    const CURRENT = new Atomic<shared<Config> | null>(null);\n\n\
    function main() {\n  CURRENT.store(shared({ name: \"a\" }));\n  \
    console.log(CURRENT.load()?.name);\n}\n";

/// `HOLDS` lowered for Linux with the checking allocator (`heap_checks`, on a std loaded as a
/// debug runtime's builds load it) or for the JIT.
fn lower(heap_checks: bool, jit: bool) -> vir::Program {
    lower_source(HOLDS, heap_checks, jit)
}

/// `src` lowered as [`lower`] lowers `HOLDS`.
pub(super) fn lower_source(src: &str, heap_checks: bool, jit: bool) -> vir::Program {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sm = velt_common::SourceMap::new();
    let mut diags = vec![];
    // Spelled as the loader spells the files it reaches (c_wasi.rs `std_root`).
    let std = manifest.join("../../std");
    let std = std.canonicalize().unwrap_or(std);
    // No loader serves a module in the middle of the check, as velt dev's does: the JIT build's
    // demand is loaded up front (mutex_held.rs).
    let preload = match jit {
        true => vec!["std/lang/hooks/mutex_held".to_string()],
        false => vec![],
    };
    let opts = velt_loader::LoadOptions {
        std_root: Some(std.clone()),
        root_source: Some(src.to_string()),
        target: Some(LINUX.to_string()),
        debug_runtime: heap_checks,
        preload: &preload,
        ..Default::default()
    };
    let root = manifest.join("src/tests/main.velt");
    let loaded = velt_loader::load_program(&mut sm, &root, opts, &mut diags)
        .unwrap_or_else(|e| panic!("load: {e}"));
    assert!(diags.iter().all(|d| !d.is_error()), "load:\n{diags:#?}");
    let check = velt_sema::CheckOptions {
        jit,
        ..Default::default()
    };
    let (p, diags) = velt_sema::check_with(&loaded.modules, loaded.root, check);
    let p = p.unwrap_or_else(|| panic!("check:\n{diags:#?}"));
    let opts = LowerOptions {
        source_map: Some(&sm),
        std_root: Some(&std),
        target: Some(LINUX),
        heap_hooks: heap_checks,
        heap_checks,
        jit,
        ..Default::default()
    };
    let v = crate::lower_checked(&p, &opts).unwrap_or_else(|d| panic!("lower: {d:?}"));
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    v
}

/// The arguments of `velt_main`'s calls of the extern or function named `name`.
fn main_calls<'a>(v: &'a vir::Program, name: &str) -> Vec<&'a [Operand]> {
    let main = v.funcs.iter().find(|f| f.symbol == "velt_main").unwrap();
    let named = |c: &Callee| match c {
        Callee::Extern(e) => v.externs[e.0 as usize].symbol == name,
        Callee::Func(f) => v.funcs[f.0 as usize].symbol.contains(name),
        _ => false,
    };
    (main.blocks.iter())
        .filter_map(|b| match &b.term {
            Terminator::Call { callee, args, .. } if named(callee) => Some(&args[..]),
            _ => None,
        })
        .collect()
}

/// Whether static `id` is a statics table whose release slot holds `_Gstatics_drop`.
fn holds_release(v: &vir::Program, id: vir::StaticId) -> bool {
    let s = &v.statics[id.0 as usize];
    s.relocs.iter().any(|(at, c)| {
        *at == 8 && matches!(c, Const::Func(f) if v.funcs[f.0 as usize].symbol == "_Gstatics_drop")
    })
}

#[test]
fn a_linked_program_hands_its_statics_table_to_heap_end_only() {
    let v = lower(true, false);
    assert!(main_calls(&v, "velt_rt_statics").is_empty(), "{v}");
    let main = v.funcs.iter().find(|f| f.symbol == "velt_main").unwrap();
    // `heapEnd(code, table)`: the table's address is cast to `u64` before the call.
    let table = (main.blocks.iter())
        .flat_map(|b| &b.stmts)
        .find_map(|s| match s {
            vir::Stmt::Assign(_, vir::Rvalue::Cast(Operand::Const(Const::Static(id), _), _)) => {
                Some(*id)
            }
            _ => None,
        });
    let table = table.unwrap_or_else(|| panic!("no table cast in velt_main:\n{v}"));
    assert!(holds_release(&v, table), "{v}");
    assert_eq!(main_calls(&v, "heapEnd").len(), 1, "{v}");
}

#[test]
fn a_linked_program_without_the_checks_has_no_table() {
    let v = lower(false, false);
    assert!(main_calls(&v, "velt_rt_statics").is_empty(), "{v}");
    assert!(!v.funcs.iter().any(|f| f.symbol == "_Gstatics_drop"), "{v}");
}

#[test]
fn the_jit_hands_the_runtime_its_statics_table() {
    let v = lower(false, true);
    let calls = main_calls(&v, "velt_rt_statics");
    assert_eq!(calls.len(), 1, "{v}");
    let Operand::Const(Const::Static(id), _) = calls[0][0] else {
        panic!("velt_rt_statics takes {:?}", calls[0]);
    };
    assert!(holds_release(&v, id), "{v}");
}
