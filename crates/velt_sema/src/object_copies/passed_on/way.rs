//! Where an object goes from the copy that left a field of it out (see the parent module).
//!
//! Of each function on the way, what runs whenever it does is read once ([`facts`]): which value goes into
//! which constant or parameter, over which copies, and of which a field is read. The statements after one
//! that may return, and those of a branch or a loop, aren't among it.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::super::{
    call_local::{fn_def, inside},
    Copy, Seen,
};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Arm, BinOp, Block, Callee, Conversion, Def, DefId, Expr, ExprKind as E, Intrinsic, Lit,
    LocalId, PatKind, Stmt, StmtKind as S, TyId, TyKind, UnOp,
};
use crate::visit_ref::{self, Visit};

/// A field that a copy left out and that is used of a later one.
pub(super) struct Missed {
    pub field: String,
    /// The copy that left it out, and the first that has a place for it again.
    pub first: usize,
    pub last: usize,
    /// The types of the objects it is absent from.
    pub held: Vec<TyId>,
}

/// What a value is made of: a variable, then the copies made of it in turn.
#[derive(Clone)]
struct Value {
    local: Option<LocalId>,
    /// The fields that the object literal it is lacks.
    lacks: Vec<String>,
    copies: Vec<usize>,
}

#[derive(Clone, Copy)]
enum Use {
    /// It becomes the value of a constant of the function.
    Into(LocalId),
    /// It is given to a parameter of a function.
    Given(DefId, LocalId),
    /// A field of an object of that type is read.
    Read(u32, TyId),
    /// It is printed, serialized, or its keys are listed.
    Whole,
}

/// What runs whenever a function does.
#[derive(Default)]
struct Facts {
    uses: Vec<(Value, Use)>,
    /// The variables that are assigned to, anywhere in it.
    assigned: FxHashSet<LocalId>,
    /// The constants that are an object literal, with the fields it lacks.
    literals: FxHashMap<LocalId, Vec<String>>,
}

struct Way<'a> {
    cx: &'a Ctx<'a>,
    copies: &'a [Copy],
    /// The copies by place and type, and those that are views of the object.
    at: FxHashMap<(Span, TyId), usize>,
    views: &'a FxHashSet<(Span, TyId)>,
    /// The looks at a whole value.
    whole: FxHashSet<(Span, TyId)>,
    facts: FxHashMap<DefId, std::rc::Rc<Facts>>,
}

/// The object on its way: the field it lost, and the types it has had since a copy with a place for it.
#[derive(Clone)]
struct Going {
    field: String,
    last: Option<usize>,
    held: Vec<TyId>,
}

/// The fields of `lost`, by copy, that a later copy of the same object misses where the program uses them.
pub(super) fn missed(
    cx: &Ctx,
    copies: &[Copy],
    (lost, views): (&[Vec<String>], &FxHashSet<(Span, TyId)>),
    seen: &[(TyId, Span, Seen)],
) -> Vec<Missed> {
    let from = |i: &usize| !lost[*i].is_empty();
    let spans: Vec<Span> = (0..copies.len())
        .filter(from)
        .map(|i| copies[i].span)
        .collect();
    if spans.is_empty() {
        return vec![];
    }
    let whole =
        |s: &&(TyId, Span, Seen)| matches!(s.2, Seen::Printed | Seen::Serialized | Seen::Keys);
    let mut way = Way {
        cx,
        copies,
        at: (copies.iter().enumerate().filter(|(_, c)| !c.record))
            .map(|(i, c)| ((c.span, c.to), i))
            .collect(),
        views,
        whole: seen.iter().filter(whole).map(|s| (s.1, s.0)).collect(),
        facts: FxHashMap::default(),
    };
    let mut out: Vec<Missed> = vec![];
    for i in cx.defs_holding(spans.iter().copied()) {
        // Only a body that such a copy is made in.
        let Some(Some(Def::Fn(f))) = cx.defs.get(i) else {
            continue;
        };
        let body = [f.body.block.span];
        if body[0] != Span::DUMMY && !spans.iter().any(|&s| inside(s, &body)) {
            continue;
        }
        let f = DefId(i as u32);
        let facts = way.facts(f);
        for (value, to) in &facts.uses {
            for (k, &first) in value.copies.iter().enumerate() {
                for field in &lost[first] {
                    if way.is_view(first) || way.lacked(&facts, value, k, field) {
                        continue;
                    }
                    let going = Going {
                        field: field.clone(),
                        last: None,
                        held: vec![],
                    };
                    let mut met = FxHashSet::default();
                    let found = way.follow((f, &value.copies[k + 1..], *to), going, &mut met);
                    if let Some((last, held)) = found.and_then(|g| Some((g.last?, g.held))) {
                        let field = field.clone();
                        out.push(Missed {
                            field,
                            first,
                            last,
                            held,
                        });
                    }
                }
            }
        }
    }
    out.sort_by_key(|m| (copies[m.first].span.file, copies[m.first].span.lo));
    out
}

