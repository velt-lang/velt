//! A function that tells the members of a union apart with type assertions has a copy for calls that
//! already say which member they pass, without the tests they decide and what those rule out (#7066).
//!
//! ```ts
//! function vec3(x: number, y: number, z: number): Vec3;
//! function vec3(xy: Vec2, z: number): Vec3;
//! function vec3(all: Vec3): Vec3;
//! function vec3(x: number | Vec2 | Vec3, y?: number, z?: number): Vec3 {
//!   if (typeof x === "number") { return new Vec3(x, y as number, z as number); }
//!   if (y !== undefined) { const xy = x as Vec2; return new Vec3(xy.x, xy.y, y); }
//!   return x as Vec3;
//! }
//! ```
//!
//! An assertion that doesn't hold is an error a `catch` gets, so `vec3` may throw, and with it each
//! function that calls it: their results come back through memory with a tag, and LLVM puts none of
//! them into its caller. But `vec3(xy, 1)` passes a `Vec2` and a number. In the copy for such calls
//! `typeof x === "number"` is false, `y !== undefined` is true and `x as Vec2` holds: nothing in it
//! throws. (An overload's signature is a function of its own that calls the shared body,
//! `overloads.rs`: a call like any other here.)
//!
//! Only a copy without any assertion that may fail is made, so a program without such calls stays as
//! it is; the calls that say the same of what the body asks share one, and a function has
//! [`COPIES`] at most. An assertion that may fail stays the error it is. The whole checked program is
//! there: no rule of the checker sees the copies.
//!
//! Nothing is known of a parameter the body assigns. Not copied: generic, async and generator
//! functions, and one with a closure, whose definition is one body's. Std's are left out too: an
//! assertion of theirs that may not fail counts as none (velt_vir `can_throw`), and std's code is
//! compiled once for all programs.

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{
    failed_assertion, failed_conversion, Arm, Block, Callee, Def, DefId, Expr, ExprKind as E,
    FnDef, Intrinsic, Lit, LocalId, LogicOp, Pat, PatKind as P, Program, Stmt, StmtKind as S, TyId,
    UnOp, UseMode,
};
use crate::visit::{self, VisitMut};
use crate::visit_ref;

/// What is known of a value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Known {
    /// The nothing of an option.
    Nothing,
    /// An option that holds a value, and what is known of that.
    Some(Option<Box<Known>>),
    /// A union's value of this variant.
    Member(DefId, u32),
}

impl Known {
    /// As a part of a name.
    fn letters(&self) -> String {
        match self {
            Known::Nothing => "n".into(),
            Known::Some(None) => "s".into(),
            Known::Some(Some(k)) => format!("s{}", k.letters()),
            Known::Member(_, v) => format!("v{v}_"),
        }
    }
}

/// Whether a value fits a pattern.
#[derive(Clone, Copy, PartialEq)]
enum Fits {
    Yes,
    No,
    Maybe,
}

/// The most copies of one function.
const COPIES: usize = 8;

/// What a call says of the parameters, by their numbers.
type Shape = Vec<(usize, Known)>;

/// Makes the copies, where a failed assertion is an error to catch (one error type for all).
pub(crate) fn run(p: &mut Program) {
    if p.types.one_error.is_none() {
        return;
    }
    let trial = std::env::var("VELT_TRIAL").unwrap_or_default();
    if trial.contains("no_copies") {
        return;
    }
    let mut from: FxHashMap<DefId, FnDef> = FxHashMap::default();
    for (i, d) in p.defs.iter().enumerate() {
        let id = DefId(i as u32);
        if let Def::Fn(f) = d {
            let own = !std(f) && !p.unchecked.contains(&id) && !p.cpu_targets.contains_key(&id);
            if own && !f.params.is_empty() && copied(f) {
                from.insert(id, f.clone());
            }
        }
    }
    if from.is_empty() {
        return;
    }
    let mut made = FxHashMap::default();
    let mut at = 0;
    // (A copy may call another function so, or its own.)
    while at < p.defs.len() {
        let next = p.defs.len();
        let mut calls = Calls {
            from: &from,
            made: &mut made,
            next,
            new: vec![],
        };
        if let Def::Fn(f) = &mut p.defs[at] {
            if !std(f) {
                visit::block(&mut f.body.block, &mut calls);
            }
        }
        for (copy, of) in calls.new {
        if trial.contains("say") {
            eprintln!("copied {}", copy.name);
        }
            let id = DefId(p.defs.len() as u32);
            p.defs.push(Def::Fn(copy));
            if let Some(live) = p.live.as_mut().filter(|l| l.contains(&of)) {
                live.insert(id);
            }
            for set in [&mut p.runs_code, &mut p.ends_uncaught] {
                if set.contains(&of) {
                    set.insert(id);
                }
            }
        }
        at += 1;
    }
}

