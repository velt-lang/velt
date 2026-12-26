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
