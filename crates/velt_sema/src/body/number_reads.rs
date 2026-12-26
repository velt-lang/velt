//! `f32`s joined with numbers: `[x, n]` with `x: f32` and `n: number` is a `number[]`, as
//! `c ? x : n` is a `number`. Both are the one type `number` in TypeScript.
//!
//! An array's elements and the arrays spread into one convert where they meet
//! (`expr/mixed_array.rs`). Where one is inside a value checked before the other was seen
//! (`[{ a: x }, { a: n }]`, `pair(x, n)` of a `<T>(a: T, b: T)`, `[x].concat([n])`), or in a
//! variable without a written type that a number is assigned to (`let low = x; low = n`), the
//! types don't fit. The expression that gave the `f32` is noted, and when the check ends with
//! errors the program is checked once more reading each such expression as a number, with the
//! array literals that keep their literal types and by the same rule (`kept_literals`): if that
//! check has errors the first one hasn't, the first one's are reported. So a program without
//! errors is checked once, and is what it was.
//!
//! A written type is never changed: `(f32 | number)[]` stays one, and an `f32` variable or
//! field with its type refuses a number. An array literal of both may go where the first is
//! written (`const l = [x, n]; const u: (f32 | number)[] | null = l`): when errors are left, a
//! later check (`kept_literals::retries`) keeps the `f32`s of the literals the errors come from.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::FnCx;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, ExprKind as H, FloatTy, LitValue, TyId, TyKind};
use crate::type_walk::Walked;

/// What a check notes about `f32`s joined with numbers (module docs).
#[derive(Default, Clone)]
pub(crate) struct NumberJoins {
    /// The expressions to read as numbers in the next check.
    found: Vec<Span>,
    /// Those to read so if an error comes from them: their values are joined with numbers, as an
    /// array of a union of both (`["a", x, n]`), which may be what the program wants.
    joined: Vec<Span>,
    /// The expressions that give the `f32`s in each variable declared without a type, by the
    /// place of its name (a module's: of its initializer).
    decls: FxHashMap<Span, Vec<Span>>,
    /// The array literals whose `f32`s became numbers beside one ([`FnCx::joins_elements`]).
    arrays: Vec<Span>,
    /// The calls of `Math` that gave an `f32` (`expr/math_f32.rs`).
    math: Vec<Span>,
    /// In this round none does either: `[x, n]` is an `(f32 | number)[]`, `Math.abs(x)` a number.
    kept_f32s: bool,
}

/// std's own checks note nothing: its unit starts from none of these.
#[cfg(test)]
impl crate::units::codec::unit::Fresh for NumberJoins {
    fn shape(&self) -> String {
        let n = self.found.len()
            + self.joined.len()
            + self.decls.len()
            + self.arrays.len()
            + self.math.len();
        format!("{n} notes")
    }
}

/// Has this check read an `f32` where the next could read a number, or the other way?
pub(crate) fn noted(cx: &Ctx) -> bool {
    let j = &cx.number_joins;
    [&j.found, &j.joined, &j.arrays, &j.math]
        .iter()
        .any(|v| !v.is_empty())
}

/// The expressions to read as numbers in the next check, taken.
pub(crate) fn found(cx: &mut Ctx) -> Vec<Span> {
    std::mem::take(&mut cx.number_joins.found)
}

/// Those to read so if an error comes from them, taken.
pub(crate) fn joined(cx: &mut Ctx) -> Vec<Span> {
    std::mem::take(&mut cx.number_joins.joined)
}

/// Among what a round assumes (`kept_literals::Kept`): the `f32`s of the place at `at` keep their
/// type, and a call of `Math` there gives a number.
pub(crate) fn keeps_f32s(at: Span) -> Span {
    Span { hi: at.lo, ..at }
}

/// As [`keeps_f32s`], every place of the program: no place of any.
pub(crate) const ALL_KEEP_F32S: Span = Span {
    file: velt_common::FileId(u32::MAX),
    lo: u32::MAX,
    hi: u32::MAX,
};

/// Starts a round that assumes `kept`.
pub(super) fn assume(cx: &mut Ctx, kept: &[(Span, Vec<LitValue>)]) {
    cx.number_joins.kept_f32s = kept.iter().any(|(s, _)| *s == ALL_KEEP_F32S);
}

/// The places to be in the next check what they were before there were any: the calls of `Math`
/// that gave an `f32`, as numbers, and the array literals whose `f32`s became numbers. The
/// literals matter where the program has a union with an `f32` and a number (`f32 | number |
/// string`), wherever that is: a value reaches it through a `Map`'s values, an optional field, an
/// interface's method, a type parameter.
pub(crate) fn places(cx: &Ctx) -> Vec<Span> {
    let has = |e: &crate::defs::EnumInfo, f| {
        let mut members = e.variants.iter().flat_map(|v| &v.payload);
        members.any(|&t| *cx.ty.kind(t) == TyKind::Float(f))
    };
    let union = |d: &DefInfo| match d {
        DefInfo::Enum(e) => e.is_union && has(e, FloatTy::F32) && has(e, FloatTy::F64),
        _ => false,
    };
    let joins = &cx.number_joins;
    let mut places = joins.math.clone();
    if !joins.arrays.is_empty() && cx.info.iter().any(union) {
        places.extend(&joins.arrays);
    }
    places
}