fn std(f: &FnDef) -> bool {
    f.name.starts_with("std/")
}

/// Gives the calls of the functions `from` their copies.
struct Calls<'a> {
    from: &'a FxHashMap<DefId, FnDef>,
    /// Per function the copies there are, by what they ask and by what a call says; `None` where an
    /// assertion may still fail.
    made: &'a mut FxHashMap<DefId, FxHashMap<Shape, Option<DefId>>>,
    /// How many definitions there are before the new ones.
    next: usize,
    /// The new ones, with the function each is of.
    new: Vec<(FnDef, DefId)>,
}

impl VisitMut for Calls<'_> {
    fn expr(&mut self, e: &mut Expr) {
        let E::Call {
            callee: Callee::Def(d, targs),
            args,
        } = &mut e.kind
        else {
            return;
        };
        let Some(f) = self.from.get(d).filter(|_| targs.is_empty()) else {
            return;
        };
        let nothing = Facts::default();
        let says: Shape = (f.params.iter().zip(args.iter()).enumerate())
            .filter(|(_, (param, arg))| arg.ty == param.ty)
            .filter_map(|(i, (_, arg))| Some((i, nothing.of(arg)?)))
            .collect();
        if std::env::var("VELT_TRIAL").is_ok_and(|t| t.contains("shape")) {
            eprintln!("call of {}: {says:?}", f.name);
            for (x, q) in args.iter().zip(&f.params) {
                eprintln!("  arg {:?} of {:?} for {:?}", x.kind, x.ty, q.ty);
            }
        }
        if says.is_empty() {
            return;
        }
        let made = self.made.entry(*d).or_default();
        let to = match made.get(&says) {
            Some(to) => *to,
            None => {
                let full = made.values().flatten().collect::<FxHashSet<_>>().len() >= COPIES;
                let to = copy(f, &says).and_then(|(copy, asks)| match made.get(&asks) {
                    Some(to) => *to,
                    None if full => None,
                    None => {
                        let id = DefId((self.next + self.new.len()) as u32);
                        self.new.push((copy, *d));
                        made.insert(asks, Some(id));
                        Some(id)
                    }
                });
                made.insert(says, to);
                to
            }
        };
        if let Some(to) = to {
            *d = to;
        }
    }
}

/// Is `f` a function of the kind that is copied (module docs), with an assertion that may fail?
fn copied(f: &FnDef) -> bool {
    if f.is_async || f.is_generator || f.generics > 0 || !f.captures.is_empty() {
        return false;
    }
    let has = Has::of(f);
    has.assertion && !has.closure
}

/// What a body has.
#[derive(Default)]
struct Has {
    assertion: bool,
    closure: bool,
}

impl Has {
    fn of(f: &FnDef) -> Has {
        let mut has = Has::default();
        visit_ref::block(&f.body.block, &mut has);
        has
    }
}

impl visit_ref::Visit for Has {
    fn expr(&mut self, e: &Expr) {
        self.assertion |= fails(e);
        self.closure |= matches!(e.kind, E::Closure(_));
    }
}

