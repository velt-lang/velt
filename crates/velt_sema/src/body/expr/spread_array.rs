//! Array spread `[a, ...xs, b]` (https://veltlang.com/docs/reference/types/ "Objects, arrays, tuples and maps"),
//! desugared without new HIR into
//! `{ let out = with_capacity(len); out.push(a); for (e of xs) out.push(<share of e>); ...; out }`
//! (Copy elements are copied), each element converted to the literal's element type
//! (`const ns: Named[] = [...cs]` makes interface values of the `C`s). A string or a `Map` is the
//! array of its characters or entries (bound to a temporary first), and a tuple the array of
//! its elements (`tuple_to_array.rs`). A source that is an iterable
//! (`[...gen()]`) is a `for...of` pushing its values at its position (`body/consume.rs`).
//!
//! Everything is evaluated in written order, as in JS (`eval_effects.rs` tells what can be
//! moved). A spread array that is not a place, or one whose read runs something (`get()[0]`), is
//! bound before the array is made (its length sizes it). When that would move it past an element with effects (`[g(), ...f()]`), or move
//! its effects past an element that reads what they may change (`[n, ...bump()]`), those
//! elements are bound before it, in order. After an iterable (`[...gen(), ...f()]`), which runs
//! where it is written, and after a spread of a place that a later effect could change
//! (`[...xs, ...f()]`), it is bound where it is pushed (unless it is a constant,
//! `[...gen(), ...[1, 2]]`), and so is everything after it; the first allocation holds the
//! rest and some spare room, and such a source makes room for exactly its length before its
//! pushes when that is too small (one exact reallocation, `Intrinsic::ArrayReserve`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::eval_effects::Effects;
use super::spread_reads::is_new_array;
use crate::body::consume::{Consumable, Synth};
use crate::body::places::{is_place, set_place_mode};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{
    self, BinOp, ExprKind as H, Intrinsic, Pat, PatKind, StmtKind as S, TyId, UseMode,
};

/// A source of array spread.
enum Src {
    /// An array (a place, or a temporary bound first) and its element type.
    Array(hir::Expr, TyId),
    /// An array value bound to a temporary after the elements with effects before it, before
    /// the array is made, and its element type.
    Unbound(hir::Expr, TyId),
    /// An array value bound to a temporary where it is pushed, after an iterable (see the
    /// module docs), and its element type.
    Late(hir::Expr, TyId),
    /// An iterable, consumed by a `for...of` at its position.
    Iter(Consumable),
}

