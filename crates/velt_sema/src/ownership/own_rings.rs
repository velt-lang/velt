//! What a function that keeps itself captures (`const me = () => { kept.push(me); }`) lives in cells.
//!
//! Such a function is read inside itself as its code with the environment it runs with
//! (`Intrinsic::ClosureSibling`), so nothing of its own holds it. It makes a cycle where it puts itself
//! into what it captured: its environment holds the list, which holds the environment. The cycle
//! collector (docs/internals/design/cycles.md) starts from a block released while others hold it, and a
//! variable that is moved into the environment is no block of its own and is released by nobody. In
//! a cell it is: the function around it releases it when it ends, while the environment holds it.
//!
//! Not a variable that the function could not put itself into: a list it only calls the elements of, or any,
//! where all it does with itself is to give it to a declared function alone (`setTimeout(me, 10)`),
//! or to lend it to one (`kids.forEach(me)`). A cell
//! would cost there and free nothing.
//!
//! So for a function that reads itself through the variable it is assigned to (`const me: Job = …`, a
//! late constant, `crate::body`): that variable's cell is a block the collector empties, but the ring of
//! the environment and the list goes past it, and stays when the cell is gone.

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, PatKind, Stmt,
    StmtKind as S, TyId, TyKind,
};
use crate::visit_ref::{self, Visit};

/// Adds the variables that functions which keep themselves capture to `boxed`, by the function that
/// declares them.
pub(crate) fn box_own_rings(cx: &mut Ctx, boxed: &mut FxHashMap<DefId, FxHashSet<LocalId>>) {
    let mut found: Vec<(DefId, LocalId)> = vec![];
    let held = Held::default();
    for i in cx.unit_defs() {
        // Again where that asked of types it did not know.
        loop {
            let kept = kept_by(cx, &held, i);
            if kept.is_empty() {
                break;
            }
            let asked: Vec<TyId> = held.asked.take();
            if asked.is_empty() {
                found.extend(kept);
                break;
            }
            for t in asked {
                let no = !super::local_async::may_hold_fn(cx, t);
                held.none.borrow_mut().insert(t, no);
            }
        }
    }
    found.retain(|&(d, l)| {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return false;
        };
        let local = &f.body.locals[l.0 as usize];
        let t = local.ty;
        !local.weak
            && !local.boxed
            && !matches!(cx.ty.kind(t), TyKind::Promise(..))
            && super::local_async::may_hold_fn(cx, t)
            && super::cells::boxable_local(cx, d, l)
    });
    if found.is_empty() {
        return;
    }
    // This one reads the whole program.
    let threaded = crate::moves::async_captured(cx);
    for (d, l) in found {
        if !threaded.contains(&(d, l)) {
            boxed.entry(d).or_default().insert(l);
        }
    }
}

/// Whether values of the types met so far hold no function (`may_hold_fn`), and the types to ask that of.
#[derive(Default)]
struct Held {
    none: RefCell<FxHashMap<TyId, bool>>,
    asked: RefCell<Vec<TyId>>,
}

/// The variables that definition `i` captures, with the function that declares them, if it is a closure that
/// keeps itself and could put itself there.
fn kept_by(cx: &Ctx, held: &Held, i: usize) -> Vec<(DefId, LocalId)> {
    let Some(Def::Fn(f)) = &cx.defs[i] else {
        return vec![];
    };
    if f.captures.is_empty() {
        return vec![];
    }
    let Some(&d) = cx.kept_fns.parents.get(&DefId(i as u32)) else {
        return vec![];
    };
    let Some(Def::Fn(around)) = &cx.defs[d.0 as usize] else {
        return vec![];
    };
    if !keeps_itself(cx, held, around, f) {
        return vec![];
    }
    (f.captures.iter())
        .filter(|k| k.mode == PassMode::Owned && !k.share && !only_calls(cx, held, f, k.inner))
        .map(|k| (d, k.outer))
        .collect()
}

/// Does the closure `f`, made in `around`, read itself, another member of its group or a function that
/// was being assigned when `f` was made, as a value: otherwise than to call it?
fn keeps_itself(cx: &Ctx, held: &Held, around: &FnDef, f: &FnDef) -> bool {
    let late = f.captures.iter().filter(|k| {
        let local = &around.body.locals[k.outer.0 as usize];
        matches!(cx.ty.kind(local.ty), TyKind::FnPtr { .. }) && cx.late_consts.contains(&local.span)
    });
    let names: FxHashSet<LocalId> = late.map(|k| k.inner).collect();
    // The members' locals are declared first (`crate::body::closure_group`).
    let first = f.body.block.stmts.first();
    (!names.is_empty() || first.is_some_and(|s| member(s).is_some()))
        && reads_value(cx, held, f, names)
}