/// Is `e` where an assertion that doesn't hold ends, or a value it gave is converted?
fn fails(e: &Expr) -> bool {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Panic),
            args,
        } => matches!(args.as_slice(), [m] if matches!(&m.kind, E::Lit(Lit::Str(s))
            if failed_assertion(s).or(failed_conversion(s)).is_some())),
        // `(x as Vec2).x` reads the property of whatever `x` is, as in JavaScript; what another
        // member gives, an `undefined`, is converted (`body/expr/cast_member.rs`).
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } => matches!(args.first(), Some(a) if matches!(a.kind, E::ToDyn { .. })),
        _ => false,
    }
}

/// The body of `f` for calls that say `says`, and what of that it asks; `None` where an assertion may
/// still fail.
fn copy(f: &FnDef, says: &[(usize, Known)]) -> Option<(FnDef, Shape)> {
    let mut written = Written::default();
    visit_ref::block(&f.body.block, &mut written);
    let known = (says.iter())
        .map(|(i, k)| (&f.params[*i], k))
        .filter(|(param, _)| !written.0.contains(&param.local))
        .map(|(param, k)| (param.local, (param.ty, k.clone())))
        .collect();
    let facts = Facts {
        known,
        asked: RefCell::default(),
    };
    let mut out = f.clone();
    facts.block(&mut out.body.block);
    if Has::of(&out).assertion {
        return None;
    }
    let asked = facts.asked.into_inner();
    let asks: Shape = (says.iter())
        .filter(|(i, _)| asked.contains(&f.params[*i].local))
        .cloned()
        .collect();
    // (What shows a function's name cuts it at the `#`; no name of the source has one.)
    out.name.push_str("#!");
    for (i, k) in &asks {
        out.name.push_str(&format!("{i}{}", k.letters()));
    }
    Some((out, asks))
}

/// The variables a body assigns, or lends to be changed.
#[derive(Default)]
struct Written(FxHashSet<LocalId>);

impl visit_ref::Visit for Written {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                let mut at = place;
                while let E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } = &at.kind {
                    at = x;
                }
                if let E::Local(l, _) = at.kind {
                    self.0.insert(l);
                }
            }
            E::Local(l, UseMode::BorrowMut) => {
                self.0.insert(*l);
            }
            _ => {}
        }
    }
}

/// What a call says of the parameters, by which the body is cut.
#[derive(Default)]
struct Facts {
    known: FxHashMap<LocalId, (TyId, Known)>,
    /// The parameters something was asked of.
    asked: RefCell<FxHashSet<LocalId>>,
}

impl Facts {
    /// What is known of `e`'s value. (Its parts are cut already.)
    fn of(&self, e: &Expr) -> Option<Known> {
        match &e.kind {
            E::Local(l, _) => {
                let (ty, k) = self.known.get(l)?;
                self.asked.borrow_mut().insert(*l);
                (*ty == e.ty).then(|| k.clone())
            }
            E::Lit(Lit::Null) => Some(Known::Nothing),
            E::WrapSome(x) => Some(Known::Some(self.of(x).map(Box::new))),
            E::UnwrapSome(x, _) => match self.of(x)? {
                Known::Some(k) => k.map(|k| *k),
                _ => None,
            },
            E::Variant { def, variant, .. } => Some(Known::Member(*def, *variant)),
            E::Match { .. } => self.of(only_arm(e)?),
            E::Block(Block { value: Some(v), .. }) => self.of(v),
            _ => None,
        }
    }

