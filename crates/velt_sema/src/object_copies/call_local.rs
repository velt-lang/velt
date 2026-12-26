//! Record copies that only live during a call (#379, sigx's `serializeAttrs(meta)`): a copy
//! that is the argument of a direct call, to a parameter the callee only reads and never lets
//! escape. The copy is gone when the call returns, and nothing but the callee's reads ever sees
//! it, so no identity test can tell it from the original, and the only writes that can are the
//! ones that run during the call: inside the bodies the call may run ([`CallLocal::runs`]).
//!
//! - **The call.** `f(…, copy, …)` with `f` a declared function (`Callee::Def`), and the
//!   arguments after the copy run no code (`effects::may_change_memory`), so nothing writes the
//!   original between the copy and the call. A copy whose source is another copy at the same
//!   span (`x as Record<…>` widened again for the parameter) goes with it.
//! - **The parameter only reads** ([`reads_only`]): every use of it is a field or element read,
//!   an argument of an intrinsic that reads it, or an argument passed on to a parameter that only
//!   reads in turn; or a use of a value of a plain type (a number, a string, a union of those)
//!   read out of it. A test of a field for `null` reads it (std's `Record` tests whether it has
//!   made its map, at its first write, then reads the field narrowed). A `const` that
//!   borrows a place in it (`const off = m.seqOff`) is judged as the parameter is. It is not
//!   captured, assigned, returned, stored, compared or made dynamic.
//! - **What the call may run** ([`reach`]): the callee, the functions it calls directly, and the
//!   closures and functions given as arguments, where a call through a function value is a call
//!   through a function-typed parameter of the function making it that nothing assigns (so its
//!   value is one of those; a parameter the body or a closure in it may reassign is unknown).
//!   Any other call through a value, an interface or class method slot, an operation on
//!   `any`, an async function or a generator makes the set unknown: the copy is checked as any
//!   other. So does a value given to std or an intrinsic whose own code may run there, a getter,
//!   `toString`, `toJSON` or a generator's body ([`Reach::outside`]).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalDef, LocalId,
    PassMode, Pat, PatKind, Stmt, StmtKind as S, TyId, TyKind, UseMode,
};
use crate::visit_ref::{self, Visit};

/// The record copies passed straight to a call whose parameter only reads them, by span, with
/// the spans of the function bodies the call may run.
#[derive(Default)]
pub(super) struct CallLocal {
    runs: FxHashMap<Span, Vec<Span>>,
}

impl CallLocal {
    /// Find them among the copies at `spans`.
    pub(super) fn new(cx: &mut Ctx, spans: &[Span]) -> Self {
        if spans.is_empty() {
            return Self::default();
        }
        let wanted: FxHashSet<Span> = spans.iter().copied().collect();
        let mut sites = Sites {
            wanted: &wanted,
            calls: vec![],
        };
        for i in cx.defs_holding(spans.iter().copied()) {
            if let Some(Some(Def::Fn(f))) = cx.defs.get(i) {
                visit_ref::block(&f.body.block, &mut sites);
            }
        }
        // The copy's own construction calls helpers with arguments at its span too: the call it
        // is passed to is the one around them.
        let all = sites.calls;
        let inner = |c: &Call| {
            let within = |a: Span, b: Span| a != b && b.lo <= a.lo && a.hi <= b.hi;
            all.iter().any(|o| o.span == c.span && within(c.at, o.at))
        };
        let calls: Vec<&Call> = all.iter().filter(|c| !inner(c)).collect();
        let mut memo = Memo::default();
        let mut runs: FxHashMap<Span, Vec<Span>> = FxHashMap::default();
        let mut refused: FxHashSet<Span> = FxHashSet::default();
        // A copy converts the expression at its span, so a copy at an argument's span is made
        // by that argument (the copy of `x as R` widened again for the parameter too). A span
        // in several bodies (a body checked per instance) is accepted only where every one is.
        for c in calls {
            let known = !c.others.iter().any(|&t| fn_ty(cx, t));
            let ok =
                known && c.pure_after && reads_only(cx, (c.callee, &c.targs), c.param, &mut memo);
            match ok.then(|| reach(cx, c.callee, &c.given)).flatten() {
                Some(bodies) if !refused.contains(&c.span) => {
                    runs.entry(c.span).or_default().extend(bodies);
                }
                _ => {
                    refused.insert(c.span);
                    runs.remove(&c.span);
                }
            }
        }
        CallLocal { runs }
    }