impl FnCx<'_, '_> {
    /// Array literal with `...xs` elements (see the module docs).
    pub(super) fn spread_array(
        &mut self,
        elems: &[ast::Expr],
        exp_elem: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let mut lets = vec![];
        let mut sources: Vec<Option<Src>> = vec![];
        let mut elem = exp_elem;
        // An earlier element is an iterable (or see the module docs): a later one is evaluated
        // in place.
        let mut in_place = false;
        // An earlier spread of an array the program may hold, copied where it is pushed.
        let mut place_read = false;
        // Elements that are not constants not bound yet, and those bound before a spread
        // (`Unbound`).
        let mut pending: Vec<(usize, Effects)> = vec![];
        let mut bind = vec![false; elems.len()];
        // The first spread of a value that never comes (`...boom()`).
        let mut never_src: Option<usize> = None;
        for (i, e) in elems.iter().enumerate() {
            let ast::ExprKind::Spread(inner) = &e.kind else {
                if !in_place {
                    let fx = self.effects(e);
                    if fx != Effects::Constant {
                        pending.push((i, fx));
                    }
                }
                sources.push(None);
                continue;
            };
            // `const xs: any[] = [...[c ? 1 : a.q]]`: a literal spread into `any` elements is an
            // `any[]`, so its values keep their `any` (`any_join`).
            let hint = match (&inner.kind, exp_elem) {
                (ast::ExprKind::Array(_) | ast::ExprKind::NumArray(_), Some(t))
                    if self.cx.dynamic(t).is_some() =>
                {
                    Some(self.cx.ty.array(t))
                }
                _ => None,
            };
            let mut h = self.payload_expr(inner, hint, Want::Borrow);
            h = self.record_present_iter(h, inner, "");
            h = self.read_shared(h);
            // `[...x]` of an `any`: an array, converted as `x as any[]` is (what `for...of`
            // through `any` iterates). Another value is a `TypeError` (#924).
            if self.cx.dynamic(h.ty) == Some(crate::any::Dynamic::Any) {
                h = self.any_iterator_values(h);
                let elems = self.cx.ty.array(h.ty);
                h = match self.try_coerce(h, elems) {
                    Ok(h) | Err(h) => h,
                };
            }
            // `[...boom()]`: a source that never gives a value is evaluated where it is pushed,
            // and nothing after it runs (never_operand.rs).
            if h.ty == self.cx.ty.never {
                never_src.get_or_insert(i);
                sources.push(Some(Src::Late(h, self.cx.ty.never)));
                in_place = true;
                continue;
            }
            // `[...xs]` of a `number[] | string[]` (#5142).
            if self.cx.ty.array_elem(h.ty).is_none() {
                h = self.array_union_read(h, Want::Borrow, inner.span);
            }
            // `g(...args)` with `args: A` into a rest of `unknown` (`spread_param`).
            if self.cx.ty.array_elem(h.ty).is_none() {
                h = match self.spread_param(h, span, exp_elem) {
                    Ok(h) | Err(h) => h,
                };
                h = self.spread_tuple(h, exp_elem);
            }
            if self.cx.ty.array_elem(h.ty).is_none() {
                match self.spread_iterable(h, inner) {
                    // A string's characters, a `Map`'s entries: spread as that array.
                    Some(c) if c.is_fresh() => h = c.into_fresh(),
                    Some(c) => {
                        elem.get_or_insert(c.elem);
                        sources.push(Some(Src::Iter(c)));
                        in_place = true;
                        continue;
                    }
                    None => {
                        sources.push(None);
                        continue;
                    }
                }
            }
            // A place is read again, for its length, where it is pushed and by each step of its
            // loop: one whose read runs something (`get()[0]`, `xs[next()]`) is a value.
            // Its array may still be the program's, which an element after it can change: it is
            // copied before that one runs, as a place's is.
            let held = is_place(&h) || !is_new_array(&h);
            if is_place(&h) && self.read_runs(&h) {
                let (ty, at) = (h.ty, h.span);
                h = self.intrinsic(Intrinsic::Share, vec![h], ty, at);
            }
            let et = self.cx.ty.array_elem(h.ty).expect("ICE: spread array");
            // Sources of promises join (`[...rejected, ...resolved]`, `promise_array`).
            elem = match elem {
                Some(cur) if exp_elem.is_none() => Some(match self.join_promises(cur, et) {
                    Some(j) => j,
                    None => self.join_literal_sources(cur, et, span),
                }),
                Some(cur) => Some(cur),
                None => Some(et),
            };
            let fx = match is_place(&h) {
                true => Effects::Constant,
                false => self.hir_effects(&h),
            };
            let writes_before = pending.iter().any(|p| p.1 == Effects::Writes);
            let writes = fx == Effects::Writes || writes_before;
            let mut src = if is_place(&h) {
                h
            } else if fx == Effects::Constant {
                self.temp("<spread>", h, &mut lets)
            } else if in_place || (place_read && writes) {
                in_place = true;
                sources.push(Some(Src::Late(h, et)));
                continue;
            } else if writes_before
                || bind.contains(&true)
                || (fx == Effects::Writes && !pending.is_empty())
            {
                pending.drain(..).for_each(|(k, _)| bind[k] = true);
                bind[i] = true;
                place_read |= held;
                sources.push(Some(Src::Unbound(h, et)));
                continue;
            } else {
                self.temp("<spread>", h, &mut lets)
            };
            place_read |= held;
            set_place_mode(&mut src, UseMode::Borrow);
            sources.push(Some(Src::Array(src, et)));
        }
        let Some(elem) = elem else {
            return match never_src.map(|i| (i, sources[i].take())) {
                Some((i, Some(Src::Late(h, _)))) => self.spread_never(elems, i, h, span),
                _ => self.error_expr(span),
            };
        };
        let mut plain: Vec<Option<hir::Expr>> = elems.iter().map(|_| None).collect();
        let elem = match exp_elem {
            Some(_) => elem,
            None => self.spread_plain_union(elems, &mut plain, elem, span),
        };
        for (e, src) in elems.iter().zip(&mut sources) {
            let (et, is_array) = match src {
                Some(Src::Array(_, et) | Src::Unbound(_, et) | Src::Late(_, et)) => (*et, true),
                Some(Src::Iter(c)) => (c.elem, false),
                None => continue,
            };
            // Integers spread into a float array are numbers too (`[...[1, 2]]` as `number[]`,
            // `Math.max(...ints())`). An array's elements convert like any other value of the
            // literal, fresh ones too (#268).
            // Function types that differ only in their error-set variables are one
            // (`throws::vars`).
            let fits = match is_array {
                // An `any` element converts at run time, as a value does.
                true => {
                    et == self.cx.ty.never
                        || self.spread_fits(et, elem)
                        || self.cx.dynamic(et) == Some(crate::any::Dynamic::Any)
                }
                false => {
                    let f64 = Some(self.cx.ty.f64);
                    et == elem
                        || (self.cx.ty.is_int(et) && self.float_elem(elem).is_some())
                        || self.float_spread(et, elem)
                        // A number literal is a `number` (`literal_as_number`, #3867).
                        || (self.number_literal_type(et) && self.float_elem(elem) == f64)
                        || self.cx.unify_err_vars(et, elem)
                        || self.widens_at_run_time(et, elem)
                }
            };
            self.note_f32_spread(et, elem, e.span);
            if !fits {
                // With the sets written in: the source's errors are added to the sites of the
                // element type, and the program is checked again with them.
                self.cx.fn_throws_differ(et, elem);
                self.cx.seed_promise_site(et, elem);
            }
            if !fits && !self.cx.ty.has_error(et) {
                let (from, to) = (self.cx.display(et), self.cx.display(elem));
                self.cx.err(
                    format!("cannot spread `{from}` elements into an array of `{to}`"),
                    e.span,
                );
                // Reported: its loop is not built (nor its conversion reported again).
                *src = None;
            }
        }
        // In written order: the elements with effects before a spread, and its value.
        for (i, e) in elems.iter().enumerate().filter(|&(i, _)| bind[i]) {
            match sources[i].take() {
                Some(Src::Unbound(h, et)) => {
                    let mut src = self.temp("<spread>", h, &mut lets);
                    set_place_mode(&mut src, UseMode::Borrow);
                    sources[i] = Some(Src::Array(src, et));
                }
                Some(other) => sources[i] = Some(other),
                None if matches!(e.kind, ast::ExprKind::Spread(_)) => {}
                None => {
                    let v = match plain[i].take() {
                        Some(h) => self.coerce(h, elem),
                        None => self.expr_coerce(e, elem, Want::Move),
                    };
                    let mode = self.use_mode(v.ty, Want::Move);
                    let mut t = self.temp("<elem>", v, &mut lets);
                    set_place_mode(&mut t, mode);
                    plain[i] = Some(t);
                }
            }
        }
        let arr_ty = self.cx.ty.array(elem);
        let srcs: Vec<Option<hir::Expr>> = sources
            .iter()
            .map(|s| match s {
                Some(Src::Array(h, _)) => Some(h.clone()),
                _ => None,
            })
            .collect();
        let late = sources.iter().any(|s| matches!(s, Some(Src::Late(..))));
        let cap = self.spread_capacity(elems, &srcs, late, span);
        let init = self.intrinsic(Intrinsic::ArrayWithCapacity, vec![cap], arr_ty, span);
        let iterables = sources.iter().any(|s| matches!(s, Some(Src::Iter(_))));
        // A spread iterable pushes from synthesized source, which names the array.
        let syn = iterables.then(|| {
            self.push_scope_until(span.hi);
            Synth::new(span, self.f.locals.len())
        });
        let out_l = match &syn {
            Some(syn) => self.hidden_local(syn.ident(&syn.array), init, true, &mut lets),
            None => {
                let out_l = self.new_local("<array>", arr_ty, true, span, LocalKind::Temp);
                lets.push(hir::Stmt {
                    kind: S::Let {
                        local: out_l,
                        init: Some(init),
                    },
                    span,
                });
                out_l
            }
        };
        for ((e, src), checked) in elems.iter().zip(sources).zip(plain) {
            let stmt = match (src, &e.kind) {
                (Some(Src::Array(src, et)), _) => {
                    self.push_all(out_l, arr_ty, src, (et, elem), e.span)
                }
                (Some(Src::Late(h, et) | Src::Unbound(h, et)), _) => {
                    let mut src = self.temp("<spread>", h, &mut lets);
                    set_place_mode(&mut src, UseMode::Borrow);
                    // Its length is known now: room for exactly it when the first
                    // allocation's spare room (`spread_capacity`) is too small.
                    let reserve = self.reserve_for(out_l, arr_ty, (e, &src), span);
                    lets.push(reserve);
                    self.push_all(out_l, arr_ty, src, (et, elem), e.span)
                }
                (Some(Src::Iter(c)), _) => {
                    let syn = syn.as_ref().expect("ICE: spread names");
                    let mut v = syn.name(&syn.value);
                    if let Some(f) = self.float_elem(elem).filter(|_| c.elem != elem) {
                        // An integer into a float array: `<value#N> as f64`.
                        let ty = self.cx.display(f);
                        v = syn.expr(ast::ExprKind::Cast {
                            expr: Box::new(v),
                            ty: Box::new(syn.named_type(&ty)),
                        });
                    }
                    let push = syn.method(syn.name(&syn.array), "push", vec![v]);
                    self.consume(c, syn, vec![syn.expr_stmt(push)], &mut lets);
                    continue;
                }
                (None, ast::ExprKind::Spread(_)) => continue,
                (None, _) => {
                    let v = match checked {
                        Some(h) => self.coerce(h, elem),
                        None => self.expr_coerce(e, elem, Want::Move),
                    };
                    self.push_stmt(out_l, arr_ty, v)
                }
            };
            lets.push(stmt);
        }
        if syn.is_some() {
            self.pop_scope();
        }
        let out = self.mk(H::Local(out_l, UseMode::Move), arr_ty, span);
        self.with_lets(lets, out)
    }

