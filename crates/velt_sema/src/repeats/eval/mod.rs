//! Walks a function that may run again as if it ran, with what each value depends on in place of
//! its values. Every branch is taken; a loop runs until nothing new is learned.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::Span;

mod calls;
mod outside;

use crate::hir::{
    AdtKind, Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, LocalId, Pat,
    PatKind, Program, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::ownership::local_closures::walk::children;
use crate::visit_ref::{self, Visit};

use super::facts::{bare, changes, fn_name, is_named, of_std, root_local, Facts};
use super::value::{Deps, Env, Kind, Val};
use super::{Again, Promises};

/// How many functions down helpers are followed.
const MAX_DEPTH: usize = 24;
/// Rounds a loop's body is walked at most; what isn't settled then isn't known.
const MAX_ROUNDS: usize = 8;

pub(super) struct Eval<'a> {
    p: &'a Program,
    promises: &'a Promises,
    facts: &'a Facts,
    asked: &'a BTreeSet<(u32, u32, u32)>,
    pub whole: BTreeSet<String>,
    pub values: Vec<(Span, Deps)>,
    stack: Vec<DefId>,
    /// The type of the object the maker is given, whose fields change without a write to be seen.
    given: Option<TyId>,
}

/// One run of a function.
struct Run {
    def: DefId,
    env: Env,
    /// What decides whether the code being walked runs at all.
    path: Deps,
    result: Option<Val>,
    /// A `return`, `break`, `continue` or `throw` was met.
    left: bool,
}

impl<'a> Eval<'a> {
    pub fn new(
        p: &'a Program,
        promises: &'a Promises,
        facts: &'a Facts,
        asked: &'a BTreeSet<(u32, u32, u32)>,
    ) -> Self {
        Eval {
            p,
            promises,
            facts,
            asked,
            whole: BTreeSet::new(),
            values: vec![],
            stack: vec![],
            given: None,
        }
    }