    /// The bodies the call a copy at `span` is passed to may run, if it is such a copy.
    pub(super) fn runs(&self, span: Span) -> Option<&[Span]> {
        self.runs.get(&span).map(Vec::as_slice)
    }
}

/// The bodies the call the record copy at `span` is passed to may run, if it is a copy that only
/// lives during a call; the copies of the program found once (`cache`).
pub(super) fn during(
    cx: &mut Ctx,
    cache: &mut Option<CallLocal>,
    copies: &[super::Copy],
    span: Span,
) -> Option<Vec<Span>> {
    if cache.is_none() {
        let spans: Vec<Span> = (copies.iter())
            .filter(|c| c.record && !c.generic && c.span != Span::DUMMY)
            .map(|c| c.span)
            .collect();
        *cache = Some(CallLocal::new(cx, &spans));
    }
    cache.as_ref()?.runs(span).map(<[Span]>::to_vec)
}

/// Is `at` inside one of `bodies`?
pub(super) fn inside(at: Span, bodies: &[Span]) -> bool {
    bodies
        .iter()
        .any(|b| b.file == at.file && b.lo <= at.lo && at.hi <= b.hi)
}

/// A call with a wanted copy as an argument.
struct Call {
    span: Span,
    /// The call's own span.
    at: Span,
    callee: DefId,
    /// The callee's type arguments.
    targs: Vec<TyId>,
    param: usize,
    /// The arguments after it run no code.
    pure_after: bool,
    /// The closures and functions the call's arguments give.
    given: Vec<DefId>,
    /// The types of the other arguments: a function value among them is not known.
    others: Vec<TyId>,
}

struct Sites<'a> {
    wanted: &'a FxHashSet<Span>,
    calls: Vec<Call>,
}

impl Visit for Sites<'_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call {
            callee: Callee::Def(d, targs),
            args,
        } = &e.kind
        else {
            return;
        };
        // The copies an argument makes: at its span, or at a span around it inside the call (the
        // argument `x as R` is the copy of `x` as `R`, widened again for the parameter).
        let made = |a: &Expr, w: &Span| {
            let around = |o: Span, i: Span| o.file == i.file && o.lo <= i.lo && i.hi <= o.hi;
            *w == a.span || (around(*w, a.span) && around(e.span, *w) && *w != e.span)
        };
        for (i, a) in args.iter().enumerate() {
            for &w in self.wanted.iter().filter(|w| made(a, w)) {
                self.push(e, (*d, targs), args, i, w);
            }
        }
    }
}

impl Sites<'_> {
    /// The call `e` of `d` at `targs` with the copy at `span` as its argument `i`.
    fn push(
        &mut self,
        e: &Expr,
        (d, targs): (DefId, &[TyId]),
        args: &[Expr],
        i: usize,
        span: Span,
    ) {
        {
            self.calls.push(Call {
                span,
                at: e.span,
                callee: d,
                targs: targs.to_vec(),
                param: i,
                // Making a closure runs none of its code; `reach` follows the calls of it.
                pure_after: !(args[i + 1..].iter())
                    .any(|a| given(a).is_none() && crate::effects::may_change_memory(a)),
                given: args.iter().filter_map(given).collect(),
                others: (args.iter())
                    .filter(|a| given(a).is_none())
                    .map(|a| a.ty)
                    .collect(),
            });
        }
    }
}

