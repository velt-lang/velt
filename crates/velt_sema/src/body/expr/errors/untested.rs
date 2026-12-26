//! Is a `catch` variable ever narrowed? `catch (e) { log(e); throw e; }` throws on all that the `try`
//! throws, also what is only known once the error types of function types have grown
//! (`FnCx::rethrown_srcs`); after `if (e instanceof Bad) return;` it doesn't.

use crate::body::assigned::{assigned_in_stmt, Assigned};
use velt_syntax::ast::{self, ExprKind as X, StmtKind as S};
use velt_syntax::visit::{walk_block, walk_expr, Visit};

/// May the variable `name` hold less, or something else, somewhere in `blk` than what was caught: does
/// a condition or a `switch` read it, or anything assign it (`e = new C()` of an `e: any`)? (A call of
/// an assertion function is found where it is checked, `FnCx::assertion_facts`.) Uses of another
/// variable of that name count too: they only make the answer `true`.
pub(super) fn tested(blk: &ast::Block, name: &str) -> bool {
    let mut assigned = Assigned::default();
    (blk.stmts.iter()).for_each(|s| assigned_in_stmt(s, &mut assigned));
    if assigned.contains_key(name) {
        return true;
    }
    let mut t = Tests { name, found: false };
    walk_block(blk, &mut t);
    t.found
}

struct Tests<'n> {
    name: &'n str,
    found: bool,
}

impl<'a> Visit<'a> for Tests<'_> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        let cond = match &s.kind {
            S::If { cond, .. } | S::While { cond, .. } | S::DoWhile { cond, .. } => Some(cond),
            S::For { cond, .. } => cond.as_ref(),
            S::Switch { discriminant, .. } => Some(discriminant),
            _ => None,
        };
        if let Some(cond) = cond {
            let mut r = Reads {
                name: self.name,
                found: false,
            };
            r.expr(cond);
            walk_expr(cond, &mut r);
            self.found |= r.found;
        }
    }
}

/// Does an expression read the variable `name`?
struct Reads<'n> {
    name: &'n str,
    found: bool,
}

impl<'a> Visit<'a> for Reads<'_> {
    fn expr(&mut self, e: &'a ast::Expr) {
        self.found |= matches!(&e.kind, X::Ident(i) if i.name == self.name);
    }
}
