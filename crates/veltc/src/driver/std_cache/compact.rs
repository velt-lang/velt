//! A smaller alternative to the plain executor object. Programs using strings, output and
//! errors often need its ordinary entries but none of its task hooks. Even with section
//! garbage collection the linker reads the whole symbol table and thousands of sections.
//!
//! Only packaging makes the alternative. The plain member of the executor pair then holds
//! (full, (export names, compact)), all covered by the same object hash. No entries change
//! during checking or lowering, and only one copy of any state or function is ever linked.

use std::collections::HashSet;

use velt_common::std_hooks::{prebuilt, HOOKS};
use velt_vir::vir::{Linkage, Program};
use velt_vir::ENTRY_PREFIX;

use super::prebuilt_pair::{join, split};

pub(super) fn enabled(target: &str) -> bool {
    target == "x86_64-unknown-linux-gnu"
        && std::env::var("VELT_COMPACT_HOOKS").is_ok_and(|s| s == "1")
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
) -> Result<Vec<u8>, String> {
    let modules: Vec<_> = prebuilt::ENTRY_MODULES
        .iter()
        .filter(|m| ordinary(m))
        .map(|m| format!("{ENTRY_PREFIX}{}N", velt_vir::mangle::mangle(m)))
        .collect();
    let mut exports = Vec::new();
    for f in &mut plain.funcs {
        if f.linkage == Linkage::Export {
            if modules.iter().any(|m| f.symbol.starts_with(m)) {
                exports.push(f.symbol.as_str());
            } else {
                f.linkage = Linkage::Internal;
            }
        }
    }
    exports.sort_unstable();
    let list = exports.join("\n");
    velt_vir::verify(&plain).map_err(|errs| errs.join("; "))?;
    let object = velt_codegen_llvm::emit_parts_object(&plain, opts)?;
    Ok(join(list.as_bytes(), &object))
}

/// Debug optimization leaves declarations in place, including the ones only called from
/// std functions served from the cache. Check them all. Other hook objects cannot call
/// into the executor (`prebuilt::calls_objects`).
fn fits(program: &Program, list: &str) -> bool {
    let executor = |s: &str| {
        s.starts_with(prebuilt::PREFIX)
            && prebuilt::of_symbol(s).is_none_or(|i| {
                prebuilt::object_of(HOOKS[i].module_entry, false) == prebuilt::EXECUTOR
            })
    };
    let names = program
        .externs
        .iter()
        .map(|e| e.symbol.as_str())
        .chain(program.funcs.iter().map(|f| f.symbol.as_str()));
    let exports: HashSet<_> = list.lines().collect();
    names
        .filter(|s| s.starts_with(ENTRY_PREFIX) || executor(s))
        .all(|s| exports.contains(s))
}

pub(super) fn choose<'a>(alternative: &'a [u8], program: Option<&Program>) -> Option<&'a [u8]> {
    let program = program?;
    let (list, object) = split(alternative)?;
    let use_it = !object.is_empty() && fits(program, std::str::from_utf8(list).ok()?);
    if super::stats() {
        let which = if use_it { "compact" } else { "full" };
        eprintln!("velt: executor object: {which}");
    }
    use_it.then_some(object)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_native_executor_hook_requires_the_full_object() {
        for (_, h) in prebuilt::of_object(prebuilt::EXECUTOR, false, false) {
            let mut p = Program::default();
            p.externs.push(velt_vir::vir::ExternFn {
                symbol: prebuilt::symbol(h),
                params: vec![],
                ret: velt_vir::vir::Ty::Unit,
                noreturn: false,
                host: None,
                c_decl: None,
                variadic: false,
                c_abi: None,
            });
            assert!(!fits(&p, "velt_obj_string"), "{}", h.name);
        }
        for h in HOOKS.iter().filter(|h| h.prebuilt) {
            let object = prebuilt::object_of(h.module_entry, false);
            assert!(!prebuilt::calls_objects(object, false).contains(&prebuilt::EXECUTOR));
        }
    }
}