    fn function(&self, d: DefId) -> Option<&'a FnDef> {
        match self.p.defs.get(d.0 as usize) {
            Some(Def::Fn(f)) => Some(f),
            _ => None,
        }
    }

    fn lost(&self, t: TyId, why: &str) -> Kind {
        match self.kind_at(t, String::new()) {
            Kind::Plain => Kind::Plain,
            _ => Kind::Lost(why.to_string()),
        }
    }

    fn effect(&mut self, what: impl Into<String>) {
        self.whole.insert(what.into());
    }

    /// Runs `d`, its captured variables from `around`.
    fn call(&mut self, d: DefId, around: Option<Env>, args: Vec<Val>) -> Val {
        let Some(f) = self.function(d) else {
            return self.not_known(d, args);
        };
        if self.stack.len() >= MAX_DEPTH || self.stack.contains(&d) {
            let mut v = self.not_known(d, args);
            // What it captured may be read there too.
            v.deps
                .unknown
                .insert(format!("`{}` calls itself", short(&f.name)));
            self.effect(format!("`{}` calls itself", short(&f.name)));
            return v;
        }
        if f.is_async || f.is_generator {
            self.effect(format!(
                "calls `{}`, which is async or a generator",
                short(&f.name)
            ));
        }
        let env: Env = Rc::new(RefCell::new(FxHashMap::default()));
        for c in &f.captures {
            let v = around
                .as_ref()
                .and_then(|a| a.borrow().get(&c.outer).cloned());
            let lost = || Val::of(Kind::Lost("a captured variable".to_string()));
            env.borrow_mut().insert(c.inner, v.unwrap_or_else(lost));
        }
        let own = f.params.iter().skip(f.captures.len());
        for (x, v) in own.zip(args) {
            env.borrow_mut().insert(x.local, v);
        }
        self.stack.push(d);
        let mut run = Run {
            def: d,
            env,
            path: Deps::default(),
            result: None,
            left: false,
        };
        let value = self.block(&mut run, &f.body.block);
        self.stack.pop();
        match run.result {
            Some(r) => r.or(value),
            None => value,
        }
    }

    /// The result of a call that can't be followed.
    fn not_known(&self, d: DefId, args: Vec<Val>) -> Val {
        let mut deps = Deps::default();
        args.iter().for_each(|a| deps.add(&a.deps));
        let why = format!("`{}`", short(fn_name(self.p, d)));
        Val {
            deps,
            kind: Kind::Lost(why),
        }
    }

    fn block(&mut self, r: &mut Run, b: &Block) -> Val {
        for s in &b.stmts {
            self.stmt(r, s);
        }
        match &b.value {
            Some(e) => self.expr(r, e),
            None => Val::plain(),
        }
    }

    /// Runs `body` under a condition: what it decides also decides what follows, if `body` may leave.
    fn under(&mut self, r: &mut Run, cond: &Deps, body: &mut dyn FnMut(&mut Self, &mut Run)) {
        let before = r.path.clone();
        let left = std::mem::replace(&mut r.left, false);
        r.path.add(cond);
        body(self, r);
        if !r.left {
            r.path = before;
        }
        r.left |= left;
    }

    fn stmt(&mut self, r: &mut Run, s: &Stmt) {
        match &s.kind {
            S::Let { local, init } => {
                let v = match init {
                    Some(e) => self.expr(r, e),
                    None => Val::plain(),
                };
                let v = v.with(&r.path);
                r.env.borrow_mut().insert(*local, v);
            }
            S::LetPat { pat, init } => {
                let v = self.expr(r, init).with(&r.path);
                self.bind(r, pat, v);
            }
            S::Expr(e) => {
                self.expr(r, e);
            }
            S::Return(e) => {
                let v = match e {
                    Some(e) => self.expr(r, e),
                    None => Val::plain(),
                };
                let v = v.with(&r.path);
                r.result = Some(match r.result.take() {
                    Some(old) => old.or(v),
                    None => v,
                });
                r.left = true;
            }
            S::If { cond, then, els } => {
                let c = self.expr(r, cond).deps;
                self.under(r, &c, &mut |s, r| {
                    s.block(r, then);
                });
                if let Some(els) = els {
                    self.under(r, &c, &mut |s, r| {
                        s.block(r, els);
                    });
                }
            }
            S::While {
                cond, body, step, ..
            } => self.rounds(r, &mut |s, r| {
                let c = s.expr(r, cond).deps;
                s.under(r, &c, &mut |s, r| {
                    s.block(r, body);
                    if let Some(e) = step {
                        s.expr(r, e);
                    }
                });
            }),
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                let list = self.expr(r, iter);
                self.rounds(r, &mut |s, r| {
                    let item = s.element(&list, binding.ty, iter.ty);
                    let deps = item.deps.clone();
                    s.under(r, &deps, &mut |s, r| {
                        s.bind(r, binding, item.clone());
                        s.block(r, body);
                    });
                });
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.effect("has a `try`");
                self.block(r, body);
                if let Some((_, b)) = catch {
                    self.block(r, b);
                }
                if let Some(b) = finally {
                    self.block(r, b);
                }
            }
            S::Break(_) | S::Continue(_) => r.left = true,
            S::Block(b) => {
                self.block(r, b);
            }
        }
    }

    /// Walks a loop's body until the variables no longer learn anything.
    fn rounds(&mut self, r: &mut Run, body: &mut dyn FnMut(&mut Self, &mut Run)) {
        let seen = |r: &Run| {
            let vars = r.env.borrow();
            let mut all: Vec<_> = vars.iter().map(|(l, v)| (l.0, v.deps.clone())).collect();
            all.sort_by_key(|(l, _)| *l);
            (all, r.path.clone())
        };
        for _ in 0..MAX_ROUNDS {
            let before = seen(r);
            body(self, r);
            if seen(r) == before {
                return;
            }
        }
        self.effect("a loop that isn't settled");
    }

    fn bind(&mut self, r: &mut Run, pat: &Pat, v: Val) {
        match &pat.kind {
            PatKind::Binding(l, _) => {
                r.env.borrow_mut().insert(*l, v);
            }
            PatKind::Adt { fields } => {
                for (i, sub) in fields {
                    let f = self.field(&v, pat.ty, *i, sub.ty);
                    self.bind(r, sub, f);
                }
            }
            PatKind::Tuple(xs) => {
                for (i, sub) in xs.iter().enumerate() {
                    let f = self.field(&v, pat.ty, i as u32, sub.ty);
                    self.bind(r, sub, f);
                }
            }
            PatKind::Array { elems, rest } => {
                for sub in elems {
                    let x = self.element(&v, sub.ty, pat.ty);
                    self.bind(r, sub, x);
                }
                if let Some(l) = rest {
                    let kind = Kind::Lost("the rest of an array".to_string());
                    r.env.borrow_mut().insert(*l, Val { deps: v.deps, kind });
                }
            }
            PatKind::Variant { args, .. } => {
                for sub in args {
                    let x = Val {
                        deps: v.deps.clone(),
                        kind: match &v.kind {
                            Kind::At(p) => self.kind_at(sub.ty, p.clone()),
                            Kind::Plain => Kind::Plain,
                            _ => self.lost(sub.ty, "a part of a union"),
                        },
                    };
                    self.bind(r, sub, x);
                }
            }
            PatKind::Some(x) => self.bind(r, x, v),
            PatKind::Or(xs) => xs.iter().for_each(|x| self.bind(r, x, v.clone())),
            PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
        }
    }

    /// The name of field `i` of a `t`, and whether it is a place by itself.
    fn field_of(&self, t: TyId, i: u32) -> (String, bool) {
        match self.p.types.kind(t) {
            TyKind::Adt(d, _) => match self.p.def(*d) {
                Def::Adt(a) => {
                    let name = a.fields.get(i as usize).map(|f| f.name.clone());
                    let name = name.unwrap_or_default();
                    let place = self.is_place(&a.name, &name);
                    (name, place)
                }
                _ => (i.to_string(), false),
            },
            TyKind::Option(x, _) => self.field_of(*x, i),
            _ => (i.to_string(), false),
        }
    }

    fn type_of_field(&self, t: TyId, name: &str) -> Option<TyId> {
        let TyKind::Adt(d, _) = self.p.types.kind(t) else {
            return None;
        };
        let Def::Adt(a) = self.p.def(*d) else {
            return None;
        };
        a.fields.iter().find(|f| f.name == name).map(|f| f.ty)
    }

    /// May a `t` be the object the maker is given? Object types are structural: one of the same
    /// fields, or of some of them.
    fn is_given(&self, t: TyId) -> bool {
        let Some(given) = self.given else {
            return false;
        };
        let fields = |t: TyId| match self.p.types.kind(t) {
            TyKind::Adt(d, _) => match self.p.def(*d) {
                Def::Adt(a) if a.kind != AdtKind::Class => Some(&a.fields),
                _ => None,
            },
            _ => None,
        };
        match self.p.types.kind(t) {
            TyKind::Option(x, _) => self.is_given(*x),
            _ if t == given => true,
            _ => match (fields(t), fields(given)) {
                (Some(some), Some(all)) => {
                    (some.iter()).all(|f| all.iter().any(|g| g.name == f.name))
                }
                _ => false,
            },
        }
    }

    fn is_place(&self, class: &str, member: &str) -> bool {
        (self.promises.places.iter())
            .any(|p| is_named(class, &p.class) && p.members.iter().any(|m| m == member))
    }

    /// The place `member` of `base`.
    fn place(&self, base: &Val, member: &str, ty: TyId) -> Val {
        let mut deps = base.deps.clone();
        let kind = match &base.kind {
            Kind::At(p) | Kind::Given(p) => {
                let at = format!("{p}.{member}");
                deps.places.insert(at.clone());
                self.kind_at(ty, at)
            }
            // Made in this run: nobody else can write it.
            Kind::Fresh | Kind::Fields(_) => self.lost(ty, "a place made here"),
            Kind::Lost(why) | Kind::Assigned(why) => {
                deps.unknown.insert(format!("a place by way of {why}"));
                self.lost(ty, why)
            }
            Kind::Plain | Kind::Fn(..) | Kind::Handed(_) => {
                deps.unknown.insert("a place of something else".to_string());
                self.lost(ty, "something else")
            }
        };
        Val { deps, kind }
    }

    /// Adds that `base`, a `t` from outside, may be written into by some code.
    fn looked_into(&self, base: &Val, t: TyId, field: Option<&str>, deps: &mut Deps) -> bool {
        let from_outside = matches!(base.kind, Kind::At(_) | Kind::Given(_) | Kind::Lost(_));
        let changes = from_outside && self.facts.may_change(self.p, t, field);
        if changes {
            let of = field.map(|f| format!("`{f}` of ")).unwrap_or_default();
            deps.loose.insert(format!(
                "{of}a `{}`, which some code changes",
                self.type_name(t)
            ));
        }
        changes
    }

    fn type_name(&self, t: TyId) -> String {
        match self.p.types.kind(t) {
            TyKind::Adt(d, _) => match self.p.def(*d) {
                Def::Adt(a) => short(&a.name).to_string(),
                Def::Enum(e) => short(&e.name).to_string(),
                _ => "value".to_string(),
            },
            TyKind::Option(x, _) => self.type_name(*x),
            TyKind::Array(x) => format!("{}[]", self.type_name(*x)),
            TyKind::Map(..) => "Map".to_string(),
            TyKind::Str => "string".to_string(),
            TyKind::Dyn(d, _) => match self.p.def(*d) {
                Def::Interface(i) => short(&i.name).to_string(),
                _ => "value".to_string(),
            },
            _ => "value".to_string(),
        }
    }

    fn field(&mut self, base: &Val, base_ty: TyId, i: u32, ty: TyId) -> Val {
        let (name, place) = self.field_of(base_ty, i);
        if place {
            return self.place(base, &name, ty);
        }
        let mut deps = base.deps.clone();
        match &base.kind {
            Kind::Fields(vs) => match vs.get(i as usize) {
                Some(v) => return v.clone().with(&base.deps),
                None => deps
                    .unknown
                    .extend(["a field that isn't there".to_string()]),
            },
            Kind::Given(p) => {
                let at = format!("{p}.{name}");
                deps.places.insert(at.clone());
                let kind = self.kind_at(ty, at);
                return Val { deps, kind };
            }
            Kind::Handed(given) if *given == name => {
                return Val {
                    deps,
                    kind: Kind::Given("props".to_string()),
                };
            }
            Kind::Handed(_) => {
                let kind = self.kind_at(ty, name);
                return Val { deps, kind };
            }
            _ => {}
        }
        let mut changes = self.looked_into(base, base_ty, Some(&name), &mut deps);
        if matches!(base.kind, Kind::At(_) | Kind::Lost(_)) && self.is_given(base_ty) {
            deps.loose
                .insert(format!("`{name}` of what it is given, by another way"));
            changes = true;
        }
        let kind = match &base.kind {
            Kind::At(p) if !changes => self.kind_at(ty, format!("{p}.{name}")),
            Kind::At(p) => self.lost(ty, &format!("`{p}.{name}`, which some code changes")),
            Kind::Lost(why) => self.lost(ty, why),
            _ => self.lost(ty, "a part of what is made here"),
        };
        Val { deps, kind }
    }

    /// An element of `list`, a `list_ty`.
    fn element(&mut self, list: &Val, ty: TyId, list_ty: TyId) -> Val {
        let mut deps = list.deps.clone();
        let changes = self.looked_into(list, list_ty, None, &mut deps);
        let kind = match &list.kind {
            Kind::At(p) if !changes => self.kind_at(ty, format!("{p}[]")),
            Kind::At(p) => self.lost(ty, &format!("`{p}`, which some code changes")),
            Kind::Lost(why) => self.lost(ty, why),
            _ => self.lost(ty, "a list made here"),
        };
        Val { deps, kind }
    }

    /// The value of `e`. What a value asked for depends on is what everything in its place in the
    /// source depends on: the check may have made statements of it, with nothing left that stands
    /// for the whole.
    fn expr(&mut self, r: &mut Run, e: &Expr) -> Val {
        let v = self.value(r, e);
        let (file, lo, hi) = (e.span.file.0, e.span.lo, e.span.hi);
        let around: Vec<(u32, u32, u32)> = (self.asked.range((file, 0, 0)..=(file, lo, u32::MAX)))
            .filter(|(_, _, h)| *h >= hi && hi > lo)
            .copied()
            .collect();
        if around.is_empty() {
            return v;
        }
        let mut deps = v.deps.clone().with(&r.path);
        // A list is what it holds, by whatever way it is handed on.
        if matches!(self.p.types.kind(e.ty), TyKind::Array(_) | TyKind::Map(..)) {
            self.looked_into(&v, e.ty, None, &mut deps);
        }
        for (_, l, h) in around {
            let mut deps = deps.clone();
            // An object that is handed on is looked into by whoever gets it.
            if let (Kind::Lost(why), true) = (&v.kind, (l, h) == (lo, hi)) {
                if self.holds_place(e.ty, 6) {
                    deps.unknown
                        .insert(format!("a place in what comes by way of {why}"));
                }
            }
            let at = Span::new(e.span.file, l, h);
            match self.values.iter_mut().find(|(s, _)| *s == at) {
                Some((_, d)) => d.add(&deps),
                None => self.values.push((at, deps)),
            }
        }
        v
    }

    /// May a `t` hold a place?
    fn holds_place(&self, t: TyId, levels: u32) -> bool {
        if levels == 0 {
            return true;
        }
        match self.p.types.kind(t) {
            TyKind::Adt(d, args) => {
                args.iter().any(|a| self.holds_place(*a, levels - 1))
                    || match self.p.def(*d) {
                        Def::Adt(a) if of_std(&a.name) => false,
                        Def::Adt(a) => {
                            (self.promises.places.iter()).any(|p| is_named(&a.name, &p.class))
                                || a.fields.iter().any(|f| self.holds_place(f.ty, levels - 1))
                        }
                        _ => false,
                    }
            }
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => {
                self.holds_place(*x, levels - 1)
            }
            TyKind::Map(k, v) => {
                self.holds_place(*k, levels - 1) || self.holds_place(*v, levels - 1)
            }
            TyKind::Tuple(xs) => xs.iter().any(|x| self.holds_place(*x, levels - 1)),
            _ => false,
        }
    }

    fn value(&mut self, r: &mut Run, e: &Expr) -> Val {
        match &e.kind {
            E::Lit(_) => Val::plain(),
            E::ConstArray(_) => Val::of(Kind::Fresh),
            E::Local(l, _) => {
                let v = r.env.borrow().get(l).cloned().unwrap_or_else(Val::plain);
                if let Kind::Assigned(name) = &v.kind {
                    let mut deps = v.deps.clone();
                    deps.loose
                        .insert(format!("`{name}`, which is assigned somewhere"));
                    let kind = self.lost(e.ty, &format!("`{name}`, which is assigned"));
                    return Val { deps, kind };
                }
                v
            }
            E::Global(d) => match self.p.def(*d) {
                Def::Global(g) if g.c_const.is_some() || self.facts.is_written(*d) => {
                    let mut deps = Deps::default();
                    let name = short(&g.name);
                    deps.loose
                        .insert(format!("`{name}`, a variable of a module"));
                    let kind = self.lost(e.ty, &format!("`{name}`, a variable"));
                    Val { deps, kind }
                }
                Def::Global(g) => match &bare(&g.init).kind {
                    E::Closure(k) => Val::of(Kind::Fn(*k, None)),
                    E::FnRef(d, _) => Val::of(Kind::Fn(*d, None)),
                    _ => Val::of(self.kind_at(e.ty, short(&g.name).to_string())),
                },
                _ => Val::of(self.lost(e.ty, "a module")),
            },
            E::FnRef(d, _) => Val::of(Kind::Fn(*d, None)),
            E::Closure(k) => {
                // It keeps what the variables of this run hold; one that is assigned outside it
                // reads when it runs.
                let mut deps = Deps::default();
                if let Some(f) = self.function(*k) {
                    for c in &f.captures {
                        if let Some(v) = r.env.borrow().get(&c.outer) {
                            deps.add(&v.deps);
                        }
                    }
                }
                Val {
                    deps,
                    kind: Kind::Fn(*k, Some(r.env.clone())),
                }
            }
            E::Field { base, index, .. } => {
                let b = self.expr(r, base);
                self.field(&b, base.ty, *index, e.ty)
            }
            E::Index { base, index, .. } => {
                let b = self.expr(r, base);
                let i = self.expr(r, index);
                self.element(&b, e.ty, base.ty).with(&i.deps)
            }
            E::Cast(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::Upcast(x)
            | E::Downcast(x)
            | E::UnwrapVariant { expr: x, .. } => self.expr(r, x),
            E::ToDyn { expr, .. } => self.expr(r, expr),
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                let v = self.expr(r, value).with(&r.path);
                self.write(r, place, &v);
                Val::plain().with(&v.deps)
            }
            E::Logical { lhs, rhs, .. } => {
                let a = self.expr(r, lhs);
                let mut b = Val::plain();
                self.under(r, &a.deps, &mut |s, r| b = s.expr(r, rhs));
                a.or(b)
            }
            E::If { cond, then, els } => {
                let c = self.expr(r, cond).deps;
                let (mut a, mut b) = (Val::plain(), Val::plain());
                self.under(r, &c, &mut |s, r| a = s.expr(r, then));
                self.under(r, &c, &mut |s, r| b = s.expr(r, els));
                a.or(b).with(&c)
            }
            E::Match { scrutinee, arms } => {
                let on = self.expr(r, scrutinee);
                let mut out: Option<Val> = None;
                for a in arms {
                    self.under(r, &on.deps, &mut |s, r| {
                        s.bind(r, &a.pat, on.clone());
                        let g = match &a.guard {
                            Some(g) => s.expr(r, g).deps,
                            None => Deps::default(),
                        };
                        let v = s.expr(r, &a.body).with(&g);
                        out = Some(match out.take() {
                            Some(o) => o.or(v),
                            None => v,
                        });
                    });
                }
                out.unwrap_or_else(Val::plain).with(&on.deps)
            }
            E::Block(b) => self.block(r, b),
            E::Await(x) => {
                self.effect("waits");
                self.expr(r, x)
            }
            E::Throw(x) => {
                let v = self.expr(r, x);
                r.left = true;
                Val::plain().with(&v.deps)
            }
            E::AdtLit { fields, spread, .. } => {
                let vs: Vec<Val> = fields.iter().map(|x| self.expr(r, x)).collect();
                if let Some(s) = spread {
                    // What it is spread from is read as a whole.
                    let sources: Vec<Val> = (s.sources.iter())
                        .filter_map(|l| r.env.borrow().get(l).cloned())
                        .collect();
                    let mut deps = Deps::default();
                    vs.iter().chain(&sources).for_each(|v| deps.add(&v.deps));
                    return Val {
                        deps,
                        kind: Kind::Fresh,
                    };
                }
                Val::of(Kind::Fields(vs)).gathered()
            }
            E::Tuple(xs) => {
                let vs: Vec<Val> = xs.iter().map(|x| self.expr(r, x)).collect();
                Val::of(Kind::Fields(vs)).gathered()
            }
            // A value as one of a union's members is that value.
            E::Variant { args, .. } if args.len() == 1 => self.expr(r, &args[0]),
            E::ArrayLit(_) | E::Unary { .. } | E::Binary { .. } | E::Variant { .. } => {
                let mut deps = Deps::default();
                children(e, &mut |x| deps.add(&self.expr(r, x).deps));
                let kind = match &e.kind {
                    E::ArrayLit(_) => Kind::Fresh,
                    _ => self.lost(e.ty, "a union"),
                };
                Val { deps, kind }
            }
            E::New { def, args, .. } => {
                let mut vs: Vec<Val> = args.iter().map(|x| self.expr(r, x)).collect();
                let mut deps = Deps::default();
                vs.iter().for_each(|v| deps.add(&v.deps));
                if let Def::Adt(a) = self.p.def(*def) {
                    if let (Some(c), false) = (a.ctor, of_std(&a.name)) {
                        vs.insert(0, Val::of(Kind::Fresh));
                        deps.add(&self.call(c, None, vs).deps);
                    }
                }
                Val {
                    deps,
                    kind: Kind::Fresh,
                }
            }
            E::Call { callee, args } => self.called(r, e, callee, args),
        }
    }

    /// `place` gets a part that depends on `v`: an effect, unless this run made it.
    fn write(&mut self, r: &mut Run, place: &Expr, v: &Val) {
        let Some(l) = root_local(place) else {
            self.expr(r, place);
            self.effect("writes something from outside");
            return;
        };
        let f = self.function(r.def).expect("a function that runs");
        let captured = f.captures.iter().any(|c| c.inner == l);
        let old = r.env.borrow().get(&l).cloned().unwrap_or_else(Val::plain);
        let name = &f.body.locals[l.0 as usize].name;
        if matches!(place.kind, E::Local(..)) {
            if captured {
                self.effect(format!("assigns `{name}`"));
            }
            let new = old.or(v.clone());
            r.env.borrow_mut().insert(l, new);
            return;
        }
        let by_value = matches!(self.p.types.kind(f.body.locals[l.0 as usize].ty), TyKind::Adt(d, _)
            if matches!(self.p.def(*d), Def::Adt(a) if a.kind == AdtKind::Struct));
        let own = matches!(old.kind, Kind::Fresh | Kind::Fields(_) | Kind::Plain) || by_value;
        if !own || captured {
            self.effect(format!("changes what `{name}` holds"));
        }
        // Its parts aren't told apart any more.
        let kind = match old.kind {
            Kind::Fields(_) => Kind::Fresh,
            k => k,
        };
        let new = Val {
            deps: old.deps.with(&v.deps),
            kind,
        };
        r.env.borrow_mut().insert(l, new);
    }
}

impl Val {
    /// An object depends on what its parts depend on.
    fn gathered(mut self) -> Val {
        if let Kind::Fields(vs) = &self.kind {
            let mut deps = Deps::default();
            vs.iter().for_each(|v| deps.add(&v.deps));
            self.deps = deps;
        }
        self
    }
}

/// The last part of a qualified name.
fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}
