//! What an argument of a call is known to hold (`held_fn`), asked with nothing asked before, as
//! after a reload of `velt dev`: a build has scanned every file by then.

use velt_sema::hir::{Def, DefId, Expr, ExprKind as K, StmtKind as S};

use crate::lower::whole::Whole;
use crate::lower::Cx;
use crate::tests::std_src::check_src;

/// `tick`'s default, which `loop` leaves it to, calls a function with one of its own file.
const SRC: &str = "import { tick } from \"./known_default\";
function loop(): void { tick(); }
function main() { loop(); }
";

#[test]
fn a_call_in_a_default_from_another_file_has_a_known_function() {
    let hir = check_src(SRC);
    let (at, f) = (hir.defs.iter().enumerate())
        .find_map(|(i, d)| match d {
            Def::Fn(f) if f.name == "loop" => Some((DefId(i as u32), f)),
            _ => None,
        })
        .expect("the function");
    let stmts = f.body.block.stmts.iter().filter_map(|s| match &s.kind {
        S::Expr(e) => Some(e),
        _ => None,
    });
    let arg = (stmts.chain(f.body.block.value.as_deref()))
        .find_map(only_argument)
        .and_then(only_argument)
        .expect("the call in the default");
    assert_ne!(arg.span.file, f.span.file, "the default is of its own file");
    let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
    cx.cur_def = Some(at);
    assert!(cx.held_fn(arg).is_some());
}

fn only_argument(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        K::Call { args, .. } => match &args[..] {
            [x] => Some(x),
            _ => None,
        },
        _ => None,
    }
}

/// The first value of `C`'s field calls a variable of its own (`swap?.`), the first of its
/// numbers, which in `made` is that of a closure that does nothing.
const FIRST_VALUE: &str = "let held: { names: string[] } = { names: [] };
let swap: ((n: number) => number) | undefined = (n) => { held.names = []; return n; };
class C { y: number = swap?.(3) ?? 0; }
function made(): number {
  const twice = (n: number): number => n * 2;
  return twice(new C().y);
}
function main() { made(); swap = undefined; }
";

#[test]
fn a_first_value_calls_none_of_the_functions_own_closures() {
    let hir = check_src(FIRST_VALUE);
    let (at, f) = (hir.defs.iter().enumerate())
        .find_map(|(i, d)| match d {
            Def::Fn(f) if f.name == "made" => Some((DefId(i as u32), f)),
            _ => None,
        })
        .expect("the function");
    let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
    cx.cur_def = Some(at);
    let mut s = super::Scan::of_callee(vec![]);
    cx.scan_block(&f.body.block, &mut s);
    assert_eq!(s.calls.len(), 1, "of `twice`, and none of it for `swap`");
}

/// Three calls below `a` an `any` is let go, whose object std may end.
const DEEP: &str = "let held: any = [1];
function d(): void { held = null; }
function c(): void { d(); }
function b(): void { c(); }
function a(): void { b(); }
function main() { a(); }
";

#[test]
fn what_a_deep_callee_ends_is_told_of_the_first_caller() {
    let hir = check_src(DEEP);
    let (at, _) = (hir.defs.iter().enumerate())
        .find(|(_, d)| matches!(d, Def::Fn(f) if f.name == "a"))
        .expect("the function");
    let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
    // (Nothing says here which functions are std's: its generators would be the program's.)
    cx.program_disposes = Some(false);
    let id = cx.callee_id(DefId(at as u32), &[]);
    let stores = cx.stores_of(id).expect("all of it is known");
    assert!(stores.ends() && !stores.unknown());
}
