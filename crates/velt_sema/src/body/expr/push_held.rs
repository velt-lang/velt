//! The receiver of a `push` of several items (push_items.rs), held while the items are evaluated
//! (#5506). JavaScript reads `h.list` in `h.list.push(a(), b())` before it calls `a`, so the
//! items go to that array also when `a` puts another one in `h.list`. Holding it counts a
//! reference, so it is held only where evaluating an item may replace it: where the item runs
//! code of the program (also a conversion's `toString`, `ownership/exclusive/intrinsic_code.rs`),
//! assigns a value that may be or hold an array, or changes an array in place (`rows.pop()`).

use crate::any_iface_sites::std_def;
use crate::body::places::{place_root, set_place_mode};
use crate::body::{FnCx, LocalKind, Want};
use crate::effects::writes_place;
use crate::hir::{
    self, Callee, ExprKind as H, Intrinsic, LocalId, StmtKind as S, TyId, TyKind, UseMode,
};
use crate::ownership::exclusive::intrinsic_code::{moves_elements, runs_program_code, Code};
use crate::visit_ref::{self, Visit};

impl FnCx<'_, '_> {
    /// Holds the array `recv` in a temporary made before the statement at `at` of `stmts`, those
    /// from there on being the items' (module docs), which then stands for it.
    pub(super) fn hold_receiver(
        &mut self,
        recv: &mut hir::Expr,
        at: usize,
        stmts: &mut Vec<hir::Stmt>,
    ) {
        if self.never_another(recv, &stmts[at..])
            || !stmts[at..].iter().any(|s| self.may_replace(s))
        {
            return;
        }
        let (ty, span) = (recv.ty, recv.span);
        let tmp = self.new_local("<array>", ty, true, span, LocalKind::Temp);
        let mode = self.use_mode(ty, Want::BorrowMut);
        let mut array = std::mem::replace(recv, self.mk(H::Local(tmp, mode), ty, span));
        set_place_mode(&mut array, UseMode::Borrow);
        let init = Some(self.intrinsic(Intrinsic::Share, vec![array], ty, span));
        let kind = S::Let { local: tmp, init };
        stmts.insert(at, hir::Stmt { kind, span });
    }

    /// Does `recv` name one array while `items` run: a temporary, a `const`, or a variable that no
    /// closure assigns and `items` don't?
    fn never_another(&self, recv: &hir::Expr, items: &[hir::Stmt]) -> bool {
        match recv.kind {
            H::Global(d) => self.cx.global(d).is_some_and(|g| !g.mutable),
            H::Local(l, _) => {
                self.is_temp(l)
                    || self.const_local(recv)
                    || self.own_variable(l)
                        && self.closure_assignment(l).is_none()
                        && !items.iter().any(|s| assigns(s, l))
            }
            _ => false,
        }
    }

    /// Is `l` a variable or parameter of this function, not a captured one, which code outside it
    /// may assign? A name bound by a pattern too: held, the pushes would no longer go through the
    /// name, which makes it own its array; it would borrow one that an item frees (#5547).
    fn own_variable(&self, l: LocalId) -> bool {
        self.f.kinds.get(l.0 as usize) != Some(&LocalKind::Capture)
    }

    /// Is `l` a temporary of the compiler's?
    fn is_temp(&self, l: LocalId) -> bool {
        self.f.kinds.get(l.0 as usize) == Some(&LocalKind::Temp)
    }

    /// May running `s` put another array in a variable, a field or an element (module docs)?
    fn may_replace(&mut self, s: &hir::Stmt) -> bool {
        struct Find<'a, 'b, 'c> {
            cx: &'a FnCx<'b, 'c>,
            proxies: bool,
            found: bool,
        }
        impl Visit for Find<'_, '_, '_> {
            fn expr(&mut self, e: &hir::Expr) {
                let cx = self.cx;
                self.found |= match &e.kind {
                    H::Call { callee, args } => match callee {
                        Callee::Intrinsic(i) => cx.intrinsic_may_replace(*i, args),
                        // Code of std runs none of the program's on plain values.
                        Callee::Def(d, _) => {
                            !std_def(cx.cx, *d) || !args.iter().all(|a| cx.plain_value(a.ty))
                        }
                        _ => true,
                    },
                    H::Assign { value, .. } => !cx.plain_value(value.ty),
                    H::New { .. } | H::Await(_) => true,
                    // A field of a typed proxy is read through its trap.
                    H::Field { .. } => self.proxies,
                    _ => false,
                };
            }
        }
        let mut find = Find {
            proxies: self.program_makes_proxies(),
            cx: self,
            found: false,
        };
        visit_ref::stmt(s, &mut find);
        find.found
    }

    /// May intrinsic `i` on `args` run code of the program, or change an array or an object in
    /// place that is no temporary?
    fn intrinsic_may_replace(&self, i: Intrinsic, args: &[hir::Expr]) -> bool {
        let held = |a: &hir::Expr| !self.plain_value(a.ty);
        match runs_program_code(i) {
            Code::Calls => true,
            Code::Hooks => args.iter().any(held),
            // A class's own `clone` method.
            Code::None if i == Intrinsic::Clone => args.iter().any(held),
            Code::None if i == Intrinsic::Share => false,
            // Whatever names the array: `(o ?? spare).pop()` takes from a value, no place.
            Code::None if moves_elements(i) => true,
            Code::None => args.iter().any(|a| {
                let own = place_root(a).is_some_and(|l| self.is_temp(l));
                self.may_run(a.ty) || held(a) && writes_place(a) && !own
            }),
        }
    }

    /// Is `t` a number, a `bool`, a string or `void`: a value that is no array, holds none and
    /// has no code of the program?
    fn plain_value(&self, t: TyId) -> bool {
        matches!(
            self.cx.ty.kind(t),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Unit
        )
    }

    /// May an operation on a `t` run code of the program: a dynamic, function or interface value?
    fn may_run(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Dyn(..) | TyKind::FnPtr { .. })
    }
}

/// Does `s` assign variable `l` itself?
fn assigns(s: &hir::Stmt, l: LocalId) -> bool {
    struct Find(LocalId, bool);
    impl Visit for Find {
        fn expr(&mut self, e: &hir::Expr) {
            if let H::Assign { place, .. } = &e.kind {
                self.1 |= matches!(place.kind, H::Local(x, _) if x == self.0);
            }
        }
    }
    let mut find = Find(l, false);
    visit_ref::stmt(s, &mut find);
    find.1
}
