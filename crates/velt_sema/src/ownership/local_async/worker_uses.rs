//! Where the program's code may run each of its functions from (E2, `super::worker_late`): every
//! place that calls one, gives one to a call that runs it, or takes one as a value, in the
//! bodies of the program and its packages, in the initializers of classes' fields and in those
//! of module constants. std's code runs the program's functions only through values, interfaces
//! of its own and hooks (`super::worker_implicit::called_by_std`).

use rustc_hash::FxHashMap;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S, TyId,
    TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::module_installs::initializer;
use super::reach::constructor;
use super::targets::{targets_for, Literals};
use super::worker_awaits::{call_at, settles_after, Call};
use super::worker_callbacks::{runs_callbacks_now, std_method};
use super::worker_implicit::{any_member, any_targets, initializers, with_bases, Member};

/// Code that runs as one: a function's body, the initializers of a class's fields
/// (`super::worker_implicit::initializers`), or the initializer of a module's constant or
/// variable.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Code {
    Fn(DefId),
    Fields(DefId),
    Slot(DefId),
}

/// How a place may run a function.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Way {
    /// It calls it.
    Call,
    /// It gives it to a std call that runs it before it returns, keeping nothing of its results
    /// (`forEach`, the executor of `new Promise`).
    Now,
    /// … whose value is the array of its results (`map`).
    Mapped,
    /// It gives it to `then`, `catch` or `finally`, which run it before their promise settles.
    Settled,
    /// It takes it as a value: what runs it, and when, is not known.
    Value,
}

/// A place that may run a function.
#[derive(Clone, Copy, Debug)]
pub(super) struct Use {
    pub from: Code,
    /// The call (the function's name or closure, for a value) and the type of its result.
    pub span: Span,
    pub call: Call,
    pub ty: TyId,
    /// Where in `from` it runs: `span`'s start, or its statement's for code from elsewhere (a
    /// parameter's default value).
    pub at: u32,
    pub way: Way,
}

/// The uses of each function, and of each class's field initializers.
#[derive(Default)]
pub(super) struct Uses {
    of: FxHashMap<Code, Vec<Use>>,
    /// The function each module constant holds that is given one.
    consts: FxHashMap<DefId, DefId>,
}

impl Uses {
    pub(super) fn of(&self, c: Code) -> &[Use] {
        self.of.get(&c).map_or(&[], Vec::as_slice)
    }

    /// The function module constant `g` holds.
    pub(super) fn held_by(&self, g: DefId) -> Option<DefId> {
        self.consts.get(&g).copied()
    }

    /// Is `d` a function of the program every use of which names it: a call, a call of the
    /// `const` that holds it, or a std call given it that keeps none of it? No call through
    /// another function value runs it.
    pub(super) fn only_named(&self, d: DefId) -> bool {
        let uses = self.of(Code::Fn(d));
        !uses.is_empty() && uses.iter().all(|u| u.way != Way::Value)
    }

    pub(super) fn scan(cx: &mut Ctx, lits: &Literals) -> Uses {
        let is_std = |cx: &Ctx, m: usize| cx.modules.get(m).is_some_and(|m| m.is_std);
        let mut found = vec![];
        let mut consts: FxHashMap<DefId, DefId> = FxHashMap::default();
        for d in cx.unit_fns() {
            if is_std(cx, cx.fn_info(d).module) {
                continue;
            }
            if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                let mut v = Scan::new(cx, Code::Fn(d));
                v.named = named(cx, &f.body.block);
                for s in &f.body.block.stmts {
                    (v.top, v.stmt) = (s.span, s.span);
                    walk::stmt(s, &mut v);
                }
                if let Some(e) = &f.body.block.value {
                    (v.top, v.stmt) = (e.span, e.span);
                    walk::expr(e, &mut v);
                }
                found.append(&mut v.out);
            }
        }
        for i in cx.unit_defs() {
            let d = DefId(i as u32);
            let Some(g) = cx.global(d).filter(|g| !is_std(cx, g.module)) else {
                continue;
            };
            let init = initializer(cx, d);
            if let (Some(k), false) = (init.and_then(made), g.mutable) {
                consts.insert(d, k);
            } else if let Some(e) = init {
                let mut v = Scan::new(cx, Code::Slot(d));
                (v.top, v.stmt) = (e.span, e.span);
                walk::expr(e, &mut v);
                found.append(&mut v.out);
            }
        }
        for c in program_classes(cx) {
            if let Some(f) = initializers(cx, c) {
                let mut v = Scan::new(cx, Code::Fields(c));
                walk::block(&f.body.block, &mut v);
                found.append(&mut v.out);
            }
        }
        let mut out = Uses::default();
        for (what, u) in found {
            for c in ran(cx, lits, &consts, &what) {
                out.of.entry(c).or_default().push(u);
            }
        }
        out.consts = consts;
        out
    }
}

