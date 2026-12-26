//! The app's module variables that are a part of one the workers copied (E2, `super::worker_late`):
//! with `kp = st.kids[0]`, a change of `kp.v` changes `st`. In one body the walk for changes follows
//! a value through its variables; a module variable that functions assign is a root of its own there,
//! so what each is given is found first, for the whole program:
//!
//! - its initializer, and what is assigned to it;
//! - what a function that assigns it one of its parameters is called with, or given with to a call
//!   that hands it on (`st.each((k) => { kp = k; })`).
//!
//! Only what may be the value itself counts: a variable that merely holds it (`cache.set(k, st)`)
//! changes on its own.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, Stmt, StmtKind as S, TyId,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::changes::Memo;
use super::module_installs::initializer;
use super::passed::handed;
use super::reach::{reached_locals, reaches};
use super::targets::Literals;
use super::worker_late::body;
use super::worker_roots::{app_fn, app_slot, rooted, Returns};
use super::worker_uses::{shared, Code};

/// The variables each function assigns one of its parameters, with the parameter's place.
type Keeps = FxHashMap<DefId, Vec<(DefId, usize)>>;

/// Of the app's variables, those that are a part of one of `read`, each with that one.
pub(super) fn aliases(
    cx: &mut Ctx,
    codes: &[Code],
    read: &FxHashSet<DefId>,
    lits: &Rc<Literals>,
    rets: &mut Returns,
) -> FxHashMap<DefId, DefId> {
    let mut memo = Memo {
        lits: lits.clone(),
        held: true,
        ..Memo::default()
    };
    let copied: Vec<TyId> = (read.iter())
        .filter_map(|&g| cx.global(g).map(|g| g.ty))
        .collect();
    // The variables that may be one, by their types.
    let mut may: FxHashSet<DefId> = FxHashSet::default();
    for d in cx.unit_defs() {
        let d = DefId(d as u32);
        let Some(ty) = cx.global(d).map(|g| g.ty) else {
            continue;
        };
        if app_slot(cx, d)
            && !read.contains(&d)
            && copied
                .iter()
                .any(|&t| handed(cx, t, ty, &mut memo) == Some(true))
        {
            may.insert(d);
        }
    }
    let mut out = FxHashMap::default();
    if may.is_empty() {
        return out;
    }
    // Again while one is found that gives its parameter to one found before (`(k) => keep(k)`).
    let mut keeps = Keeps::default();
    loop {
        let mut more = false;
        for &code in codes {
            let Code::Fn(d) = code else { continue };
            if keeps.contains_key(&d) {
                continue;
            }
            let kept = assigned_params(cx, d, &may, &keeps);
            if !kept.is_empty() {
                keeps.insert(d, kept);
                more = true;
            }
        }
        if !more {
            break;
        }
    }
    // What each is given: the variable, and the one it is a part of.
    let mut given: Vec<(DefId, DefId)> = vec![];
    for &code in codes {
        let slot = match code {
            Code::Slot(g) => Some(g).filter(|g| may.contains(g)),
            _ => None,
        };
        let Some(mut f) = body(cx, code) else {
            continue;
        };
        let mut kept = kept_by_calls(cx, &f, &keeps, &mut memo);
        if let Some((g, init)) = slot.and_then(|g| Some((g, initializer(cx, g)?.clone()))) {
            kept.push((g, init));
        }
        if kept.is_empty() && !assigns(&f, &may) {
            continue;
        }
        let to = kept.iter().map(|k| k.0).collect::<Vec<_>>();
        let values = kept.into_iter().map(|(_, e)| Stmt {
            span: e.span,
            kind: S::Expr(e),
        });
        // Written after the body, so that they are read with its roots.
        let at = f.body.block.stmts.len();
        f.body.block.stmts.extend(values);
        let r = rooted(cx, &f, lits, rets);
        let taint = reached_locals(cx, &r.copy, &r.roots, &mut memo);
        let slot_of = |l: LocalId| r.slots.iter().find(|s| s.1 == l).map(|s| s.0);
        let mut found: Vec<(DefId, Expr)> = vec![];
        for (g, s) in to.into_iter().zip(&r.copy.body.block.stmts[at..]) {
            if let S::Expr(e) = &s.kind {
                found.push((g, e.clone()));
            }
        }
        let mut assigned = Assigned(vec![]);
        walk::block(&r.copy.body.block, &mut assigned);
        for (l, e) in assigned.0 {
            found.extend(slot_of(l).filter(|g| may.contains(g)).map(|g| (g, e)));
        }
        for (g, e) in found {
            let Some((root, true)) = reaches(cx, &e, &taint, &mut memo) else {
                continue;
            };
            given.extend(slot_of(root.local).map(|of| (g, of)));
        }
    }
    // One given such a variable is one too.
    loop {
        let before = out.len();
        for &(g, of) in &given {
            let copied = match read.contains(&of) {
                true => Some(of),
                false => out.get(&of).copied(),
            };
            if let Some(of) = copied.filter(|_| !read.contains(&g)) {
                out.entry(g).or_insert(of);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// The locals assigned as a whole, each with the value.
struct Assigned(Vec<(LocalId, Expr)>);

impl Visit for Assigned {
    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, value } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.0.push((l, (**value).clone()));
            }
        }
    }
}

