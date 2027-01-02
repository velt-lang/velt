//! Where a body uses its locals, for the check of spawned calls ([`super`]): whether the program
//! reads a value after the call that gave it to a task. Made once per body, whatever the number of
//! calls in it.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Callee, Def, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
    TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::changes::{Memo, Root, Roots};
use super::super::reach::{is_part, plain, reached_locals, reaches};
use super::body::{awaited_in, declared, locals_of, Used};
use super::flow::{meet, member, touch, Ask, Flow, Place, Read, Spawned};
use super::touched::{element, is_element, Changed, Into, Touched};
use super::{unshared, Lost, Whose};

/// Of so many values changed in one body it is asked whether they are read out of what holds them:
/// each asks for a walk of the body.
const MAX_THROUGH: usize = 64;

/// How often a body's locals are looked at for what they are made of, at most.
const MAX_ROUNDS: usize = 32;

/// A read of a value out of what holds it.
struct Held {
    at: usize,
    /// The locals it names, and those awaited in it.
    by: Vec<LocalId>,
    awaited: Vec<LocalId>,
    /// The fields read of a value of this type, a part of the one asked about or itself; without
    /// them where it is of what holds that.
    ty: TyId,
    fields: Vec<String>,
    into: Option<Into>,
    /// The fields to that of what `into` is given, where that holds it (`hs.map((x) => x.j.out)`).
    before: Vec<String>,
}

type Reads = Vec<Held>;

pub(super) struct Uses {
    /// The order it runs in.
    flow: Flow,
    /// The places read and the calls made, once one is asked about ([`Uses::through`]).
    places: Option<Vec<Place>>,
    /// The locals whose object the body freezes.
    frozen: FxHashSet<LocalId>,
    /// What each local is by itself, and what the values it was made of are ([`own_roots`]).
    pub own: Rc<Roots>,
    pub holders: Rc<Roots>,
    /// The reads of each value asked about out of what holds it, and the locals each names.
    through: FxHashMap<LocalId, Reads>,
}

impl Uses {
    pub fn new(cx: &mut Ctx, f: &FnDef, memo: &mut Memo) -> Uses {
        let mut u = Uses {
            flow: Flow::new(cx, &f.body.block),
            places: None,
            frozen: FxHashSet::default(),
            own: Rc::default(),
            holders: Rc::default(),
            through: FxHashMap::default(),
        };
        let mut lets = vec![];
        walk::block(
            &f.body.block,
            &mut Walk {
                cx,
                u: &mut u,
                lets: &mut lets,
            },
        );
        u.own = Rc::new(own_roots(cx, f, &lets, true, memo));
        u.holders = Rc::new(own_roots(cx, f, &lets, false, memo));
        u
    }

    /// Does the body freeze the object `l` is (`Object.freeze(l)`)?
    pub fn freezes(&self, l: LocalId) -> bool {
        self.frozen.contains(&l)
    }

    /// Is `v` certain to be used after the change `s` of it: later in the body, or in the next turn
    /// of the loop around the call?
    pub fn after(&self, v: Whose, s: Spawned, ask: Ask) -> Option<Used> {
        self.flow.after(v, s, ask).map(|r| match r {
            Read::Later => Used::After,
            Read::Again => Used::NextTurn,
        })
    }

    /// The part `p` of what the task of `x` is given, by a `const` that is the value `x.root` is, or a
    /// part of it, under another type (`const s: Sink = k;`), as one of `x.root`, of type `ty`; and
    /// [`part_of`]'s other answer.
    pub fn named_part(
        &self,
        cx: &mut Ctx,
        x: &Lost,
        ty: TyId,
        p: &[String],
    ) -> Option<(Changed, bool)> {
        let (name, before) = x.given.as_ref()?;
        // A declared `struct` is copied into the other name.
        let same = match cx.ty.kind(ty) {
            TyKind::Adt(d, _) => {
                (cx.adt(*d)).is_some_and(|a| a.kind != AdtKind::Struct || a.decl.get().is_none())
            }
            _ => false,
        };
        if !same || !matches!(cx.ty.kind(x.ty), TyKind::Dyn(..)) {
            return None;
        }
        let on: Vec<String> = before.iter().chain(p).cloned().collect();
        let fields = self.flow.named_by(*name, x.root, &on)?;
        let whole = !fields[..fields.len() - p.len()]
            .iter()
            .any(|f| is_element(f));
        Some((Changed::new(cx, ty, fields), whole))
    }

