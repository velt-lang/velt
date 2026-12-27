//! The lines of release IR a budget counts: those of a release `velt`'s build. The tests run a
//! debug `velt`, whose programs have std's checking allocator (std/lang/hooks/heap_check*.velt,
//! rt_abi.md "Memory"), about 8,000 lines: its functions are left out, and heap.velt's start, end
//! and exit.
#![allow(dead_code)]

/// The lines of `ir` (an LLVM module's text) outside the checking allocator's functions, without
/// the marks that say where a local's place on the stack is needed (`llvm.lifetime.start` and
/// `.end`): LLVM makes no code of them.
pub fn without_checks(ir: &str) -> usize {
    let mut lines = 0;
    let mut skipping = false;
    for line in ir.lines() {
        if line.starts_with("define ") {
            let name = line.split('@').nth(1).unwrap_or_default();
            skipping = name.contains("heap__check")
                || name.contains("std_heap_check_")
                || ["N9heapStart", "N7heapEnd", "N8heapExit", "N8heapKept"]
                    .iter()
                    .any(|f| name.contains(&format!("P4heap{f}")));
        }
        if !skipping && !line.contains("@llvm.lifetime.") {
            lines += 1;
        }
        if line == "}" {
            skipping = false;
        }
    }
    lines
}