impl Way<'_> {
    fn is_view(&self, c: usize) -> bool {
        let c = &self.copies[c];
        self.views.contains(&(c.span, c.to))
    }

    /// Is `field` known not to be in what copy `k` of `value` copies?
    fn lacked(&self, facts: &Facts, value: &Value, k: usize, field: &str) -> bool {
        let named = |fs: &[String]| fs.iter().any(|f| f == field);
        named(&value.lacks)
            || (value.local.and_then(|l| facts.literals.get(&l))).is_some_and(|l| named(l))
            || (value.copies[..k].iter()).any(|&c| !named(&self.copies[c].fields))
    }

    /// Follows the object over `copies` of function `f` and into what it is used for: what it is where the
    /// field is missed.
    fn follow(
        &mut self,
        (f, copies, to): (DefId, &[usize], Use),
        mut going: Going,
        met: &mut FxHashSet<(DefId, LocalId, bool)>,
    ) -> Option<Going> {
        for &i in copies {
            if self.is_view(i) {
                return None;
            }
            let c = &self.copies[i];
            let has = |fs: &[String]| fs.contains(&going.field);
            if has(&c.absent) || going.last.is_some() && has(&c.fields) {
                going.last.get_or_insert(i);
                going.held.push(c.to);
            } else {
                going.last = None;
                going.held.clear();
            }
        }
        let (f, local) = match to {
            Use::Into(l) => (f, l),
            Use::Given(d, l) => (d, l),
            Use::Read(i, t) => {
                let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
                    return None;
                };
                let field = self.cx.adt(*d)?.fields.get(i as usize)?;
                return (going.last.is_some() && field.name == going.field).then_some(going);
            }
            Use::Whole => return going.last.is_some().then_some(going),
        };
        if !met.insert((f, local, going.last.is_some())) {
            return None;
        }
        let facts = self.facts(f);
        if facts.assigned.contains(&local) {
            return None;
        }
        (facts.uses.iter().filter(|(v, _)| v.local == Some(local)))
            .find_map(|(v, to)| self.follow((f, &v.copies, *to), going.clone(), met))
    }

    fn facts(&mut self, d: DefId) -> std::rc::Rc<Facts> {
        if let Some(f) = self.facts.get(&d) {
            return f.clone();
        }
        let mut read = Read {
            way: self,
            facts: Facts::default(),
            functions: FxHashMap::default(),
        };
        if let Some(f) = fn_def(self.cx, d).filter(|f| !f.is_generator) {
            visit_ref::block(&f.body.block, &mut Assigned(&mut read.facts.assigned));
            read.block(&f.body.block);
        }
        let facts = std::rc::Rc::new(read.facts);
        self.facts.insert(d, facts.clone());
        facts
    }
}

struct Assigned<'a>(&'a mut FxHashSet<LocalId>);

impl Visit for Assigned<'_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.0.insert(l);
            }
        }
    }
}

/// May what is walked leave the function, or never come to its end (a call of type `never`)?
struct Leaves {
    never: TyId,
    found: bool,
}

impl Visit for Leaves {
    fn stmt(&mut self, s: &Stmt) {
        self.found |= matches!(s.kind, S::Return(_) | S::Break(_) | S::Continue(_));
    }

    fn expr(&mut self, e: &Expr) {
        self.found |= matches!(e.kind, E::Throw(_))
            || e.ty == self.never && matches!(e.kind, E::Call { .. });
    }
}

fn leaves(cx: &Ctx, s: &Stmt) -> bool {
    let mut l = Leaves {
        never: cx.ty.never,
        found: false,
    };
    visit_ref::stmt(s, &mut l);
    l.found
}