/// Does a value of type `t` hold no function? A type that is not known yet is asked of (`Held::asked`), and may
/// hold one meanwhile.
fn plain(cx: &Ctx, held: &Held, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never => true,
        _ => match held.none.borrow().get(&t) {
            Some(&none) => none,
            None => {
                held.asked.borrow_mut().push(t);
                false
            }
        },
    }
}

/// Does `f` nothing with the captured `local`, a function or a list of them, but call it with values that hold no
/// function and ask for its length? It then can't put itself there.
fn only_calls(cx: &Ctx, held: &Held, f: &FnDef, local: LocalId) -> bool {
    let mut uses = Uses {
        cx,
        held,
        locals: FxHashSet::from_iter([local]),
        calls: FxHashSet::default(),
        other: false,
    };
    visit_ref::block(&f.body.block, &mut uses);
    !uses.other
}

struct Uses<'a, 'm> {
    cx: &'a Ctx<'m>,
    held: &'a Held,
    /// The captured variable, and those that hold an element of it.
    locals: FxHashSet<LocalId>,
    /// The reads that only call it or ask for its length, by their address.
    calls: FxHashSet<usize>,
    other: bool,
}

impl Uses<'_, '_> {
    /// Does `e` only read one of the locals? That read is then no other use.
    fn reads(&mut self, e: &Expr) -> bool {
        let one = matches!(&e.kind, E::Local(l, _) if self.locals.contains(l));
        one && self.calls.insert(place(e))
    }
}

impl Visit for Uses<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let element = match &s.kind {
            // `for (const f of fs)`, `const f = fs[i];`
            S::ForOf { binding, iter, .. } => match binding.kind {
                PatKind::Binding(l, _) => Some((l, iter as &Expr)),
                _ => None,
            },
            S::Let {
                local,
                init: Some(init),
            } => match &init.kind {
                E::Index { base, .. } => Some((*local, base as &Expr)),
                _ => None,
            },
            _ => None,
        };
        if let Some((l, of)) = element {
            if self.reads(of) {
                self.locals.insert(l);
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call {
                callee: Callee::Indirect(f),
                args,
            } if args.iter().all(|a| plain(self.cx, self.held, a.ty)) => {
                let of = match &f.kind {
                    E::Index { base, .. } => base,
                    _ => f,
                };
                self.calls.insert(place(of));
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::ArrayLen),
                args,
            } => self.calls.extend(args.iter().map(place)),
            E::Local(l, _) => {
                self.other |= self.locals.contains(l) && !self.calls.contains(&place(e));
            }
            E::Closure(c) => {
                let Some(Def::Fn(f)) = &self.cx.defs[c.0 as usize] else {
                    return;
                };
                let mut inner = f.captures.iter().filter(|k| self.locals.contains(&k.outer));
                self.other |= inner.any(|k| !only_calls(self.cx, self.held, f, k.inner));
            }
            _ => {}
        }
    }
}

/// The local that `s` declares for a member of the closure's group.
fn member(s: &Stmt) -> Option<LocalId> {
    let S::Let {
        local,
        init: Some(init),
    } = &s.kind
    else {
        return None;
    };
    let sibling = matches!(
        &init.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::ClosureSibling(_)),
            ..
        }
    );
    sibling.then_some(*local)
}

/// Does `f`, or a closure made in it, read one of the locals `names`, which hold a member of the group,
/// as a value? Those that `f` declares for the members (`crate::body::closure_group`) are found here.
fn reads_value(cx: &Ctx, held: &Held, f: &FnDef, names: FxHashSet<LocalId>) -> bool {
    let mut own = Own {
        cx,
        held,
        names,
        called: FxHashSet::default(),
        kept: false,
    };
    visit_ref::block(&f.body.block, &mut own);
    own.kept
}

struct Own<'a, 'm> {
    cx: &'a Ctx<'m>,
    held: &'a Held,
    names: FxHashSet<LocalId>,
    /// The reads that only say what is called, or give the member to a function alone, by their address.
    called: FxHashSet<usize>,
    kept: bool,
}

