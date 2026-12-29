//! The values whose type the program wrote, for the errors no other round of the check takes away
//! (`crate::settled_errors`): a round may infer another type for a value, never for one of these.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::DefInfo;
use crate::hir::{self, AdtKind, Callee, DefId, ExprKind as H, LitValue, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is the type of `e` the one written where it was declared: the result type of a function
    /// that isn't generic, a variable's or a parameter's, a field's of such a value? At most a type
    /// guard gives it another (`body/asked_guards.rs`).
    pub(crate) fn of_written_type(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            H::Await(p) => self.of_written_type(p),
            H::Call {
                callee: Callee::Def(d, args),
                ..
            } => {
                args.is_empty()
                    && matches!(self.cx.info.get(d.0 as usize), Some(DefInfo::Fn(f))
                        if f.ret_span.is_some() && f.generics.names.is_empty())
            }
            H::Call {
                callee: Callee::Dyn {
                    method_type_args, ..
                },
                args,
            } => {
                let of_plain = |r: &hir::Expr| matches!(self.cx.ty.kind(r.ty), TyKind::Dyn(_, a) if a.is_empty());
                method_type_args.is_empty()
                    && (args.first()).is_some_and(|r| of_plain(r) && self.of_written_type(r))
            }
            H::Local(l, _) => {
                let local = &self.f.locals[l.0 as usize];
                local.ty == e.ty
                    && (self.cx.has_written_type(local.span) || self.f.written_consts.contains(l))
            }
            H::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(DefInfo::Global(g)) if g.ty == e.ty => {
                    g.src.ann.is_some()
                        || !g.mutable
                            && (g.init.as_ref())
                                .is_some_and(|i| i.ty == g.ty && self.of_written_type(i))
                }
                _ => false,
            },
            H::Field { base, index, .. } => {
                let TyKind::Adt(d, args) = self.cx.ty.kind(base.ty) else {
                    return false;
                };
                let field = |i: u32| self.cx.adt(*d)?.fields.get(i as usize);
                args.is_empty()
                    && field(*index)
                        .is_some_and(|f| f.ty == e.ty && self.cx.has_written_type(f.span))
                    && self.of_written_type(base)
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
        let l = *local;
        if self.declared_local(name) == Some(l)
            && self.f.locals[l.0 as usize].ty == init.ty
            && self.of_written_type(init)
        {
            self.f.written_consts.insert(l);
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
            a.generics.names.is_empty()
                && (a.kind != AdtKind::Anon || self.cx.alias_names.contains_key(&t))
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