    /// A spread source that is not an array: an iterable (`[...gen()]`), else an error.
    fn spread_iterable(&mut self, h: hir::Expr, inner: &ast::Expr) -> Option<Consumable> {
        let h = self.unbrand(h);
        let h = self.widen_str_literals(h);
        let h = match self.drained(h) {
            Ok(values) => {
                let elem = self.cx.ty.array_elem(values.ty)?;
                return Some(Consumable::fresh(values, elem));
            }
            Err(h) => h,
        };
        let ty = h.ty;
        if self.is_consumable(ty) {
            return self.consumable(h);
        }
        if !self.cx.ty.is_bottom(ty) && !self.refuse_tuple_rest(ty, "spreading", inner.span) {
            let tn = self.cx.display(ty);
            self.cx.error(
                Diagnostic::error(
                    format!("cannot spread a value of type `{tn}` into an array"),
                    inner.span,
                )
                .with_note("what `for...of` iterates can be spread: arrays, strings, `Map`s, generators and iterables (values with a `[Symbol.iterator]()` method)"),
            );
        }
        None
    }

    /// `n_plain + xs.length + ...` as a `usize`. With a source whose length is known only where
    /// it is pushed (`late`, `[...xs, ...f()]`), half as much again and 4 more: room for a few
    /// elements of it without moving the first ones (it reserves exactly what does not fit).
    fn spread_capacity(
        &mut self,
        elems: &[ast::Expr],
        sources: &[Option<hir::Expr>],
        late: bool,
        span: Span,
    ) -> hir::Expr {
        let usize_ = self.cx.ty.usize;
        let plain = elems
            .iter()
            .filter(|e| !matches!(e.kind, ast::ExprKind::Spread(_)))
            .count();
        let mut cap = self.mk(
            H::Lit(hir::Lit::Int(velt_common::U128::new(plain as u128))),
            usize_,
            span,
        );
        for (e, src) in elems.iter().zip(sources) {
            let Some(src) = src else {
                continue;
            };
            let len = self.spread_len(e, src, span);
            let kind = H::Binary {
                op: BinOp::Add,
                lhs: Box::new(cap),
                rhs: Box::new(len),
            };
            cap = self.mk(kind, usize_, span);
        }
        if late {
            let lit = |cx: &mut Self, n| cx.mk(H::Lit(hir::Lit::Int(n)), usize_, span);
            let one = lit(self, velt_common::U128::new(1));
            let half = H::Binary {
                op: BinOp::Shr,
                lhs: Box::new(cap.clone()),
                rhs: Box::new(one),
            };
            let half = self.mk(half, usize_, span);
            let four = lit(self, velt_common::U128::new(4));
            for rhs in [half, four] {
                let kind = H::Binary {
                    op: BinOp::Add,
                    lhs: Box::new(cap),
                    rhs: Box::new(rhs),
                };
                cap = self.mk(kind, usize_, span);
            }
        }
        cap
    }

