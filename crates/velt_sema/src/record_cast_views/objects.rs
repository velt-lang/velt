//! What the program does with the objects it makes, for the casts of one that nothing else sees
//! ([`super::unseen_objects`]): where each value comes from, how often each variable is named, and
//! what each function is called with.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::variable;
use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::fresh_returns::fresh_callees;
use crate::hir::UseMode;
use crate::hir::{
    Callee, Conversion, Def, DefId, Expr, ExprKind as E, Intrinsic as I, Lit, LocalId, Pat,
    PatKind, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::visit_ref::{self as visit, Visit};

/// A variable, by the function it is in.
pub(super) type Var = (DefId, LocalId);

/// Where a value comes from: every one of these may be it, or be what it holds.
#[derive(Clone, Default)]
pub(super) struct Made {
    /// The variables whose objects it may be, and those it may be the member `.1` of.
    pub vars: Vec<LocalId>,
    pub members_of: Vec<(LocalId, String)>,
    /// The classes and functions that make it, also those variables hold.
    pub by: Vec<DefId>,
    pub called: Vec<Callable>,
    /// The members of the literals it may be, each with its type and what it is given (`None`: not
    /// known).
    pub members: Vec<(String, TyId, Option<Made>)>,
    /// What those functions and classes are given, and an array's elements.
    pub held: Vec<(TyId, Option<Made>)>,
}

/// What a use of a variable tells of its object.
#[derive(Clone)]
pub(super) enum Look {
    /// Nothing that a write changes (`typeof o`, `o === null`).
    Nothing,
    /// What it is then (`"k" in o`, `o.f = 1`).
    Then,
    /// The value of this field, of a plain type.
    Field(String),
    /// The value at the end of this path of fields, of a plain type (`o.at.x`).
    Path(Vec<String>),
}

/// What a call names.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Callable {
    Fn(DefId),
    /// A variable or a constant that holds a closure.
    Local(Var),
    Global(DefId),
    /// A method through an interface: any class's of that name.
    Method(String),
}

pub(super) struct Call {
    pub f: DefId,
    pub at: Span,
    pub args: Vec<Option<Made>>,
}

/// A conversion of an `any`.
pub(super) struct ObjectCast {
    pub f: DefId,
    /// The value's span, and the type it is converted to.
    pub at: Span,
    pub to: TyId,
    pub of: Option<Made>,
}

#[derive(Default)]
pub(super) struct Objects {
    pub casts: Vec<ObjectCast>,
    /// What each variable is given where it is declared, and where.
    pub given: FxHashMap<Var, (Span, Option<Made>)>,
    /// How often each is named, its declaration and a closure's capture included.
    pub named: FxHashMap<Var, usize>,
    /// The uses among them that may tell nothing of what is written to the object later.
    pub passing: FxHashMap<Var, Vec<(Span, Look)>>,
    /// The variables whose object is copied as one of another type, which the program may make a view
    /// of it, and those a function returns.
    pub converted: FxHashSet<Var>,
    pub returned: FxHashSet<Var>,
    pub loops: Vec<(DefId, Span)>,
    pub calls: FxHashMap<Callable, Vec<Call>>,
    /// The closures that variables and constants hold, and a captured variable's own.
    pub closures: FxHashMap<Callable, DefId>,
    pub captured: FxHashMap<Var, Var>,
    /// What is used as a value and not called there: not every call of it is known.
    pub values: FxHashSet<Callable>,
    /// The names read or called of an `any`; `None`: one known only as the program runs.
    pub any_names: FxHashSet<Option<String>>,
}

struct Walk<'a, 'm> {
    cx: &'a Ctx<'m>,
    f: DefId,
    out: Objects,
    /// The callees of calls, and the variables in the places `Objects::passing` is of. By the
    /// expression itself: two uses made of one in the source (`o ?? x`) have one span.
    callees: FxHashSet<*const Expr>,
    passes: FxHashMap<*const Expr, Look>,
    /// The places assigned to, by the expression as well.
    targets: FxHashSet<*const Expr>,
}