/// Does body `f` assign one of `may`?
fn assigns(f: &FnDef, may: &FxHashSet<DefId>) -> bool {
    struct Any<'a>(&'a FxHashSet<DefId>, bool);
    impl Visit for Any<'_> {
        fn expr(&mut self, e: &Expr) {
            if let E::Assign { place, .. } = &e.kind {
                self.1 |= matches!(place.kind, E::Global(g) if self.0.contains(&g));
            }
        }
    }
    let mut v = Any(may, false);
    walk::block(&f.body.block, &mut v);
    v.1
}

/// Those of `may` that function `d` assigns one of its parameters, itself or by one of `keeps` that it
/// calls, each with the parameter's place.
fn assigned_params(
    cx: &Ctx,
    d: DefId,
    may: &FxHashSet<DefId>,
    keeps: &Keeps,
) -> Vec<(DefId, usize)> {
    struct Kept<'a> {
        may: &'a FxHashSet<DefId>,
        keeps: &'a Keeps,
        f: &'a FnDef,
        out: Vec<(DefId, usize)>,
    }
    impl Kept<'_> {
        /// Variable `g` is given `value`.
        fn give(&mut self, g: DefId, value: &Expr) {
            let mut v = shared(value);
            while let E::WrapSome(x) | E::Upcast(x) = &v.kind {
                v = shared(x);
            }
            let E::Local(l, _) = v.kind else { return };
            let params = self.f.params.iter().skip(self.f.captures.len());
            let at = params.map(|p| p.local).position(|p| p == l);
            self.out.extend(at.map(|i| (g, i)));
        }
    }
    impl Visit for Kept<'_> {
        fn expr(&mut self, e: &Expr) {
            match &e.kind {
                E::Assign { place, value } => match place.kind {
                    E::Global(g) if self.may.contains(&g) => self.give(g, value),
                    _ => {}
                },
                E::Call {
                    callee: Callee::Def(d, _),
                    args,
                } => {
                    for &(g, i) in self.keeps.get(d).into_iter().flatten() {
                        if let Some(a) = args.get(i) {
                            self.give(g, a);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) if app_fn(cx, d) && f.params.len() > f.captures.len() => {
            let out = vec![];
            let mut v = Kept { may, keeps, f, out };
            walk::block(&f.body.block, &mut v);
            v.out
        }
        _ => vec![],
    }
}

/// What the calls of body `f` give the variables that the functions they run, or are given, assign a
/// parameter (`keeps`).
fn kept_by_calls(cx: &mut Ctx, f: &FnDef, keeps: &Keeps, memo: &mut Memo) -> Vec<(DefId, Expr)> {
    /// What each is given: an argument, or by the call that is given the function with it.
    struct Calls<'a> {
        keeps: &'a Keeps,
        found: Vec<(DefId, Expr)>,
        handed: Vec<(DefId, Expr)>,
    }
    impl Visit for Calls<'_> {
        fn expr(&mut self, e: &Expr) {
            let E::Call { callee, args } = &e.kind else {
                return;
            };
            if let Callee::Def(d, _) = callee {
                for &(g, i) in self.keeps.get(d).into_iter().flatten() {
                    self.found.extend(args.get(i).map(|a| (g, a.clone())));
                }
            }
            let func = |a: &Expr| match shared(a).kind {
                E::Closure(k) | E::FnRef(k, _) => Some(k),
                _ => None,
            };
            for k in args.iter().filter_map(func) {
                for &(g, _) in self.keeps.get(&k).into_iter().flatten() {
                    let others = args.iter().filter(|x| func(x).is_none());
                    self.handed.extend(others.map(|x| (g, x.clone())));
                }
            }
        }
    }
    if keeps.is_empty() {
        return vec![];
    }
    let mut v = Calls {
        keeps,
        found: vec![],
        handed: vec![],
    };
    walk::block(&f.body.block, &mut v);
    let mut found = v.found;
    for (g, x) in v.handed {
        let ty = cx.global(g).map(|g| g.ty);
        if ty.is_some_and(|t| handed(cx, x.ty, t, memo) == Some(true)) {
            found.push((g, x));
        }
    }
    found
}