    /// The length of the source `src` of spread element `e` (`Intrinsic::SpreadLen`), with the
    /// text Node names a call's source by (`f`, `o.m`: its callee) where `e` spreads a call.
    fn spread_len(&mut self, e: &ast::Expr, src: &hir::Expr, span: Span) -> hir::Expr {
        let (usize_, str_) = (self.cx.ty.usize, self.cx.ty.str_);
        let mut args = vec![src.clone()];
        // Node's text where it isn't the source's name alone: a call's source, and any source
        // spread into a rest parameter (`Math.max(...xs)`).
        let pack = self.rest_packs.contains(&span);
        let text = match (spread_source(e), pack) {
            (Source::Call(f), false) => Some(format!(
                "{f} is not a function or its return value is not iterable"
            )),
            (Source::Call(f), true) => Some(format!(
                "{f}(...) is not iterable (cannot read property undefined)"
            )),
            (Source::Path(p), true) => Some(format!(
                "{p} is not iterable (cannot read property undefined)"
            )),
            _ => None,
        };
        if let Some(text) = text {
            args.push(self.mk(H::Lit(hir::Lit::Str(text)), str_, span));
        }
        self.intrinsic(Intrinsic::SpreadLen, args, usize_, span)
    }

    /// `out.reserve(src.length);` (`Intrinsic::ArrayReserve`: one exact reallocation).
    fn reserve_for(
        &mut self,
        out: hir::LocalId,
        arr_ty: TyId,
        (e, src): (&ast::Expr, &hir::Expr),
        span: Span,
    ) -> hir::Stmt {
        let unit = self.cx.ty.unit;
        let len = self.spread_len(e, src, span);
        let target = self.mk(H::Local(out, UseMode::BorrowMut), arr_ty, span);
        let call = self.intrinsic(Intrinsic::ArrayReserve, vec![target, len], unit, span);
        hir::Stmt {
            kind: S::Expr(call),
            span,
        }
    }