/// The functions the record copy at `span` is given to straight, each with the parameter.
pub(super) fn params_given(cx: &Ctx, span: Span) -> Vec<(DefId, usize)> {
    let wanted: FxHashSet<Span> = std::iter::once(span).collect();
    let mut sites = Sites {
        wanted: &wanted,
        calls: vec![],
    };
    for i in cx.defs_holding(std::iter::once(span)) {
        if let Some(Some(Def::Fn(f))) = cx.defs.get(i) {
            visit_ref::block(&f.body.block, &mut sites);
        }
    }
    sites.calls.iter().map(|c| (c.callee, c.param)).collect()
}

/// The function a call's argument gives, if it is a closure or a function.
fn given(a: &Expr) -> Option<DefId> {
    match &a.kind {
        E::Closure(c) => Some(*c),
        E::FnRef(f, _) => Some(*f),
        // Given to an optional function parameter.
        E::WrapSome(x) => given(x),
        _ => None,
    }
}

/// The local `e` reads, also through `x!` or a narrowed optional (a function value called).
fn local_of(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, _) => Some(*l),
        E::UnwrapSome(x, _) | E::WrapSome(x) => local_of(x),
        _ => None,
    }
}

pub(super) fn fn_def<'a>(cx: &'a Ctx, d: DefId) -> Option<&'a FnDef> {
    match cx.defs.get(d.0 as usize) {
        Some(Some(Def::Fn(f))) => Some(f),
        _ => None,
    }
}

/// The memo of [`reads_only`]: per function, its type arguments and the parameter.
#[derive(Default)]
pub(super) struct Memo {
    known: FxHashMap<(DefId, Vec<TyId>, usize), bool>,
    /// The keys in the order they were asked about.
    log: Vec<(DefId, Vec<TyId>, usize)>,
}

/// Does function `d`, at type arguments `targs`, only read its parameter `param` (module docs)?
/// Memoized; a function being asked about counts as reading only, so recursion is judged by its
/// other uses. When it turns out not to, what was found while it was asked about may rest on
/// that and is forgotten.
pub(super) fn reads_only(
    cx: &mut Ctx,
    (d, targs): (DefId, &[TyId]),
    param: usize,
    memo: &mut Memo,
) -> bool {
    let key = (d, targs.to_vec(), param);
    if let Some(&r) = memo.known.get(&key) {
        return r;
    }
    memo.known.insert(key.clone(), true);
    let mark = memo.log.len();
    memo.log.push(key.clone());
    let r = reads_only_now(cx, (d, targs), param, memo);
    if !r {
        for k in memo.log.drain(mark..) {
            memo.known.remove(&k);
        }
        memo.known.insert(key, false);
    }
    r
}

fn reads_only_now(
    cx: &mut Ctx,
    (d, targs): (DefId, &[TyId]),
    param: usize,
    memo: &mut Memo,
) -> bool {
    let Some(f) = fn_def(cx, d) else {
        return false;
    };
    // A closure's captures are its leading parameters; `param` counts the written ones.
    let Some(p) = f.params.get(f.captures.len() + param) else {
        return false;
    };
    let local = p.local;
    let declared = f.body.locals.get(local.0 as usize);
    if !matches!(p.mode, PassMode::Borrow | PassMode::Copy) || declared.is_none_or(|l| l.mutable) {
        return false;
    }
    let mut uses = Uses {
        locals: vec![local],
        defs: &f.body.locals,
        total: 0,
        good: vec![],
        bad: false,
        closures: vec![],
    };
    visit_ref::block(&f.body.block, &mut uses);
    let captured = uses.closures.iter().any(|&c| {
        fn_def(cx, c).is_none_or(|cf| {
            cf.captures
                .iter()
                .any(|cap| uses.locals.contains(&cap.outer))
        })
    });
    if uses.bad || captured {
        return false;
    }
    let Uses { total, good, .. } = uses;
    let mut seen = 0;
    for (ty, how) in good {
        let ty = cx.subst(ty, targs);
        let fine = match how {
            How::Read => true,
            How::Plain => plain(cx, ty),
            How::Passed(callee, inner, i) => {
                let inner: Vec<TyId> = inner.iter().map(|&t| cx.subst(t, targs)).collect();
                plain(cx, ty) || reads_only(cx, (callee, &inner), i, memo)
            }
        };
        if !fine {
            return false;
        }
        seen += 1;
    }
    seen == total
}

