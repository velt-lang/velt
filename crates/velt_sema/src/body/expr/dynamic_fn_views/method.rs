//! A method of an object literal that uses `this`, replaced through an `any` (#7925):
//!
//! ```ts
//! const lit: any = { n: 1, add(k: number): number { return this.n + k; } };
//! lit.add = (k: number) => k + 100;
//! ```
//!
//! The literal's field holds a function that takes the object first (`literal_this.rs`), and a call
//! through the object's type or an `any` passes it. So what is written becomes one: `(self, k) => f(k)`,
//! with `self` as the `this` of a function that takes one (`this_fn_call.rs`). A function of the
//! field's own type is no exception: it was no method where it was read.
//!
//! The write is lowering's (velt_vir `any_set.rs`), which looks for the conversion of the field's type
//! among `hir::Program::any_fn_views`, by its name (`hir::METHOD_VIEW`): the same type may be another
//! function's, whose first argument is one.

use rustc_hash::FxHashMap;
use velt_common::Span;
use velt_syntax::ast;

use crate::body::expr::literal_receiver::CALL;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, TyId, TyKind};

/// The name of the function held in such a closure.
pub(in crate::body::expr) const HELD: &str = "the value converted to a method";

/// Is `callee` the function held in such a closure?
pub(in crate::body::expr) fn is_call(callee: &ast::Expr) -> bool {
    matches!(&callee.kind, ast::ExprKind::Ident(id) if id.name == HELD)
}

/// By interface: how many type parameters a literal's type has, the interface's arguments in them, and
/// the types of its methods ([`Ctx::written_literals`]).
pub(in crate::body::expr) type WrittenLiterals =
    FxHashMap<DefId, Vec<(usize, Vec<TyId>, Vec<TyId>)>>;

impl FnCx<'_, '_> {
    /// The function held as `any` in `h` as a method of type `exp`, whose first of `n` parameters is the
    /// object. `None` where an argument or the result has no conversion through `any`.
    pub(in crate::body::expr) fn dynamic_as_method(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        n: usize,
    ) -> Option<hir::Expr> {
        let rest = matches!(self.cx.ty.kind(exp), TyKind::FnPtr { rest: true, .. });
        if n == 0 || rest && n == 1 {
            return None;
        }
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        let span = h.span;
        self.dyn_fn.method = true;
        let v = self.forwarding(h, exp, (n, rest), |s, arrow, exp| {
            let outer = std::mem::replace(&mut s.dyn_fn.forwarding, true);
            let c = s.closure(arrow, Some(exp), true);
            s.dyn_fn.forwarding = outer;
            c
        });
        if let Some(d) = crate::body::expr::dynamic_fn_throws::closure_def(&v) {
            self.cx.dynamic_fn_closures.insert(d);
        }
        if !mark.own_failed(self.cx) {
            self.report_dynamic_throws(exp, span);
            return Some(v);
        }
        self.cx.diags.truncate(diags);
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        None
    }

    /// `f(self, …args)` in such a closure: `f` called with the rest, and `self` as its `this` in a
    /// program with functions that take one.
    pub(in crate::body::expr) fn call_as_method(
        &mut self,
        f: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        let Some((this, args)) = args.split_first() else {
            unreachable!("ICE: a method called without its object");
        };
        if self.calls_pass_this() {
            return self.call_on_function(f, this, HELD, args, span);
        }
        self.call(f, &[], args, false, None, span)
    }
}

impl Ctx<'_> {
    /// The object literals with a method using `this` that a write names (`writes`), by the interface
    /// they are held as: one with such a method always is.
    pub(in crate::body::expr) fn written_literals(
        &self,
        writes: impl Fn(&str) -> bool,
    ) -> WrittenLiterals {
        let mut out = WrittenLiterals::default();
        for i in &self.impls {
            let TyKind::Adt(d, own) = self.ty.kind(i.ty) else {
                continue;
            };
            let Some(a) = self.adt(*d).filter(|_| self.literal_structs.contains(d)) else {
                continue;
            };
            // A function in the field of a method's name that takes the object first, as the interface
            // it is held as (`any.rs` `literal_accessors`).
            let method = |name: &str| {
                let named = |m: &&crate::defs::IfaceMethod| m.name == name && !m.is_getter;
                let field = a.fields.iter().find(|f| f.name == name);
                let first = field.and_then(|f| match self.ty.kind(f.ty) {
                    TyKind::FnPtr { params, .. } => params.first(),
                    _ => None,
                });
                first
                    .is_some_and(|t| matches!(self.ty.kind(*t), TyKind::Dyn(d, _) if *d == i.iface))
                    && (self.iface(i.iface)).is_some_and(|f| f.methods.iter().any(|m| named(&m)))
            };
            let fields = a.fields.iter().filter(|f| {
                let name = f.name.strip_prefix(CALL).unwrap_or(&f.name);
                writes(name) && method(name)
            });
            let methods: Vec<TyId> = fields.map(|f| f.ty).collect();
            if !methods.is_empty() {
                let of = (own.len(), i.iface_args.clone(), methods);
                out.entry(i.iface).or_default().push(of);
            }
        }
        out
    }

    /// The types of those methods in the literals held as interface `iface` at `args`, to `out`: the
    /// field's, and that of the one for any `this` (`literal_receiver.rs`).
    pub(in crate::body::expr) fn written_methods(
        &mut self,
        (iface, args): (DefId, &[TyId]),
        literals: &WrittenLiterals,
        out: &mut Vec<TyId>,
    ) {
        for (own, of, methods) in literals.get(&iface).into_iter().flatten() {
            // In a generic function: the interface's arguments say which instance it is.
            let mut slots = vec![None; *own];
            for (pattern, arg) in of.iter().zip(args) {
                self.match_ty(*pattern, *arg, &mut slots);
            }
            if let Some(own) = slots.into_iter().collect::<Option<Vec<TyId>>>() {
                out.extend(methods.iter().map(|t| self.subst(*t, &own)));
            }
        }
    }

    /// Notes the type `t` of a method that a write through `any` may replace.
    pub(in crate::body::expr) fn note_method_view(&mut self, t: TyId) {
        if matches!(self.ty.kind(t), TyKind::FnPtr { .. }) && !self.has_type_params(t) {
            self.fn_views.methods.entry(t).or_insert(None);
        }
    }
}
