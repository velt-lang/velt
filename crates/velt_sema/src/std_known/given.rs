//! Function values a function of std is given: a call through one of its own parameters says nothing of
//! which code runs, and each call of the function does (`names.some((n) => n != "")`). A function that
//! calls none but those is no guess where std gives it functions of its own, as one with a `throws`
//! clause for what they throw isn't.

use std::collections::BTreeSet;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{self, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, StmtKind};
use crate::throws::given_fns::{assigned, peel};

/// What a call gives for a parameter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gives {
    /// A function of the body's, or none: the body makes it, or names it.
    Known,
    /// This local of the caller's.
    Local(LocalId),
    /// Another value: whose code it is isn't told.
    Other,
}

/// What a body does with function values.
#[derive(Clone, Default)]
pub(super) struct Given {
    /// The parameters it calls, by their position in a call.
    calls: BTreeSet<usize>,
    /// The locals around the closure whose function values it calls.
    outer: Vec<LocalId>,
    /// Its own parameters and what it captured, by the local around it: those that are what was given.
    params: FxHashMap<LocalId, usize>,
    captured: FxHashMap<LocalId, LocalId>,
    /// Constants that hold a function written in the body, or one by its name.
    known: FxHashSet<LocalId>,
    /// The calls of functions, with what each gives.
    gives: Vec<(DefId, Vec<Gives>)>,
    /// The closures it makes.
    makes: Vec<DefId>,
}

impl Given {
    pub fn of(cx: &Ctx, d: DefId, f: &FnDef) -> Given {
        let mut written = written(cx, f);
        // One with a default may be that, for an `undefined` too: whose code it is isn't told. (`this`
        // comes first.)
        let info = cx.fn_info(d);
        let first = usize::from(info.this.is_some());
        let told = |x: &Expr| matches!(peel(x).kind, E::Lit(_));
        for (i, p) in info.params.iter().enumerate() {
            if p.default.as_ref().is_some_and(|x| !told(x)) {
                written.extend(f.params.get(first + i).map(|p| p.local));
            }
        }
        // (A closure's captures are among its parameters.)
        let captures: FxHashMap<_, _> = f.captures.iter().map(|c| (c.inner, c.outer)).collect();
        let own = f.params.iter().map(|p| p.local).enumerate();
        Given {
            params: own
                .filter(|(_, l)| !written.contains(l) && !captures.contains_key(l))
                .map(|(i, l)| (l, i))
                .collect(),
            captured: (captures.into_iter())
                .filter(|(l, _)| !written.contains(l))
                .collect(),
            ..Given::default()
        }
    }

    /// Does it call what it is given?
    pub fn calls(&self) -> bool {
        !self.calls.is_empty()
    }

    /// The body has the statement `s`.
    pub fn stmt(&mut self, s: &hir::Stmt, f: &FnDef) {
        if let StmtKind::Let { local, init } = &s.kind {
            let mutable = f.body.locals[local.0 as usize].mutable;
            let known = |x: &Expr| matches!(peel(x).kind, E::Closure(_) | E::FnRef(..));
            if !mutable && init.as_ref().is_some_and(known) {
                self.known.insert(*local);
            }
        }
    }

    /// The body calls the function value `x`; whether which one it is isn't told.
    pub fn call(&mut self, x: &Expr) -> bool {
        match peel(x).kind {
            E::Local(l, _) => !self.local(l),
            _ => true,
        }
    }

    /// The function value in the local `l` is called; `false` when it is none it was given.
    fn local(&mut self, l: LocalId) -> bool {
        if self.known.contains(&l) {
            // The body makes it, or names it: it runs it.
        } else if let Some(&i) = self.params.get(&l) {
            self.calls.insert(i);
        } else if let Some(&outer) = self.captured.get(&l) {
            if !self.outer.contains(&outer) {
                self.outer.push(outer);
            }
        } else {
            return false;
        }
        true
    }

    /// The body calls `g` with `args`.
    pub fn gives(&mut self, g: DefId, args: &[Expr]) {
        let gives = args.iter().map(|x| match peel(x).kind {
            E::Closure(_) | E::FnRef(..) | E::Lit(_) => Gives::Known,
            E::Local(l, _) => Gives::Local(l),
            _ => Gives::Other,
        });
        self.gives.push((g, gives.collect()));
    }

    /// The body makes the closure `g`.
    pub fn makes(&mut self, g: DefId) {
        self.makes.push(g);
    }

    /// Takes what the functions it runs do with what it gives them, `of` each; whether one of them
    /// may call code that isn't told. `me`: the function itself.
    pub fn spread<'a>(
        &mut self,
        me: DefId,
        runs: &[DefId],
        of: impl Fn(DefId) -> Option<&'a Given>,
    ) -> bool {
        let mut open = false;
        let mut called: Vec<LocalId> = vec![];
        for &g in runs {
            let asks = match g == me {
                true => &self.calls,
                false => match of(g) {
                    Some(s) => &s.calls,
                    None => continue,
                },
            };
            if asks.is_empty() {
                continue;
            }
            let mut seen = false;
            for (_, gives) in self.gives.iter().filter(|(h, _)| *h == g) {
                seen = true;
                for &i in asks {
                    // (Left out of the call: what it is then isn't told here.)
                    match gives.get(i) {
                        Some(Gives::Known) => {}
                        Some(Gives::Local(l)) => called.push(*l),
                        Some(Gives::Other) | None => open = true,
                    }
                }
            }
            // It is run some other way: a closure handed on, a field's initializer.
            open |= !seen || self.makes.contains(&g);
        }
        for &g in &self.makes {
            called.extend(of(g).into_iter().flat_map(|s| s.outer.iter().copied()));
        }
        called
            .into_iter()
            .fold(open, |open, l| !self.local(l) || open)
    }

    /// How much is known of it: it only grows.
    pub fn size(&self) -> usize {
        self.calls.len() + self.outer.len()
    }
}

/// The locals of `f` that its body writes, or a closure in it.
fn written(cx: &Ctx, f: &FnDef) -> FxHashSet<LocalId> {
    let mut out = assigned(f);
    crate::visit_ref::exprs(&f.body.block, &mut |e| {
        let E::Closure(g) = e.kind else { return };
        if let Some(Def::Fn(g)) = &cx.defs[g.0 as usize] {
            let within = written(cx, g);
            let captures = g.captures.iter().filter(|c| within.contains(&c.inner));
            out.extend(captures.map(|c| c.outer));
        }
    });
    out
}