    /// Whether the test `e` holds, where that is known and making it does nothing else.
    fn holds(&self, e: &Expr) -> Option<bool> {
        match &e.kind {
            E::Lit(Lit::Bool(b)) => Some(*b),
            E::Unary {
                op: UnOp::Not,
                expr,
            } => self.holds(expr).map(|b| !b),
            E::Logical { op, lhs, rhs } => match (op, self.holds(lhs)?) {
                (LogicOp::And, false) => Some(false),
                (LogicOp::Or, true) => Some(true),
                _ => self.holds(rhs),
            },
            E::Match { scrutinee, .. } if quiet(scrutinee) => self.holds(only_arm(e)?),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::IsNullish),
                args,
            } => match args.as_slice() {
                [x] if quiet(x) => match self.of(x)? {
                    Known::Nothing => Some(true),
                    // (What it holds may be a nothing of its own.)
                    Known::Some(_) | Known::Member(..) => None,
                },
                _ => None,
            },
            E::Block(Block {
                stmts,
                value: Some(v),
                ..
            }) if stmts.is_empty() => self.holds(v),
            _ => None,
        }
    }

    fn fits(&self, p: &Pat, k: Option<&Known>) -> Fits {
        match (&p.kind, k) {
            (P::Wildcard | P::Binding(..), _) => Fits::Yes,
            (P::Variant { def, variant, args }, Some(Known::Member(d, v))) if def == d => {
                match variant == v {
                    true => self.all(args),
                    false => Fits::No,
                }
            }
            (P::None, Some(Known::Nothing)) => Fits::Yes,
            (P::None, Some(Known::Some(_))) | (P::Some(_), Some(Known::Nothing)) => Fits::No,
            (P::Some(p), Some(Known::Some(k))) => self.fits(p, k.as_deref()),
            (P::Or(ps), _) => {
                let each: Vec<Fits> = ps.iter().map(|p| self.fits(p, k)).collect();
                match () {
                    () if each.contains(&Fits::Yes) => Fits::Yes,
                    () if each.iter().all(|f| *f == Fits::No) => Fits::No,
                    () => Fits::Maybe,
                }
            }
            _ => Fits::Maybe,
        }
    }

    fn all(&self, args: &[Pat]) -> Fits {
        match args.iter().all(|p| self.fits(p, None) == Fits::Yes) {
            true => Fits::Yes,
            false => Fits::Maybe,
        }
    }

    fn block(&self, b: &mut Block) {
        let mut ends = None;
        for (i, s) in b.stmts.iter_mut().enumerate() {
            self.stmt(s);
            if leaves(s) {
                ends = Some(i + 1);
                break;
            }
        }
        match ends {
            // (What follows can't run.)
            Some(n) => {
                b.stmts.truncate(n);
                b.value = None;
            }
            None => {
                if let Some(v) = &mut b.value {
                    self.expr(v);
                }
            }
        }
    }

    fn stmt(&self, s: &mut Stmt) {
        match &mut s.kind {
            S::Let { init, .. } | S::Return(init) => {
                if let Some(e) = init {
                    self.expr(e);
                }
            }
            S::LetPat { init, .. } => self.expr(init),
            S::Expr(e) => self.expr(e),
            S::If { cond, then, els } => {
                self.expr(cond);
                let taken = match self.holds(cond) {
                    Some(true) => Some(std::mem::replace(then, empty(s.span))),
                    Some(false) => Some(els.take().unwrap_or_else(|| empty(s.span))),
                    None => None,
                };
                match taken {
                    Some(mut b) => {
                        self.block(&mut b);
                        s.kind = S::Block(b);
                    }
                    None => {
                        self.block(then);
                        if let Some(b) = els {
                            self.block(b);
                        }
                    }
                }
            }
            S::While {
                cond, body, step, ..
            } => {
                self.expr(cond);
                self.block(body);
                if let Some(e) = step {
                    self.expr(e);
                }
            }
            S::ForOf { iter, body, .. } => {
                self.expr(iter);
                self.block(body);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                if let Some((_, b)) = catch {
                    self.block(b);
                }
                if let Some(b) = finally {
                    self.block(b);
                }
            }
            S::Block(b) => self.block(b),
            S::Break(_) | S::Continue(_) => {}
        }
    }

    fn expr(&self, e: &mut Expr) {
        match &mut e.kind {
            E::Block(b) => return self.block(b),
            E::If { cond, then, els } => {
                self.expr(cond);
                let taken = match self.holds(cond) {
                    Some(true) => &**then,
                    Some(false) => &**els,
                    None => {
                        self.expr(then);
                        return self.expr(els);
                    }
                };
                // (Both have the type of the whole, or `never`.)
                if taken.ty == e.ty {
                    let mut taken = taken.clone();
                    self.expr(&mut taken);
                    *e = taken;
                    return;
                }
                self.expr(then);
                return self.expr(els);
            }
            E::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                if let Some(k) = self.of(scrutinee) {
                    self.cut(arms, &k);
                }
                for a in arms {
                    if let Some(g) = &mut a.guard {
                        self.expr(g);
                    }
                    self.expr(&mut a.body);
                }
                return;
            }
            _ => {}
        }
        self.parts(e);
    }

    /// Takes out the arms that a value of which `k` is known never reaches.
    fn cut(&self, arms: &mut Vec<Arm>, k: &Known) {
        if arms.iter().all(|a| self.fits(&a.pat, Some(k)) == Fits::No) {
            // (Only code that never runs asks so.)
            return;
        }
        let mut reached = true;
        arms.retain(|a| {
            let fits = self.fits(&a.pat, Some(k));
            let keep = reached && fits != Fits::No;
            reached &= !(fits == Fits::Yes && a.guard.is_none());
            keep
        });
    }

    /// The parts of an expression that is no block, choice or match.
    fn parts(&self, e: &mut Expr) {
        match &mut e.kind {
            E::Unary { expr: x, .. }
            | E::Cast(x)
            | E::Await(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::Upcast(x)
            | E::Downcast(x)
            | E::ToDyn { expr: x, .. }
            | E::Throw(x)
            | E::Field { base: x, .. } => self.expr(x),
            E::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            E::Logical { op, lhs, rhs } => {
                self.expr(lhs);
                // (The other side doesn't run.)
                if self.holds(lhs) == Some(matches!(op, LogicOp::Or)) {
                    *e = lhs.as_ref().clone();
                    return;
                }
                self.expr(rhs);
            }
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                self.expr(place);
                self.expr(value);
            }
            E::Index { base, index, .. } => {
                self.expr(base);
                self.expr(index);
            }
            E::Call { callee, args } => {
                if let Callee::Indirect(c) = callee {
                    self.expr(c);
                }
                args.iter_mut().for_each(|a| self.expr(a));
            }
            E::AdtLit { fields: xs, .. }
            | E::Variant { args: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs)
            | E::New { args: xs, .. } => xs.iter_mut().for_each(|a| self.expr(a)),
            E::Lit(_)
            | E::ConstArray(_)
            | E::Global(_)
            | E::FnRef(..)
            | E::Closure(_)
            | E::Local(..)
            | E::Block(_)
            | E::If { .. }
            | E::Match { .. } => {}
        }
    }
}

