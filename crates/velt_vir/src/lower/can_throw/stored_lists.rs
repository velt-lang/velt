//! Lists that go somewhere as they are: a literal is a new list, no view, and another reference to a
//! view reads nothing of it (array_view.rs).

use velt_sema::hir::{Callee, Def, Expr, ExprKind as E, LocalId};

use super::scan::Scan;

/// An expression by its place in the program, which doesn't change while it is read.
pub(super) fn place(e: &Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

impl Scan<'_, '_> {
    /// The value `e` goes into a variable, a field, an element, an argument or a result: a list literal
    /// there is no view, and nothing is done with it but that. (What is done with one straight away
    /// tests for a view as with any. What gives one of two is asked of the two.)
    pub(super) fn stored(&mut self, e: &Expr) {
        match &e.kind {
            E::ArrayLit(_) | E::ConstArray(_) | E::Tuple(_) => _ = self.fresh.insert(place(e)),
            E::WrapSome(x) => self.stored(x),
            E::Block(b) => {
                self.fresh.insert(place(e));
                b.value.iter().for_each(|x| self.stored(x));
            }
            E::If { then, els, .. } => {
                self.fresh.insert(place(e));
                self.stored(then);
                self.stored(els);
            }
            _ => {}
        }
    }

    /// [`stored`](Self::stored) of a value that is kept on this thread, as it is: also a variable's, or
    /// what a call of the program's gives.
    pub(super) fn kept(&mut self, e: &Expr) {
        self.stored(e);
        match &e.kind {
            E::Local(..) => _ = self.fresh.insert(place(e)),
            E::Call { callee, .. } if !matches!(callee, Callee::Intrinsic(_)) => {
                self.fresh.insert(place(e));
            }
            E::WrapSome(x) => self.kept(x),
            E::Block(b) => b.value.iter().for_each(|x| self.kept(x)),
            E::If { then, els, .. } => {
                self.kept(then);
                self.kept(els);
            }
            _ => {}
        }
    }

    /// The arguments of a call of `f`. One that makes a promise or a generator may copy a list for
    /// another thread, C is given its elements, and what a method does with its own list is asked here.
    pub(super) fn arguments(&mut self, f: &Def, args: &[Expr]) {
        let method = match f {
            Def::Fn(f) if !f.is_async && !f.is_generator => usize::from(f.self_ty.is_some()),
            _ => args.len(),
        };
        let (own, given) = args.split_at(method.min(args.len()));
        own.iter().for_each(|x| self.stored(x));
        given.iter().for_each(|x| self.kept(x));
    }

    /// `value` goes to `to`.
    pub(super) fn assigned(&mut self, to: &Expr, value: &Expr) {
        self.kept(value);
        // (A constructor gives a new object's field its first value.)
        let new = |x: &Expr| self.ctor && matches!(x.kind, E::Local(LocalId(0), _));
        if matches!(&to.kind, E::Field { base, .. } if new(base)) {
            self.fresh.insert(place(to));
        }
    }
}