/// How a use of the parameter may be fine.
enum How {
    /// A read that keeps nothing (an intrinsic reading it, a `for...of` over it).
    Read,
    /// Fine when the value is of a plain type.
    Plain,
    /// Passed to parameter `.2` of function `.0` at type arguments `.1`: fine when that one only
    /// reads too.
    Passed(DefId, Vec<TyId>, usize),
}

/// The uses of one parameter in a body.
struct Uses<'a> {
    /// The parameter, and the `const`s that borrow a place in it.
    locals: Vec<LocalId>,
    /// The body's locals.
    defs: &'a [LocalDef],
    /// Uses of those (`Local` nodes).
    total: u32,
    /// The uses whose context may be fine, each with the type of the place used.
    good: Vec<(TyId, How)>,
    /// A use that is never fine.
    bad: bool,
    closures: Vec<DefId>,
}

impl Uses<'_> {
    /// Is `e` a place rooted at the parameter (`p`, `p.a`, `p[k]`)?
    fn rooted(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Local(l, _) => self.locals.contains(l),
            E::Field { base, .. } | E::Index { base, .. } => self.rooted(base),
            E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Upcast(x) => self.rooted(x),
            _ => false,
        }
    }

    /// `const l = x` of a rooted place `x`, borrowed: another name of the place, whose uses are
    /// judged as the parameter's. False when `l` holds a value of its own or may be assigned.
    fn names(&mut self, p: &Pat, x: &Expr) -> bool {
        let PatKind::Binding(l, UseMode::Borrow) = p.kind else {
            return false;
        };
        let fixed =
            (self.defs.get(l.0 as usize)).is_some_and(|d| !(d.mutable || d.boxed || d.weak));
        let named = fixed && place_mode(x) == Some(UseMode::Borrow);
        if named {
            self.good.push((x.ty, How::Read));
            self.locals.push(l);
        }
        named
    }

    /// A rooted place `c` used where only a plain value may be.
    fn plain_use(&mut self, c: &Expr) {
        self.good.push((c.ty, How::Plain));
    }

    /// A rooted place `c` used by a parent of kind `parent`.
    fn classify(&mut self, parent: &Expr, i: usize, c: &Expr) {
        match place_mode(c) {
            Some(UseMode::BorrowMut) => self.bad = true,
            Some(UseMode::Move) => return self.plain_use(c),
            _ => {}
        }
        match &parent.kind {
            E::Call {
                callee: Callee::Def(d, targs),
                ..
            } => self.good.push((c.ty, How::Passed(*d, targs.clone(), i))),
            E::Call {
                callee: Callee::Intrinsic(x),
                ..
            } if !crate::effects::runs_user_code(*x) && !keeps(*x) => {
                self.good.push((c.ty, How::Read))
            }
            // `p.f == null` / `!= null` (a match of its scrutinee on `null` or not, binding
            // nothing; std's `Record` tests whether it has made its map yet): whether a value is
            // there, which keeps nothing and tells no two values apart.
            E::Match { arms, .. }
                if arms.iter().all(|a| a.guard.is_none() && tests_only(&a.pat)) =>
            {
                self.good.push((c.ty, How::Read))
            }
            // Compared, stored, converted, returned out of an expression: only a plain value.
            _ => self.plain_use(c),
        }
    }
}

/// Is `p` a pattern that only tests whether an option holds a value (`null`, not `null`, or
/// anything), binding nothing?
fn tests_only(p: &Pat) -> bool {
    match &p.kind {
        PatKind::Wildcard | PatKind::None => true,
        PatKind::Some(inner) => matches!(inner.kind, PatKind::Wildcard),
        _ => false,
    }
}

