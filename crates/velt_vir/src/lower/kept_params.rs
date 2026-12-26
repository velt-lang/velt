//! Does a function keep the object a parameter of it refers to (`Cx::keeps_param`)? One that doesn't
//! only reads and writes its fields (of an array: its elements), asks whether it is there, and hands it to functions that don't
//! keep it either: when it returns, nothing refers to the object that didn't before. The caller may
//! then have made it in its own frame (frame_literals.rs).
//!
//! The scan knows the few things that keep nothing; whatever else the body does with the object keeps
//! it: a variable of a closure, an element or a field of another object, a `return`, a `throw`, an
//! `any`, another task, a function called through a value or a table. An async function or a
//! generator keeps every parameter, in its state.

use rustc_hash::FxHashSet;
use velt_sema::hir::{
    self, Block, Callee, DefId, Expr, ExprKind as E, Intrinsic as I, LocalId, Pat, PatKind,
    StmtKind as S,
};

use super::frame_envs::children;
use super::record;
use super::whole::Whole;
use super::Cx;

/// More functions reached than this, and the parameter counts as kept.
const MOST: usize = 64;

impl Cx<'_> {
    /// Does `def` keep the object its parameter `i` refers to? Memoized. (Not asked in `velt dev`,
    /// which keeps answers over an edit.)
    pub(super) fn keeps_param(&mut self, def: DefId, i: u32) -> bool {
        record::answer("keeps_param", (def, i), |_| {
            if let Some(&k) = self.kept_params.get(&(def, i)) {
                return k;
            }
            let k = self.find_keeps_param(def, i);
            self.kept_params.insert((def, i), k);
            k
        })
    }

    fn find_keeps_param(&mut self, def: DefId, i: u32) -> bool {
        let hir = self.hir;
        let mut seen = FxHashSet::from_iter([(def, i)]);
        let mut todo = vec![(def, i)];
        while let Some((d, i)) = todo.pop() {
            let hir::Def::Fn(f) = hir.def(d) else {
                return true;
            };
            let odd = f.is_async || f.is_generator || self.is_generated(d);
            let Some(p) = f.params.get(i as usize).filter(|_| !odd) else {
                return true;
            };
            let mut s = Scan {
                hir,
                names: FxHashSet::from_iter([p.local]),
                given: vec![],
            };
            // Again while it finds other names: a closure may be written before the variable it reads.
            loop {
                let names = s.names.len();
                if s.block(&f.body.block) {
                    return true;
                }
                if s.names.len() == names {
                    break;
                }
            }
            for g in s.given {
                if seen.insert(g) {
                    todo.push(g);
                }
            }
            if seen.len() > MOST {
                return true;
            }
        }
        false
    }
}

struct Scan<'h> {
    hir: Whole<'h>,
    /// The variables that refer to the object.
    names: FxHashSet<LocalId>,
    /// The functions it is given to, and as which parameter.
    given: Vec<(DefId, u32)>,
}