/// The fields the program takes away or sets to `undefined`, with the type they are written at
/// (`delete o.a`, `o.a = undefined`): an object of that type may lack one that its type has.
pub(super) fn taken_away(cx: &Ctx) -> Vec<(String, TyId)> {
    struct Taken<'a>(&'a Ctx<'a>, Vec<(String, TyId)>);
    impl Visit for Taken<'_> {
        fn expr(&mut self, e: &Expr) {
            let E::Assign { place, value } = &e.kind else {
                return;
            };
            let E::Field { base, index, .. } = &place.kind else {
                return;
            };
            let TyKind::Adt(d, _) = self.0.ty.kind(base.ty) else {
                return;
            };
            let field = (self.0.adt(*d)).and_then(|a| a.fields.get(*index as usize));
            if let Some(f) = field.filter(|_| absent(value)) {
                self.1.push((f.name.clone(), base.ty));
            }
        }
    }
    let mut taken = Taken(cx, vec![]);
    for d in (0..cx.defs.len()).filter_map(|i| cx.defs.get(i)) {
        if let Some(Def::Fn(f)) = d {
            visit_ref::block(&f.body.block, &mut taken);
        }
    }
    taken.1
}

/// Reads the [`Facts`] of a function.
struct Read<'a, 'b> {
    way: &'a Way<'b>,
    facts: Facts,
    /// The constants that are a closure.
    functions: FxHashMap<LocalId, DefId>,
}

impl Read<'_, '_> {
    /// The copy that `e` makes.
    fn copy(&self, e: &Expr) -> Option<usize> {
        let made = matches!(&e.kind, E::AdtLit { converted, .. } if *converted == Conversion::Copy);
        made.then(|| self.way.at.get(&(e.span, e.ty)).copied())?
    }

    fn value(&self, e: &Expr) -> Option<Value> {
        match &e.kind {
            E::Local(l, _) => Some(Value {
                local: Some(*l),
                lacks: vec![],
                copies: vec![],
            }),
            E::WrapSome(x) | E::UnwrapSome(x, _) | E::Cast(x) => self.value(x),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => self.value(args.first()?),
            E::Block(b) => {
                let v = self.value(b.value.as_ref()?)?;
                Some(self.declared(b, v))
            }
            // `T | null` as `U | null`: the copy, where it is no `null`.
            E::If { cond, then, els } => {
                let (_, there) = self.no_null(cond)?;
                let (x, other) = match there {
                    true => (then, els),
                    false => (els, then),
                };
                self.value(x).filter(|_| absent(other))
            }
            E::Match { scrutinee, arms } => {
                let (l, body) = arms.iter().find_map(some_of)?;
                let mut v = self.value(body).filter(|v| v.local == Some(l))?;
                let from = self.value(scrutinee)?;
                v.copies.splice(..0, from.copies);
                Some(Value {
                    local: from.local,
                    ..v
                })
            }
            E::AdtLit { fields, .. } => match self.copy(e) {
                Some(c) => {
                    let mut v = fields.iter().find_map(|f| self.value(copied(f)?))?;
                    v.copies.push(c);
                    Some(v)
                }
                None => Some(Value {
                    local: None,
                    lacks: self.lacks(e),
                    copies: vec![],
                }),
            },
            _ => Some(Value {
                local: None,
                lacks: vec![],
                copies: vec![],
            }),
        }
    }

    /// `v`, a value of the block `b`, as a value of what is around it.
    fn declared(&self, b: &Block, mut v: Value) -> Value {
        for (i, s) in b.stmts.iter().enumerate().rev() {
            let S::Let {
                local,
                init: Some(x),
            } = &s.kind
            else {
                continue;
            };
            let from = (self.finished(s, &b.stmts[i + 1..]).map(|f| f.1)).or_else(|| self.value(x));
            if let (true, Some(from)) = (v.local == Some(*local), from) {
                v.copies.splice(..0, from.copies);
                (v.local, v.lacks) = (from.local, from.lacks);
            }
        }
        v
    }

    /// The variable `cond` asks whether it is `null`, and whether it is none where `cond` is true.
    fn no_null(&self, cond: &Expr) -> Option<(LocalId, bool)> {
        match &cond.kind {
            E::Unary {
                op: UnOp::Not,
                expr: x,
            } => self.no_null(x).map(|(l, there)| (l, !there)),
            E::Binary {
                op: op @ (BinOp::Eq | BinOp::NotEq),
                lhs,
                rhs,
            } => {
                let x = match (absent(lhs), absent(rhs)) {
                    (false, true) => lhs,
                    (true, false) => rhs,
                    _ => return None,
                };
                Some((self.value(x)?.local?, *op == BinOp::NotEq))
            }
            E::Call {
                callee:
                    Callee::Intrinsic(
                        i @ (Intrinsic::IsNull | Intrinsic::IsNullish | Intrinsic::Truthy),
                    ),
                args,
            } => {
                let v = self.value(args.first()?).filter(|v| v.copies.is_empty())?;
                Some((v.local?, *i == Intrinsic::Truthy))
            }
            _ => None,
        }
    }

