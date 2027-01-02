//! Pattern bindings in the flow graph: a bound local holds a value of unknown origin, and, when
//! the matched value is a local's, what that local holds.

use crate::hir::{Expr, ExprKind as E, Pat, PatKind};

use super::super::containers::is_element;
use super::{Node, Read, To, Walk};

impl Walk<'_, '_> {
    /// Destructuring a getter binds the result of a getter call to
    /// one local. The call has already selected the part being bound.
    pub(super) fn bound_getter(&mut self, pat: &Pat, init: &Expr) {
        let PatKind::Binding(l, _) = pat.kind else {
            return;
        };
        let E::Call {
            callee: crate::hir::Callee::Dyn { slot, .. },
            args,
        } = &init.kind
        else {
            return;
        };
        if let Some(recv) = args.first() {
            let n = self.local(l, pat.ty);
            self.read_getter(recv.ty, *slot, init.ty, To::Node(n, None));
        }
    }

    pub(super) fn bind(&mut self, p: &Pat) {
        self.bind_from(p, None, None);
    }

    /// [`Self::bind`], where the matched value is node `from`'s: a part of it is bound, so its
    /// values flow into the bindings too (`match j { Some(v) => … }` binds what `j` holds).
    /// `exact`: the node of just what is bound, where the graph has one.
    pub(super) fn bind_from(&mut self, p: &Pat, from: Option<usize>, exact: Option<usize>) {
        match &p.kind {
            PatKind::Binding(l, _) => {
                let n = self.local(*l, p.ty);
                self.g.unknown[n] = true;
                self.g.fn_fields.other_values.insert(n);
                if exact.is_none() {
                    self.g.fn_fields.loosen(n);
                }
                if let Some(m) = from {
                    self.g.srcs[n].push((m, None));
                }
                match exact {
                    Some(m) if from != exact => self.g.srcs[n].push((m, None)),
                    Some(_) => {}
                    None if !self.std
                        && self.g.consts.is_empty()
                        && is_element(self.cx, self.g.tys[n]) =>
                    {
                        self.read(n, Read::Local(self.d, *l))
                    }
                    None => self.g.opaque[n] = true,
                }
            }
            PatKind::Variant { args, .. } | PatKind::Or(args) => {
                args.iter().for_each(|a| self.bind_from(a, from, exact))
            }
            PatKind::Tuple(args) => args.iter().for_each(|a| self.bind_from(a, from, None)),
            PatKind::Adt { fields } => {
                for (i, a) in fields {
                    let holder = match self.cx.ty.kind(p.ty) {
                        crate::hir::TyKind::Adt(d, _) => Some(*d),
                        _ => None,
                    };
                    let exact = holder.and_then(|d| self.dyn_field(d, *i));
                    let bound = self.binds(a);
                    self.bind_from(a, from, exact);
                    if let (Some(d), Some((l, was_loose))) = (holder, bound) {
                        self.bound_fn(l, was_loose, d, *i);
                    }
                }
            }
            PatKind::Array { elems, rest } => {
                elems.iter().for_each(|a| self.bind_from(a, from, None));
                if let Some(l) = rest {
                    let n = self.local(*l, p.ty);
                    self.g.unknown[n] = true;
                    self.g.fn_fields.binds_part(n);
                    self.g.opaque[n] = true;
                }
            }
            PatKind::Some(a) => self.bind_from(a, from, exact),
            PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
        }
    }

    /// The node of the value a `match` matches, whose values its bindings take: a local's own,
    /// else one of its own (`j ?? null` and `pick(j)` bind what `j` holds, #2893). Used there,
    /// as any matched value: nowhere the graph follows past the bindings.
    pub(super) fn matched(&mut self, scrutinee: &Expr) -> usize {
        match &scrutinee.kind {
            E::Local(l, _) => {
                self.value(scrutinee, To::Drop);
                self.local(*l, scrutinee.ty)
            }
            _ => {
                let k = self.g.scrutinees;
                self.g.scrutinees += 1;
                let n = self.g.node(Node::Scrut(k), scrutinee.ty);
                self.value(scrutinee, To::Node(n, None));
                // Used here, as before: nowhere the graph follows past the bindings.
                self.connect(n, To::Drop);
                n
            }
        }
    }
}