/// Does intrinsic `i` keep its argument, or tell it apart by identity: a share of it, a key or
/// hash of it, an identity test, or its address as a value?
fn keeps(i: crate::hir::Intrinsic) -> bool {
    use crate::hir::Intrinsic as I;
    matches!(
        i,
        I::Share
            | I::Hash
            | I::HashBySecret
            | I::KeyEq
            | I::KeyOf
            | I::KeyWrite
            | I::IncludesEq
            | I::Same
            | I::SameValue
            | I::LooseEq
            | I::PromiseSame
            | I::WeakMapSet
            | I::PtrToAddress
            | I::ExportedAddress
    )
}

/// The use mode of a place expression.
fn place_mode(e: &Expr) -> Option<UseMode> {
    match &e.kind {
        E::Local(_, m) | E::Field { mode: m, .. } | E::Index { mode: m, .. } => Some(*m),
        E::UnwrapSome(_, m) | E::UnwrapVariant { mode: m, .. } => Some(*m),
        _ => None,
    }
}

/// The direct sub-expressions of `e`, with their position among a call's arguments.
fn kids<'e>(e: &'e Expr) -> Vec<(usize, &'e Expr)> {
    let one = |x: &'e Expr| vec![(0, x)];
    match &e.kind {
        E::Unary { expr: x, .. }
        | E::Cast(x)
        | E::Await(x)
        | E::WrapSome(x)
        | E::Downcast(x)
        | E::ToDyn { expr: x, .. }
        | E::Throw(x) => one(x),
        E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => vec![(0, lhs), (1, rhs)],
        E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
            vec![(0, place), (1, value)]
        }
        E::Call { callee, args } => {
            let mut v: Vec<(usize, &Expr)> = args.iter().enumerate().collect();
            if let Callee::Indirect(c) = callee {
                v.push((usize::MAX, c));
            }
            v
        }
        E::If { cond, then, els } => vec![(0, cond), (1, then), (2, els)],
        E::AdtLit { fields: xs, .. }
        | E::Variant { args: xs, .. }
        | E::ArrayLit(xs)
        | E::Tuple(xs)
        | E::New { args: xs, .. } => xs.iter().enumerate().collect(),
        E::Match { scrutinee, .. } => one(scrutinee),
        E::Block(b) => b.value.as_deref().map_or(vec![], one),
        // Projections are judged where the whole place is used.
        _ => vec![],
    }
}

impl Visit for Uses<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(l, _) if self.locals.contains(l) => self.total += 1,
            E::Closure(c) => self.closures.push(*c),
            // A write into the place, also of a plain value (`q.n = 1` with `const q = p.f`).
            E::Assign { place, .. } | E::CompoundAssign { place, .. } if self.rooted(place) => {
                self.bad = true;
            }
            _ => {}
        }
        // The index of `p[p.k]` is a use inside a projection: not counted as fine.
        if self.rooted(e) {
            return;
        }
        for (i, c) in kids(e) {
            if self.rooted(c) {
                self.classify(e, i, c);
            }
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Expr(x) if self.rooted(x) => self.good.push((x.ty, How::Read)),
            S::Let { init: Some(x), .. } | S::Return(Some(x)) if self.rooted(x) => {
                self.plain_use(x)
            }
            S::If { cond: x, .. } | S::While { cond: x, .. } if self.rooted(x) => self.plain_use(x),
            S::ForOf { iter, .. } if self.rooted(iter) => match place_mode(iter) {
                Some(UseMode::Borrow | UseMode::Copy) => self.good.push((iter.ty, How::Read)),
                _ => self.bad = true,
            },
            S::LetPat { pat, init } if self.rooted(init) && !self.names(pat, init) => {
                self.plain_use(init)
            }
            _ => {}
        }
    }
}

/// Is `t` a value with no object inside: a number, a string, a boolean, a literal, or a union
/// or optional of those?
fn plain(cx: &mut Ctx, t: TyId) -> bool {
    match cx.ty.kind(t).clone() {
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Literal(_)
        | TyKind::Symbol => true,
        TyKind::Option(x, _) => plain(cx, x),
        _ => cx
            .union_members(t)
            .is_some_and(|ms| ms.into_iter().all(|m| plain(cx, m))),
    }
}

