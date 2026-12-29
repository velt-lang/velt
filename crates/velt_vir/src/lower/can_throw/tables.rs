//! What the solver reads of the program's tables and of a closure's other entries, and what it leaves
//! unread.

use velt_sema::hir::{self, Def, DefId, TyKind};

use super::solve::{quiet_call, slot_class, Node, Solver};

impl Solver<'_, '_> {
    /// The rest entry closure `d`'s environment holds (`hir::FnWrapped`), which is called as a
    /// value of its own type, `(...args: unknown[]) => R`, though the program makes none.
    pub(super) fn rest_entry(&mut self, d: DefId) {
        use hir::FnWrapped as W;
        let Some(W::Hidden(e) | W::HiddenLocal(_, e) | W::HiddenFn(_, _, e)) =
            self.p.fn_wrappers.get(&d)
        else {
            return;
        };
        // Each function type with its own error type: the entry throws as the closure does.
        let (Some(throws), Def::Fn(f)) = (self.p.types.one_error, self.p.def(*e)) else {
            return;
        };
        let t = self.types.intern(TyKind::FnPtr {
            params: (f.params.iter().skip(f.captures.len()))
                .map(|p| p.ty)
                .collect(),
            ret: f.ret,
            throws,
            rest: true,
        });
        self.made.push((t, *e, None));
        self.out.closures.entry(*e).or_insert(t);
    }

    /// The methods of a class's table (`d`) and those they override. With one error type for all a
    /// slot may have async functions and others that throw: it has an answer of its own, under the
    /// class that has it first ([`slot_class`]).
    pub(super) fn table(&mut self, d: DefId, a: &hir::AdtDef) {
        if self.p.types.one_error.is_some() {
            for (s, &m) in a.vtable.iter().enumerate() {
                // (Then all that its slot may hold are.)
                if self.is_calm(m) {
                    continue;
                }
                self.fixed.insert(m);
                self.tabled.insert(m);
                if !quiet_call(self.p, m) {
                    let s = s as u32;
                    self.same(Node::Slot(slot_class(self.p, d, s), s), Node::Fn(m));
                }
            }
            return;
        }
        let base = match a.base.map(|b| self.p.types.kind(b)) {
            Some(TyKind::Adt(b, _)) => match self.p.def(*b) {
                Def::Adt(b) => b.vtable.as_slice(),
                _ => &[],
            },
            _ => &[],
        };
        for (s, &m) in a.vtable.iter().enumerate() {
            self.fixed.insert(m);
            if let Some(&b) = base.get(s).filter(|&&b| b != m) {
                self.same(Node::Fn(b), Node::Fn(m));
            }
        }
    }

    /// Does `d` throw nothing, nor say anything of others ([`super::calm`])?
    pub(super) fn is_calm(&self, d: DefId) -> bool {
        self.calm.get(d.0 as usize) == Some(&true)
    }
}
