//! Calls of an overloaded function with an `any` argument (#5817). `tsc` takes the first signature for
//! one, as an `any` fits every type, but that says only what type the call has: at run time there is
//! the implementation alone. A signature's function would hold the value to its own parameter's type,
//! so where another signature takes the call too, the implementation is called with the value as it is,
//! and what it returns is the call's: of the signatures' result type when they all have the same, else
//! an `any` that remembers the first signature's (`any_fallback`): a use that takes no `any`
//! converts the value to that.
//!
//! TypeScript has a type for such an `any`, the first signature's result, and with it for the
//! parameters of a callback passed to its methods (`f(x).then((v) => …)`). They need no types here
//! either: `OverloadAny::values`.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;

use super::overload_call::Misfits;
use super::trial_memo::NamedLocal;
use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId, TyKind};

/// What a call of an overload set depends on: where it is, what it is called on, its expected type,
/// and what its arguments name.
type CallKey = (Span, Option<TyId>, Option<TyId>, Vec<NamedLocal>);

/// What the calls keep (module docs).
#[derive(Default)]
pub(crate) struct OverloadAny {
    /// The signature each call takes, and the type its implementation's result has when that is
    /// called. A call that is an argument of others is checked in each of their tries: choosing
    /// again there, by more tries, would multiply the work at each level.
    chosen: FxHashMap<CallKey, (usize, Option<TyId>)>,
    /// Where an `any` was converted to a type.
    pub unboxed: Vec<Span>,
    /// The overloaded method whose next call is of its implementation.
    whole_call: Option<String>,
    /// The `any`s that are the result of a call of an overload set, or come from one: the
    /// expressions, and the names of the variables and parameters that hold them.
    pub values: FxHashSet<Span>,
    /// What the fields of a variable's object literal hold of them: the first signature's result, by
    /// the variable's place and the field's name. (The literal's type has an `any` there, shared
    /// with other literals of its shape.)
    fields: FxHashMap<(Span, String), TyId>,
    /// The types of `values` that are fields of an object literal.
    field_values: FxHashMap<Span, TyId>,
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
    /// The type of what the method is called on.
    pub recv: Option<TyId>,
    pub exp: Option<TyId>,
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
        let named = set.args.iter().flat_map(|a| self.named_local_types(a));
        let key = (span, set.recv, set.exp, named.collect());
        let known = self.overload_any.chosen.get(&key).copied();
        let (k, whole) = match known {
            Some(choice) => choice,
            None => match self.choose(&set, span, &mut call) {
                Ok(choice) => {
                    self.overload_any.chosen.insert(key, choice);
                    choice
                }
                Err(misfits) => return self.no_overload(set.name, misfits, set.args, span),
            },
        };
        match whole {
            Some(to) => self.implementation_call(set.name, to, span, &mut call),
            None => call(self, Some(k)),
        }
    }

    /// The first signature that accepts the call, and the type of the implementation's result when
    /// that is called.
    fn choose(
        &mut self,
        set: &Set<'_>,
        span: Span,
        call: &mut impl FnMut(&mut Self, Option<usize>) -> hir::Expr,
    ) -> Result<(usize, Option<TyId>), Misfits> {
        let mut held = vec![None; set.sigs];
        let k = self.pick_signature(set.name, set.sigs, |s, k| {
            let before = s.overload_any.unboxed.len();
            let h = call(s, Some(k));
            held[k] = s.any_held(&h, set.args, before).then_some(h.ty);
            s.overload_any.unboxed.truncate(before);
            h
        })?;
        // Type arguments say which signature is meant.
        let first = held[k].filter(|_| !set.typed);
        let Some(to) = first.and_then(|t| self.shared_result(set, k, t, call)) else {
            return Ok((k, None));
        };
        // Another object type is expected (one with fewer fields), which the first signature's result,
        // made by the call, converts to by a copy: that call, as an `any` gives no such copy.
        if self.cx.dynamic(to).is_some() && self.copied_for(set.exp, first) {
            return Ok((k, None));
        }
        let whole = self.pick_signature(set.name, 1, |s, _| {
            s.implementation_call(set.name, to, span, call)
        });
        Ok((k, whole.is_ok().then_some(to)))
    }

    /// Is `exp` an object type other than `first`?
    fn copied_for(&self, exp: Option<TyId>, first: Option<TyId>) -> bool {
        let (Some(exp), Some(first)) = (exp, first) else {
            return false;
        };
        exp != first && self.cx.is_object_type(exp)
    }

    /// The call of the implementation of `name`, its result as a `to`.
    fn implementation_call(
        &mut self,
        name: &str,
        to: TyId,
        span: Span,
        call: &mut impl FnMut(&mut Self, Option<usize>) -> hir::Expr,
    ) -> hir::Expr {
        self.overload_any.whole_call = Some(name.to_string());
        let h = call(self, None);
        self.overload_any.whole_call = None;
        match self.cx.dynamic(to) {
            _ if self.cx.ty.has_error(h.ty) => h,
            Some(_) => {
                self.overload_any.values.insert(span);
                self.coerce(h, to)
            }
            None => self.signature_conversion(h, to, None),
        }
    }

    /// The type of a call that signatures from `k` on accept, whose first one's result is a `first`:
    /// that when the others' is the same, else an `any` that remembers it. `None` when no other signature accepts it.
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
            false => self.any_ty().map(|any| self.any_or_first(any, first)),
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
        let is_arg = |span: Span| args.iter().any(|a| is_value_of(a, span));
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

    /// Notes that `h`, written at `at`, is a field of an object literal.
    pub(super) fn note_overload_field(&mut self, h: &hir::Expr, at: Span) {
        if let Some(t) = self.overload_first(h) {
            self.overload_any.field_values.insert(at, t);
        }
    }

    /// The value at `span` is one of [`OverloadAny::values`].
    pub(super) fn note_overload_value(&mut self, span: Span) {
        self.overload_any.values.insert(span);
    }

    /// Does a value stored in a variable of type `t` narrow it: is that a union, or nullable?
    pub(super) fn narrows_when_stored(&mut self, t: TyId) -> bool {
        self.cx.dynamic(t).is_none()
            && (self.cx.ty.opt_payload(t).is_some() || self.cx.union_members(t).is_some())
    }

    /// The first signature's result, when `h` is the `any` an overloaded function's call gave: its
    /// type says so, or it is read from a field of an object literal's variable.
    pub(super) fn overload_first(&self, h: &hir::Expr) -> Option<TyId> {
        let known = self.cx.ty.overload_first(h.ty);
        known.or_else(|| {
            let H::Field { base, index, .. } = &h.kind else {
                return None;
            };
            let (H::Local(l, _), TyKind::Adt(d, _)) = (&base.kind, self.cx.ty.kind(base.ty)) else {
                return None;
            };
            let name = &self.cx.adt(*d)?.fields.get(*index as usize)?.name;
            let declared = self.f.locals[l.0 as usize].span;
            self.overload_any
                .fields
                .get(&(declared, name.clone()))
                .copied()
        })
    }

    /// `v`, stored in a place of type `to`: the result of an overloaded function's call as the first
    /// signature's result, where TypeScript narrows the place to that.
    pub(super) fn stored_overload(&mut self, v: hir::Expr, to: TyId) -> hir::Expr {
        let Some(first) = self.overload_first(&v) else {
            return v;
        };
        match self.narrows_when_stored(to) {
            true => self.coerce(v, first),
            false => v,
        }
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
        if let Some(A::Object(props)) = v.init.as_ref().map(|e| &e.kind) {
            for (field, value) in self.props(props) {
                let at = value.map_or(field.span, |e| e.span);
                if let Some(&t) = self.overload_any.field_values.get(&at) {
                    let key = (name.span, field.name.clone());
                    self.overload_any.fields.insert(key, t);
                }
            }
        }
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

/// Is `span` that of `e`, or of the value in it that a cast (`x as any`) or parentheses only type?
fn is_value_of(e: &ast::Expr, span: Span) -> bool {
    use ast::ExprKind as A;
    e.span == span
        || match &e.kind {
            A::Cast { expr: x, .. } | A::Paren(x) | A::NonNull(x) => is_value_of(x, span),
            _ => false,
        }
}
