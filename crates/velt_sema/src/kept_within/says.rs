//! What a body says to the rest of the program, for an edit that says nothing new ([`super`]).
//!
//! Two lists of numbers. **Its own**: every object, function and array it makes, calls, gives on, stores or
//! returns, each expression as a whole with the variables it names, and what it reads and writes of captured
//! variables, of the module's and of fields. Two versions of a body have the same own list or the passes are asked.
//! **In common**: what it does with numbers, truth values and texts that the program as a whole is asked
//! about: the types it converts, the fields it reads one from, the functions of std it calls with them. An edit may say
//! one more or one less where another body says it too.
//!
//! What is in neither list is a body's own business: numbers and texts in variables nothing captures, and the
//! order, the conditions and the places of it all. The passes that go by those are run again for the body.

use std::fmt::Debug;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use super::plain::{bare, plain_pat, texts, LENGTHS, QUIET, TASKS};
use crate::ctx::Ctx;
use crate::hir::{
    BinOp, Block, Callee, Conversion, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Lit,
    LocalId, Pat, PatKind, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::kept_literals::hidden_place;

/// What one body says, each list in order.
#[derive(Default, PartialEq, Eq)]
pub(super) struct Said {
    pub own: Vec<u64>,
    pub common: Vec<u64>,
}

/// A body: a function's, or the value of a module constant.
#[derive(Clone, Copy)]
pub(super) enum Of<'a> {
    Fn(&'a FnDef),
    Init(&'a Expr),
}

/// The name of a variable the check makes for the object of `o.n += 1`.
const RECEIVER: &str = "<receiver>";

/// Does a call of this function's throw?
type Throws<'a> = &'a dyn Fn(DefId) -> bool;

/// Does this function keep to what it is given (`super::calm`)?
type Keeps<'a> = &'a dyn Fn(DefId) -> bool;

/// What `body` says; `Err`: something in it goes by more than these lists tell.
pub(super) fn of(
    cx: &Ctx,
    body: Of,
    (throws, calm): (Throws, Keeps),
) -> Result<Said, &'static str> {
    let mut w = Walk::new(cx, throws, calm);
    match body {
        Of::Fn(f) => w.function(f),
        Of::Init(e) => {
            let (code, _) = w.expr(e);
            w.own(("value", code));
        }
    }
    if let Some(why) = w.refused {
        return Err(why);
    }
    let mut own = w.own;
    own.extend(w.once);
    own.sort_unstable();
    let mut common: Vec<u64> = w.common.into_iter().collect();
    common.sort_unstable();
    Ok(Said { own, common })
}

/// What `f` says in common, of a body that says more than the lists tell too.
pub(super) fn in_common(cx: &Ctx, f: &FnDef) -> Vec<u64> {
    let mut w = Walk::new(cx, &|_| false, &|_| true);
    w.function(f);
    w.common.into_iter().collect()
}

fn hash(x: impl Hash) -> u64 {
    let mut h = FxHasher::default();
    x.hash(&mut h);
    h.finish()
}

struct Walk<'a, 'm> {
    cx: &'a Ctx<'m>,
    throws: Throws<'a>,
    calm: Keeps<'a>,
    /// What each variable is called here: its name and type, and how many of these there were before it.
    codes: Vec<u64>,
    /// The variables that a closure sees too.
    seen: FxHashSet<LocalId>,
    own: Vec<u64>,
    /// Those of its own that it may say more than once: a call that makes and keeps nothing, a field written.
    once: FxHashSet<u64>,
    common: FxHashSet<u64>,
    /// How many `try` began, and the one it is in.
    tries: u32,
    within: u32,
    /// The variables that may be another name for what they begin with: never assigned, and no closure's.
    receivers: FxHashSet<LocalId>,
    refused: Option<&'static str>,
    /// It is a constructor: which of its fields it gives a value, and where, others ask.
    makes: bool,
}

/// A value's number, and whether it is no object, function or array: it carries nothing on.
type Value = (u64, bool);

impl<'a, 'm> Walk<'a, 'm> {
    fn new(cx: &'a Ctx<'m>, throws: Throws<'a>, calm: Keeps<'a>) -> Self {
        Walk {
            cx,
            throws,
            calm,
            codes: vec![],
            seen: FxHashSet::default(),
            own: vec![],
            once: FxHashSet::default(),
            common: FxHashSet::default(),
            tries: 0,
            within: 0,
            receivers: FxHashSet::default(),
            refused: None,
            makes: false,
        }
    }
}

impl Walk<'_, '_> {
    fn bare(&self, t: TyId) -> bool {
        bare(self.cx, t)
    }

    fn own(&mut self, what: impl Hash + Debug) {
        self.told(&what, hash(&what));
        self.own.push(hash(what));
    }

    fn once(&mut self, what: impl Hash + Debug) {
        self.told(&what, hash(&what));
        self.once.insert(hash(what));
    }

    fn common(&mut self, what: impl Hash + Debug) {
        self.told(&what, hash(&what));
        self.common.insert(hash(what));
    }

    /// For a debug compiler with `VELT_WITHIN_SAYS` set: what each number stands for.
    fn told(&self, what: &impl Debug, code: u64) {
        if cfg!(debug_assertions) && std::env::var_os("VELT_WITHIN_SAYS").is_some() {
            eprintln!("within: {code:x} {what:?}");
        }
    }

    fn refuse(&mut self, why: &'static str) -> Value {
        self.refused.get_or_insert(why);
        (0, false)
    }

    fn function(&mut self, f: &FnDef) {
        self.makes = f.name.ends_with(".constructor");
        // (An async one that waits is refused where it does.)
        if f.is_generator {
            self.refuse("it is a generator");
        }
        self.seen.extend(f.captures.iter().map(|c| c.inner));
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            let E::Closure(c) = e.kind else { return };
            if let Some(Some(Def::Fn(c))) = self.cx.defs.get(c.0 as usize) {
                self.seen.extend(c.captures.iter().map(|c| c.outer));
            }
        });
        let mut before: FxHashMap<u64, u32> = FxHashMap::default();
        for (i, l) in f.body.locals.iter().enumerate() {
            let name = match hidden_place(&l.name) {
                Some((head, _, tail)) => hash((head, tail)),
                None => hash(&l.name),
            };
            let called = hash((name, l.ty));
            let nth = before.entry(called).or_default();
            let code = hash((called, *nth));
            *nth += 1;
            self.codes.push(code);
            let id = LocalId(i as u32);
            let first = i < f.params.len();
            let fixed = l.name == RECEIVER || !l.mutable;
            if fixed && !first && !l.weak && !self.bare(l.ty) && !self.seen.contains(&id) {
                self.receivers.insert(id);
                continue;
            }
            if !self.bare(l.ty) || self.seen.contains(&id) {
                self.own(("variable", code, l.weak));
            }
        }
        // (What a closure captured comes first, in the order its body names it, which nobody else goes by.)
        for (i, p) in f.params.iter().skip(f.captures.len()).enumerate() {
            let code = self.code(p.local);
            self.own(("parameter", i, code));
        }
        for c in &f.captures {
            let code = self.code(c.inner);
            self.own(("capture", code));
        }
        self.block(&f.body.block);
        if let Some(e) = &f.body.block.value {
            self.given(e, "returned");
        }
    }

    fn block(&mut self, b: &Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
    }

    /// A block whose value nobody reads here.
    fn inner(&mut self, b: &Block) {
        self.block(b);
        if let Some(e) = &b.value {
            self.given(e, "value");
        }
    }

    /// `e` goes to where `how` says, which no expression says.
    fn given(&mut self, e: &Expr, how: &'static str) {
        let (code, bare) = self.expr(e);
        if !bare {
            self.own((how, code));
        }
    }

    fn code(&self, l: LocalId) -> u64 {
        self.codes.get(l.0 as usize).copied().unwrap_or_default()
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let { local, init: None } => {
                if self.receivers.contains(local) {
                    self.own(("variable", self.code(*local)));
                }
            }
            S::Let {
                local,
                init: Some(init),
            } => {
                // Another name for an object (`const row = rows[i]`, and the check's own of `o.n += 1`).
                if self.receivers.contains(local) {
                    if let Some(code) = self.place(init) {
                        self.codes[local.0 as usize] = code;
                        return;
                    }
                    self.own(("variable", self.code(*local)));
                }
                let (code, bare) = self.expr(init);
                if !bare || self.seen.contains(local) {
                    self.own(("let", self.code(*local), code));
                }
            }
            S::LetPat { pat, init } => {
                let (code, _) = self.expr(init);
                let pat = self.pat(pat);
                self.own(("let", pat, code));
            }
            S::Expr(e) => self.given(e, "done"),
            S::Return(Some(e)) => self.given(e, "returned"),
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.condition(cond);
                self.inner(then);
                els.iter().for_each(|b| self.inner(b));
            }
            S::While {
                cond, body, step, ..
            } => {
                self.condition(cond);
                self.inner(body);
                step.iter().for_each(|e| self.given(e, "done"));
            }
            S::ForOf {
                binding,
                iter,
                body,
                consume,
                ..
            } => {
                let (code, _) = self.expr(iter);
                let pat = self.pat(binding);
                self.own(("each", pat, code, consume));
                self.inner(body);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.tries += 1;
                let around = std::mem::replace(&mut self.within, self.tries);
                self.inner(body);
                self.within = around;
                let caught = catch.as_ref().map(|(l, _)| l.map(|l| self.code(l)));
                self.own(("try", self.tries, around, caught, finally.is_some()));
                catch.iter().for_each(|(_, b)| self.inner(b));
                finally.iter().for_each(|b| self.inner(b));
            }
            S::Block(b) => self.inner(b),
        }
    }

    /// A condition. (Who reads that one is always true looks at one body: the moves, a constructor's fields, what a
    /// task is handed.)
    fn condition(&mut self, e: &Expr) {
        self.given(e, "asked");
    }

    fn pat(&mut self, p: &Pat) -> u64 {
        let mut each = |ps: &[Pat]| -> Vec<u64> { ps.iter().map(|p| self.pat(p)).collect() };
        match &p.kind {
            PatKind::Wildcard => hash((0, p.ty)),
            PatKind::Binding(l, _) => hash((1, self.code(*l), p.ty)),
            PatKind::Lit(l) => hash((2, format!("{l:?}"), p.ty)),
            PatKind::Variant { def, variant, args } => hash((3, def, variant, each(args), p.ty)),
            PatKind::Adt { fields } => {
                let all = fields.iter().map(|(i, p)| (*i, self.pat(p)));
                hash((4, all.collect::<Vec<_>>(), p.ty))
            }
            PatKind::Tuple(ps) => hash((5, each(ps), p.ty)),
            PatKind::Array { elems, rest } => {
                let elems = each(elems);
                hash((6, elems, rest.map(|l| self.code(l)), p.ty))
            }
            PatKind::Or(ps) => hash((7, each(ps), p.ty)),
            PatKind::None => hash((8, p.ty)),
            PatKind::Some(p) => hash((9, self.pat(p))),
            PatKind::InstanceOf(d) => hash((10, d, p.ty)),
        }
    }

    /// The number of `e`, if it is a variable, or a field of one, that holds an object.
    fn place(&mut self, e: &Expr) -> Option<u64> {
        match &e.kind {
            E::Local(l, _) => Some(self.code(*l)),
            E::Global(d) => {
                self.once(("of the module", d));
                Some(hash(("global", d)))
            }
            E::Field { base, index, .. } => {
                let base = self.place(base)?;
                Some(hash(("field", base, index, e.ty)))
            }
            E::Index { base, index, .. } if self.bare(index.ty) => {
                let base = self.place(base)?;
                let (_, plain) = self.expr(index);
                self.common(("element", index.ty, e.ty));
                plain.then(|| hash(("element", base, e.ty)))
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => {
                self.common(("shared", e.ty));
                self.place(&args[0])
            }
            E::UnwrapSome(x, _) => Some(hash(("there", self.place(x)?))),
            E::UnwrapVariant { expr, variant, .. } => {
                Some(hash(("member", self.place(expr)?, variant)))
            }
            E::Upcast(x) => Some(hash(("as", self.place(x)?, e.ty))),
            E::Downcast(x) => Some(hash(("as", self.place(x)?, e.ty))),
            _ => None,
        }
    }

    fn all<'e>(&mut self, of: impl IntoIterator<Item = &'e Expr>) -> Vec<Value> {
        of.into_iter().map(|e| self.expr(e)).collect()
    }

    /// An expression of which `code` is the number, which has to be as often in both bodies.
    fn done(&mut self, e: &Expr, code: u64) -> Value {
        if self.bare(e.ty) {
            self.own(code);
            return (hash(e.ty), true);
        }
        (code, false)
    }

    fn expr(&mut self, e: &Expr) -> Value {
        let bare = self.bare(e.ty);
        let nothing = (hash(e.ty), true);
        match &e.kind {
            E::Lit(l) => {
                // (Which code of std a text names, the walk of what the bodies reach has asked.)
                if matches!(l, Lit::Str(s) if s == crate::names_cause::CAUSE) {
                    self.own("a cause");
                }
                match bare {
                    true => nothing,
                    false => (hash(("none", e.ty)), false),
                }
            }
            E::Local(l, _) => match bare {
                // (That a closure sees it too is said where it is captured.)
                true => nothing,
                false => (self.code(*l), false),
            },
            E::Global(d) => {
                self.once(("of the module", d));
                match bare {
                    true => nothing,
                    false => (hash(("global", d)), false),
                }
            }
            E::Field { base, index, .. } => match self.place(base) {
                Some(of) if bare => {
                    if self.cx.throwing_ops.contains(&e.span) {
                        self.once(("may throw", self.within, of, index));
                    }
                    if matches!(base.kind, E::Global(_)) {
                        self.once(("field", of, index));
                    }
                    self.common(("read", base.ty, index, e.ty));
                    nothing
                }
                Some(_) => (self.place(e).unwrap_or_default(), false),
                None => {
                    let (of, _) = self.expr(base);
                    self.done(e, hash(("field", of, index, e.ty)))
                }
            },
            E::Index { base, index, .. } => match self.place(e) {
                Some(_) if bare => nothing,
                Some(code) => (code, false),
                None => {
                    let (_, plain) = self.expr(index);
                    let (of, _) = self.expr(base);
                    self.done(e, hash(("element", of, index.ty, plain, e.ty)))
                }
            },
            E::Unary { op, expr } => {
                let (x, plain) = self.expr(expr);
                self.common(("unary", format!("{op:?}"), e.ty));
                match plain {
                    true => nothing,
                    false => self.done(e, hash(("unary", x))),
                }
            }
            E::Binary { op, lhs, rhs } => {
                let of = self.all([&**lhs, &**rhs]);
                let what = (format!("{op:?}"), lhs.ty, rhs.ty, e.ty);
                if !of.iter().all(|v| v.1) {
                    return self.done(e, hash((what, of)));
                }
                if self.may_fail(*op, lhs.ty) {
                    self.once(("may fail", self.within, &what));
                }
                self.common(what);
                nothing
            }
            E::Logical { lhs, rhs, .. } => {
                self.condition(lhs);
                self.condition(rhs);
                nothing
            }
            E::Cast(x) => {
                let (code, plain) = self.expr(x);
                self.common(("cast", x.ty, e.ty));
                match plain {
                    true => nothing,
                    false => self.done(e, hash(("cast", code, e.ty))),
                }
            }
            E::WrapSome(x) | E::UnwrapSome(x, _) => {
                if let (false, Some(code)) = (bare, self.place(e)) {
                    return (code, false);
                }
                let (code, plain) = self.expr(x);
                match plain {
                    true => nothing,
                    false => (hash(("maybe", code, e.ty)), false),
                }
            }
            E::If { cond, then, els } => {
                self.condition(cond);
                let of = self.all([&**then, &**els]);
                match bare {
                    true => nothing,
                    false => (hash(("either", of)), false),
                }
            }
            E::Block(b) => {
                self.block(b);
                match &b.value {
                    Some(v) => self.expr(v),
                    None => nothing,
                }
            }
            E::Assign { place, value } => self.assign(e, "set", place, value),
            E::CompoundAssign { op, place, value } => {
                if self.may_fail(*op, place.ty) {
                    self.once(("may fail", self.within, format!("{op:?}"), place.ty));
                }
                self.assign(e, "change", place, value)
            }
            E::Call { callee, args } => self.call(e, callee, args),
            E::Match { scrutinee, arms } => {
                let (of, _) = self.expr(scrutinee);
                let (mut all, mut plain) = (vec![], self.bare(scrutinee.ty));
                for a in arms {
                    let pat = self.pat(&a.pat);
                    a.guard.iter().for_each(|g| self.given(g, "asked"));
                    let value = self.expr(&a.body);
                    plain &= value.1 && plain_pat(&a.pat);
                    all.push((pat, a.guard.is_some(), value));
                }
                // (A `switch` over numbers or texts.)
                if plain && bare {
                    return nothing;
                }
                self.own(("match", of, scrutinee.ty, &all));
                match bare {
                    true => nothing,
                    false => (hash(("match", of, all)), false),
                }
            }
            E::New {
                def,
                type_args,
                args,
            } => {
                let args = self.all(args);
                let types: Vec<TyId> = type_args.iter().copied().collect();
                self.done(e, hash(("new", def, types, args, e.ty, self.within)))
            }
            E::AdtLit {
                def,
                type_args,
                fields,
                converted,
                spread,
            } => {
                if *converted != Conversion::No || spread.is_some() {
                    return self.refuse("it makes an object of another");
                }
                let of = self.all(fields);
                let given: Vec<bool> = fields.iter().map(crate::kept_plain::absent).collect();
                let types: Vec<TyId> = type_args.iter().copied().collect();
                (hash(("literal", def, types, of, given)), false)
            }
            E::Variant {
                def,
                type_args,
                variant,
                args,
            } => {
                let of = self.all(args);
                let types: Vec<TyId> = type_args.iter().copied().collect();
                (hash(("variant", def, types, variant, of)), false)
            }
            E::ArrayLit(xs) | E::Tuple(xs) => {
                let of = self.all(xs);
                (hash(("list", of, e.ty)), false)
            }
            E::ConstArray(_) => (hash(("numbers", e.ty)), false),
            E::Closure(d) => (hash(("closure", d)), false),
            E::FnRef(d, types) => (hash(("function", d, types)), false),
            E::UnwrapVariant { expr, variant, .. } => match self.place(e) {
                Some(code) if !bare => (code, false),
                _ => {
                    let (of, _) = self.expr(expr);
                    self.once(("member", of, expr.ty, variant));
                    match bare {
                        true => nothing,
                        false => (hash(("member", of, variant)), false),
                    }
                }
            },
            E::Upcast(x) | E::Downcast(x) => {
                let (of, _) = self.expr(x);
                (hash(("as", of, e.ty)), false)
            }
            E::ToDyn { expr, impl_index } => {
                let (of, _) = self.expr(expr);
                (hash(("dynamic", of, expr.ty, impl_index)), false)
            }
            E::Throw(x) => {
                let (of, _) = self.expr(x);
                self.own(("throw", of, x.ty, self.within));
                nothing
            }
            E::Await(_) => self.refuse("it waits"),
        }
    }

    fn assign(&mut self, e: &Expr, how: &'static str, place: &Expr, value: &Expr) -> Value {
        let (code, plain) = self.expr(value);
        let nothing = (hash(e.ty), true);
        if let E::Local(l, _) = place.kind {
            if plain && self.bare(place.ty) && !self.seen.contains(&l) {
                return nothing;
            }
        }
        if let E::Field { base, index, .. } = &place.kind {
            let fails = self.cx.throwing_ops.contains(&e.span)
                || self.cx.throwing_ops.contains(&place.span);
            let quiet = plain && self.bare(place.ty) && !self.makes && !fails;
            if quiet && !matches!(base.kind, E::Global(_)) && self.place(base).is_some() {
                self.common(("writes", base.ty, index));
                return nothing;
            }
        }
        let to = match &place.kind {
            E::Index { base, index, .. } => {
                let (_, i) = self.expr(index);
                let of = match self.place(base) {
                    Some(of) => of,
                    None => self.expr(base).0,
                };
                hash(("element", of, base.ty, index.ty, i))
            }
            E::Field { base, index, .. } if self.place(place).is_none() => {
                hash(("field", self.expr(base).0, index, place.ty))
            }
            _ => match self.place(place) {
                Some(of) => of,
                None => return self.refuse("it writes to what has no name"),
            },
        };
        let what = (how, to, place.ty, code, self.within);
        match plain {
            true => self.once(what),
            false => self.own(what),
        }
        match self.bare(e.ty) {
            true => nothing,
            false => (code, false),
        }
    }

    fn call(&mut self, e: &Expr, callee: &Callee, args: &[Expr]) -> Value {
        let nothing = (hash(e.ty), true);
        let bare = self.bare(e.ty);
        let mut plain = true;
        let mut named = true;
        let mut of = vec![];
        for a in args {
            let place = match self.bare(a.ty) {
                true => None,
                false => self.place(a),
            };
            let v = match place {
                Some(code) => (code, false),
                None => {
                    let v = self.expr(a);
                    named &= v.1;
                    v
                }
            };
            plain &= v.1;
            of.push((v.0, a.ty));
        }
        let types = |ts: &[TyId]| ts.to_vec();
        let what = match callee {
            Callee::Def(d, ts) => {
                let std = (self.cx.try_fn(*d))
                    .is_some_and(|f| self.cx.modules[f.module].is_std && !f.is_async);
                // Nothing that isn't a number or a text comes of a type it is called with.
                let of_bare = |t: TyId| match self.cx.ty.kind(t) {
                    TyKind::Adt(_, ts) | TyKind::Dyn(_, ts) => ts.iter().all(|t| self.bare(*t)),
                    _ => true,
                };
                let keeps = || {
                    named
                        && (self.calm)(*d)
                        && ts.iter().all(|t| self.bare(*t))
                        && args.iter().all(|a| of_bare(a.ty))
                };
                if bare && !(self.throws)(*d) && (plain && std || keeps()) {
                    let on: Vec<TyId> = args.iter().map(|a| a.ty).collect();
                    self.common(("called", d, ts, on, e.ty));
                    return nothing;
                }
                hash((d, types(ts)))
            }
            Callee::Intrinsic(i) => {
                let name = format!("{i:?}");
                if TASKS.iter().any(|t| name.starts_with(t)) {
                    return self.refuse("it starts a task, takes a lock or hands something over");
                }
                let format =
                    name.starts_with("Print") && texts(args).iter().any(|s| s.contains('%'));
                if plain && bare && !format && QUIET.contains(&name.as_str()) {
                    self.common((name, of, e.ty));
                    return nothing;
                }
                if let (true, true) = (bare, LENGTHS.contains(&name.as_str())) {
                    let on: Vec<TyId> = args.iter().map(|a| a.ty).collect();
                    self.common((name, on, e.ty));
                    return nothing;
                }
                if name == "Panic" || name == "Exit" {
                    self.own((&name, self.within));
                }
                hash(name)
            }
            Callee::Indirect(f) => {
                let code = match self.place(f) {
                    Some(code) => code,
                    None => {
                        named = false;
                        self.expr(f).0
                    }
                };
                hash(("value", code, f.ty))
            }
            Callee::Virtual { slot } => hash(("virtual", slot)),
            Callee::Dyn {
                slot,
                method_type_args,
            } => {
                let ts: Vec<TyId> = method_type_args.iter().copied().collect();
                hash(("interface", slot, ts))
            }
            Callee::ParamMethod {
                iface,
                iface_args,
                slot,
                method_type_args,
            } => {
                let a: Vec<TyId> = iface_args.iter().copied().collect();
                let b: Vec<TyId> = method_type_args.iter().copied().collect();
                hash(("bound", iface, a, slot, b))
            }
        };
        // A text given to what isn't the program's own may be a name, a key or a format.
        let own = match callee {
            Callee::Def(d, _) => {
                (self.cx.try_fn(*d)).is_some_and(|f| !self.cx.modules[f.module].is_std)
            }
            Callee::Indirect(_) => true,
            _ => false,
        };
        let texts = match own {
            true => vec![],
            false => texts(args),
        };
        let code = hash(("call", what, of, texts, e.ty, self.within));
        self.told(&format!("{callee:?}"), code);
        match bare && named {
            true => {
                self.once(code);
                nothing
            }
            false => self.done(e, code),
        }
    }

    /// Can `op` of two values of type `of` throw?
    fn may_fail(&self, op: BinOp, of: TyId) -> bool {
        use BinOp as B;
        match self.cx.ty.kind(of) {
            TyKind::Int(_) => matches!(op, B::Div | B::Rem | B::Pow | B::Shl | B::Shr | B::UShr),
            TyKind::Float(_) | TyKind::Str | TyKind::Bool => false,
            _ => true,
        }
    }
}
