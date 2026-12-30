//! The plain expressions of a body, for a save that changes nothing else (`crate::kept_literals`): `n * 2` made
//! `(n + 1) * 2`, `a.x > 3 && on` made `a.x >= 3 || on`. A number, a truth value or a text's comparison made of
//! literals, variables, fields and operators alone tells the passes over the whole program nothing: it makes
//! and gives away no object, calls, stores and captures nothing, and no pass writes anything into it. So the
//! finished program gets the new one in the place of the old.
//!
//! **What is plain** ([`Plain::is`]) is a closed list; all else goes the way of every other edit.
//! - Its type, and that of each part, is a number's, `boolean` or `string`, and each operator is one that can't
//!   fail: whole numbers are divided by a literal alone (a `bigint` is none of them), and nothing is converted.
//! - What it reads (a length counts as a field of its array or text) ([`each_read`]) is a variable of such a type, declared so, or a field of an object that a variable or a
//!   module's one holds, read as a field: a getter is a call.
//!
//! **An optional field of an object literal** is given a plain value or left out by the same rule ([`Given`]): no pass
//! asks which of the two but where the type's layout is shared with one that adds fields (`crate::layout_merge`), and
//! the order of the keys, which is compared apart (`kept_literals.rs` `Orders`).
//!
//! **What it reads stays** ([`Captured::allow`]). Where a body reads what says when it is let go or may be moved, what
//! the task of a closure still sees of it, what a constructor reads before it is there, and what code on another
//! thread reads. So each expression reads the same fields, texts, module variables and captured variables as before.
//! Numbers and truth values in the function's own variables are nobody else's.

use rustc_hash::FxHashSet;

use velt_common::{Span, U128};

use crate::ctx::Ctx;
use crate::hir::{
    BinOp, Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Lit, LocalId, TyId, TyKind, UnOp,
    UseMode,
};

/// A plain expression a save changes, as the body before had it and as it is now.
#[derive(Clone, Debug)]
pub(crate) struct Changed {
    pub was: Expr,
    pub now: Expr,
    /// Where `now` can throw ([`throwing_reads`]).
    pub throws: Vec<Span>,
}

/// What an object literal gives an optional field: a plain expression, or nothing (`Intrinsic::FieldAbsent`). A page's
/// style gets a property and loses one so.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    /// The literal: where it is, its type and how many fields that has.
    pub literal: Span,
    pub def: DefId,
    pub fields: usize,
    pub at: usize,
    pub value: Expr,
}

impl Given {
    /// Is it the field of the same literal, once that is where `moved` says?
    pub fn is_of(&self, other: &Given) -> bool {
        (self.def, self.fields, self.at) == (other.def, other.fields, other.at)
    }
}

/// Is `e` what a literal leaves a field absent with?
pub(crate) fn absent(e: &Expr) -> bool {
    matches!(
        &e.kind,
        E::Call { callee: Callee::Intrinsic(Intrinsic::FieldAbsent), args } if args.is_empty()
    )
}

/// The plain expression in the value of an optional field; `None`: it is absent.
pub(crate) fn inside(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        E::WrapSome(x) => Some(x),
        _ => None,
    }
}

/// Tells the plain expressions of a body.
pub(crate) struct Plain<'a, 'm> {
    pub cx: &'a Ctx<'m>,
    /// The function whose body it is; `None`: a constant's initializer, which has no variables of its own.
    pub of: Option<&'a FnDef>,
}

impl Plain<'_, '_> {
    fn value(&self, t: TyId) -> bool {
        matches!(
            self.cx.ty.kind(t),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
        )
    }