/// `e` without the share or conversion around it.
pub(super) fn shared(e: &Expr) -> &Expr {
    match &e.kind {
        E::Upcast(x) => shared(x),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => shared(&args[0]),
        _ => e,
    }
}

/// The function `e` makes or names.
pub(super) fn made(e: &Expr) -> Option<DefId> {
    match e.kind {
        E::Closure(k) | E::FnRef(k, _) => Some(k),
        _ => None,
    }
}

/// The locals of body `b` whose `let` gives them a function, when nothing assigns them and no
/// closure captures them: calling one calls that function.
pub(super) fn named(cx: &Ctx, b: &Block) -> FxHashMap<LocalId, DefId> {
    struct Named<'a, 'm> {
        cx: &'a Ctx<'m>,
        lets: FxHashMap<LocalId, DefId>,
        not: Vec<LocalId>,
    }
    impl Visit for Named<'_, '_> {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Let {
                local,
                init: Some(e),
            } = &s.kind
            {
                self.lets.extend(made(e).map(|k| (*local, k)));
            }
        }

        fn expr(&mut self, e: &Expr) {
            match &e.kind {
                E::Assign { place, .. } => {
                    if let E::Local(l, _) = place.kind {
                        self.not.push(l);
                    }
                }
                E::Closure(k) => {
                    if let Some(Some(Def::Fn(f))) = self.cx.defs.get(k.0 as usize) {
                        self.not.extend(f.captures.iter().map(|c| c.outer));
                    }
                }
                _ => {}
            }
        }
    }
    let mut v = Named {
        cx,
        lets: FxHashMap::default(),
        not: vec![],
    };
    walk::block(b, &mut v);
    for l in v.not {
        v.lets.remove(&l);
    }
    v.lets
}

/// The classes the program and its packages declare.
pub(super) fn program_classes(cx: &Ctx) -> Vec<DefId> {
    (crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT).into_iter())
        .map(|i| DefId(i as u32))
        .filter(|&d| (cx.adt(d)).is_some_and(|a| !cx.modules[a.module].is_std))
        .collect()
}

/// What a place names, before the functions it may run are known.
enum What {
    Fn(DefId),
    New(DefId),
    /// What a module's constant holds.
    Const(DefId),
    /// A call through an interface or a class's table, with its receiver's type.
    Slot(Callee, Option<TyId>),
    Any(Member),
}

/// The code `what` may run.
fn ran(cx: &mut Ctx, lits: &Literals, consts: &FxHashMap<DefId, DefId>, what: &What) -> Vec<Code> {
    match what {
        What::Const(g) => consts.get(g).map(|&d| Code::Fn(d)).into_iter().collect(),
        What::Fn(d) => vec![Code::Fn(*d)],
        What::New(c) => (constructor(cx, *c).into_iter().map(Code::Fn))
            .chain(with_bases(cx, *c).into_iter().map(Code::Fields))
            .collect(),
        What::Any(m) => (any_targets(cx, lits, m).into_iter().map(Code::Fn)).collect(),
        What::Slot(callee, recv) => {
            if let Some(t) = targets_for(cx, lits, callee, *recv) {
                return t.into_iter().map(|t| Code::Fn(t.0)).collect();
            }
            // Not known: any method of that name.
            let slot = match (callee, recv.map(|t| cx.ty.kind(t))) {
                (Callee::ParamMethod { iface, slot, .. }, _) => (*iface, *slot),
                (Callee::Dyn { slot, .. }, Some(TyKind::Dyn(iface, _))) => (*iface, *slot),
                _ => return vec![],
            };
            let Some(name) = (cx.iface(slot.0))
                .and_then(|i| i.methods.get(slot.1 as usize))
                .map(|m| m.name.clone())
            else {
                return vec![];
            };
            (program_classes(cx).into_iter())
                .filter_map(|c| cx.adt(c)?.methods.get(&name).map(|m| Code::Fn(m.def)))
                .collect()
        }
    }
}

/// Is `at` in the code at `outer`?
pub(super) fn holds(outer: Span, at: Span) -> bool {
    outer.file == at.file && outer.lo <= at.lo && at.hi <= outer.hi
}

/// Where in its body the code at `at` runs, in the statement at `stmt`: at its own start, or at the
/// statement's when it is written elsewhere (a parameter's default value).
pub(super) fn runs_at(stmt: Span, at: Span) -> u32 {
    match holds(stmt, at) {
        true => at.lo,
        false if stmt.file == at.file => stmt.lo.max(at.lo),
        false => stmt.lo,
    }
}

