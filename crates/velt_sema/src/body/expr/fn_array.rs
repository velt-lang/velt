//! The element type of an array literal of containers of functions (`[[f], [g]]`, `[{ f },
//! { f: g }]`): the elements' types joined place by place ([`FnCx::join_promises`]), so a
//! function that throws in one element and one that doesn't in another give a function type
//! throwing what they throw, as TS has no error types to tell them apart (#4907).

use velt_syntax::ast;

use crate::anon::ShapeField;
use crate::body::narrow::nothing_word;
use crate::body::recheck::Mark;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, DefId, ExprKind as H, TyId, TyKind};

/// The first type parameter number [`FnCx::open_fn_errors`] gives an object type's opened fields
/// while it builds the object type (above any a program's types use); each is replaced by the
/// opened field's type.
const OPENED_FIELD: u32 = 1 << 24;

impl FnCx<'_, '_> {
    /// Is `t` a container of functions (not a function itself): an array, tuple, generic
    /// type's argument or anonymous object type's field holding one (`null` and `undefined`
    /// allowed)?
    pub(super) fn fn_container(&self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        !matches!(self.cx.ty.kind(core), TyKind::FnPtr { .. }) && self.holds_fn(core, 0, &|_| true)
    }

    /// Does `t` hold a function type `f` with `test(f)` where [`Self::fn_container`] looks?
    fn holds_fn(&self, t: TyId, depth: u32, test: &dyn Fn(TyId) -> bool) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        if depth > 8 {
            return false;
        }
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { .. } => test(t),
            &TyKind::Array(x) => self.holds_fn(x, depth + 1, test),
            TyKind::Tuple(xs) => xs.iter().any(|&x| self.holds_fn(x, depth + 1, test)),
            TyKind::Adt(d, xs) => {
                xs.iter().any(|&x| self.holds_fn(x, depth + 1, test))
                    || (self.cx.adt(*d)).is_some_and(|a| {
                        a.kind == AdtKind::Anon
                            && a.fields
                                .iter()
                                .any(|f| self.holds_fn(f.ty, depth + 1, test))
                    })
            }
            _ => false,
        }
    }

    /// Does `t` hold a function type left open by [`Self::open_fn_errors`], an element's type
    /// that a hint gave and its value didn't fix?
    fn holds_open_fn(&self, t: TyId) -> bool {
        self.cx.ty.has_error(t) || self.holds_fn(t, 0, &|f| self.cx.ty.has_error(f))
    }

    /// `t` with each function in it (where [`Self::fn_container`] looks) allowed to throw
    /// anything, and a promise it returns to reject with anything: the type the elements after
    /// the first are checked against, so each says what it throws. A function whose result
    /// never arrives stays as it is (`never_fn_elem`).
    fn open_fn_errors(&mut self, t: TyId, depth: u32) -> TyId {
        if depth > 8 {
            return t;
        }
        if let Some(n) = self.cx.ty.nothing_of(t) {
            let core = self.cx.ty.core(t).unwrap_or(t);
            let open = self.open_fn_errors(core, depth + 1);
            return self.cx.ty.option_of(open, n);
        }
        let error = self.cx.ty.error;
        match self.cx.ty.kind(t).clone() {
            TyKind::FnPtr {
                params, ret, rest, ..
            } if !self.never_result_fn(t) => {
                let ret = match *self.cx.ty.kind(ret) {
                    TyKind::Promise(v, _) => self.cx.ty.promise_rejecting(v, error),
                    _ => ret,
                };
                self.cx.ty.intern(TyKind::FnPtr {
                    params,
                    ret,
                    throws: error,
                    rest,
                })
            }
            TyKind::Array(x) => {
                let x = self.open_fn_errors(x, depth + 1);
                self.cx.ty.array(x)
            }
            TyKind::Tuple(xs) => {
                let xs = (xs.iter())
                    .map(|&x| self.open_fn_errors(x, depth + 1))
                    .collect();
                self.cx.ty.intern(TyKind::Tuple(xs))
            }
            // An object type's field holding an opened function is a type argument of the
            // object type: an object literal checked against it takes that field's type from its
            // value (as a generic callee's `T` known only up to its error types), at any depth,
            // where a fixed field type would convert the value to the open function type.
            TyKind::Adt(d, xs) if self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Anon) => {
                let fields = self.cx.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
                let (mut shape, mut opened) = (vec![], vec![]);
                for f in &fields {
                    let ty = self.cx.subst(f.declared, &xs);
                    let open = self.open_fn_errors(ty, depth + 1);
                    let ty = match open == ty {
                        true => ty,
                        false => {
                            opened.push(open);
                            self.cx.ty.param(OPENED_FIELD + opened.len() as u32 - 1)
                        }
                    };
                    shape.push(ShapeField {
                        name: f.name.clone(),
                        ty,
                        readonly: f.readonly,
                        optional: f.optional,
                    });
                }
                let (d, params) = self.cx.anon_def_with(&shape, self.module);
                let args = (params.into_iter())
                    .map(|p| match *self.cx.ty.kind(p) {
                        TyKind::Param(i) if i >= OPENED_FIELD => {
                            opened[(i - OPENED_FIELD) as usize]
                        }
                        _ => p,
                    })
                    .collect();
                self.cx.ty.intern(TyKind::Adt(d, args))
            }
            TyKind::Adt(d, xs) => {
                let xs = (xs.iter())
                    .map(|&x| self.open_fn_errors(x, depth + 1))
                    .collect();
                self.cx.ty.intern(TyKind::Adt(d, xs))
            }
            _ => t,
        }
    }

    /// `t` with each function type in it (itself, or through arrays, tuples and object types) one
    /// that is given every parameter it may be called without: what the values beside one of `t`
    /// are checked against, which may have none to leave out (`[{ f: add }, { f: sub }]` with a
    /// default in `add` alone, #6766).
    pub(super) fn all_given(&mut self, t: TyId, depth: u32) -> TyId {
        if depth > 8 {
            return t;
        }
        match self.cx.ty.kind(t).clone() {
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => {
                let params = (params.iter())
                    .map(|&p| crate::body::defaults::without_undefined(self.cx, p).unwrap_or(p))
                    .collect();
                self.cx.ty.intern(TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest,
                })
            }
            TyKind::Array(x) => {
                let x = self.all_given(x, depth + 1);
                self.cx.ty.array(x)
            }
            TyKind::Tuple(xs) => {
                let xs = (xs.iter()).map(|&x| self.all_given(x, depth + 1)).collect();
                self.cx.ty.intern(TyKind::Tuple(xs))
            }
            TyKind::Adt(d, xs) if self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Anon) => {
                let fields = self.cx.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
                let mut shape = vec![];
                let mut same = true;
                for f in &fields {
                    let ty = self.cx.subst(f.declared, &xs);
                    let given = self.all_given(ty, depth + 1);
                    same &= given == ty;
                    shape.push(ShapeField {
                        name: f.name.clone(),
                        ty: given,
                        readonly: f.readonly,
                        optional: f.optional,
                    });
                }
                if same {
                    return t;
                }
                let (d, args) = self.cx.anon_def_with(&shape, self.module);
                self.cx.ty.intern(TyKind::Adt(d, args))
            }
            _ => t,
        }
    }

    /// Element type of an array literal whose first element, of type `first`, is a container
    /// of functions ([`Self::fn_container`]): the elements' types joined place by place, each
    /// checked as [`Self::fn_container_elem`] says. Checks the elements into `out`, converted to
    /// the joined type; `first` when one doesn't join, which `coerce` then reports.
    pub(super) fn common_fn_container(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        let given = self.all_given(first, 0);
        let open = self.open_fn_errors(given, 0);
        let mut elem = first;
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                if nothing_word(e).is_some() {
                    continue;
                }
                out[i] = Some(self.fn_container_elem(e, (first, open), elem));
            }
            let t = out[i].as_ref().map_or(first, |h| h.ty);
            match self.join_promises(elem, t) {
                Some(j) => elem = j,
                None => return first,
            }
        }
        // Each element converted where its functions are: a function value converted as a whole
        // array or object is wrapped, and a call through the wrapper throws what any value of
        // its function type may (the sites of that shape), not what the element's function does.
        for h in out.iter_mut() {
            if let Some(x) = h.take() {
                *h = Some(self.convert_literal(x, elem, 0));
            }
        }
        elem
    }

    /// Fresh array, tuple or object literal `h` as a `to` that differs only in what its functions
    /// throw ([`Self::join_promises`]): rebuilt with each element or field converted on its
    /// own; any other value converted as a whole.
    pub(super) fn convert_literal(&mut self, h: hir::Expr, to: TyId, depth: u32) -> hir::Expr {
        if h.ty == to || depth > 8 {
            return self.coerce(h, to);
        }
        let span = h.span;
        match (h.kind, self.cx.ty.kind(to).clone()) {
            (H::ArrayLit(xs), TyKind::Array(inner)) => {
                let xs = (xs.into_iter())
                    .map(|x| self.convert_literal(x, inner, depth + 1))
                    .collect();
                self.mk(H::ArrayLit(xs), to, span)
            }
            (H::Tuple(xs), TyKind::Tuple(ts)) if xs.len() == ts.len() => {
                let xs = (xs.into_iter().zip(ts))
                    .map(|(x, t)| self.convert_literal(x, t, depth + 1))
                    .collect();
                self.mk(H::Tuple(xs), to, span)
            }
            (
                H::AdtLit {
                    def,
                    type_args: _,
                    fields,
                    converted,
                    spread,
                },
                TyKind::Adt(d, args),
            ) if self.same_plain_anon(def, d) => {
                let tys: Vec<TyId> = (self.cx.anon_field_tys(d).into_iter())
                    .map(|t| self.cx.subst(t, &args))
                    .collect();
                let fields = (fields.into_iter().zip(tys))
                    .map(|(f, t)| self.convert_literal(f, t, depth + 1))
                    .collect();
                let kind = H::AdtLit {
                    def: d,
                    type_args: args.into(),
                    fields,
                    converted,
                    spread,
                };
                self.mk(kind, to, span)
            }
            (kind, _) => {
                let h = hir::Expr {
                    kind,
                    ty: h.ty,
                    span,
                };
                self.coerce(h, to)
            }
        }
    }

    /// Are `a` and `b` anonymous object types of the same field names, in order, none optional
    /// (whose literals hold one value per field)?
    fn same_plain_anon(&self, a: DefId, b: DefId) -> bool {
        let plain = |d: DefId| {
            self.cx
                .adt(d)
                .filter(|x| x.kind == AdtKind::Anon && x.fields.iter().all(|f| !f.optional))
        };
        match (plain(a), plain(b)) {
            (Some(x), Some(y)) => {
                x.fields.len() == y.fields.len()
                    && x.fields
                        .iter()
                        .zip(&y.fields)
                        .all(|(f, g)| f.name == g.name)
            }
            _ => false,
        }
    }

    /// Element `e` after the first of an array literal of containers of functions, whose
    /// elements so far join to `elem`: typed on its own (`{ f: (): number => { throw e; } }` is
    /// a `{ f: () => number throws E }`); else against `open`, the first element's type `first`
    /// with its functions' errors left open, where that fixes no error type (`[(x) => { throw
    /// e; }]` after `[(x: number) => x]`); each only when the type it gives joins with `elem`.
    /// Else against `first`, as any other array literal's element (`[["a", f], ["b", g]]` for
    /// a `Map`'s entries, which typed on their own are arrays, not pairs).
    fn fn_container_elem(
        &mut self,
        e: &ast::Expr,
        (first, open): (TyId, TyId),
        elem: TyId,
    ) -> hir::Expr {
        for hint in [None, Some(open)] {
            let mark = Mark::here(self.cx);
            let frames = self.trial_frames();
            let diags = self.cx.diags.len();
            let h = self.expr(e, hint, Want::Move);
            if self.cx.diags.len() == diags
                && !self.holds_open_fn(h.ty)
                && self.join_promises(elem, h.ty).is_some()
            {
                return h;
            }
            mark.rollback(self.cx);
            self.restore_trial_frames(frames);
        }
        self.mixed_elem(e, first, true)
    }
}