    /// [`Flow::reads_again`].
    pub fn reads_again(
        &self,
        v: Whose,
        s: Spawned,
        ask: &mut dyn FnMut(Into, &[String]) -> bool,
    ) -> bool {
        self.flow.reads_again(v, s, ask)
    }

    /// Is local `l` given another value somewhere? What holds the first one, and who gave it to a
    /// parameter, doesn't see a change of the other.
    pub fn reassigned(&self, l: LocalId) -> bool {
        self.flow.reassigned(l)
    }

    /// [`Flow::replaced_within`].
    pub fn replaced_within(&self, v: Whose, at: Span, fields: &[String]) -> bool {
        self.flow.replaced_within(v, at, fields)
    }

    /// May `fields` of `v` be set again after the call at `at` (`this.state = await spawn(…)`)?
    pub fn set_after(&self, v: Whose, at: Span, fields: &[String], ask: Ask) -> bool {
        self.flow.set_after(v, at, fields, ask)
    }

    /// Is a part of `v` that `fields` is in, or is, set somewhere?
    pub fn is_set(&self, v: Whose, fields: &[String]) -> bool {
        self.flow.is_set(v, fields)
    }

    /// May what the body changes change after the call of it returned?
    pub fn late(&self) -> bool {
        self.flow.late
    }

    /// Is the value of local `l` read after the call at `at` by another name (`const ys = xs;`), or
    /// out of what holds it (`jobs.push(job)`, then `jobs[0].out` or `jobs.map((j) => j.out)`)?
    pub fn through(
        &mut self,
        cx: &mut Ctx,
        f: &FnDef,
        l: LocalId,
        (s, changed): (Spawned, &Changed),
        (memo, touched): (&mut Memo, &mut Touched),
    ) -> bool {
        if self.reassigned(l) {
            return false;
        }
        if !self.through.contains_key(&l) {
            if self.through.len() >= MAX_THROUGH {
                return false;
            }
            if self.places.is_none() {
                self.places = Some(Flow::places(cx, &f.body.block));
            }
            let found = self.find_through(cx, f, l, memo);
            self.through.insert(l, found);
        }
        let mut reads = vec![];
        for r in &self.through[&l] {
            let Some(fields) = changed
                .from(r.ty)
                .or(r.before.is_empty().then_some(&[][..]))
            else {
                continue;
            };
            let fields = &[&r.before, fields].concat();
            // (What the task gave isn't what it was given.)
            let gave = |l: &LocalId| self.flow.is_result(s.at, *l, s.results);
            let result =
                s.precise && (self.flow.waits_at(s.at, &r.awaited) || r.by.iter().any(gave));
            if result || !r.before.is_empty() && !s.loose {
                continue;
            }
            let reads_it = meet(&r.fields, fields)
                && touch(&r.fields, r.into, fields, &mut |i, rest| {
                    touched.of(cx, i, rest)
                })
                .reads;
            // Another value may be there by then (`h.c = new C()`).
            let set = |l: &LocalId| self.flow.sets_part(Whose::Local(*l));
            if reads_it && !r.by.iter().any(set) {
                reads.push((r.at, r.by.clone()));
            }
        }
        self.flow.after_through(s, &reads)
    }