/// How a call of `callee`, of std's, runs a function it is given.
pub(super) fn callback_way(cx: &Ctx, callee: &Callee) -> Way {
    match std_method(cx, callee).as_deref() {
        Some("map") => Way::Mapped,
        _ if runs_callbacks_now(cx, callee) => Way::Now,
        _ if settles_after(cx, callee) => Way::Settled,
        _ => Way::Value,
    }
}

/// The scan of one code's places.
struct Scan<'a, 'm> {
    cx: &'a Ctx<'m>,
    from: Code,
    /// The statement being looked at, and the one of the body's own that holds it.
    stmt: Span,
    top: Span,
    /// The functions given to a call looked at already, whose own visit comes next.
    given: Vec<DefId>,
    /// The body's `const`s of a function, by local ([`named`]), and those of them a call looked
    /// at already names.
    named: FxHashMap<LocalId, DefId>,
    called: Vec<Span>,
    out: Vec<(What, Use)>,
}

impl<'a, 'm> Scan<'a, 'm> {
    fn new(cx: &'a Ctx<'m>, from: Code) -> Self {
        Scan {
            cx,
            from,
            stmt: Span::default(),
            top: Span::default(),
            given: vec![],
            named: FxHashMap::default(),
            called: vec![],
            out: vec![],
        }
    }

    fn add(&mut self, what: What, e: &Expr, way: Way) {
        let u = Use {
            from: self.from,
            span: e.span,
            call: call_at(e),
            ty: e.ty,
            at: runs_at(self.stmt, e.span),
            way,
        };
        self.out.push((what, u));
    }

    /// The call `e` runs `f` (`way`), when it is a function made or named there, or a `const` that
    /// holds one.
    fn give(&mut self, f: &Expr, e: &Expr, way: Way) {
        match shared(f).kind {
            E::Closure(k) | E::FnRef(k, _) => {
                self.given.push(k);
                self.add(What::Fn(k), e, way);
            }
            E::Local(l, _) => {
                if let Some(&k) = self.named.get(&l) {
                    self.called.push(shared(f).span);
                    self.add(What::Fn(k), e, way);
                }
            }
            E::Global(g) => {
                self.called.push(shared(f).span);
                self.add(What::Const(g), e, way);
            }
            _ => {}
        }
    }

    /// `e` names a `const` that may hold a function: a use as a value, but where a call looked
    /// at already names it.
    fn names(&mut self, e: &Expr, what: What) {
        match self.called.iter().position(|s| *s == e.span) {
            Some(i) => {
                self.called.swap_remove(i);
            }
            None => self.add(what, e, Way::Value),
        }
    }
}

impl Visit for Scan<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        // The statements of a parameter's default value are written elsewhere.
        if holds(self.top, s.span) {
            self.stmt = s.span;
        }
        if let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        {
            // The closure is used where its `const` is.
            if self.named.contains_key(local) {
                self.given.extend(made(e));
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call { callee, args } => {
                match callee {
                    Callee::Def(d, _) => self.add(What::Fn(*d), e, Way::Call),
                    Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                        let recv = args.first().map(|a| a.ty);
                        self.add(What::Slot(callee.clone(), recv), e, Way::Call);
                    }
                    // `(async () => { … })()`, `load()` of `const load = async () => { … }`.
                    Callee::Indirect(f) => self.give(f, e, Way::Call),
                    Callee::Intrinsic(_) => {
                        if let Some(m) = any_member(callee, args) {
                            self.add(What::Any(m), e, Way::Call);
                        }
                    }
                }
                let named = |a: &Expr| match shared(a).kind {
                    E::Closure(_) | E::FnRef(..) | E::Global(_) => true,
                    E::Local(l, _) => self.named.contains_key(&l),
                    _ => false,
                };
                if !args.iter().any(named) {
                    return;
                }
                let way = callback_way(self.cx, callee);
                if way == Way::Value {
                    return;
                }
                for a in args {
                    self.give(a, e, way);
                }
            }
            E::New { def, .. } => self.add(What::New(*def), e, Way::Call),
            E::Closure(k) | E::FnRef(k, _) => match self.given.iter().position(|g| g == k) {
                Some(i) => {
                    self.given.swap_remove(i);
                }
                None => self.add(What::Fn(*k), e, Way::Value),
            },
            E::Local(l, _) => {
                if let Some(&k) = self.named.get(l) {
                    self.names(e, What::Fn(k));
                }
            }
            E::Global(g) => self.names(e, What::Const(*g)),
            _ => {}
        }
    }
}