    fn push_stmt(&mut self, out: hir::LocalId, arr_ty: TyId, v: hir::Expr) -> hir::Stmt {
        let target = self.mk(H::Local(out, UseMode::BorrowMut), arr_ty, v.span);
        self.push_onto(target, v)
    }

    /// `target.push(v);` (`target` used mutably).
    pub(super) fn push_onto(&mut self, target: hir::Expr, v: hir::Expr) -> hir::Stmt {
        let span = v.span;
        let unit = self.cx.ty.unit;
        let call = self.intrinsic(Intrinsic::ArrayPush, vec![target, v], unit, span);
        hir::Stmt {
            kind: S::Expr(call),
            span,
        }
    }

    /// Do the elements `et` of a spread array convert to the element type `elem`?
    pub(super) fn spread_fits(&mut self, et: TyId, elem: TyId) -> bool {
        et == elem
            || (self.cx.ty.is_int(et) && self.float_elem(elem).is_some())
            || self.float_spread(et, elem)
            || self.cx.unify_err_vars(et, elem)
            || self.converts_to(et, elem)
            || self.widens(et, elem)
            || self.widens_at_run_time(et, elem)
            // A value of a type parameter bounded by the element type's primitive, converted
            // as one (`Math.max(...xs)` with `xs: T[]`, `T extends number`; #4025).
            || self.primitive_bound(et) == Some(elem)
            // A function converted through a wrapper, which allows what it throws (#4907).
            || self.cx.fn_throws_differ(et, elem) == Some(true)
    }

    /// Promises spread into an array of a wider error type convert one by one
    /// (`Intrinsic::PromiseWiden`), as each element pushed would.
    fn widens_at_run_time(&mut self, et: TyId, elem: TyId) -> bool {
        self.widens_promise(et, elem)
    }

    /// Is a spread of `et` elements into an array of `elem` one of `f32`s (or `f16`s) into
    /// numbers, which hold each exactly?
    pub(super) fn float_spread(&self, et: TyId, elem: TyId) -> bool {
        let f64_ = self.cx.ty.f64;
        self.cx.ty.is_float(et) && et != f64_ && self.float_elem(elem) == Some(f64_)
    }