/// The spans of the bodies a call of `callee` given the functions `given` may run, or `None`
/// when that is not known (module docs).
pub(super) fn reach(cx: &Ctx, callee: DefId, given: &[DefId]) -> Option<Vec<Span>> {
    let mut todo: Vec<DefId> = vec![callee];
    todo.extend(given.iter().copied());
    let mut done: FxHashSet<DefId> = FxHashSet::default();
    let mut bodies = vec![];
    while let Some(d) = todo.pop() {
        if !done.insert(d) {
            continue;
        }
        let f = match cx.defs.get(d.0 as usize) {
            Some(Some(Def::Fn(f))) => f,
            // A C function runs no code of the program but the callbacks it is given (checked
            // where it is called, `Reach::passed`); so does one declared by a native package,
            // which has no definition here (`exit$exit`).
            Some(Some(Def::ExternFn(_))) | Some(None) => continue,
            _ => return None,
        };
        // Never the callee itself (an async function's or generator's parameters are owned, which
        // `reads_only` refuses); a function the call reaches can be one, and part of its body
        // runs later, on a turn or `next()` this set does not follow.
        if f.is_async || f.is_generator {
            return None;
        }
        // A declared function's `span` is its signature (with the parameter defaults); a
        // closure's holds its body too.
        bodies.extend([f.span, f.body.block.span]);
        // A parameter the body (or a closure capturing it) may assign holds what was assigned,
        // not only what the callers gave: a call through it is unknown. Not
        // `LocalDef::mutable`: mutation inference also sets it on a callback parameter whose
        // calls may write (weak evidence), which would make most callbacks unknown.
        let mut rebound = Rebound {
            cx,
            locals: FxHashSet::default(),
            all: false,
        };
        visit_ref::block(&f.body.block, &mut rebound);
        let written: FxHashSet<LocalId> = (f.params.iter().skip(f.captures.len()))
            .map(|p| p.local)
            .filter(|l| !rebound.all && !rebound.locals.contains(l))
            .collect();
        let std = (cx.try_fn(d)).is_some_and(|i| cx.scopes[i.module].is_std);
        let mut r = Reach {
            cx,
            std,
            params: &written,
            calls: vec![],
            inits: vec![],
            unknown: false,
        };
        visit_ref::block(&f.body.block, &mut r);
        if r.unknown {
            return None;
        }
        todo.extend(r.calls);
        bodies.extend(r.inits);
    }
    Some(bodies)
}

/// The locals a body may assign (`reach`): assignment places, and everything a closure in it
/// captures (the closure may assign it).
struct Rebound<'a> {
    cx: &'a Ctx<'a>,
    locals: FxHashSet<LocalId>,
    /// A closure whose captures are not known.
    all: bool,
}

impl Visit for Rebound<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                self.locals.extend(local_of(place));
            }
            E::Closure(c) => match fn_def(self.cx, *c) {
                Some(cf) => self.locals.extend(cf.captures.iter().map(|cap| cap.outer)),
                None => self.all = true,
            },
            _ => {}
        }
    }
}

/// The calls one body makes (`reach`).
struct Reach<'a> {
    cx: &'a Ctx<'a>,
    /// The body is std's: what it is given was judged where the program calls it.
    std: bool,
    /// The function's written parameters: a call through one of them calls what its callers give.
    params: &'a FxHashSet<LocalId>,
    calls: Vec<DefId>,
    /// The field initializers its `new`s run, which are in no function's body.
    inits: Vec<Span>,
    unknown: bool,
}

