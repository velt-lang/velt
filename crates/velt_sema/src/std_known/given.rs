//! Function values a function of std is given: a call through one of its own parameters says nothing of
//! which code runs, and each call of the function does (`names.some((n) => n != "")`). A function that
//! calls none but those is no guess where std gives it functions of its own, as one with a `throws`
//! clause for what they throw isn't.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{self, DefId, Expr, ExprKind as E, FnDef, LocalId, StmtKind, TyKind};
use crate::throws::given_fns::{assigned, peel};
use crate::types::Types;

/// What a call gives for the function values the callee takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gives {
    /// This local of the caller's.
    Local(LocalId),
    /// Another value: whose code it is isn't told.
    Other,
}

/// What a body does with function values.
#[derive(Clone, Default)]
pub(super) struct Given {
    /// It calls one that it is given itself.
    pub calls: bool,
    /// The locals around the closure whose function values it calls.
    outer: Vec<LocalId>,
    /// Its own parameters, never written, and what it captured, by the local around it.
    params: FxHashSet<LocalId>,
    captured: FxHashMap<LocalId, LocalId>,
    /// The locals it writes.
    written: FxHashSet<LocalId>,
    /// Constants that hold a function written in the body, or one by its name.
    known: FxHashSet<LocalId>,
    /// The calls of functions, with what each gives beside functions known here.
    gives: Vec<(DefId, Vec<Gives>)>,
    /// The closures it makes.
    makes: Vec<DefId>,
}

impl Given {
    pub fn of(f: &FnDef) -> Given {
        let written = assigned(f);
        // (A closure's captures are among its parameters.)
        let captured: FxHashMap<_, _> = f.captures.iter().map(|c| (c.inner, c.outer)).collect();
        Given {
            params: (f.params.iter().map(|p| p.local))
                .filter(|l| !written.contains(l) && !captured.contains_key(l))
                .collect(),
            captured,
            written,
            ..Given::default()
        }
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
        } else if self.params.contains(&l) {
            self.calls = true;
        } else if let Some(&outer) = self.captured.get(&l).filter(|_| !self.written.contains(&l)) {
            if !self.outer.contains(&outer) {
                self.outer.push(outer);
            }
        } else {
            return false;
        }
        true
    }

    /// The body calls `g` with `args`.
    pub fn gives(&mut self, ty: &Types, g: DefId, args: &[Expr]) {
        let gives = args.iter().filter_map(|x| {
            let t = ty.core(x.ty).unwrap_or(x.ty);
            if !matches!(ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
                return None;
            }
            match peel(x).kind {
                E::Closure(_) | E::FnRef(..) | E::Lit(_) => None,
                E::Local(l, _) => Some(Gives::Local(l)),
                _ => Some(Gives::Other),
            }
        });
        let gives = gives.collect();
        self.gives.push((g, gives));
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
        let calls = |g: DefId| match g == me {
            true => self.calls,
            false => of(g).is_some_and(|s| s.calls),
        };
        for &g in runs.iter().filter(|&&g| calls(g)) {
            let mut seen = false;
            for (_, gives) in self.gives.iter().filter(|(h, _)| *h == g) {
                seen = true;
                for give in gives {
                    match give {
                        Gives::Local(l) => called.push(*l),
                        Gives::Other => open = true,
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
        usize::from(self.calls) + self.outer.len()
    }
}