impl Ctx<'_> {
    pub(super) fn objects(&self) -> Objects {
        let mut w = Walk {
            cx: self,
            f: super::CONSTANTS,
            out: Objects::default(),
            callees: FxHashSet::default(),
            passes: FxHashMap::default(),
            targets: FxHashSet::default(),
        };
        for i in 0..self.defs.len() {
            let d = DefId(i as u32);
            if std_def(self, d) {
                continue;
            }
            let init = match (&self.defs[i], &self.info[i]) {
                (Some(Def::Fn(f)), _) => {
                    w.f = d;
                    w.returns(f.body.block.value.as_deref());
                    visit::block(&f.body.block, &mut w);
                    w.f = super::CONSTANTS;
                    continue;
                }
                (Some(Def::Global(g)), _) => &g.init,
                (_, DefInfo::Global(g)) => match &g.init {
                    Some(init) => init,
                    None => continue,
                },
                _ => continue,
            };
            if let E::Closure(c) = &init.kind {
                w.out.closures.insert(Callable::Global(d), *c);
            }
            visit::expr(init, &mut w);
        }
        w.out
    }

    /// Is a value of type `t` one that no write changes?
    pub(super) fn plain_value(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Option(t, _) => self.plain_value(*t),
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_) => true,
            _ => (self.union_def(t))
                .and_then(|(d, _)| self.enum_info(d))
                .is_some_and(|e| e.variants.iter().all(|v| self.plain_value(v.payload[0]))),
        }
    }
}

impl Walk<'_, '_> {
    /// What `e` is made of; `None`: not known.
    fn made(&self, e: &Expr) -> Option<Made> {
        let mut made = Made::default();
        self.add(e, &mut made).then_some(made)
    }

    fn add(&self, e: &Expr, made: &mut Made) -> bool {
        if self.cx.plain_value(e.ty) {
            return true;
        }
        if let Some(l) = variable(e) {
            made.vars.push(l);
            return true;
        }
        let known = |x: &Expr| (x.ty, self.made(x));
        match &e.kind {
            E::Lit(_) | E::ConstArray(_) | E::Closure(_) => true,
            E::ToDyn { expr: x, .. } | E::WrapSome(x) | E::UnwrapSome(x, _) | E::Upcast(x) => {
                self.add(x, made)
            }
            E::If { then, els, .. } => self.add(then, made) && self.add(els, made),
            E::Block(b) => b.value.as_ref().is_some_and(|v| self.add(v, made)),
            E::Match { arms, .. } => arms.iter().all(|a| self.add(&a.body, made)),
            // An object given as another type: the program may see it through the copy.
            E::AdtLit { converted, .. } if *converted != Conversion::No => {
                let sources = copied(e);
                made.vars.extend(&sources);
                !sources.is_empty()
            }
            E::AdtLit { fields, .. } => {
                let names = (0..).map(|i| self.field(e.ty, i));
                for (name, x) in names.zip(fields) {
                    let Some(name) = name else {
                        return false;
                    };
                    let (ty, given) = known(x);
                    made.members.push((name, ty, given));
                }
                true
            }
            E::ArrayLit(xs) | E::Tuple(xs) => {
                made.held.extend(xs.iter().map(known));
                true
            }
            E::Field { base, index, .. } => {
                let member = variable(base).zip(self.field(base.ty, *index));
                made.members_of.extend(member.clone());
                member.is_some()
            }
            E::New { args, .. }
            | E::Call {
                callee: Callee::Def(..),
                args,
            } => {
                if self.clones(e) {
                    return true;
                }
                let Some(by) = fresh_callees(e) else {
                    return false;
                };
                made.by.extend(by);
                made.held.extend(args.iter().map(known));
                true
            }
            E::Call {
                callee: Callee::Indirect(to),
                args,
            } => {
                let to = named(to, self.f);
                made.called.extend(to.clone());
                made.held.extend(args.iter().map(known));
                to.is_some()
            }
            _ => false,
        }
    }

    /// Is `e` a call of `structuredClone`, whose result holds nothing of its argument?
    fn clones(&self, e: &Expr) -> bool {
        let E::Call {
            callee: Callee::Def(d, _),
            ..
        } = &e.kind
        else {
            return false;
        };
        let info = self.cx.info.get(d.0 as usize);
        matches!(info, Some(DefInfo::Fn(f)) if f.name.ends_with("structuredClone"))
            && std_def(self.cx, *d)
    }

