//! Where a body uses its locals, for the check of spawned calls ([`super`]): whether the program
//! reads a value after the call that gave it to a task. Made once per body, whatever the number of
//! calls in it.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::changes::{Memo, Root, Roots};
use super::super::reach::{is_part, plain, reached_locals, reaches};
use super::body::{declared, locals_of, Used};
use super::flow::{Flow, Read};
use super::{unshared, Whose};

/// Of so many values changed in one body it is asked whether they are read out of what holds them:
/// each asks for a walk of the body.
const MAX_THROUGH: usize = 64;

/// How often a body's locals are looked at for what they are made of, at most.
const MAX_ROUNDS: usize = 32;

/// Reads of a value, and the locals each names.
type Reads = Vec<(usize, Vec<LocalId>)>;

pub(super) struct Uses {
    /// The order it runs in.
    flow: Flow,
    /// The places read and the calls made, once one is asked about ([`Uses::through`]).
    places: Option<Vec<(usize, Expr)>>,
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

    /// Is `v` certain to be used after the call at `at`, which changes `fields` of it: later in the
    /// body, or in the next turn of the loop around the call? `whole`: the task was given the value
    /// itself, not an element of it, of which the next turn may give another
    /// (`spawn(run(jobs[i]))`).
    pub fn after(&self, v: Whose, at: Span, fields: &[String], whole: bool) -> Option<Used> {
        self.flow.after(v, at, fields, whole).map(|r| match r {
            Read::Later => Used::After,
            Read::Again => Used::NextTurn,
        })
    }

    /// Is local `l` given another value somewhere? What holds the first one, and who gave it to a
    /// parameter, doesn't see a change of the other.
    pub fn reassigned(&self, l: LocalId) -> bool {
        self.flow.reassigned(l)
    }

    /// Is the value of local `l` read after the call at `at` by another name (`const ys = xs;`), or
    /// out of what holds it (`jobs.push(job)`, then `jobs[0].out` or `jobs.map((j) => j.out)`)?
    pub fn through(
        &mut self,
        cx: &mut Ctx,
        f: &FnDef,
        l: LocalId,
        at: Span,
        memo: &mut Memo,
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
        self.flow.after_through(at, &self.through[&l])
    }

    fn find_through(&self, cx: &mut Ctx, f: &FnDef, l: LocalId, memo: &mut Memo) -> Reads {
        let ty = f.body.locals[l.0 as usize].ty;
        let roots = Roots::from_iter([(l, (Root { local: l, ty }, true))]);
        let taint = reached_locals(cx, f, &roots, memo);
        if taint.len() < 2 {
            return vec![];
        }
        let mut out = vec![];
        for (n, e) in self.places.iter().flatten() {
            let itself = matches!(e.kind, E::Local(x, _) if x == l);
            let part = !itself
                && !plain(cx, e.ty)
                && reaches(cx, e, &taint, memo).is_some_and(|(_, direct)| direct);
            if part || gives_part(cx, e, ty, &taint, memo) {
                out.push((*n, locals_of(cx, e)));
            }
        }
        out
    }
}

/// Does call `e` give a part of the value `taint` follows, of type `root`, to a closure it is given
/// (`jobs.map((j) => j.out)`)?
fn gives_part(
    cx: &mut Ctx,
    e: &Expr,
    root: crate::hir::TyId,
    taint: &Roots,
    memo: &mut Memo,
) -> bool {
    let E::Call { args, .. } = &e.kind else {
        return false;
    };
    let closures: Vec<_> = (args.iter())
        .filter_map(|a| match a.kind {
            E::Closure(k) => Some(k),
            _ => None,
        })
        .collect();
    if closures.is_empty() || !args.iter().any(|a| reaches(cx, a, taint, memo).is_some()) {
        return false;
    }
    for k in closures {
        let params: Vec<_> = match &cx.defs[k.0 as usize] {
            Some(Def::Fn(k)) => (k.params.iter().skip(k.captures.len()))
                .map(|p| k.body.locals[p.local.0 as usize].ty)
                .collect(),
            _ => vec![],
        };
        if params.into_iter().any(|t| is_part(cx, t, root, memo)) {
            return true;
        }
    }
    false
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
            S::LetPat { init: e, .. } | S::ForOf { iter: e, .. } => locals_of(self.cx, e),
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