    /// Reads with `read` what runs only where `l` is no `null`: for an object in `l` it always does, so what is
    /// done with it counts, and nothing else.
    fn where_there(&mut self, l: LocalId, read: impl FnOnce(&mut Self)) {
        let before = self.facts.uses.len();
        read(self);
        let more = self.facts.uses.split_off(before);
        let of = more.into_iter().filter(|(v, _)| v.local == Some(l));
        self.facts.uses.extend(of);
    }

    /// The fields the object literal `e` leaves absent.
    fn lacks(&self, e: &Expr) -> Vec<String> {
        let E::AdtLit {
            def,
            fields,
            spread: None,
            ..
        } = &e.kind
        else {
            return vec![];
        };
        let Some(a) = self.way.cx.adt(*def) else {
            return vec![];
        };
        (a.fields.iter().zip(fields))
            .filter(|(_, x)| absent(x))
            .map(|(f, _)| f.name.clone())
            .collect()
    }

    fn used(&mut self, e: &Expr, to: Use) {
        let Some(v) = self.value(e) else { return };
        if let (Use::Into(l), [], false) = (to, &v.copies[..], v.lacks.is_empty()) {
            self.facts.literals.insert(l, v.lacks.clone());
        }
        if v.local.is_some() || !v.copies.is_empty() {
            self.facts.uses.push((v, to));
        }
    }

    fn given(&mut self, d: DefId, args: &[Expr], before: usize) {
        let Some(f) = fn_def(self.way.cx, d) else {
            return;
        };
        for (i, a) in args.iter().enumerate() {
            if let Some(p) = f.params.get(f.captures.len() + before + i) {
                self.used(a, Use::Given(d, p.local));
            }
        }
    }

    /// Whether what follows `b` runs too.
    fn block(&mut self, b: &Block) -> bool {
        let on = b.stmts.iter().enumerate().all(|(i, s)| {
            if let Some((to, v)) = self.finished(s, &b.stmts[i + 1..]) {
                self.facts.uses.push((v, Use::Into(to)));
            }
            self.stmt(s)
        });
        if let (true, Some(v)) = (on, &b.value) {
            self.expr(v);
        }
        on
    }

    /// The variable `s` gives a copy whose literal names nothing of what it copies, with what that is: the
    /// optional fields are set by the statements `after` it, each where the source has it.
    fn finished(&self, s: &Stmt, after: &[Stmt]) -> Option<(LocalId, Value)> {
        let S::Let {
            local,
            init: Some(x),
        } = &s.kind
        else {
            return None;
        };
        let c = self.copy(x).filter(|_| self.value(x).is_none())?;
        let mut v = after.iter().find_map(|s| self.value(self.present(s)?))?;
        v.copies.push(c);
        Some((*local, v))
    }