    fn text(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Str)
    }

    /// Is `e` a plain expression (module docs)? A text only as the operand of a comparison: one that is made or
    /// handed on is counted.
    pub fn is(&self, e: &Expr) -> bool {
        self.value(e.ty) && !self.text(e.ty) && self.part(e)
    }

    /// Is `e`, a value for an optional field, absent or a plain expression? A text is one if it stands there itself.
    pub fn is_given(&self, e: &Expr) -> bool {
        let option = matches!(self.cx.ty.kind(e.ty), TyKind::Option(x, _) if self.value(*x));
        let text =
            |x: &Expr| matches!(&x.kind, E::Lit(Lit::Str(s)) if s != crate::names_cause::CAUSE);
        let mut own = true;
        if let Some(x) = inside(e) {
            each_read(x, &mut |r| own &= matches!(r.kind, E::Local(..)));
        }
        option && own && (absent(e) || inside(e).is_some_and(|x| self.is(x) || text(x)))
    }

    fn part(&self, e: &Expr) -> bool {
        if !self.value(e.ty) {
            return false;
        }
        match &e.kind {
            E::Lit(Lit::Str(s)) => s != crate::names_cause::CAUSE,
            E::Lit(l) => matches!(l, Lit::Int(_) | Lit::Float(_) | Lit::Bool(_)),
            E::Unary { op, expr } => {
                let whole = matches!(self.cx.ty.kind(e.ty), TyKind::Int(_));
                // (The least integer has no negative.)
                (!whole || *op != UnOp::Neg || matches!(expr.kind, E::Lit(_))) && self.part(expr)
            }
            E::Binary { op, lhs, rhs } => {
                // By a whole number that stands there and isn't 0: the one way to divide by none is out.
                let by = matches!(rhs.kind, E::Lit(Lit::Int(n)) if n.get() != 0)
                    && matches!(op, BinOp::Div | BinOp::Rem);
                (by || self.never_fails(*op, lhs.ty)) && self.part(lhs) && self.part(rhs)
            }
            E::Logical { lhs, rhs, .. } => {
                matches!(self.cx.ty.kind(e.ty), TyKind::Bool) && self.part(lhs) && self.part(rhs)
            }
            // A length is a whole number, read as a `number`.
            E::Cast(x) => length_of(x).is_some() && self.read(x),
            _ if sides(e).is_some() => sides(e).is_some_and(|s| s.iter().all(|x| self.side(x))),
            _ => is_read(e) && self.read(e),
        }
    }

    /// Is `e`, compared by `===`, a plain expression, or `null` or a read of one that may be none?
    fn side(&self, e: &Expr) -> bool {
        let option = matches!(self.cx.ty.kind(e.ty), TyKind::Option(x, _) if self.value(*x));
        match &e.kind {
            _ if !option => self.part(e),
            E::Lit(Lit::Null) => true,
            E::WrapSome(x) => self.part(x),
            E::Local(l, m) => *m != UseMode::Move && self.declared(*l) == Some(e.ty),
            E::Field { base, mode, .. } => {
                matches!(mode, UseMode::Copy | UseMode::Borrow) && self.holder(base)
            }
            _ => false,
        }
    }

    /// Can `op` of two values of type `of` not fail?
    fn never_fails(&self, op: BinOp, of: TyId) -> bool {
        use BinOp as B;
        match self.cx.ty.kind(of) {
            TyKind::Float(_) => !matches!(op, B::Pow | B::Shl | B::Shr | B::UShr),
            // (A sum too large for its type wraps.)
            TyKind::Int(_)
                if matches!(
                    op,
                    B::Add | B::Sub | B::Mul | B::BitAnd | B::BitOr | B::BitXor
                ) =>
            {
                true
            }
            TyKind::Int(_) | TyKind::Str | TyKind::Bool => {
                matches!(op, B::Eq | B::NotEq | B::Lt | B::LtEq | B::Gt | B::GtEq)
            }
            _ => false,
        }
    }

    /// Is `e` a variable or a field that is read as it stands?
    fn read(&self, e: &Expr) -> bool {
        let mode = |m: UseMode| match self.text(e.ty) {
            true => m == UseMode::Borrow,
            false => m == UseMode::Copy,
        };
        match &e.kind {
            E::Local(l, m) => mode(*m) && self.declared(*l) == Some(e.ty),
            E::Field { base, mode: m, .. } => mode(*m) && self.holder(base),
            E::Global(_) => true,
            _ => length_of(e).is_some_and(|x| self.holder(x)),
        }
    }

    /// Is `e` a variable, the module's or the function's, that holds an object, or a field of one that does?
    fn holder(&self, e: &Expr) -> bool {
        let object = matches!(
            self.cx.ty.kind(e.ty),
            TyKind::Adt(..) | TyKind::Array(_) | TyKind::Str
        );
        object
            && match &e.kind {
                E::Local(l, UseMode::Borrow) => self.declared(*l) == Some(e.ty),
                E::Global(_) => true,
                E::Field {
                    base,
                    mode: UseMode::Borrow,
                    ..
                } => self.holder(base),
                _ => false,
            }
    }

    fn declared(&self, l: LocalId) -> Option<TyId> {
        let local = self.of?.body.locals.get(l.0 as usize)?;
        (!local.weak).then_some(local.ty)
    }
}

