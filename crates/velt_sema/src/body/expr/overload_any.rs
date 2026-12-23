//! Calls of an overloaded function with an `any` argument (#5817). `tsc` takes the first signature for
//! one, as an `any` fits every type, but that says only what type the call has: at run time there is
//! the implementation alone. A signature's function would hold the value to its own parameter's type,
//! so where another signature takes the call too, the implementation is called with the value as it is,
//! and what it returns is the call's: of the signatures' result type when they all have the same, else
//! an `any`.
//!
//! TypeScript has a type for such an `any`, the first signature's result, and with it for the
//! parameters of a callback passed to its methods (`f(x).then((v) => …)`). They need no types here
//! either: `OverloadAny::values`.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId};

/// What the calls keep (module docs).
#[derive(Default)]
pub(crate) struct OverloadAny {
    /// Where an `any` was converted to a type.
    pub unboxed: Vec<Span>,
    /// The overloaded method whose next call is of its implementation.
    whole_call: Option<String>,
    /// The `any`s that are the result of a call of an overload set, or come from one: the
    /// expressions, and the names of the variables and parameters that hold them.
    pub values: FxHashSet<Span>,
    /// The arguments being checked are of a call of a method of one of `values`.
    pub callbacks: bool,
}

/// An overload set called with `args`.
pub(super) struct Set<'a> {
    pub name: &'a str,
    /// How many signatures it has.
    pub sigs: usize,
    pub args: &'a [ast::Expr],
    /// The call has type arguments.
    pub typed: bool,
}

impl FnCx<'_, '_> {
    /// The call of the first signature that accepts it, or of the implementation (module docs);
    /// `call`: of signature `Some(k)`, or of the implementation.
    pub(super) fn set_call(
        &mut self,
        set: Set<'_>,
        span: Span,
        mut call: impl FnMut(&mut Self, Option<usize>) -> hir::Expr,
    ) -> hir::Expr {
        let mut held = vec![None; set.sigs];
        let picked = self.pick_signature(set.name, set.sigs, |s, k| {
            let before = s.overload_any.unboxed.len();
            let h = call(s, Some(k));
            held[k] = s.any_held(&h, set.args, before).then_some(h.ty);
            s.overload_any.unboxed.truncate(before);
            h
        });
        let k = match picked {
            Ok(k) => k,
            Err(misfits) => return self.no_overload(set.name, misfits, set.args, span),
        };
        // Type arguments say which signature is meant.
        let first = held[k].filter(|_| !set.typed);
        if let Some(to) = first.and_then(|t| self.shared_result(&set, k, t, &mut call)) {
            let mut whole = |s: &mut Self| {
                s.overload_any.whole_call = Some(set.name.to_string());
                let h = call(s, None);
                s.overload_any.whole_call = None;
                match s.cx.dynamic(to) {
                    _ if s.cx.ty.has_error(h.ty) => h,
                    Some(_) => {
                        s.overload_any.values.insert(span);
                        s.coerce(h, to)
                    }
                    None => s.signature_conversion(h, to, None),
                }
            };
            if self.pick_signature(set.name, 1, |s, _| whole(s)).is_ok() {
                return whole(self);
            }
        }
        call(self, Some(k))
    }

    /// The type of a call that signatures from `k` on accept, whose first one's result is a `first`:
    /// that when the others' is the same, else `any`. `None` when no other signature accepts it.
    fn shared_result(
        &mut self,
        set: &Set<'_>,
        k: usize,
        first: TyId,
        call: &mut impl FnMut(&mut Self, Option<usize>) -> hir::Expr,
    ) -> Option<TyId> {
        let mut results = vec![];
        for j in k + 1..set.sigs {
            let mut ty = first;
            let fits = self.pick_signature(set.name, 1, |s, _| {
                let h = call(s, Some(j));
                ty = h.ty;
                h
            });
            if fits.is_ok() {
                results.push(ty);
            }
        }
        match results.iter().all(|&t| t == first) {
            _ if results.is_empty() => None,
            true => Some(first),
            false => self.any_ty(),
        }
    }

    /// Is a call of the method `name` being checked one of its implementation: in a signature's body,
    /// or the one [`Self::set_call`] makes?
    pub(super) fn calls_whole(&mut self, name: &str) -> bool {
        if self.overload_any.whole_call.as_deref() == Some(name) {
            self.overload_any.whole_call = None;
            return true;
        }
        self.in_signature_of(name)
    }

    /// Does signature call `h` hold one of `args`, an `any`, to a type: converted to the
    /// parameter's (among the conversions from `before` on), or as the type argument of a type
    /// parameter with a constraint, which an `any` always meets?
    fn any_held(&self, h: &hir::Expr, args: &[ast::Expr], before: usize) -> bool {
        let is_arg = |span: Span| args.iter().any(|a| a.span == span);
        if self.overload_any.unboxed[before..]
            .iter()
            .any(|&s| is_arg(s))
        {
            return true;
        }
        let H::Call {
            callee: Callee::Def(d, _),
            args: passed,
        } = &h.kind
        else {
            return false;
        };
        let f = self.cx.try_fn(*d);
        f.is_some_and(|f| f.generics.constraints.iter().any(Option::is_some))
            && (passed.iter()).any(|a| is_arg(a.span) && self.cx.dynamic(a.ty).is_some())
    }

    /// Is the `any` `recv`, whose method the call at `span` calls, one of `OverloadAny::values`? What
    /// the call gives is one too then.
    pub(super) fn is_overload_any(&mut self, recv: &hir::Expr, span: Span) -> bool {
        if self.overload_any.values.is_empty() {
            return false;
        }
        let mut at = recv;
        let found = loop {
            if self.overload_any.values.contains(&at.span) {
                break true;
            }
            at = match &at.kind {
                H::Local(l, _) => {
                    let declared = self.f.locals[l.0 as usize].span;
                    break self.overload_any.values.contains(&declared);
                }
                H::Await(x) | H::Downcast(x) => x,
                H::Block(hir::Block { value: Some(v), .. }) => v,
                H::Call {
                    callee:
                        Callee::Intrinsic(
                            Intrinsic::Share
                            | Intrinsic::AnyTo
                            | Intrinsic::AnyGet
                            | Intrinsic::AnyIndex
                            | Intrinsic::AnyCall,
                        ),
                    args,
                } if !args.is_empty() => &args[0],
                _ => break false,
            };
        };
        if found {
            self.overload_any.values.insert(span);
        }
        found
    }

    /// `const name = e`: a variable without a written type that holds one of `OverloadAny::values`
    /// (or a part of one) is one.
    pub(super) fn note_overload_any(&mut self, v: &ast::VarDecl, name: &ast::Ident) {
        if self.overload_any.values.is_empty() || v.ty.is_some() {
            return;
        }
        use ast::ExprKind as A;
        let mut at = v.init.as_ref();
        while let Some(e) = at {
            let known = match &e.kind {
                A::Ident(id) => {
                    (self.peek_local(&id.name)).map(|(f, l)| f.locals[l.0 as usize].span)
                }
                _ => Some(e.span),
            };
            if known.is_some_and(|s| self.overload_any.values.contains(&s)) {
                self.overload_any.values.insert(name.span);
                return;
            }
            at = match &e.kind {
                A::Await(x) | A::Paren(x) | A::NonNull(x) => Some(x),
                A::Member { object, .. } | A::Index { object, .. } => Some(object),
                _ => None,
            };
        }
    }
}
