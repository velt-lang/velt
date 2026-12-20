//! A call through a module-level `const` holding a closure changes what that closure changes
//! (`ownership::evidence`, #1836), and so does a call handing that closure to std as a callback,
//! whichever of the caller and the closure the ownership fixpoint visits first (#5345): the
//! caller's param is written, so it is not passed read-only.

mod common;

use common::fn_named;
use common::programs::ok_src;
use velt_sema::hir::PassMode;

const CLASSES: &str = "\
class I2 { s: string = \"a\"; }
class A2 { c: I2 = new I2(); xs: I2[] = [new I2(), new I2()]; }
";

const WRITER: &str = "const KK = (q: A2) => { q.c = new I2(); q.xs = []; };\n";

/// Calls the closure through its `const`, and hands it to `forEach`.
const CALLERS: &str = "\
function r2(q: A2) { KK(q); }
function r3(qs: A2[]) { qs.forEach(KK); }
";

const MAIN: &str = "\
function main() {
  const a = new A2();
  r2(a);
  const qs = [new A2()];
  r3(qs);
  console.log(a.c.s, a.xs.length, qs[0].xs.length);
}
";

/// Whether `r2`'s and `r3`'s params are written: passed `BorrowMut`, or `Borrow` but written
/// (`LocalDef::mutable`), which keeps lowering from marking them read-only.
fn written(src: &str) -> [bool; 2] {
    let p = ok_src(src);
    ["r2", "r3"].map(|n| {
        let f = fn_named(&p, n);
        let q = &f.params[0];
        q.mode != PassMode::Borrow || f.body.locals[q.local.0 as usize].mutable
    })
}

#[test]
fn a_param_a_module_const_closure_writes_is_written_in_either_order() {
    let first = format!("{CLASSES}{WRITER}{CALLERS}{MAIN}");
    assert_eq!(written(&first), [true, true], "closure declared first");
    let last = format!("{CLASSES}{CALLERS}{WRITER}{MAIN}");
    assert_eq!(written(&last), [true, true], "closure declared last");
}

/// A cycle through the closure (`r4` → `KK2` → `touch` → `r4`): what `KK2` changes is known only
/// after `touch` is inferred, which reads `r4`, so `r4` is visited before `KK2` changes and must
/// be visited again when it does.
const CYCLE: &str = "class I2 { s: string = \"a\"; }
class A2 { c: I2 = new I2(); }
function touch(q: A2, n: number) { if (n > 0) { r4(q, n - 1); } else { q.c = new I2(); } }
const KK2: (q: A2, n: number) => void = (q: A2, n: number) => { touch(q, n); };
function r4(q: A2, n: number) { KK2(q, n); }
function main() {
  const a = new A2();
  r4(a, 2);
  console.log(a.c.s);
}
";

#[test]
fn a_param_written_through_a_cycle_over_a_module_const_closure_is_written() {
    let p = ok_src(CYCLE);
    let f = fn_named(&p, "r4");
    let q = &f.params[0];
    let written = q.mode != PassMode::Borrow || f.body.locals[q.local.0 as usize].mutable;
    assert!(written, "r4's q: {:?}, not marked written", q.mode);
}
