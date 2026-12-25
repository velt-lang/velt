//! A call through a module-level `const` holding a closure changes what that closure changes
//! (`ownership::evidence`, #1836), and so does a call handing that closure to std as a callback,
//! whichever of the caller and the closure the ownership fixpoint visits first (#5345): the
//! caller's param is written, so it is not passed read-only. Where no mode says so, lowering has it
//! from `Program::runs_code` and `code_written` (`ownership::exclusive` runs_code.rs, #5375).

mod common;

use common::fn_named;
use common::programs::ok_src;
use velt_sema::hir::{Def, DefId, PassMode, Program};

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

/// Whether function `name`'s object of `class` is written: its first param is passed `BorrowMut`,
/// marked written (`LocalDef::mutable`), or the function may run code that writes the class. Each
/// keeps lowering from marking the param read-only.
fn is_written(p: &Program, name: &str, class: &str) -> bool {
    let f = fn_named(p, name);
    let q = &f.params[0];
    let def = |named: &dyn Fn(&Def) -> bool| {
        DefId(p.defs.iter().position(named).expect("a definition") as u32)
    };
    let d = def(&|d| matches!(d, Def::Fn(f) if f.name == name));
    let c = def(&|d| matches!(d, Def::Adt(a) if a.name == class));
    q.mode != PassMode::Borrow
        || f.body.locals[q.local.0 as usize].mutable
        || p.runs_code.contains(&d) && p.code_written.contains(&c)
}

fn written(src: &str) -> [bool; 2] {
    let p = ok_src(src);
    ["r2", "r3"].map(|n| is_written(&p, n, "A2"))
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
    assert!(is_written(&p, "r4", "A2"), "r4's q");
}

/// The caller's caller (#5375): `run` hands its param to `step`, which writes it through a known
/// callee (a module `const` closure that writes it itself, or one that hands it to a function
/// writing it, or a closure literal). `run`'s param is written too, so it is not read-only: a
/// release build read `b.count` once around `run`'s loop.
const CHAIN: &str = "\
class Part { n: number = 0; }
class Box { part: Part = new Part(); count: number = 0; }
function bumpFn(b: Box, k: number) { b.count = b.count + k; b.part.n = b.part.n + 1; }
const viaConst = (b: Box, k: number): void => { bumpFn(b, k); };
const itself = (b: Box, k: number): void => { b.count = b.count + k; };
function stepConst(b: Box, k: number): number { const x = b.count; viaConst(b, k); return b.count - x; }
function stepItself(b: Box, k: number): number { const x = b.count; itself(b, k); return b.count - x; }
function stepLiteral(b: Box, k: number): number {
  const x = b.count;
  ((y: Box, j: number): void => { y.count = y.count + j; })(b, k);
  return b.count - x;
}
function runConst(b: Box, n: number): number { let t = 0; for (let i = 0; i < n; i++) { t += stepConst(b, i); } return t; }
function runItself(b: Box, n: number): number { let t = 0; for (let i = 0; i < n; i++) { t += stepItself(b, i); } return t; }
function runLiteral(b: Box, n: number): number { let t = 0; for (let i = 0; i < n; i++) { t += stepLiteral(b, i); } return t; }
function main() {
  const b = new Box();
  console.log(runConst(b, 3), runItself(b, 3), runLiteral(b, 3), b.count);
}
";

#[test]
fn the_caller_of_a_param_written_through_a_known_callee_writes_it_too() {
    let p = ok_src(CHAIN);
    for name in [
        "stepConst",
        "stepItself",
        "stepLiteral",
        "runConst",
        "runItself",
        "runLiteral",
    ] {
        assert!(is_written(&p, name, "Box"), "{name}'s b");
    }
}

/// What a known callee writes is no mode change (#5375): its callers still take aliasing
/// arguments (`part(a, a)`) and call it inside a loop over a part of the argument.
const ALIASED: &str = "\
class I2 { s: string = \"a\"; }
class A2 { c: I2 = new I2(); xs: I2[] = [new I2(), new I2()]; }
const KK = (q: A2) => { q.c = new I2(); q.xs = []; };
const KX = (xs: I2[]) => { xs.length = 0; };
function part(w: A2, q: A2) { const x = w.xs[0]; KX(q.xs); return x.s.length; }
function walk(w: A2, q: A2) { let n = 0; for (const e of w.xs) { KK(q); n += e.s.length; } return n; }
function outer(w: A2, q: A2) { return part(w, q) + walk(w, q); }
function main() {
  const a = new A2();
  console.log(part(a, a), walk(a, a), outer(a, a));
  const b = new A2();
  for (const e of b.xs) { outer(b, b); console.log(e.s); }
}
";

#[test]
fn a_param_written_through_a_known_callee_still_takes_aliasing_arguments() {
    let p = ok_src(ALIASED);
    for name in ["part", "walk", "outer"] {
        let f = fn_named(&p, name);
        let q = &f.params[1];
        assert_eq!(q.mode, PassMode::Borrow, "{name}'s q");
        assert!(is_written(&p, name, "A2"), "{name}'s q");
    }
}
