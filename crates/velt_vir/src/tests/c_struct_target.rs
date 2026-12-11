//! C structs by value on a target without a C convention for them here (#2187 layer 3,
//! `c_struct_abi::supported`): the declaration's error.

use std::path::Path;

use super::c_wasi::check_for;
use crate::LowerOptions;

/// A C struct by value lowered for a target without a C convention for it here
/// (`c_struct_abi::supported`): an error at the declaration naming the target and the way that
/// crosses everywhere (a `Ptr<S>`), not an ICE. std builds for no such target, so the program is
/// checked for x86-64 Linux and lowered for riscv64.
#[test]
fn a_struct_by_value_on_a_target_without_its_convention_is_an_error() {
    let src = "declare c struct P { x: f64; y: f64; }\n\
        declare c(\"c\") function take(p: P): void;\n\
        function main() {\n  // SAFETY: a test of lowering only; never run.\n  \
        unsafe { take({ x: 1, y: 2 }); }\n}\n";
    let (p, sm) = check_for(src, "x86_64-unknown-linux-gnu");
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let opts = LowerOptions {
        source_map: Some(&sm),
        std_root: Some(&std),
        target: Some("riscv64gc-unknown-linux-gnu"),
        ..Default::default()
    };
    let errs = crate::lower_checked(&p, &opts).expect_err("lowered");
    let e = (errs.iter())
        .map(|d| format!("{}; {}", d.message, d.notes.join("; ")))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        e.contains("C function `take` takes or returns a C struct by value, which is not supported on riscv64gc-unknown-linux-gnu yet")
            && e.contains("a `Ptr<S>` to the struct crosses on every target"),
        "{e}"
    );
}