impl FnCx<'_, '_> {
    /// Is `t` an `f32`?
    pub(crate) fn is_f32(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Float(FloatTy::F32))
    }

    /// Is `wide` the type `narrow` with a `number` for each `f32` that differs (`number[]` for
    /// `f32[]`)? One at least does: a `readonly f32[]` and an `f32[]` are two types with the same.
    pub(crate) fn reads_as_number(&self, narrow: TyId, wide: TyId) -> bool {
        let same = |a, b| a == b || self.same_but_floats(a, b, 0);
        same(narrow, wide) && !same(wide, narrow)
    }

    fn same_but_floats(&self, a: TyId, b: TyId, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if depth > 8 {
            return false;
        }
        let all = |xs: &[TyId], ys: &[TyId]| {
            xs.len() == ys.len()
                && (xs.iter().zip(ys)).all(|(&x, &y)| self.same_but_floats(x, y, depth + 1))
        };
        match (self.cx.ty.kind(a), self.cx.ty.kind(b)) {
            (TyKind::Float(FloatTy::F32), TyKind::Float(FloatTy::F64)) => true,
            (TyKind::Array(x), TyKind::Array(y)) => self.same_but_floats(*x, *y, depth + 1),
            (TyKind::Option(x, m), TyKind::Option(y, n)) if m == n => {
                self.same_but_floats(*x, *y, depth + 1)
            }
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => all(xs, ys),
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) if d == e => all(xs, ys),
            // Two object types of one shape.
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) if xs.is_empty() && ys.is_empty() => {
                let (Some(x), Some(y)) = (self.cx.adt(*d), self.cx.adt(*e)) else {
                    return false;
                };
                let anon = |a: &crate::defs::AdtInfo| matches!(a.kind, hir::AdtKind::Anon);
                anon(x)
                    && anon(y)
                    && x.fields.len() == y.fields.len()
                    && (x.fields.iter().zip(&y.fields)).all(|(f, g)| {
                        f.name == g.name && self.same_but_floats(f.ty, g.ty, depth + 1)
                    })
            }
            _ => false,
        }
    }

    /// Adds to `out` the places of the expressions that give `h` its `f32`s: `h` itself, an
    /// element or a field of a literal, a branch; of a variable holding an array or an object,
    /// those of its initializer.
    fn f32_sources(&self, h: &hir::Expr, out: &mut Vec<Span>) {
        if self.is_f32(h.ty) {
            // `x!` and `(x)` are at the place of what is read.
            out.push(h.span);
        }
        match &h.kind {
            H::ArrayLit(xs) | H::Tuple(xs) | H::AdtLit { fields: xs, .. } => {
                xs.iter().for_each(|x| self.f32_sources(x, out));
            }
            H::If { then, els, .. } => {
                self.f32_sources(then, out);
                self.f32_sources(els, out);
            }
            H::WrapSome(x) => self.f32_sources(x, out),
            H::Block(hir::Block { value: Some(v), .. }) => self.f32_sources(v, out),
            H::Local(..) | H::Global(_) if !self.is_f32(h.ty) => {
                out.extend(self.declared_f32s(h));
            }
            _ => {}
        }
    }

    /// The expressions that give the variable `h` reads its `f32`s, if it is one declared
    /// without a type.
    fn declared_f32s(&self, h: &hir::Expr) -> &[Span] {
        let decl = match &h.kind {
            H::Local(l, _) => Some(self.decl_span(*l)),
            H::Global(d) => (self.cx.global(*d)).and_then(|g| Some(g.src.init?.span)),
            _ => None,
        };
        let from = decl.and_then(|d| self.cx.number_joins.decls.get(&d));
        from.map_or(&[], Vec::as_slice)
    }

    /// The variable declared at `decl` (`NumberJoins::decls`) without a type starts as `init`.
    pub(crate) fn note_f32_decl(&mut self, decl: Span, init: &hir::Expr) {
        if !self.may_hold_f32(init.ty) || self.cx.scopes[self.module].is_std {
            return;
        }
        let mut from = vec![];
        self.f32_sources(init, &mut from);
        // Each once: `[a, a]` has those of `a` twice, and is itself in the next one twice.
        let mut seen = FxHashSet::default();
        from.retain(|&at| seen.insert(at));
        if !from.is_empty() {
            self.cx.number_joins.decls.insert(decl, from);
        }
    }

    /// May a value of type `t` be an `f32`, or an array, a tuple or an object holding one?
    pub(crate) fn may_hold_f32(&self, t: TyId) -> bool {
        self.holds_f32(t, &mut Walked::default())
    }

    fn holds_f32(&self, t: TyId, walked: &mut Walked<()>) -> bool {
        // A type walked before holds none: the first `f32` found ends the walk.
        if walked.known(t).is_some() {
            return false;
        }
        let found = match self.cx.ty.kind(t) {
            TyKind::Float(f) => *f == FloatTy::F32,
            TyKind::Array(x) | TyKind::Option(x, _) => self.holds_f32(*x, walked),
            TyKind::Tuple(xs) => xs.iter().any(|&x| self.holds_f32(x, walked)),
            TyKind::Adt(_, xs) if !xs.is_empty() => xs.iter().any(|&x| self.holds_f32(x, walked)),
            TyKind::Adt(d, _) => self.cx.adt(*d).is_some_and(|a| {
                matches!(a.kind, hir::AdtKind::Anon) && a.fields.iter().any(|f| self.is_f32(f.ty))
            }),
            _ => false,
        };
        walked.done(t, ());
        found
    }

    fn note_joined(&mut self, places: impl IntoIterator<Item = Span>) {
        if !self.cx.scopes[self.module].is_std {
            self.cx.number_joins.found.extend(places);
        }
    }

    /// `narrow`, a value whose type differs from `wide`'s only by `f32`s where that has
    /// numbers, is joined with one of type `wide`: what gives it its `f32`s is read as numbers.
    pub(crate) fn join_as_number(&mut self, narrow: &hir::Expr, wide: TyId) {
        if self.may_hold_f32(narrow.ty) && self.reads_as_number(narrow.ty, wide) {
            let mut from = vec![];
            self.f32_sources(narrow, &mut from);
            if !self.cx.scopes[self.module].is_std {
                self.cx.number_joins.joined.extend(from);
            }
        }
    }

    /// `v` is stored into `place`, a variable declared without a type, or an element or a field
    /// of one: a number stored where it has an `f32` makes it one of numbers.
    pub(crate) fn join_stored(&mut self, place: &hir::Expr, v: &hir::Expr) {
        if self.may_hold_f32(place.ty) && self.reads_as_number(place.ty, v.ty) {
            let mut root = place;
            while let H::Field { base, .. } | H::Index { base, .. } = &root.kind {
                root = base;
            }
            let from = self.declared_f32s(root).to_vec();
            self.note_joined(from);
        }
    }

    /// The call of a function whose parameter of type `target` has its type from the receiver
    /// `recv` or from the other arguments `args`, given a value of type `found`.
    pub(crate) fn join_passed(
        &mut self,
        target: TyId,
        found: TyId,
        recv: &[Span],
        args: &[Vec<Span>],
    ) {
        if self.may_hold_f32(target) && self.reads_as_number(target, found) {
            let from = recv.iter().chain(args.iter().flatten()).copied();
            self.note_joined(from);
        }
    }

    /// A value of type `found` doesn't convert to `expected`. A number where a value before it
    /// gave an `f32` as the type ([`Self::beside_f32s`]): those are to be numbers.
    pub(crate) fn note_f32_mismatch(&mut self, expected: TyId, found: TyId) {
        if self.reads_as_number(expected, found) {
            let beside = self.f32_beside.clone();
            self.note_joined(beside);
        }
    }

    /// Runs `check` on what takes its type from the values `before` it (the other elements of an
    /// array, the first branch of a `?:`, a call's receiver and earlier arguments).
    pub(crate) fn beside_f32s<R>(
        &mut self,
        before: &[Span],
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let outer = self.f32_beside.len();
        self.f32_beside.extend(before);
        let r = check(self);
        self.f32_beside.truncate(outer);
        r
    }

    /// Do the `f32`s of the array literal at `at` become numbers beside one? Noted if so.
    pub(crate) fn joins_elements(&mut self, at: Span) -> bool {
        let joins = self.unlike_before(at);
        if joins && !self.cx.scopes[self.module].is_std {
            self.cx.number_joins.arrays.push(at);
        }
        joins
    }

    /// Does the call of `Math` of `f32`s at `at` give an `f32`? Noted if so.
    pub(crate) fn math_gives_f32(&mut self, at: Span) -> bool {
        let gives = self.unlike_before(at);
        if gives && !self.cx.scopes[self.module].is_std {
            self.cx.number_joins.math.push(at);
        }
        gives
    }

    /// Is the place at `at` not to be what it was before (`places`)?
    fn unlike_before(&self, at: Span) -> bool {
        let kept = self.cx.number_joins.kept_f32s || self.cx.keeps_literals(keeps_f32s(at));
        self.cx.scopes[self.module].is_std || !kept
    }

    /// The places [`Self::f32_sources`] gives for `h`.
    pub(crate) fn f32_places(&self, h: &hir::Expr) -> Vec<Span> {
        let mut from = vec![];
        if self.may_hold_f32(h.ty) {
            self.f32_sources(h, &mut from);
        }
        from
    }

    /// `h`, the value of the expression at `at`, as a number where the check before this one
    /// found that it is joined with one.
    pub(crate) fn read_as_number(&mut self, h: hir::Expr, at: Span) -> hir::Expr {
        if self.is_f32(h.ty) && self.cx.keeps_literals(at) {
            let (f64_, span) = (self.cx.ty.f64, h.span);
            return self.mk(H::Cast(Box::new(h)), f64_, span);
        }
        h
    }
}
