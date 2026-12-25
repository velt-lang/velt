//! Where each closure of the checked program is made, which locals hold it, and what the program
//! puts into its locals' values, for the `perf/cycle-capable` lint (docs/internals/design/cycles.md
//! "The lint"): a closure that captures a local holding closures that capture it back (two `const`
//! arrows that call each other), or a local whose value the closure is put into (`hs.push(h)`,
//! `o.f = () => o.n`), closes a cycle; one that captures a parameter, or a local nothing puts it
//! back into, only shares a type with what it captures. Read from the checked program, only when
//! the lint asks (velt_vir `CycleEdge::Capture`).

use rustc_hash::FxHashMap;

use crate::body::places::place_root;
use crate::hir::StmtKind as S;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Program, Stmt};
use crate::visit_ref::{self, Visit};

/// Where a closure is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureSite {
    /// The function whose body holds the closure expression.
    pub parent: DefId,
    /// The locals of `parent` the closure is put in as it is made: `const f = () => …`,
    /// `f = () => …` (the closure anywhere in the value written).
    pub held_by: Vec<LocalId>,
}

/// A value put into a local's value by a function: `x.f = v`, `x[i] = v`, a method of `x` that
/// keeps its argument ([`STORING`]: `x.push(v)`, not `x.includes(v)`), or `x`'s initializer
/// (`const x = [v]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Store {
    /// The local (of the function that stores) whose value takes it.
    pub into: LocalId,
    pub value: Stored,
}

/// What a [`Store`] puts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    /// A closure made there.
    Closure(DefId),
    /// The value of a local of the function that stores.
    Local(LocalId),
}

/// [`closure_sites`]' answer.
#[derive(Clone, Debug, Default)]
pub struct ClosureSites {
    pub closures: FxHashMap<DefId, ClosureSite>,
    /// Per function, the values it puts into its locals' values.
    pub stores: FxHashMap<DefId, Vec<Store>>,
}

/// The closures of `p`, each with where it is made, and the values each function stores.
pub fn closure_sites(p: &Program) -> ClosureSites {
    struct Walk<'a> {
        parent: DefId,
        out: &'a mut ClosureSites,
        p: &'a Program,
    }
    impl Walk<'_> {
        fn site(&mut self, c: DefId) -> &mut ClosureSite {
            let parent = self.parent;
            (self.out.closures.entry(c)).or_insert_with(|| ClosureSite {
                parent,
                held_by: vec![],
            })
        }
        fn held(&mut self, l: LocalId, value: &Expr) {
            let mut made = vec![];
            visit_ref::exprs_in(value, &mut |e: &Expr| {
                if let E::Closure(c) = e.kind {
                    made.push(c);
                }
            });
            for c in made {
                let site = self.site(c);
                if !site.held_by.contains(&l) {
                    site.held_by.push(l);
                }
            }
        }
        /// The closures made in `value` and the locals it reads as values (not those it calls),
        /// stored into `into`.
        fn store(&mut self, into: LocalId, value: &Expr) {
            let (mut found, mut called) = (vec![], vec![]);
            visit_ref::exprs_in(value, &mut |e: &Expr| match &e.kind {
                E::Closure(c) => found.push(Stored::Closure(*c)),
                E::Local(l, _) => found.push(Stored::Local(*l)),
                E::Call {
                    callee: Callee::Indirect(f),
                    ..
                } => called.extend(place_root(f)),
                _ => {}
            });
            let stores = self.out.stores.entry(self.parent).or_default();
            for value in found {
                let only_called = matches!(value, Stored::Local(l) if called.contains(&l));
                if !only_called && !stores.contains(&Store { into, value }) {
                    stores.push(Store { into, value });
                }
            }
        }
    }
    impl Visit for Walk<'_> {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Let {
                local,
                init: Some(e),
            } = &s.kind
            {
                self.held(*local, e);
                self.store(*local, e);
            }
        }
        fn expr(&mut self, e: &Expr) {
            match &e.kind {
                E::Closure(c) => {
                    self.site(*c);
                }
                E::Assign { place, value } => match (&place.kind, place_root(place)) {
                    (E::Local(l, _), _) => self.held(*l, value),
                    (_, Some(x)) => self.store(x, value),
                    _ => {}
                },
                E::Call { callee, args } => {
                    if !storing(self.p, callee) {
                        return;
                    }
                    let Some((receiver, rest)) = args.split_first() else {
                        return;
                    };
                    // A receiver passed shared is the same value.
                    let receiver = match &receiver.kind {
                        E::Call {
                            callee: Callee::Intrinsic(Intrinsic::Share),
                            args,
                        } if args.len() == 1 => &args[0],
                        _ => receiver,
                    };
                    if let Some(x) = place_root(receiver) {
                        for a in rest {
                            self.store(x, a);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = ClosureSites::default();
    for (i, d) in p.defs.iter().enumerate() {
        let Def::Fn(f) = d else { continue };
        let mut w = Walk {
            parent: DefId(i as u32),
            out: &mut out,
            p,
        };
        visit_ref::block(&f.body.block, &mut w);
    }
    out
}

/// The methods that keep an argument in their receiver (`args[0]`): an array's `push`,
/// `unshift`, `splice` and `fill`, a map's `set`, a set's `add`. A call of any other function,
/// a free one included, stores nothing (`includes`, `indexOf` only read).
pub(crate) const STORING: [&str; 6] = ["push", "unshift", "splice", "fill", "set", "add"];

/// Is a call of `callee` one of [`STORING`] on its receiver?
fn storing(p: &Program, callee: &Callee) -> bool {
    match callee {
        Callee::Intrinsic(Intrinsic::ArrayPush) => true,
        Callee::Def(d, _) => matches!(p.def(*d), Def::Fn(f)
            if f.self_ty.is_some() && STORING.contains(&crate::hir::declared_fn_name(&f.name))),
        _ => false,
    }
}