/// The array or text whose length `e` reads.
fn length_of(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::ArrayLen | Intrinsic::StrLen),
            args,
        } => match args.as_slice() {
            [x] => Some(x),
            _ => None,
        },
        _ => None,
    }
}

/// What `e` compares by `===`, where that is no operator: of texts, and of values that may be none.
fn sides(e: &Expr) -> Option<&[Expr]> {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Same),
            args,
        } if args.len() == 2 => Some(args),
        _ => None,
    }
}

/// Does `e` read a variable, a field or a length?
fn is_read(e: &Expr) -> bool {
    matches!(e.kind, E::Local(..) | E::Field { .. } | E::Global(_)) || length_of(e).is_some()
}

/// `f` with each variable, field and length `e` reads as a whole (`a.b.c`, not `a.b` too), in order.
pub(crate) fn each_read<'e>(e: &'e Expr, f: &mut impl FnMut(&'e Expr)) {
    match &e.kind {
        _ if is_read(e) => f(e),
        E::Unary { expr, .. } | E::Cast(expr) | E::WrapSome(expr) => each_read(expr, f),
        E::Call { .. } => (sides(e).into_iter().flatten()).for_each(|x| each_read(x, f)),
        E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => {
            each_read(lhs, f);
            each_read(rhs, f);
        }
        _ => {}
    }
}

/// As [`each_read`], to change them.
fn each_read_mut(e: &mut Expr, f: &mut impl FnMut(&mut Expr)) {
    if is_read(e) {
        return f(e);
    }
    match &mut e.kind {
        E::Unary { expr, .. } | E::Cast(expr) | E::WrapSome(expr) => each_read_mut(expr, f),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Same),
            args,
        } => args.iter_mut().for_each(|x| each_read_mut(x, f)),
        E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => {
            each_read_mut(lhs, f);
            each_read_mut(rhs, f);
        }
        _ => {}
    }
}

/// The variable a read starts at, and the fields from there; [`LENGTH`] is that of what stands before it.
pub(crate) type Path = (Root, Vec<u32>);

const LENGTH: u32 = u32::MAX;

fn path(e: &Expr) -> Path {
    if let Some(x) = length_of(e) {
        let (root, mut fields) = path(x);
        fields.push(LENGTH);
        return (root, fields);
    }
    match &e.kind {
        E::Field { base, index, .. } => {
            let (root, mut fields) = path(base);
            fields.push(*index);
            (root, fields)
        }
        E::Local(l, _) => (Root::Local(*l), vec![]),
        E::Global(d) => (Root::Global(*d), vec![]),
        _ => (Root::Other, vec![]),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Root {
    Local(LocalId),
    Global(DefId),
    Other,
}

/// The variables of a function that closures capture, and those it captured itself.
pub(crate) struct Captured {
    locals: FxHashSet<LocalId>,
    /// The body starts a task: what the arguments of its call name is held meanwhile (`moves/going.rs`).
    spawns: bool,
}

impl Captured {
    pub fn of(cx: &Ctx, body: &FnDef) -> Captured {
        let mut out: FxHashSet<LocalId> = body.captures.iter().map(|c| c.inner).collect();
        let mut spawns = false;
        crate::visit_ref::exprs(&body.body.block, &mut |e| {
            spawns |= matches!(
                e.kind,
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::Spawn | Intrinsic::SpawnHandled),
                    ..
                }
            );
            let E::Closure(c) = e.kind else { return };
            if let Some(Some(crate::hir::Def::Fn(f))) = cx.defs.get(c.0 as usize) {
                out.extend(f.captures.iter().map(|c| c.outer));
            }
        });
        Captured {
            locals: out,
            spawns,
        }
    }

    /// May `was` become `now`: does `now` read what `was` does, but for numbers and truth values in variables that
    /// nothing captures (module docs)?
    pub fn allow(&self, cx: &Ctx, was: Option<&Expr>, now: Option<&Expr>) -> bool {
        let said = |e: Option<&Expr>| {
            let mut out = FxHashSet::default();
            let Some(e) = e else { return out };
            each_read(e, &mut |r| {
                let (root, fields) = path(r);
                let own = matches!(root, Root::Local(l) if !self.locals.contains(&l));
                let bare = |t: TyId| {
                    matches!(
                        cx.ty.kind(t),
                        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool
                    )
                };
                let bare =
                    bare(r.ty) || matches!(cx.ty.kind(r.ty), TyKind::Option(x, _) if bare(*x));
                if !own || !bare || !fields.is_empty() {
                    out.insert((root, fields));
                }
            });
            out
        };
        // (An argument of a spawned call that is worked out names no variable: `moves/going.rs`.)
        let worked_out =
            |e: Option<&Expr>| e.is_some_and(|e| matches!(e.kind, E::Lit(_) | E::Binary { .. }));
        let (was_said, now_said) = (said(was), said(now));
        was_said == now_said
            && (!self.spawns || was_said.is_empty() || worked_out(was) == worked_out(now))
    }
}