fn place(e: &Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

impl Own<'_, '_> {
    /// Is the value of `e` a member, or a closure that captured one (`() => me()`), which holds its environment?
    /// The locals that a block names it by on the way are members' from here on.
    fn carries(&mut self, e: &Expr) -> bool {
        match &e.kind {
            E::Local(l, _) => self.names.contains(l),
            E::Closure(c) => match &self.cx.defs[c.0 as usize] {
                Some(Def::Fn(f)) => f.captures.iter().any(|k| self.names.contains(&k.outer)),
                _ => false,
            },
            // What a wrapper of a function calls.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::RestOf),
                args,
            } => args.iter().any(|a| self.carries(a)),
            E::WrapSome(x) => self.carries(x),
            E::If { then, els, .. } => self.carries(then) | self.carries(els),
            E::Block(b) => {
                b.stmts.iter().for_each(|s| self.named(s));
                b.value.as_deref().is_some_and(|v| self.carries(v))
            }
            _ => false,
        }
    }

    /// The reads of a member that make the value of `e` keep it nowhere.
    fn harmless(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(..) | E::Closure(_) => _ = self.called.insert(place(e)),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::RestOf),
                args,
            } => args.iter().for_each(|a| self.harmless(a)),
            E::WrapSome(x) => self.harmless(x),
            E::If { then, els, .. } => {
                self.harmless(then);
                self.harmless(els);
            }
            E::Block(b) => b.value.iter().for_each(|v| self.harmless(v)),
            _ => {}
        }
    }

    /// `const w = me;`: `w` is one more name of it.
    fn named(&mut self, s: &Stmt) {
        self.names.extend(member(s));
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if self.carries(init) {
                self.names.insert(*local);
                self.harmless(init);
            }
        }
    }

    /// What `e` calls a declared function with and only lends it (`n.kids.forEach(me)`): it is kept nowhere,
    /// whatever else the function is given (`super::kept_fns`).
    fn lent(&mut self, callee: &Callee, args: &[Expr]) {
        let Callee::Def(d, _) = callee else {
            return;
        };
        let carried: Vec<bool> = args.iter().map(|a| self.carries(a)).collect();
        if !carried.contains(&true) {
            return;
        }
        let lent = super::kept_fns::lent_args(self.cx, callee);
        let may_keep = super::kept_fns::may_keep_args(self.cx, callee, args);
        let generic = super::kept_fns::generic_param_args(self.cx, callee, args);
        let modes = super::patch::modes_of(self.cx, *d);
        for (k, a) in args.iter().enumerate().filter(|(k, _)| carried[*k]) {
            let borrowed = modes.get(k) == Some(&PassMode::Borrow) && !may_keep;
            if borrowed && !generic.get(k).is_some_and(|g| *g) || k < 64 && lent >> k & 1 != 0 {
                self.harmless(a);
            }
        }
    }

    /// Where `e` calls a declared function with a member and values that hold no function (`setTimeout(me, 10)`),
    /// and whose result goes nowhere or holds none, that function has nothing of the closure's to put the member into.
    fn given_alone(&mut self, e: &Expr) {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let declared = match callee {
            Callee::Def(..) | Callee::Intrinsic(_) => true,
            Callee::Indirect(f) => matches!(f.kind, E::Global(_) | E::FnRef(..)),
            _ => false,
        };
        if declared && (args.iter()).all(|a| self.carries(a) || plain(self.cx, self.held, a.ty)) {
            args.iter().for_each(|a| self.harmless(a));
        }
    }
}

impl Visit for Own<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        self.named(s);
        if let S::Expr(e) = &s.kind {
            self.given_alone(e);
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call { callee, args } => {
                self.lent(callee, args);
                if let Callee::Indirect(f) = callee {
                    self.called.insert(place(f));
                }
                if plain(self.cx, self.held, e.ty) {
                    self.given_alone(e);
                }
            }
            // A comparison.
            E::Binary { lhs, rhs, .. } => self.called.extend([place(lhs), place(rhs)]),
            E::Local(l, _) => {
                self.kept |= self.names.contains(l) && !self.called.contains(&place(e));
            }
            E::Closure(c) => {
                let Some(Def::Fn(f)) = &self.cx.defs[c.0 as usize] else {
                    return;
                };
                let names: FxHashSet<LocalId> = (f.captures.iter())
                    .filter(|k| self.names.contains(&k.outer))
                    .map(|k| k.inner)
                    .collect();
                let held = !names.is_empty() && !self.called.contains(&place(e));
                self.kept |= held || !names.is_empty() && reads_value(self.cx, self.held, f, names);
            }
            _ => {}
        }
    }
}