impl Visit for Reach<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call { callee, args } => {
                match callee {
                    Callee::Def(d, _) => {
                        self.calls.push(*d);
                        let info = self.cx.try_fn(*d);
                        if info.is_some_and(|i| self.cx.scopes[i.module].is_std) {
                            self.outside(args);
                        }
                    }
                    Callee::Indirect(c) if self.param(c) => {}
                    Callee::Intrinsic(Intrinsic::Share) => {}
                    Callee::Intrinsic(i) if !crate::effects::runs_user_code(*i) => {
                        self.outside(args)
                    }
                    _ => self.unknown = true,
                }
                self.passed(args);
            }
            // `new` runs the constructor and the field initializers.
            E::New { def, args, .. } => {
                let Some(a) = self.cx.adt(*def) else {
                    self.unknown = true;
                    return;
                };
                // Dropping it runs its `[Symbol.dispose]`.
                self.unknown |= a.methods.keys().any(|m| m.contains("ispose"));
                self.calls.extend(a.ctor);
                let inits = (a.fields.iter().filter_map(|f| f.default.as_ref()))
                    .chain(a.redefined.iter().filter_map(|r| r.init.as_ref()));
                for x in inits {
                    self.inits.push(x.span);
                    visit_ref::expr(x, self);
                }
                self.passed(args);
            }
            E::Await(_) => self.unknown = true,
            _ => {}
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        if let S::ForOf { iter, .. } = &s.kind {
            self.outside(std::slice::from_ref(iter));
        }
    }
}

impl Reach<'_> {
    /// The values `args` given to std or an intrinsic: unknown when reading one may run code of
    /// the program (functions given are looked at by [`Self::passed`]).
    fn outside(&mut self, args: &[Expr]) {
        self.unknown |= !self.std
            && (args.iter()).any(|a| !is_fn(self.cx, a) && !quiet(self.cx, a.ty, &mut vec![]));
    }

    /// Is `c` one of the function's own parameters (also optional, called as `f?.()`)?
    fn param(&self, c: &Expr) -> bool {
        local_of(c).is_some_and(|l| self.params.contains(&l))
    }

    /// A function value passed on is one the callee may call: known only when it is a closure,
    /// a function, or one of this function's own parameters.
    fn passed(&mut self, args: &[Expr]) {
        for a in args {
            if let Some(g) = given(a) {
                self.calls.push(g);
            } else if is_fn(self.cx, a) && !self.param(a) {
                self.unknown = true;
            }
        }
    }
}

/// Does reading a `t` and all it holds (`JSON.stringify`, `join`, `for...of`) run no code of the
/// program? Not where it may hold an instance of a class of the program's, an object with methods,
/// accessors or functions, a value typed by an interface or `any`, or an iterator.
fn quiet(cx: &Ctx, t: TyId, seen: &mut Vec<TyId>) -> bool {
    if seen.contains(&t) {
        return true;
    }
    seen.push(t);
    let kind = cx.ty.kind(t);
    let held = match kind {
        TyKind::Dyn(..) | TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Param(_) => {
            return false
        }
        TyKind::Adt(d, args) => {
            let container = ["Record", "Map", "Set"];
            if container.iter().any(|n| cx.prelude_adt(n) == Some(*d)) {
                args.clone()
            } else if let Some(e) = cx.enum_info(*d) {
                (e.variants.iter().flat_map(|v| v.payload.iter().copied()))
                    .chain(args.iter().copied())
                    .collect()
            } else if let Some((base, _)) = cx.record_view(t) {
                vec![base]
            } else {
                match cx.adt(*d) {
                    // A class of std that nothing extends (`RegExp`, `Atomic`) has std's methods
                    // only: they run what it holds. A generator holds its body.
                    Some(a)
                        if match cx.scopes[a.module].is_std {
                            true => {
                                !cx.is_generator_class(*d)
                                    && (a.kind != AdtKind::Class || !cx.has_subclass(*d))
                            }
                            false => a.kind != AdtKind::Class && a.methods.is_empty(),
                        } =>
                    {
                        (a.fields.iter().map(|f| f.ty))
                            .chain(args.iter().copied())
                            .filter(|&f| !matches!(cx.ty.kind(f), TyKind::Param(_)))
                            .collect()
                    }
                    _ => return false,
                }
            }
        }
        k => crate::types::contents(k),
    };
    held.into_iter().all(|p| quiet(cx, p, seen))
}

/// Is `e` a function value (of a function or closure type, also optional)?
fn is_fn(cx: &Ctx, e: &Expr) -> bool {
    fn_ty(cx, e.ty)
}

fn fn_ty(cx: &Ctx, t: TyId) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    matches!(cx.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_))
}