    fn find_through(&self, cx: &mut Ctx, f: &FnDef, l: LocalId, memo: &mut Memo) -> Reads {
        let ty = f.body.locals[l.0 as usize].ty;
        let roots = Roots::from_iter([(l, (Root { local: l, ty }, true))]);
        let taint = reached_locals(cx, f, &roots, memo);
        if taint.len() < 2 {
            return vec![];
        }
        let mut out = vec![];
        for p in self.places.iter().flatten() {
            let e = &p.expr;
            let value = e.ty == ty || element(cx, ty) == Some(e.ty);
            // Read further: what that gives is a place of its own.
            if !value && !p.fields.is_empty() {
                continue;
            }
            let (by, awaited) = (locals_of(cx, e), awaited_in(cx, e));
            for (before, t, into) in gives_part(cx, e, ty, &taint, memo) {
                out.push(Held {
                    at: p.at,
                    by: by.clone(),
                    awaited: awaited.clone(),
                    ty: t,
                    fields: vec![],
                    into: Some(into),
                    before,
                });
            }
            let itself = matches!(e.kind, E::Local(x, _) if x == l);
            let part = !itself
                && !plain(cx, e.ty)
                && reaches(cx, e, &taint, memo).is_some_and(|(_, direct)| direct);
            if part {
                out.push(Held {
                    at: p.at,
                    by,
                    awaited,
                    ty: e.ty,
                    fields: p.fields.clone(),
                    into: p.into,
                    before: vec![],
                });
            }
        }
        out
    }
}

/// The fields of a value of type `t` that are a `root`, or an element of one: which, and their types.
fn holds(cx: &mut Ctx, t: TyId, root: TyId) -> Vec<(Vec<String>, TyId)> {
    let of = [Some(root), element(cx, root)];
    let count = match cx.ty.kind(t) {
        TyKind::Tuple(ts) => ts.len(),
        TyKind::Adt(d, _) => cx.adt(*d).map_or(0, |a| a.fields.len()),
        _ => 0,
    };
    (0..count)
        .filter_map(|i| {
            let name = member(cx, t, i as u32);
            let types = Changed::new(cx, t, vec![name.clone()]).types;
            let ty = *types.get(1)?;
            of.contains(&Some(ty)).then(|| (vec![name], ty))
        })
        .collect()
}

/// The parameters, with their types, to which call `e` gives a part of the value `taint` follows, of
/// type `root`, of the closures it is given (`jobs.map((j) => j.out)`).
fn gives_part(
    cx: &mut Ctx,
    e: &Expr,
    root: TyId,
    taint: &Roots,
    memo: &mut Memo,
) -> Vec<(Vec<String>, TyId, Into)> {
    let E::Call { args, .. } = &e.kind else {
        return vec![];
    };
    let closures: Vec<_> = (args.iter())
        .filter_map(|a| match a.kind {
            E::Closure(k) => Some(k),
            _ => None,
        })
        .collect();
    if closures.is_empty() || !args.iter().any(|a| reaches(cx, a, taint, memo).is_some()) {
        return vec![];
    }
    let mut out = vec![];
    for k in closures {
        let params: Vec<_> = match &cx.defs[k.0 as usize] {
            Some(Def::Fn(f)) => (f.params.iter().skip(f.captures.len()))
                .map(|p| (f.body.locals[p.local.0 as usize].ty, (k, p.local)))
                .collect(),
            _ => vec![],
        };
        for (t, into) in params {
            if is_part(cx, t, root, memo) {
                out.push((vec![], t, into));
            } else {
                let found = holds(cx, t, root);
                out.extend(found.into_iter().map(|(before, t)| (before, t, into)));
            }
        }
    }
    out
}

/// A local a body declares.
struct Let {
    local: LocalId,
    /// With a container without anything in it (`[]`, `new Map()`).
    empty: bool,
    /// The locals its value is made with.
    of: Vec<LocalId>,
}