    /// The float type of an array element type `number` or `number | null` (integers spread
    /// into it convert, as JS numbers).
    fn float_elem(&self, elem: TyId) -> Option<TyId> {
        let inner = self.cx.ty.core(elem).unwrap_or(elem);
        self.cx.ty.is_float(inner).then_some(inner)
    }

    /// `for (const e of src) out.push(e / share of e);`, each element converted from the
    /// source's element type to the literal's `elem` (integers to a float `elem`, `C`s to
    /// interface values in `const ns: Named[] = [...cs]`).
    fn push_all(
        &mut self,
        out: hir::LocalId,
        arr_ty: TyId,
        src: hir::Expr,
        types: (TyId, TyId),
        span: Span,
    ) -> hir::Stmt {
        let target = self.mk(H::Local(out, UseMode::BorrowMut), arr_ty, span);
        self.push_all_to(target, src, types, span)
    }

    /// `for (const e of src) target.push(e / share of e);` (see `push_all`).
    pub(super) fn push_all_to(
        &mut self,
        target: hir::Expr,
        src: hir::Expr,
        (src_elem, elem): (TyId, TyId),
        span: Span,
    ) -> hir::Stmt {
        let mode = self.elem_read_mode(src_elem);
        let e = self.new_local("<elem>", src_elem, false, span, LocalKind::Elem);
        let read = self.mk(H::Local(e, mode), src_elem, span);
        let value = self.spread_elem_value(read, (src_elem, elem));
        let push = self.push_onto(target, value);
        let binding = Pat {
            kind: PatKind::Binding(e, mode),
            ty: src_elem,
            span,
        };
        hir::Stmt {
            kind: S::ForOf {
                label: None,
                binding: Box::new(binding),
                iter: Box::new(src),
                body: Box::new(hir::Block {
                    stmts: vec![push],
                    value: None,
                    span,
                }),
                consume: false,
                share_elems: false,
                elems_stay: false,
            },
            span,
        }
    }
    /// How an element of type `t` of a spread source is read: copied, or borrowed and shared.
    pub(super) fn elem_read_mode(&mut self, t: TyId) -> UseMode {
        if self.cx.is_copy(t) {
            UseMode::Copy
        } else {
            UseMode::Borrow
        }
    }

    /// The element `read` (read with `elem_read_mode`) of a spread source, converted from the
    /// source's element type to `elem`: integers into a float `elem`, a share of a value that
    /// is not Copy.
    pub(super) fn spread_elem_value(
        &mut self,
        read: hir::Expr,
        (src_elem, elem): (TyId, TyId),
    ) -> hir::Expr {
        let span = read.span;
        let float = self
            .float_elem(elem)
            .filter(|_| self.cx.ty.is_int(src_elem) || self.float_spread(src_elem, elem));
        let value = if let Some(f) = float {
            // Into `number[]` or `(number | null)[]`: the number, then wrapped.
            self.mk(H::Cast(Box::new(read)), f, span)
        } else if self.cx.is_copy(src_elem) {
            read
        } else {
            self.intrinsic(Intrinsic::Share, vec![read], src_elem, span)
        };
        self.coerce(value, elem)
    }
}

/// What spread element `e` spreads, as Node names it: a call's callee (`...f()`, `...o.m()`), or a
/// variable or member path (`...xs`, `...o.xs`).
enum Source {
    Call(String),
    Path(String),
    Other,
}

fn spread_source(e: &ast::Expr) -> Source {
    let ast::ExprKind::Spread(inner) = &e.kind else {
        return Source::Other;
    };
    let mut inner = inner.as_ref();
    while let ast::ExprKind::Paren(x) = &inner.kind {
        inner = x;
    }
    match &inner.kind {
        ast::ExprKind::Call { callee, .. } => path_text(callee).map_or(Source::Other, Source::Call),
        _ => path_text(inner).map_or(Source::Other, Source::Path),
    }
}

fn path_text(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ast::ExprKind::Ident(id) => Some(id.name.clone()),
        ast::ExprKind::This => Some("this".to_string()),
        ast::ExprKind::Paren(x) => path_text(x),
        ast::ExprKind::Member { object, prop, .. } => {
            Some(format!("{}.{}", path_text(object)?, prop.name))
        }
        _ => None,
    }
}