/// The body of the one arm that `e`, a match, has left, where nothing guards it.
fn only_arm(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        E::Match { arms, .. } => match arms.as_slice() {
            [Arm {
                guard: None, body, ..
            }] => Some(body),
            _ => None,
        },
        _ => None,
    }
}

/// Is `e` a read of a variable that leaves it as it is?
fn quiet(e: &Expr) -> bool {
    match &e.kind {
        E::Local(_, m) => matches!(m, UseMode::Copy | UseMode::Borrow),
        E::UnwrapSome(x, m)
        | E::UnwrapVariant {
            expr: x, mode: m, ..
        } => matches!(m, UseMode::Copy | UseMode::Borrow) && quiet(x),
        _ => false,
    }
}

/// Does nothing after `s` in its block run?
fn leaves(s: &Stmt) -> bool {
    let ends = |b: &Block| b.stmts.last().is_some_and(leaves);
    match &s.kind {
        S::Return(_) | S::Break(_) | S::Continue(_) => true,
        S::Expr(e) => matches!(e.kind, E::Throw(_)),
        S::Block(b) => ends(b),
        S::If {
            then, els: Some(b), ..
        } => ends(then) && ends(b),
        _ => false,
    }
}

fn empty(span: velt_common::Span) -> Block {
    Block {
        stmts: vec![],
        value: None,
        span,
    }
}
