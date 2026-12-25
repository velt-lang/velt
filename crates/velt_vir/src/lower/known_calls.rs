//! Calls of a function value whose body is known: a `const` holding one arrow or function
//! expression (`const see = (s: string): void => { … }`), at module level, in a function, or
//! captured by a closure. What such a call writes is what the body writes (replaceable.rs), as for
//! a declared function. A parameter holds what the caller gives it, which the call may tell
//! (`xs.map((x) => …)`, callee_stores.rs). A `let`, a field, an element or a value chosen at run
//! time may hold any function.

use rustc_hash::FxHashMap;
use velt_sema::hir::{self, Callee, DefId, ExprKind as K, Intrinsic, LocalId, StmtKind as S};

use super::frame_envs::children;
use super::module_state::reassigned_slots;
use super::record::{Said, Say};
use super::whole::Whole;
use crate::lower::record::Overview;

/// What a function value is known to be.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    Closure(DefId),
    /// The function's own argument at this position (after its captures).
    Param(usize),
}

impl Say for Held {
    fn say(&self) -> Said {
        match self {
            Held::Closure(d) => d.say(),
            Held::Param(i) => i.say(),
        }
    }
}

/// What the callee expression and the arguments of each call hold, by the address of the
/// expression: the program is not changed while it is lowered, and a copy of a call made
/// meanwhile is one not known.
#[derive(Default)]
pub(super) struct KnownCalls {
    by_expr: FxHashMap<usize, Held>,
    /// The same by place, as a function's questions name them (keep/again.rs).
    at: FxHashMap<velt_common::Span, Held>,
    /// The address of the program they were found in, which alone they are asked of.
    program: usize,
}

/// Which program `hir` is: nothing of it is read.
fn address(hir: Whole<'_>) -> usize {
    super::record::table(|o| std::ptr::from_ref(hir.program(o)) as usize)
}

impl KnownCalls {
    pub(super) fn get(&self, e: &hir::Expr) -> Option<Held> {
        self.by_expr.get(&key(e)).copied()
    }

    pub(super) fn at(&self, at: velt_common::Span) -> Option<Held> {
        self.at.get(&at).copied()
    }

    /// Are these the calls of `hir`? A reload replaces the program, and the expressions of another
    /// may lie at the addresses of the old one's.
    pub(super) fn is_of(&self, hir: Whole<'_>) -> bool {
        self.program == address(hir)
    }

    pub(super) fn of(hir: Whole<'_>, o: Overview<'_>) -> KnownCalls {
        let reassigned = reassigned_slots(hir, o);
        let mut globals = FxHashMap::default();
        for (i, def) in hir.all_defs(o).iter().enumerate() {
            let d = DefId(i as u32);
            if let hir::Def::Global(g) = def {
                if let (Some(c), false) = (literal(&g.init), reassigned.contains(&d)) {
                    globals.insert(d, c);
                }
            }
        }
        let mut w = Walk {
            hir,
            globals,
            out: KnownCalls {
                program: address(hir),
                ..KnownCalls::default()
            },
        };
        for def in hir.all_defs(o) {
            if let hir::Def::Fn(f) = def {
                w.block(&f.body.block, f, &mut params(f));
            }
        }
        w.out
    }
}

fn key(e: &hir::Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

/// The locals of a function that hold one function.
type Names = FxHashMap<LocalId, Held>;

fn params(f: &hir::FnDef) -> Names {
    let own = f.params.iter().skip(f.captures.len()).enumerate();
    own.filter(|(_, p)| {
        let l = &f.body.locals[p.local.0 as usize];
        !l.mutable && !l.boxed
    })
    .map(|(i, p)| (p.local, Held::Param(i)))
    .collect()
}

struct Walk<'h> {
    hir: Whole<'h>,
    globals: FxHashMap<DefId, DefId>,
    out: KnownCalls,
}

/// The closure `e` makes: a literal, or a function converted to another function type that calls
/// it (a block holding the literal and an adapter) is not one.
fn literal(e: &hir::Expr) -> Option<DefId> {
    match &e.kind {
        K::Closure(d) => Some(*d),
        _ => None,
    }
}

impl Walk<'_> {
    /// What `e` holds: a literal, or a name or module constant holding one.
    fn holds(&self, e: &hir::Expr, names: &Names) -> Option<Held> {
        match &e.kind {
            K::Closure(d) => Some(Held::Closure(*d)),
            K::Local(l, _) => names.get(l).copied(),
            K::Global(d) => self.globals.get(d).copied().map(Held::Closure),
            K::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => match args.as_slice() {
                [x] => self.holds(x, names),
                _ => None,
            },
            _ => None,
        }
    }

    fn block(&mut self, b: &hir::Block, f: &hir::FnDef, names: &mut Names) {
        for s in &b.stmts {
            self.stmt(s, f, names);
        }
        if let Some(e) = &b.value {
            self.expr(e, f, names);
        }
    }

    fn stmt(&mut self, s: &hir::Stmt, f: &hir::FnDef, names: &mut Names) {
        match &s.kind {
            S::Let { local, init } => {
                let Some(init) = init else { return };
                self.expr(init, f, names);
                let l = &f.body.locals[local.0 as usize];
                if let (Some(c), false, false) = (self.holds(init, names), l.mutable, l.boxed) {
                    names.insert(*local, c);
                }
            }
            S::LetPat { init, .. } | S::Expr(init) | S::Return(Some(init)) => {
                self.expr(init, f, names)
            }
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.expr(cond, f, names);
                self.block(then, f, names);
                els.iter().for_each(|b| self.block(b, f, names));
            }
            S::While {
                cond, body, step, ..
            } => {
                self.expr(cond, f, names);
                self.block(body, f, names);
                step.iter().for_each(|e| self.expr(e, f, names));
            }
            S::ForOf { iter, body, .. } => {
                self.expr(iter, f, names);
                self.block(body, f, names);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body, f, names);
                catch.iter().for_each(|(_, b)| self.block(b, f, names));
                finally.iter().for_each(|b| self.block(b, f, names));
            }
            S::Block(b) => self.block(b, f, names),
        }
    }

    fn expr(&mut self, e: &hir::Expr, f: &hir::FnDef, names: &mut Names) {
        match &e.kind {
            K::Block(b) => return self.block(b, f, names),
            // What it captures it knows by the names its creator does, but for its creator's
            // arguments.
            K::Closure(d) => {
                let hir::Def::Fn(c) = self.hir.def(*d) else {
                    return;
                };
                let captured: Names = (c.captures.iter())
                    .filter_map(|cap| match names.get(&cap.outer)? {
                        h @ Held::Closure(_) => Some((cap.inner, *h)),
                        Held::Param(_) => None,
                    })
                    .collect();
                if !captured.is_empty() {
                    let mut own = params(c);
                    own.extend(captured);
                    self.block(&c.body.block, c, &mut own);
                }
                return;
            }
            K::Call { callee, args } => {
                let callee = match callee {
                    Callee::Indirect(c) => Some(&**c),
                    _ => None,
                };
                for x in callee.into_iter().chain(args) {
                    if let Some(h) = self.holds(x, names) {
                        self.out.at.entry(x.span).or_insert(h);
                        self.out.by_expr.insert(key(x), h);
                    }
                }
            }
            _ => {}
        }
        children(e, &mut |x| self.expr(x, f, names));
    }
}
