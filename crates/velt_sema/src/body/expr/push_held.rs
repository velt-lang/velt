//! The receiver of a `push` of several items (push_items.rs), held while the items are evaluated
//! (#5506). JavaScript reads `h.list` in `h.list.push(a(), b())` before it calls `a`, so the
//! items go to that array also when `a` puts another one in `h.list`. Holding it counts a
//! reference, so it is held only where evaluating an item may replace it: where the item runs
//! code of the program, or assigns a value that may be or hold an array.

use crate::any_iface_sites::std_def;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, StmtKind as S, TyId, TyKind, UseMode};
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
        if self.never_another(recv) || !stmts[at..].iter().any(|s| self.may_replace(s)) {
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

    /// Does `recv` name one array whatever runs: a temporary, or a `const`?
    fn never_another(&self, recv: &hir::Expr) -> bool {
        match recv.kind {
            H::Global(d) => self.cx.global(d).is_some_and(|g| !g.mutable),
            H::Local(l, _) => {
                self.f.kinds.get(l.0 as usize) == Some(&LocalKind::Temp) || self.const_local(recv)
            }
            _ => false,
        }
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
                        Callee::Intrinsic(Intrinsic::Share) => false,
                        Callee::Intrinsic(Intrinsic::Yield | Intrinsic::YieldDelegate) => true,
                        Callee::Intrinsic(_) => args.iter().any(|a| cx.may_run(a.ty)),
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
