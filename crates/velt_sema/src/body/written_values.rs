//! The values whose type the program wrote, for the errors no other round of the check takes away
//! (`crate::settled_errors`): a round may infer another type for a value, never for one of these.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::DefInfo;
use crate::hir::{self, AdtKind, Callee, DefId, ExprKind as H, LitValue, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is the type of `e` the one written where it was declared, the same in every round
    /// (`crate::closed_types`)? At most a type guard gives it another (`body/asked_guards.rs`).
    pub(crate) fn of_written_type(&mut self, e: &hir::Expr) -> bool {
        let mut at = vec![];
        self.written_at(e, &mut at) && at.into_iter().all(|at| self.cx.is_closed_at(at))
    }

    /// Is the type of `e` the one written where it was declared: the result type of a function
    /// that isn't generic, a variable's or a parameter's, a field's of such a value? Then `at` gets
    /// where those are that it follows from.
    fn written_at(&self, e: &hir::Expr, at: &mut Vec<Span>) -> bool {
        let mut found = |t: Option<Span>| {
            at.extend(t);
            t.is_some()
        };
        match &e.kind {
            H::Await(p) => self.written_at(p, at),
            H::Call {
                callee: Callee::Def(d, args),
                ..
            } => match self.cx.info.get(d.0 as usize) {
                Some(DefInfo::Fn(f)) if args.is_empty() && f.generics.names.is_empty() => {
                    found(f.ret_span)
                }
                _ => false,
            },
            H::Call {
                callee:
                    Callee::Dyn {
                        slot,
                        method_type_args,
                    },
                args,
            } => {
                let Some(r) = args.first().filter(|_| method_type_args.is_empty()) else {
                    return false;
                };
                let method = match self.cx.ty.kind(r.ty) {
                    TyKind::Dyn(d, a) if a.is_empty() => self.cx.iface(*d),
                    _ => None,
                };
                let method = method.and_then(|i| i.methods.get(*slot as usize));
                found(method.and_then(|m| self.cx.written_range(m.span))) && self.written_at(r, at)
            }
            H::Local(l, _) => {
                let local = &self.f.locals[l.0 as usize];
                if local.ty != e.ty {
                    return false;
                }
                if let Some(of) = self.f.written_consts.get(l) {
                    at.extend(of);
                    return true;
                }
                found(self.cx.written_range(local.span))
            }
            H::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(DefInfo::Global(g)) if g.ty == e.ty => match (g.src.ann, &g.init) {
                    (Some(t), _) => found(Some(t.span)),
                    (None, Some(i)) => !g.mutable && i.ty == g.ty && self.written_at(i, at),
                    (None, None) => false,
                },
                _ => false,
            },
            H::Field { base, index, .. } => {
                let TyKind::Adt(d, args) = self.cx.ty.kind(base.ty) else {
                    return false;
                };
                let field = self.cx.adt(*d).and_then(|a| a.fields.get(*index as usize));
                let field = field.filter(|f| args.is_empty() && f.ty == e.ty);
                found(field.and_then(|f| self.cx.written_range(f.span)))
                    && self.written_at(base, at)
            }
            _ => false,
        }
    }

    /// Notes the `const` `name` just declared by the last of `out`, whose own type isn't written, where
    /// its value's is.
    pub(crate) fn note_written_const(&mut self, name: &str, out: &[hir::Stmt]) {
        let Some(hir::StmtKind::Let {
            local,
            init: Some(init),
            ..
        }) = out.last().map(|s| &s.kind)
        else {
            return;
        };
        let (l, mut at) = (*local, vec![]);
        if self.declared_local(name) == Some(l)
            && self.f.locals[l.0 as usize].ty == init.ty
            && self.written_at(init, &mut at)
        {
            self.f.written_consts.insert(l, at);
        }
    }

    /// `d`, about to be reported, says that `found` doesn't convert to `expected`: does it say so in
    /// every round?
    pub(crate) fn settle_mismatch(&mut self, expected: TyId, found: &hir::Expr, d: &Diagnostic) {
        if self.cx.settled_mismatch(expected, found.ty) {
            self.cx.settle(d);
        } else if self.cx.lacks_a_test(expected, found.ty) && self.of_written_type(found)
            || self.is_other_literal(expected, found)
        {
            self.cx.settle_written(d, None);
        }
    }

    /// Is `found` a literal that isn't one of those `expected`, all literals, has? Or a string or a
    /// number that the program wrote as one?
    fn is_other_literal(&mut self, expected: TyId, found: &hir::Expr) -> bool {
        let Some(all) = self.cx.literals_of(expected) else {
            return false;
        };
        if let Some(v) = self.cx.lit_value(found.ty) {
            return !all.contains(&v);
        }
        match &found.kind {
            H::Lit(hir::Lit::Str(s)) => {
                !(all.iter()).any(|v| matches!(v, LitValue::Str(t) if t == s))
            }
            _ => self.cx.is_plain(found.ty) && self.of_written_type(found),
        }
    }

    /// The errors since `before` that say which fields the object literal `props` at `span` has too
    /// many or too few for `def`, the type expected where it is: the same in every round, for a type
    /// that the program gave a name.
    pub(crate) fn settle_literal(
        &mut self,
        def: DefId,
        props: &[ast::ObjectProp],
        span: Span,
        before: usize,
    ) {
        let t = self.cx.ty.intern(TyKind::Adt(def, vec![]));
        let named = self.cx.adt(def).is_some_and(|a| {
            a.generics.names.is_empty() && (a.kind != AdtKind::Anon || self.cx.is_closed_alias(t))
        });
        if !named || self.picked_member {
            return;
        }
        let key = |at: Span| {
            props.iter().any(|p| match p {
                ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => k.span == at,
                _ => false,
            })
        };
        let own: Vec<Diagnostic> = (self.cx.diags.iter().skip(before))
            .filter(|d| {
                (d.labels.first()).is_some_and(|l| match l.span == span {
                    true => d.message.starts_with("missing field `"),
                    false => d.message.starts_with("no field `") && key(l.span),
                })
            })
            .cloned()
            .collect();
        for d in own {
            self.cx.settle_fields(&d, t);
        }
    }
}