/// Is `finished`, of the finished program, what the check made of `checked`: did no pass write into it?
pub(crate) fn untouched(checked: &Expr, finished: &Expr) -> bool {
    let same = |a: &Expr, b: &Expr| untouched(a, b);
    match (&checked.kind, &finished.kind) {
        (E::Lit(a), E::Lit(b)) => a == b,
        (E::Local(a, m), E::Local(b, n)) => a == b && m == n,
        (E::Global(a), E::Global(b)) => a == b,
        (E::Cast(a), E::Cast(b)) | (E::WrapSome(a), E::WrapSome(b)) => same(a, b),
        (E::Call { callee: a, .. }, E::Call { callee: b, .. }) => {
            let of = |c: &Callee| match c {
                Callee::Intrinsic(i) => Some(*i),
                _ => None,
            };
            if let (Some(xs), Some(ys)) = (sides(checked), sides(finished)) {
                return xs.iter().zip(ys).all(|(x, y)| same(x, y));
            }
            match (length_of(checked), length_of(finished)) {
                (Some(x), Some(y)) => of(a) == of(b) && same(x, y),
                _ => false,
            }
        }
        (E::Unary { op, expr }, E::Unary { op: o, expr: x }) => op == o && same(expr, x),
        (
            E::Binary { op, lhs, rhs },
            E::Binary {
                op: o,
                lhs: l,
                rhs: r,
            },
        ) => op == o && same(lhs, l) && same(rhs, r),
        (
            E::Logical { op, lhs, rhs },
            E::Logical {
                op: o,
                lhs: l,
                rhs: r,
            },
        ) => op == o && same(lhs, l) && same(rhs, r),
        (
            E::Field { base, index, mode },
            E::Field {
                base: b,
                index: i,
                mode: m,
            },
        ) => index == i && mode == m && same(base, b),
        _ => false,
    }
}

/// `now` with the types of the finished program, where a field's object may have another than in the check: from
/// the expression it takes the place of, as finished.
fn finished(now: &Expr, was: &Expr) -> Option<Expr> {
    let mut out = now.clone();
    let mut all = true;
    let mut known = vec![];
    each_read(was, &mut |r| known.push(r));
    each_read_mut(&mut out, &mut |r| {
        if matches!(r.kind, E::Local(..)) {
            return;
        }
        let at = path(r);
        match known.iter().find(|k| path(k) == at) {
            Some(k) => {
                let spans = spans_of(r);
                *r = (*k).clone();
                put_spans(r, &mut spans.into_iter());
            }
            None => all = false,
        }
    });
    all.then_some(out)
}

/// The places of `e` and its parts, from the outside in.
pub(crate) fn spans_of(e: &Expr) -> Vec<Span> {
    let mut out = vec![];
    crate::visit_ref::exprs_in(e, &mut |e| out.push(e.span));
    out
}

fn put_spans(e: &mut Expr, to: &mut impl Iterator<Item = Span>) {
    if let Some(s) = to.next() {
        e.span = s;
    }
    match &mut e.kind {
        E::Field { base, .. } => put_spans(base, to),
        E::Call { args, .. } => args.iter_mut().for_each(|x| put_spans(x, to)),
        _ => {}
    }
}