    /// The name of field `index` of `t`.
    fn field(&self, t: TyId, index: u32) -> Option<String> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return None;
        };
        let f = self.cx.adt(*d)?.fields.get(index as usize)?;
        Some(f.name.clone())
    }

    /// The variable that `e`, a field of an object within another, starts at, and the names on the way.
    fn field_path<'e>(&self, mut e: &'e Expr) -> Option<(&'e Expr, Vec<String>)> {
        let mut names = vec![];
        while let E::Field { base, index, .. } = &e.kind {
            names.push(self.field(base.ty, *index)?);
            e = base;
        }
        (names.len() > 1 && matches!(e.kind, E::Local(..))).then_some((e, names))
    }

    fn call(&mut self, to: Callable, at: Span, args: Vec<Option<Made>>) {
        let f = self.f;
        let calls = self.out.calls.entry(to).or_default();
        calls.push(Call { f, at, args });
    }

    fn returns(&mut self, e: Option<&Expr>) {
        let var = e.and_then(value_variable).map(|l| (self.f, l));
        self.out.returned.extend(var);
    }

    /// The variable `e` is, whatever it is seen as, is in a place `Objects::passing` is of.
    fn passes(&mut self, e: &Expr, look: Look) {
        match &e.kind {
            // (A write through a cast, `(o as T).f = 1`, is met again as the field it names.)
            E::Local(..) => _ = self.passes.entry(e).or_insert(look),
            E::ToDyn { expr: x, .. } | E::WrapSome(x) | E::UnwrapSome(x, _) | E::Upcast(x) => {
                self.passes(x, look)
            }
            E::Call {
                callee: Callee::Intrinsic(I::Share | I::AnyTo),
                args,
            } => {
                if let [x] = args.as_slice() {
                    self.passes(x, look);
                }
            }
            _ => {}
        }
    }

    fn intrinsic(&mut self, i: I, e: &Expr, args: &[Expr]) {
        match (i, args) {
            (I::AnyTypeof | I::AnyTruthy | I::AnyIsArray | I::AnyIsPromise, [x, ..])
            | (I::IsNull | I::IsNullish, [x]) => self.passes(x, Look::Nothing),
            (I::AnyStrictEq | I::AnyLooseEq, [a, b]) => {
                // A copy is told from the object where it is compared with one.
                if self.never_object(b) {
                    self.passes(a, Look::Nothing);
                } else if self.never_object(a) {
                    self.passes(b, Look::Nothing);
                }
            }
            (I::AnyHas, [x, ..]) => self.passes(x, Look::Then),
            (I::AnyGet | I::AnyCall | I::AnyIndex, [_, key, ..]) => {
                let name = match &key.kind {
                    E::Lit(Lit::Str(s)) => Some(s.to_string()),
                    _ => None,
                };
                if i != I::AnyIndex {
                    self.out.any_names.insert(name);
                }
            }
            (I::AnyTo, [value]) => {
                let to = self.cx.ty.opt_payload(e.ty).unwrap_or(e.ty);
                let of = self.made(value);
                let (f, at) = (self.f, value.span);
                self.out.casts.push(ObjectCast { f, at, to, of });
            }
            _ => {}
        }
    }

    /// Is `e` a value that is no object?
    fn never_object(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Lit(_) => true,
            E::ToDyn { expr: x, .. } => self.never_object(x) || self.cx.plain_value(x.ty),
            _ => self.cx.plain_value(e.ty),
        }
    }

    fn given(&mut self, l: LocalId, at: Span, made: Option<Made>) {
        self.out.given.insert((self.f, l), (at, made));
    }

    /// `const { a, b } = init`: each variable is that member of `init`.
    fn pattern(&mut self, p: &Pat, at: Span, init: &Expr) {
        let PatKind::Adt { fields } = &p.kind else {
            return;
        };
        let Some(of) = variable(init) else {
            return;
        };
        for (i, x) in fields {
            let PatKind::Binding(l, _) = &x.kind else {
                continue;
            };
            let made = self.field(init.ty, *i).map(|name| Made {
                members_of: vec![(of, name)],
                ..Made::default()
            });
            self.given(*l, at, made);
        }
    }
}