/// Each says whether the object is kept.
impl Scan<'_> {
    /// Is `e` the object?
    fn is(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Local(l, _) => self.names.contains(l),
            E::Upcast(x) | E::WrapSome(x) | E::UnwrapSome(x, _) => self.is(x),
            E::Call {
                callee: Callee::Intrinsic(I::Share),
                args,
            } => matches!(args.as_slice(), [x] if self.is(x)),
            E::Block(b) if b.stmts.is_empty() => b.value.as_ref().is_some_and(|x| self.is(x)),
            _ => false,
        }
    }

    fn block(&mut self, b: &Block) -> bool {
        b.stmts.iter().any(|s| self.stmt(&s.kind)) || b.value.as_ref().is_some_and(|e| self.expr(e))
    }

    fn stmt(&mut self, s: &S) -> bool {
        match s {
            S::Let {
                local,
                init: Some(e),
            } if self.is(e) => {
                self.names.insert(*local);
                false
            }
            S::Let { init, .. } | S::Return(init) => init.as_ref().is_some_and(|e| self.expr(e)),
            S::LetPat { pat, init } if self.is(init) => self.pattern(pat),
            S::LetPat { init, .. } => self.expr(init),
            // (A statement of its own does nothing with it.)
            S::Expr(e) => !self.is(e) && self.expr(e),
            S::If { cond, then, els } => {
                self.expr(cond) || self.block(then) || els.as_ref().is_some_and(|b| self.block(b))
            }
            S::While {
                cond, body, step, ..
            } => self.expr(cond) || self.block(body) || step.as_ref().is_some_and(|e| self.expr(e)),
            // (Each element, no part of the array; the caller asks only of one of numbers.)
            S::ForOf { iter, body, .. } => (!self.is(iter) && self.expr(iter)) || self.block(body),
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body)
                    || catch.as_ref().is_some_and(|(_, b)| self.block(b))
                    || finally.as_ref().is_some_and(|b| self.block(b))
            }
            S::Block(b) => self.block(b),
            S::Break(_) | S::Continue(_) => false,
        }
    }

    /// The object is matched with `p`.
    fn pattern(&mut self, p: &Pat) -> bool {
        match &p.kind {
            PatKind::Binding(l, _) => {
                self.names.insert(*l);
                false
            }
            PatKind::Some(p) => self.pattern(p),
            // What a field holds is no part of the object.
            PatKind::Adt { .. } | PatKind::Wildcard | PatKind::None | PatKind::Lit(_) => false,
            PatKind::Or(ps) => ps.iter().any(|p| self.pattern(p)),
            PatKind::Variant { .. }
            | PatKind::Tuple(_)
            | PatKind::Array { .. }
            | PatKind::InstanceOf(_) => true,
        }
    }

    fn expr(&mut self, e: &Expr) -> bool {
        if self.is(e) {
            return true;
        }
        match &e.kind {
            E::Field { base, .. } => !self.is(base) && self.expr(base),
            E::Index { base, index, .. } => (!self.is(base) && self.expr(base)) || self.expr(index),
            E::Closure(d) => match self.hir.def(*d) {
                hir::Def::Fn(c) => c.captures.iter().any(|c| self.names.contains(&c.outer)),
                _ => true,
            },
            E::Block(b) => self.block(b),
            E::Match { scrutinee, arms } => {
                let whole = self.is(scrutinee);
                (!whole && self.expr(scrutinee))
                    || arms.iter().any(|a| {
                        (whole && self.pattern(&a.pat))
                            || a.guard.as_ref().is_some_and(|g| self.expr(g))
                            || self.expr(&a.body)
                    })
            }
            E::Call { callee, args } => self.call(callee, args),
            E::New { def, args, .. } => {
                let ctor = match self.hir.def(*def) {
                    hir::Def::Adt(a) => a.ctor,
                    _ => None,
                };
                // (Its first parameter is `this`.)
                args.iter()
                    .enumerate()
                    .any(|(i, a)| match (self.is(a), ctor) {
                        (true, Some(c)) => {
                            self.given.push((c, i as u32 + 1));
                            false
                        }
                        (kept, _) => kept || self.expr(a),
                    })
            }
            _ => {
                let mut kept = false;
                children(e, &mut |x| kept = kept || self.expr(x));
                kept
            }
        }
    }

    fn call(&mut self, callee: &Callee, args: &[Expr]) -> bool {
        match callee {
            Callee::Def(d, _) => {
                for (i, a) in args.iter().enumerate() {
                    if self.is(a) {
                        self.given.push((*d, i as u32));
                    } else if self.expr(a) {
                        return true;
                    }
                }
                false
            }
            Callee::Intrinsic(i) => {
                // What a task is given goes there, by a call or not.
                if matches!(i, I::Spawn | I::SpawnHandled) {
                    let before = self.given.len();
                    return args.iter().any(|a| self.expr(a)) || self.given.len() != before;
                }
                let asks = matches!(
                    i,
                    I::IsNull | I::IsNullish | I::FieldPresent | I::FieldAbsent | I::ArrayLen
                );
                (args.iter()).any(|a| !(asks && self.is(a)) && self.expr(a))
            }
            Callee::Indirect(c) => self.expr(c) || args.iter().any(|a| self.expr(a)),
            _ => args.iter().any(|a| self.expr(a)),
        }
    }
}