/// Which of the reads of `e` can throw, by what `throws` says of a place: a proxy's trap may. Each with which of its
/// parts it is noted at. `None`: something else of it can.
pub(crate) fn throwing_reads(
    e: &Expr,
    throws: impl Fn(&Span) -> bool,
) -> Option<FxHashSet<(Path, usize)>> {
    let mut out = FxHashSet::default();
    let mut found = 0;
    each_read(e, &mut |r| {
        for (i, s) in spans_of(r).iter().enumerate() {
            if throws(s) {
                found += 1;
                out.insert((path(r), i));
            }
        }
    });
    let all = spans_of(e).iter().filter(|s| throws(s)).count();
    (all == found).then_some(out)
}

/// `e` with the module's variables it reads by the numbers `of` gives.
pub(crate) fn number(e: &mut Expr, of: &impl Fn(DefId) -> DefId) {
    fn root(e: &mut Expr, of: &impl Fn(DefId) -> DefId) {
        match &mut e.kind {
            E::Global(d) => *d = of(*d),
            E::Field { base, .. } => root(base, of),
            E::Call { args, .. } => args.iter_mut().for_each(|x| root(x, of)),
            _ => {}
        }
    }
    each_read_mut(e, &mut |r| root(r, of));
}

/// Is `true` or `false` written in `e`? What runs may have been decided by it.
pub(crate) fn says_truth(e: &Expr) -> bool {
    let mut says = false;
    crate::visit_ref::exprs_in(e, &mut |e| says |= matches!(e.kind, E::Lit(Lit::Bool(_))));
    says
}

/// Puts a mark in the place of each of `changed` in the finished body `f`, whose variables the check called `names`,
/// and what belongs there into `now`, by the mark's number ([`Unmark`]). `Err`: a pass wrote into one, or it isn't there; a
/// `copy` for some calls (`crate::call_copies`) has none of what was cut out of it.
pub(crate) fn mark(
    f: &mut FnDef,
    names: &[String],
    changed: &[Changed],
    copy: bool,
    now: &mut Vec<Expr>,
) -> Result<(), String> {
    let same_names = f.body.locals.len() >= names.len()
        && (f.body.locals.iter().zip(names)).all(|(l, n)| l.name == *n || n.starts_with('<'));
    if !same_names {
        return Err("the finished function has other variables".into());
    }
    let mut marks = Marks {
        changed,
        first: now.len(),
        now: vec![None; changed.len()],
        other: false,
    };
    crate::visit::block(&mut f.body.block, &mut marks);
    let all: Option<Vec<Expr>> = (marks.now.into_iter().zip(changed))
        .map(|(found, c)| found.or_else(|| copy.then(|| c.now.clone())))
        .collect();
    match all {
        Some(all) if !marks.other => {
            now.extend(all);
            Ok(())
        }
        _ => Err("an expression is not in the finished program as it was".into()),
    }
}

struct Marks<'a> {
    changed: &'a [Changed],
    /// The number of the first of these.
    first: usize,
    /// Each as finished, once it is found.
    now: Vec<Option<Expr>>,
    /// One stands for two that are no longer the same.
    other: bool,
}

impl crate::visit::VisitMut for Marks<'_> {
    fn expr(&mut self, e: &mut Expr) {
        let there = |c: &Changed| c.was.span == e.span && c.was.ty == e.ty;
        let is = |c: &Changed| there(c) && untouched(&c.was, e);
        let mut found = self.changed.iter().enumerate().filter(|(_, c)| is(c));
        let Some((i, c)) = found.next() else {
            // One of these that a pass wrote into would stay as it is. (A comparison of values that may be none
            // is a match with others at its place.)
            let kind = std::mem::discriminant(&e.kind);
            let literal = matches!(e.kind, E::Lit(_));
            let written = |c: &Changed| there(c) && std::mem::discriminant(&c.was.kind) == kind;
            self.other |= !literal && self.changed.iter().any(written);
            return;
        };
        self.other |= found.any(|(_, o)| !untouched(&o.now, &c.now));
        match finished(&c.now, e) {
            Some(now) => self.now[i] = Some(now),
            None => self.other = true,
        }
        e.kind = E::Lit(Lit::Int(U128::new(MARK - (self.first + i) as u128)));
    }
}

/// The first mark's value: no program has it, as no integer type does.
const MARK: u128 = u128::MAX;

/// Puts the expressions in where [`mark`] left their numbers.
pub(crate) struct Unmark<'a>(pub &'a [Expr]);

impl crate::visit::VisitMut for Unmark<'_> {
    fn expr(&mut self, e: &mut Expr) {
        if let E::Lit(Lit::Int(n)) = e.kind {
            if let Some(now) = self
                .0
                .get((MARK - n.get()).min(usize::MAX as u128) as usize)
            {
                *e = now.clone();
            }
        }
    }
}