    /// What `s` looks for a field in, where it is a copy's: `if (x has f) copy.f = x.f`.
    fn present<'e>(&self, s: &'e Stmt) -> Option<&'e Expr> {
        let S::If { cond, .. } = &s.kind else {
            return None;
        };
        let E::Call {
            callee: Callee::Intrinsic(Intrinsic::FieldPresent),
            args,
        } = &cond.kind
        else {
            return None;
        };
        let made = self.way.at.keys().any(|(at, _)| *at == cond.span);
        copied(args.first().filter(|_| made)?)
    }

    fn stmt(&mut self, s: &Stmt) -> bool {
        if self.present(s).is_some() {
            return true;
        }
        match &s.kind {
            S::Let {
                local,
                init: Some(x),
            } => {
                self.expr(x);
                match &x.kind {
                    E::Closure(d) => _ = self.functions.insert(*local, *d),
                    _ => self.used(x, Use::Into(*local)),
                }
            }
            S::LetPat { pat, init } => {
                self.expr(init);
                if let PatKind::Adt { fields } = &pat.kind {
                    for (i, _) in fields {
                        self.used(init, Use::Read(*i, init.ty));
                    }
                }
            }
            S::Expr(x) | S::Return(Some(x)) => self.expr(x),
            S::If { cond, then, els } => {
                self.expr(cond);
                let there = self.no_null(cond).and_then(|(l, there)| match there {
                    true => Some((l, then)),
                    false => Some((l, els.as_ref()?)),
                });
                if let Some((l, b)) = there {
                    self.where_there(l, |r| _ = r.block(b));
                }
            }
            S::While { cond, .. } => self.expr(cond),
            S::ForOf { iter, .. } => self.expr(iter),
            S::Block(b) => _ = self.block(b),
            S::Try { body, .. } => _ = self.block(body),
            _ => {}
        }
        !leaves(self.way.cx, s)
    }

    /// `e`, which runs: what of it runs with it.
    fn expr(&mut self, e: &Expr) {
        if self.way.whole.contains(&(e.span, e.ty)) {
            self.used(e, Use::Whole);
        }
        match &e.kind {
            // What a copy reads to make the object is no use of it.
            E::AdtLit { .. } if self.copy(e).is_some() => {}
            E::AdtLit { fields: xs, .. }
            | E::Variant { args: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs) => xs.iter().for_each(|x| self.expr(x)),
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
            | E::Logical { lhs: x, .. } => self.expr(x),
            E::If { cond, then, els } => {
                self.expr(cond);
                if let Some((l, there)) = self.no_null(cond) {
                    let x = if there { then } else { els };
                    self.where_there(l, |r| r.expr(x));
                }
            }
            E::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                if let Some((l, x)) = arms.iter().find_map(some_of) {
                    self.used(scrutinee, Use::Into(l));
                    self.where_there(l, |r| r.expr(x));
                }
            }
            E::Assign { value, .. } | E::CompoundAssign { value, .. } => self.expr(value),
            E::Binary { lhs: a, rhs: b, .. }
            | E::Index {
                base: a, index: b, ..
            } => {
                self.expr(a);
                self.expr(b);
            }
            E::Field { base, index, .. } => {
                self.expr(base);
                self.used(base, Use::Read(*index, base.ty));
            }
            E::Block(b) => _ = self.block(b),
            E::New { def, args, .. } => {
                args.iter().for_each(|a| self.expr(a));
                // The constructor's first parameter is the new object.
                if let Some(d) = self.way.cx.adt(*def).and_then(|a| a.ctor) {
                    self.given(d, args, 1);
                }
            }
            E::Call { callee, args } => {
                args.iter().for_each(|a| self.expr(a));
                // `JSON.stringify(x)` is a look where it is called.
                for a in args {
                    if self.way.whole.contains(&(e.span, a.ty)) {
                        self.used(a, Use::Whole);
                    }
                }
                let called = match callee {
                    Callee::Def(d, _) => Some(*d),
                    Callee::Indirect(c) => match &c.kind {
                        E::Local(l, _) => self.functions.get(l).copied(),
                        E::Global(g) => match self.way.cx.info.get(g.0 as usize) {
                            Some(DefInfo::Global(g)) if !g.mutable => {
                                g.init.as_ref().and_then(function)
                            }
                            _ => None,
                        },
                        _ => function(c),
                    },
                    _ => None,
                };
                if let Some(d) = called {
                    self.given(d, args, 0);
                }
            }
            E::Lit(_)
            | E::ConstArray(_)
            | E::Local(..)
            | E::Global(_)
            | E::FnRef(..)
            | E::Closure(_) => {}
        }
    }
}

/// The function `e` is.
fn function(e: &Expr) -> Option<DefId> {
    match &e.kind {
        E::Closure(d) | E::FnRef(d, _) => Some(*d),
        _ => None,
    }
}

/// The variable of `Some(x) => body`, and the body.
fn some_of(a: &Arm) -> Option<(LocalId, &Expr)> {
    match (&a.pat.kind, &a.guard) {
        (PatKind::Some(p), None) => match p.kind {
            PatKind::Binding(l, _) => Some((l, &a.body)),
            _ => None,
        },
        _ => None,
    }
}

/// What the field `f` of a copy is read of.
fn copied(f: &Expr) -> Option<&Expr> {
    match &f.kind {
        E::Field { base, .. } => Some(base),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => copied(args.first()?),
        E::WrapSome(x) | E::Cast(x) | E::ToDyn { expr: x, .. } => copied(x),
        _ => None,
    }
}

/// Is `x` what an object literal has for a field it doesn't name?
fn absent(x: &Expr) -> bool {
    matches!(
        &x.kind,
        E::Lit(Lit::Null)
            | E::Call {
                callee: Callee::Intrinsic(Intrinsic::FieldAbsent),
                ..
            }
    )
}