/// The locals of `f` with the value each is, or is a part of: a parameter, or a local given a value
/// of unknown origin, is its own, and one given a new value too when `own`, else a holder of the
/// one it was made of.
fn own_roots(cx: &mut Ctx, f: &FnDef, lets: &[Let], own: bool, memo: &mut Memo) -> Roots {
    let itself = |cx: &mut Ctx, l: LocalId| {
        let ty = f.body.locals[l.0 as usize].ty;
        (!plain(cx, ty)).then_some((l, (Root { local: l, ty }, true)))
    };
    let mut roots: Roots = FxHashMap::default();
    for p in &f.params {
        roots.extend(itself(cx, p.local));
    }
    // A number or a string is nothing's part.
    let lets: Vec<&Let> = (lets.iter())
        .filter(|x| !plain(cx, f.body.locals[x.local.0 as usize].ty))
        .collect();
    // A container made empty is what is put in it later (`jobs.push(job)`): looked at last.
    for empty in [false, true] {
        for round in 0.. {
            let taint = reached_locals(cx, f, &roots, memo);
            let open: FxHashSet<LocalId> = (lets.iter())
                .filter(|x| x.empty == empty && !roots.contains_key(&x.local))
                .filter(|x| taint.get(&x.local).is_none_or(|t| own && !t.1))
                .map(|x| x.local)
                .collect();
            // First those made of nothing that is still open: a local computed from another one is a
            // part of that.
            let ready = |x: &&&Let| {
                let waits = x.of.iter().any(|l| *l != x.local && open.contains(l));
                open.contains(&x.local) && (!waits || round >= MAX_ROUNDS)
            };
            let before = roots.len();
            for x in lets.iter().filter(ready) {
                roots.extend(itself(cx, x.local));
            }
            if roots.len() == before {
                break;
            }
        }
    }
    reached_locals(cx, f, &roots, memo)
}

struct Walk<'a, 'c> {
    cx: &'a Ctx<'c>,
    u: &'a mut Uses,
    lets: &'a mut Vec<Let>,
}

fn freezes(e: &Expr) -> Option<&[Expr]> {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Freeze),
            args,
        } => Some(args),
        _ => None,
    }
}

impl Visit for Walk<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let of = match &s.kind {
            S::Let {
                init: Some(e),
                local,
            } => {
                if freezes(unshared(e)).is_some() {
                    self.u.frozen.insert(*local);
                }
                self.lets.push(Let {
                    local: *local,
                    empty: empty(self.cx, e),
                    of: locals_of(self.cx, e),
                });
                return;
            }
            S::LetPat { init, .. } => locals_of(self.cx, init),
            S::ForOf { iter, .. } => locals_of(self.cx, iter),
            _ => vec![],
        };
        let mut own = vec![];
        declared(s, &mut own);
        self.lets.extend(own.into_iter().map(|local| Let {
            local,
            empty: false,
            of: of.clone(),
        }));
    }

    fn expr(&mut self, e: &Expr) {
        for a in freezes(e).into_iter().flatten() {
            if let E::Local(l, _) = unshared(a).kind {
                self.u.frozen.insert(l);
            }
        }
    }
}

fn empty(cx: &Ctx, e: &Expr) -> bool {
    match &unshared(e).kind {
        E::ArrayLit(xs) => xs.is_empty(),
        E::New { def, .. } => {
            let library = cx.adt(*def).is_some_and(|a| cx.scopes[a.module].is_library);
            library && locals_of(cx, e).is_empty()
        }
        _ => false,
    }
}

/// The part `p` of what the task of `x` is given, as one of the value it is, or is a part of, of type
/// `ty`; and whether that is the same value in the next turn of a loop.
pub(super) fn part_of(cx: &mut Ctx, x: &Lost, ty: TyId, p: &[String]) -> Option<(Changed, bool)> {
    if let Some((root, before)) = &x.given {
        if *root == x.root {
            let fields = before.iter().chain(p).cloned().collect();
            let whole = !before.iter().any(|f| is_element(f));
            return Some((Changed::new(cx, ty, fields), whole));
        }
    }
    let given = Changed::new(cx, x.ty, p.to_vec());
    let whole = element(cx, ty) != Some(x.ty);
    Some((given.of(cx, ty)?, whole))
}
