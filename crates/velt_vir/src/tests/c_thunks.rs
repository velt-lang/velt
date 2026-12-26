//! C function pointers (`CFunction<F>`, #2187 step 5, lower/c_thunk.rs): the C function built for
//! a Velt function converted to one has `F`'s C signature (on wasm32, `usize`/`isize` as C's
//! 32-bit words), stops unwinding, and a call through one is a call through the pointer with that
//! signature. Lowered only: running a wasm32 program needs a WebAssembly runtime.

use super::address_thunk::lower_src;
use crate::vir::{self, Callee, Terminator, Ty};

const WASI: &str = "wasm32-wasip1";
const NATIVE: &str = "x86_64-unknown-linux-gnu";

/// A std module (only std calls the C library on wasm32): `qsort` with a top-level comparator,
/// and a call through a C function pointer of words.
const SRC: &str = "import { CFunction, Ptr } from \"velt/ffi\";\n\
    type Cmp = (a: Ptr<void>, b: Ptr<void>) => i32;\n\
    declare c(\"c\") function qsort(base: i32[], n: usize, size: usize, cmp: CFunction<Cmp>): void;\n\
    function same(a: Ptr<void>, b: Ptr<void>): i32 {\n  return 0;\n}\n\
    function step(n: usize, back: isize): isize {\n  return back - (n as isize);\n}\n\
    function main() {\n  \
    const xs: i32[] = [2, 1];\n  \
    // SAFETY: a test of lowering only.\n  \
    unsafe { qsort(xs, 2, 4, same); }\n  \
    const f: CFunction<(n: usize, back: isize) => isize> = step;\n  \
    // SAFETY: as above.\n  \
    console.log(unsafe { f(1, 2) });\n}\n";

/// The C function built for the function named `name` (`…name$cfn<type>`).
fn thunk<'a>(v: &'a vir::Program, name: &str) -> &'a vir::Function {
    (v.funcs.iter())
        .find(|f| f.symbol.contains(name) && f.symbol.contains("$cfn"))
        .unwrap_or_else(|| panic!("no C function of `{name}` in:\n{v}"))
}

#[test]
fn a_c_function_has_the_pointer_s_c_signature_and_stops_unwinding() {
    for (target, word, signed) in [(WASI, Ty::U32, Ty::I32), (NATIVE, Ty::U64, Ty::I64)] {
        let v = lower_src(SRC, target);
        let f = thunk(&v, "step");
        assert_eq!(
            (f.params.clone(), f.ret),
            (vec![word, signed], signed),
            "{target}"
        );
        assert!(f.stops_unwind, "{target}");
        let cmp = thunk(&v, "same");
        assert_eq!(
            (cmp.params.clone(), cmp.ret),
            (vec![Ty::Ptr, Ty::Ptr], Ty::I32)
        );
        assert!(cmp.stops_unwind, "{target}");
    }
}

#[test]
fn a_call_through_a_c_function_pointer_passes_c_s_words() {
    for (target, word, signed) in [(WASI, Ty::U32, Ty::I32), (NATIVE, Ty::U64, Ty::I64)] {
        let v = lower_src(SRC, target);
        let main = (v.funcs.iter())
            .find(|f| f.symbol == "_V4main")
            .unwrap_or_else(|| panic!("no main in:\n{v}"));
        let through: Vec<_> = (main.blocks.iter())
            .filter_map(|b| match &b.term {
                Terminator::Call {
                    callee: Callee::Ptr(through),
                    ..
                } => Some((through.params.clone(), through.ret)),
                _ => None,
            })
            .collect();
        assert_eq!(
            through,
            vec![(vec![word, signed], signed)],
            "{target}:\n{v}"
        );
    }
}