/// The variables whose objects the literal `e` copies the fields of.
fn copied(e: &Expr) -> Vec<LocalId> {
    let E::AdtLit { fields, spread, .. } = &e.kind else {
        return vec![];
    };
    let mut out: Vec<LocalId> = spread.iter().flat_map(|s| s.sources.clone()).collect();
    for x in fields {
        let mut x = x;
        loop {
            match &x.kind {
                E::WrapSome(y) | E::ToDyn { expr: y, .. } | E::Upcast(y) => x = y,
                E::Field { base, .. } => {
                    out.extend(variable(base));
                    break;
                }
                _ => break,
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The variable `e` is, whatever it is seen as.
fn value_variable(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::ToDyn { expr: x, .. } | E::WrapSome(x) | E::UnwrapSome(x, _) | E::Upcast(x) => {
            value_variable(x)
        }
        _ => variable(e),
    }
}

/// The variable or constant `e` that may hold a closure.
fn named(e: &Expr, f: DefId) -> Option<Callable> {
    match &e.kind {
        E::Global(d) => Some(Callable::Global(*d)),
        _ => variable(e).map(|l| Callable::Local((f, l))),
    }
}

impl Visit for Walk<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } => {
                if let E::Closure(c) = &init.kind {
                    let v = Callable::Local((self.f, *local));
                    self.out.closures.insert(v, *c);
                }
                let made = self.made(init);
                self.given(*local, s.span, made);
            }
            S::LetPat { pat, init } => self.pattern(pat, s.span, init),
            S::Return(e) => self.returns(e.as_ref()),
            S::While { .. } | S::ForOf { .. } => self.out.loops.push((self.f, s.span)),
            _ => {}
        }
    }

    fn local(&mut self, l: LocalId) {
        *self.out.named.entry((self.f, l)).or_default() += 1;
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Closure(c) => {
                if let Some(Some(Def::Fn(f))) = self.cx.defs.get(c.0 as usize) {
                    for k in &f.captures {
                        *self.out.named.entry((self.f, k.outer)).or_default() += 1;
                        self.out.captured.insert((*c, k.inner), (self.f, k.outer));
                    }
                }
            }
            E::FnRef(d, _) => _ = self.out.values.insert(Callable::Fn(*d)),
            E::Local(l, _) => {
                let v = (self.f, *l);
                if !self.callees.contains(&std::ptr::from_ref(e)) {
                    self.out.values.insert(Callable::Local(v));
                }
                if let Some(look) = self.passes.get(&std::ptr::from_ref(e)) {
                    let uses = self.out.passing.entry(v).or_default();
                    uses.push((e.span, look.clone()));
                }
            }
            E::Global(d) if !self.callees.contains(&std::ptr::from_ref(e)) => {
                self.out.values.insert(Callable::Global(*d));
            }
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                self.targets.insert(std::ptr::from_ref(&**place));
                if let E::Field { base, .. } = &place.kind {
                    if self.cx.plain_value(place.ty) {
                        self.passes(base, Look::Then);
                    }
                }
            }
            E::Field { base, index, mode } if self.cx.plain_value(e.ty) => {
                let known = self.passes.contains_key(&std::ptr::from_ref(&**base));
                // Not one that is written to: a class's instance on the way takes it, and the writes
                // that are listed name none of those.
                let read =
                    *mode != UseMode::BorrowMut && !self.targets.contains(&std::ptr::from_ref(e));
                if let Some((root, path)) = self.field_path(e).filter(|_| read && !known) {
                    self.passes(root, Look::Path(path));
                }
                let name = self.field(base.ty, *index).filter(|_| !known);
                if let Some(name) = name {
                    self.passes(base, Look::Field(name));
                }
            }
            E::AdtLit { converted, .. } if *converted != Conversion::No => {
                for l in copied(e) {
                    // Whatever its fields are, the copy may be of use as the object.
                    *self.out.named.entry((self.f, l)).or_default() += 1;
                    self.out.converted.insert((self.f, l));
                }
            }
            E::New { def, args, .. } => {
                if let Some(ctor) = self.cx.adt(*def).and_then(|a| a.ctor) {
                    // Its `this` comes first.
                    let mut given = vec![None];
                    given.extend(args.iter().map(|a| self.made(a)));
                    self.call(Callable::Fn(ctor), e.span, given);
                }
            }
            E::Call { callee, args } => {
                let given = |w: &Self| args.iter().map(|a| w.made(a)).collect();
                match callee {
                    Callee::Def(d, _) => self.call(Callable::Fn(*d), e.span, given(self)),
                    Callee::Virtual { slot } => {
                        let class = args.first().and_then(|a| self.cx.class_of(a.ty));
                        let methods = class.map_or_else(Vec::new, |(c, _)| {
                            crate::fresh_returns::slot_methods(self.cx, c, *slot)
                        });
                        for m in methods {
                            self.call(Callable::Fn(m), e.span, given(self));
                        }
                    }
                    Callee::Dyn { slot, .. } => {
                        let iface = args.first().map(|a| self.cx.ty.kind(a.ty));
                        if let Some(TyKind::Dyn(i, _)) = iface {
                            self.method(*i, *slot, e.span, given(self));
                        }
                    }
                    Callee::ParamMethod { iface, slot, .. } => {
                        self.method(*iface, *slot, e.span, given(self));
                    }
                    Callee::Indirect(to) => {
                        if let Some(c) = named(to, self.f) {
                            self.callees.insert(&**to);
                            self.call(c, e.span, given(self));
                        }
                    }
                    Callee::Intrinsic(i) => self.intrinsic(*i, e, args),
                }
            }
            _ => {}
        }
    }
}

impl Walk<'_, '_> {
    /// A call of the method in slot `slot` of interface `iface`.
    fn method(&mut self, iface: DefId, slot: u32, at: Span, args: Vec<Option<Made>>) {
        let methods = self.cx.iface(iface).map(|i| &i.methods);
        let name = methods.and_then(|m| Some(m.get(slot as usize)?.name.clone()));
        if let Some(name) = name {
            self.call(Callable::Method(name), at, args);
        }
    }
}
