//! Which `try` bodies leave the code after them as it was, so that their `catch` may take an error
//! nothing they throw has (catch_any.rs module docs).

use crate::body::{FnCx, LocalKind};
use crate::hir::{self, TyId, UseMode};
use crate::visit::VisitMut;

use super::catch_any::{root, Root};

/// Does the `try` body `b` (whose locals from `outer` on are its own) leave every fact the code
/// after the `try` is checked against as it was before it: no assignment to a variable declared
/// outside it without a value (`late`), no move for good of one, no closure that moves or assigns
/// one (what it returns, `None` otherwise, is for [`FnCx::keeps_moved`] and
/// [`FnCx::keeps_outer`]), and no `throw` or expression of type `never` but a block, `if` or `match` whose paths end in a `return`,
/// `break` or `continue`? Those leave on a path that the `catch`'s doesn't meet, and what the
/// paths that reach the `try`'s end narrow differently is the narrowing `try_stmt` compares.
///
/// The `panic` of a `!` whose value is nothing (`m.get(k)!`, `matching.rs`) ends the program, so
/// its path reaches neither the `try`'s end nor the `catch`, and the paths that go on narrow
/// nothing for it.
///
/// `faults`: the frozen writes' errors (`hook_calls::Call::emit_fault`), when they are what made
/// the `try` one whose `catch` may take a `TypeError` (no call through `any` in it): the error of
/// a write that fails is raised before the store, after its value is in a temporary, so neither
/// the store into a field or element of an outer variable nor the error's call (of type `never`)
/// changes what the code after the `try` is checked against.
///
/// `moves`: the `try` calls `JSON.stringify`, whose argument may move a variable (converted to the
/// type written, its last use). The moves check then sees the `catch` as one that is reached.
///
/// `rethrows`: is this operand of a `throw` nothing but the `TypeError` of a check
/// ([`FnCx::rethrows_fault`])? Its `throw` is one more such check that failed.
pub(crate) fn plain_try(
    b: &hir::Block,
    outer: usize,
    never: TyId,
    faults: Option<&[hir::DefId]>,
    moves: bool,
    late: &dyn Fn(hir::LocalId) -> bool,
    rethrows: &dyn Fn(&hir::Expr) -> bool,
) -> Option<Left> {
    struct Plain<'f> {
        outer: usize,
        never: TyId,
        ok: bool,
        faults: Option<&'f [hir::DefId]>,
        moves: bool,
        late: &'f dyn Fn(hir::LocalId) -> bool,
        rethrows: &'f dyn Fn(&hir::Expr) -> bool,
        /// The `panic`s of the checks (`!`) met so far whose arms are still to visit.
        checks: usize,
        left: Left,
    }
    impl VisitMut for Plain<'_> {
        fn expr(&mut self, e: &mut hir::Expr) {
            use hir::ExprKind as H;
            let outer = |l: hir::LocalId| (l.0 as usize) < self.outer;
            // So is a conversion of an `any` to a union or an enum that holds no such value.
            let fault = |e: &hir::Expr| {
                e.fails_conversion() || self.faults.is_some_and(|f| fault_call(e, f))
            };
            // A block, `if` or `match` is `never` when its paths end, in what it holds: a
            // `return`, `break` or `continue` (statements, leaving on paths the `catch`'s doesn't
            // meet) or an expression of type `never` this visit meets too.
            let holds = matches!(e.kind, H::Block(_) | H::If { .. } | H::Match { .. });
            let rethrow = matches!(&e.kind, H::Throw(t) if (self.rethrows)(t));
            if self.checks > 0 && panics(e) {
                self.checks -= 1;
            } else if e.ty == self.never && !fault(e) && !holds && !rethrow {
                self.ok = false;
            }
            match &e.kind {
                H::Match { arms, .. } if e.ty != self.never => {
                    self.checks += arms.iter().filter(|a| panics(&a.body)).count();
                }
                H::Assign { place, .. } | H::CompoundAssign { place, .. } => {
                    // A field or element of an outer variable, written after a frozen test.
                    let projected = self.faults.is_some() && !matches!(place.kind, H::Local(..));
                    // An outer variable that has a value (not a `let x;`) has one on every path
                    // into the `catch`, assigned or not; the narrowing an assignment brings is
                    // the `try`'s narrowing, which must be what it was before (`try_stmt`).
                    let assigned = match root(place) {
                        Root::Local(l) => outer(l) && (self.late)(l),
                        // A field of an object a call gave or a `!` tested (`n.next!.v = 1`): no
                        // variable is assigned, and what the operand reads is met by this visit.
                        Root::Global | Root::Other => false,
                    };
                    if assigned && !projected {
                        self.ok = false;
                    }
                }
                H::Local(l, UseMode::Move) if outer(*l) && !self.moves => {
                    self.left.moved.push((*l, e.ty));
                }
                H::Closure(d) => self.left.closures.push(*d),
                H::Throw(_) if !rethrow => self.ok = false,
                _ => {}
            }
        }
    }
    let mut v = Plain {
        outer,
        never,
        ok: true,
        faults,
        moves,
        late,
        rethrows,
        checks: 0,
        left: Left::default(),
    };
    crate::visit::block(&mut b.clone(), &mut v);
    v.ok.then_some(v.left)
}

/// What a plain `try` body has done to the variables declared outside it, as far as its caller
/// must judge.
#[derive(Default)]
pub(crate) struct Left {
    /// Those it moves, with the type moved.
    pub moved: Vec<(hir::LocalId, TyId)>,
    /// The closures it makes.
    pub closures: Vec<hir::DefId>,
}

impl FnCx<'_, '_> {
    /// Does a move of outer variable `l` (its value, or the part narrowed to `ty`) leave it with
    /// its value for a path that uses it later? Such a move is a share wherever the place is used
    /// again (`ownership::shares`), and the `catch` is one more path that may. Not of a `using`
    /// variable or of what holds a promise, which may be moved for good.
    pub(crate) fn keeps_moved(&mut self, l: hir::LocalId, ty: TyId) -> bool {
        !matches!(self.f.kinds.get(l.0 as usize), Some(LocalKind::Using)) && !self.holds_promise(ty)
    }
}

/// Is `e` a `panic`?
fn panics(e: &hir::Expr) -> bool {
    use hir::{Callee, ExprKind as H, Intrinsic};
    let H::Call { callee, .. } = &e.kind else {
        return false;
    };
    matches!(callee, Callee::Intrinsic(Intrinsic::Panic))
}

/// Is `e` a call of a frozen write's error hook (`faults`), or a block (the guard's `let`s of
/// its operands) that ends in one?
fn fault_call(e: &hir::Expr, faults: &[hir::DefId]) -> bool {
    use hir::ExprKind as H;
    match &e.kind {
        H::Call {
            callee: hir::Callee::Def(d, _),
            ..
        } => faults.contains(d),
        H::Block(b) => match (&b.value, b.stmts.last()) {
            (Some(v), _) => fault_call(v, faults),
            (
                None,
                Some(hir::Stmt {
                    kind: hir::StmtKind::Expr(v),
                    ..
                }),
            ) => fault_call(v, faults),
            _ => false,
        },
        _ => false,
    }
}
