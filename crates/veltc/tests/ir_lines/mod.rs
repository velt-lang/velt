//! The lines of release IR a budget counts, as the budgets were set: a build that links a debug
//! runtime (what a `velt` built by cargo links, as the tests run), without std's heap hooks. With
//! them such a build takes std's checking allocator (std/lang/hooks/heap_check*.velt, rt_abi.md
//! "Memory"), about 8,000 lines a release runtime's build never has, and its fast path inlined
//! where a block is made or freed; a release runtime's build calls mimalloc there. Its functions
//! that a build without the hooks still has (the report of a freed string's count, which std's
//! strings read through it) are left out too, as are heap.velt's start, end and exit.
#![allow(dead_code)]

/// `VELT_HEAP_HOOKS` for a build whose IR a budget counts.
pub const HOOKS: &str = "0";

/// The lines of `ir` (an LLVM module's text) outside the checking allocator's functions.
pub fn without_checks(ir: &str) -> usize {
    let mut lines = 0;
    let mut skipping = false;
    for line in ir.lines() {
        if line.starts_with("define ") {
            let name = line.split('@').nth(1).unwrap_or_default();
            skipping = name.contains("heap__check")
                || name.contains("std_heap_check_")
                || ["N9heapStart", "N7heapEnd", "N8heapExit"]
                    .iter()
                    .any(|f| name.contains(&format!("P4heap{f}")));
        }
        if !skipping {
            lines += 1;
        }
        if line == "}" {
            skipping = false;
        }
    }
    lines
}