/// Puts a mark in the place of each of the values `changed` gives a field of a literal in the finished body `f`, before
/// and after, and the values after into `now` ([`mark`]). `Err`: a literal isn't there as the check left it (in
/// a `copy` it may be gone, as in [`mark`]).
pub(crate) fn give(
    f: &mut FnDef,
    changed: &[(Given, Given)],
    copy: bool,
    now: &mut Vec<Expr>,
) -> Result<(), String> {
    let mut give = Give {
        changed,
        found: vec![0; changed.len()],
        other: false,
        now,
    };
    crate::visit::block(&mut f.body.block, &mut give);
    let there = |n: &usize| *n == 1 || copy && *n == 0;
    match give.other || !give.found.iter().all(there) {
        true => Err("a literal is not in the finished program as it was".into()),
        false => Ok(()),
    }
}

struct Give<'a> {
    changed: &'a [(Given, Given)],
    /// How often each was found.
    found: Vec<usize>,
    other: bool,
    now: &'a mut Vec<Expr>,
}

impl crate::visit::VisitMut for Give<'_> {
    fn expr(&mut self, e: &mut Expr) {
        let span = e.span;
        let E::AdtLit { fields, .. } = &mut e.kind else {
            return;
        };
        for (i, (was, now)) in self.changed.iter().enumerate() {
            if was.literal != span {
                continue;
            }
            let as_was = |x: &Expr| match (inside(&was.value), inside(x)) {
                (Some(a), Some(b)) => untouched(a, b),
                (None, None) => absent(x),
                _ => false,
            };
            let there = fields.len() == was.fields && fields.get(was.at).is_some_and(as_was);
            if !there {
                self.other = true;
                continue;
            }
            self.found[i] += 1;
            let field = &mut fields[was.at];
            self.now.push(Expr {
                ty: field.ty,
                ..now.value.clone()
            });
            field.kind = E::Lit(Lit::Int(U128::new(MARK - (self.now.len() as u128 - 1))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir::{Block, Body, Stmt, StmtKind};

    fn at(lo: u32) -> Span {
        Span {
            file: velt_common::FileId(0),
            lo,
            hi: lo + 5,
        }
    }

    /// `n op by` at `lo`, where `n` is the function's first variable.
    fn of_n(op: BinOp, by: u128, lo: u32) -> Expr {
        let e = |kind, lo| Expr {
            kind,
            ty: TyId(1),
            span: at(lo),
        };
        let n = e(E::Local(LocalId(0), UseMode::Copy), lo + 10);
        let by = e(E::Lit(Lit::Int(U128::new(by))), lo + 20);
        e(
            E::Binary {
                op,
                lhs: Box::new(n),
                rhs: Box::new(by),
            },
            lo,
        )
    }

    fn function(all: &[Expr]) -> FnDef {
        let stmts = (all.iter())
            .map(|e| Stmt {
                kind: StmtKind::Expr(e.clone()),
                span: e.span,
            })
            .collect();
        FnDef {
            name: "f".into(),
            generics: 0,
            params: vec![],
            ret: TyId(0),
            is_async: false,
            is_generator: false,
            self_ty: None,
            captures: vec![],
            shares_captures: false,
            let_go: vec![],
            body: Body {
                locals: vec![],
                block: Block {
                    stmts,
                    value: None,
                    span: at(0),
                },
            },
            throws: None,
            span: at(0),
        }
    }

    /// A pass that copied an expression and wrote into one of the two: the new one doesn't take the place of one alone.
    #[test]
    fn an_expression_written_into_at_the_same_place_is_not_passed_over() {
        let changed = [Changed {
            was: of_n(BinOp::Mul, 2, 100),
            now: of_n(BinOp::Add, 2, 100),
            throws: vec![],
        }];
        let marked = |all: &[Expr]| mark(&mut function(all), &[], &changed, false, &mut vec![]);
        let was = of_n(BinOp::Mul, 2, 100);
        assert_eq!(marked(&[was.clone(), was.clone()]), Ok(()));
        assert_eq!(marked(&[was.clone(), of_n(BinOp::Mul, 3, 200)]), Ok(()));
        assert!(marked(&[was, of_n(BinOp::Mul, 3, 100)]).is_err());
    }
}
