//! Functions a module keeps although nothing in it, or nothing the linker sees, calls them.

use velt_vir::vir;

use crate::module::function_allocator;
use crate::runtime::Allocator;
use crate::types::global_name;
use crate::units::Unit;

/// `@llvm.compiler.used` of the alloc wrapper the unit defines (`Allocator::AllocWrapper`), if it
/// defines one. The wrapper is internal, and LLVM drops the unused result of an internal function
/// (dead-argument elimination): when nothing the caller does with the block is left (the program
/// exits first), the wrapper would return nothing, and the allocation in it, whose result is then
/// unused, would be deleted with its out-of-memory stop. A function listed here keeps its
/// signature (tests/golden/lang/array_alloc_runtime_exit_past_memory.velt).
pub(crate) fn kept_wrappers(program: &vir::Program, unit: &Unit) -> String {
    let kept: Vec<String> = (unit.defines.iter())
        .map(|&i| &program.funcs[i])
        .filter(|f| function_allocator(f) == Some(Allocator::AllocWrapper))
        .map(|f| format!("ptr {}", global_name(&f.symbol)))
        .collect();
    if kept.is_empty() {
        return String::new();
    }
    format!(
        "@llvm.compiler.used = appending global [{} x ptr] [{}], section \"llvm.metadata\"\n",
        kept.len(),
        kept.join(", ")
    )
}

/// On macOS, `@llvm.used` of the exported functions C calls by name
/// (`vir::Function::called_by_name`) that the unit defines, if any. The link drops what nothing
/// calls (velt_link `system.rs`), and a library the program loads (`dlopen`) or links by name
/// (`system` in a manifest) finds them in the executable: Apple's linker doesn't look at what a
/// shared library calls, as ELF's do. The symbols then say that they stay (`N_NO_DEAD_STRIP`),
/// as with `__attribute__((used))` in C.
pub(crate) fn kept_exports(program: &vir::Program, unit: &Unit) -> String {
    let kept: Vec<String> = (unit.defines.iter())
        .map(|&i| &program.funcs[i])
        .filter(|f| f.called_by_name)
        .map(|f| format!("ptr {}", global_name(&f.symbol)))
        .collect();
    if kept.is_empty() {
        return String::new();
    }
    format!(
        "@llvm.used = appending global [{} x ptr] [{}], section \"llvm.metadata\"\n",
        kept.len(),
        kept.join(", ")
    )
}
