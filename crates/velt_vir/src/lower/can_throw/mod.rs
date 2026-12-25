//! Which functions can throw, and which function types' values: one yes or no each, found once
//! from the checked bodies, before anything is lowered (#7066).
//!
//! The checker's types say what may be thrown at most. Where the answer here is "no", a function
//! returns its result plainly and a call of it has no test. The code of a function and its
//! callers must agree, so everything that asks what a function or a function type throws asks
//! here (`ask.rs`).
//!
//! - A function throws where its body has a `throw` or a call of one that throws, outside a `try`
//!   with a `catch` (`scan.rs`).
//! - The methods one table slot may hold have one answer.
//! - A function type has one answer: whether some function that throws is made a value of a type
//!   that may be it (`alike.rs`). A closure's code is called through its type, so its answer is
//!   its type's.
//! - A generic function that throws only by what its type arguments make of it (`map` by its
//!   callback) is asked per instance, from the same facts.

mod alike;
mod ask;
mod scan;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, Def, DefId, Program, TyId, TyKind, TyTable};

use alike::alike;

/// What may throw in a body.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Source {
    /// It throws whatever its type arguments are.
    Always,
    /// A call of the function, with these type arguments.
    Fn(DefId, Vec<TyId>),
    /// A call through a slot of an interface.
    Slot(DefId, u32),
    /// What gives the class's fields their first values, for these type arguments (`None`: the
    /// class's own parameters).
    Inits(DefId, Option<Vec<TyId>>),
    /// A call of a value of this function type.
    Value(TyId),
}

/// The answers of a program.
#[derive(Default)]
pub(super) struct CanThrow {
    /// By definition: does it throw for some type arguments?
    fns: Vec<bool>,
    /// The functions whose answer is not one of an instance: members of a slot,
    /// async functions.
    fixed: FxHashSet<DefId>,
    /// What throws in the generic functions, and in the first values of generic classes' fields.
    sources: FxHashMap<DefId, Vec<Source>>,
    inits: FxHashMap<DefId, Vec<Source>>,
    /// The classes whose fields' first values throw for some type arguments.
    inits_throw: FxHashSet<DefId>,
    slots: FxHashSet<(DefId, u32)>,
    /// The closures, each with its function type in its own terms.
    closures: FxHashMap<DefId, TyId>,
    /// The types of the values that throw.
    values: Vec<TyId>,
}

/// What the answers spread over.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Node {
    Fn(DefId),
    Slot(DefId, u32),
    Inits(DefId),
    /// A function made a value of this type.
    Made(TyId),
    /// A call of a value of this type.
    Called(TyId),
}

impl CanThrow {
    pub(super) fn of(p: &Program) -> CanThrow {
        Solver::new(p).solve()
    }

    /// Does a value of function type `t` throw, by the facts of the whole program? `types` are
    /// the program's, or lowering's.
    fn value(&self, p: &Program, types: &TyTable, t: TyId) -> bool {
        self.values.iter().any(|&v| alike(p, types, v, t))
    }
}

struct Solver<'p> {
    p: &'p Program,
    out: CanThrow,
    /// Who throws when the node does.
    then: FxHashMap<Node, Vec<Node>>,
    called: Vec<TyId>,
    yes: FxHashSet<Node>,
    work: Vec<Node>,
}

impl<'p> Solver<'p> {
    fn new(p: &'p Program) -> Self {
        Solver {
            p,
            out: CanThrow::default(),
            then: FxHashMap::default(),
            called: vec![],
            yes: FxHashSet::default(),
            work: vec![],
        }
    }

    fn solve(mut self) -> CanThrow {
        for (i, def) in self.p.defs.iter().enumerate() {
            let d = DefId(i as u32);
            match def {
                Def::Fn(f) => self.function(d, f),
                Def::Adt(a) => {
                    let mut found = vec![];
                    let firsts = a.fields.iter().filter_map(|f| f.default.as_ref());
                    for e in firsts.chain(a.inherited_inits.iter().map(|i| &i.init)) {
                        self.body(|w| w.value(e), &mut found);
                    }
                    self.sources(Node::Inits(d), &found);
                    if a.generics > 0 {
                        self.out.inits.insert(d, found);
                    }
                    if let Some(c) = a.ctor {
                        // A constructor gives the fields their first values itself.
                        self.edge(Node::Inits(d), Node::Fn(c));
                        let own = Source::Inits(d, None);
                        self.out.sources.entry(c).or_default().push(own);
                    }
                    self.table(a);
                }
                Def::Global(g) => {
                    self.body(|w| w.value(&g.init), &mut vec![]);
                }
                _ => {}
            }
        }
        for imp in &self.p.impls {
            let Def::Interface(i) = self.p.def(imp.iface) else {
                continue;
            };
            for (s, &m) in imp.methods.iter().enumerate() {
                let promise = i.methods.get(s).is_none_or(|m| m.promise);
                if !promise {
                    self.member(Node::Slot(imp.iface, s as u32), m);
                }
            }
        }
        for (&(d, _), &made) in &self.p.generated {
            self.same(Node::Fn(d), Node::Fn(made));
            self.out.fixed.extend([d, made]);
        }
        self.spread();
        self.finish()
    }

    fn function(&mut self, d: DefId, f: &hir::FnDef) {
        let mut found = vec![];
        self.body(|w| w.block(&f.body.block), &mut found);
        let never = |t: TyId| matches!(self.p.types.kind(t), TyKind::Never);
        if f.is_async || f.is_generator {
            // Its errors are its promise's or its generator's, whose types say so.
            self.out.fixed.insert(d);
            self.yes(Node::Fn(d));
        } else if f.throws.is_some_and(|t| !never(t)) {
            self.sources(Node::Fn(d), &found);
        }
        if f.generics > 0 {
            self.out.sources.entry(d).or_default().extend(found);
        }
    }

    /// Reads a body or a value: its sources into `found`, and the functions it makes values.
    fn body(&mut self, read: impl FnOnce(&mut scan::Scan<'_>), found: &mut Vec<Source>) {
        let mut w = scan::Scan::new(self.p);
        read(&mut w);
        for (d, t) in w.made {
            self.edge(Node::Fn(d), Node::Made(t));
        }
        for (d, t) in w.closures {
            self.edge(Node::Fn(d), Node::Made(t));
            self.closure(d, t);
        }
        for s in w.found {
            if !found.contains(&s) {
                found.push(s);
            }
        }
    }

    /// The closure `d` is made with type `t`: in its own terms, by its definition.
    fn closure(&mut self, d: DefId, t: TyId) {
        let (Def::Fn(f), TyKind::FnPtr { throws, .. }) = (self.p.def(d), self.p.types.kind(t))
        else {
            // A generic closure, called through a slot.
            self.out.fixed.insert(d);
            return;
        };
        if f.is_async || f.is_generator {
            return;
        }
        // One of a class's field may be copied to a subclass with other type arguments.
        let own = f.throws.is_none_or(|own| own == *throws);
        if own && !self.out.closures.contains_key(&d) {
            self.out.closures.insert(d, t);
        }
    }

    fn sources(&mut self, of: Node, found: &[Source]) {
        for s in found {
            let from = match s {
                Source::Always => {
                    self.yes(of);
                    continue;
                }
                Source::Fn(d, _) => Node::Fn(*d),
                Source::Slot(d, s) => Node::Slot(*d, *s),
                Source::Inits(d, _) => Node::Inits(*d),
                Source::Value(t) => {
                    if !self.then.contains_key(&Node::Called(*t)) {
                        self.called.push(*t);
                    }
                    Node::Called(*t)
                }
            };
            self.edge(from, of);
        }
    }

    /// The methods of a class's table and those they override.
    fn table(&mut self, a: &hir::AdtDef) {
        let base = a.base.map(|b| self.p.types.kind(b));
        let base = match base {
            Some(TyKind::Adt(b, _)) => match self.p.def(*b) {
                Def::Adt(b) => b.vtable.as_slice(),
                _ => &[],
            },
            _ => &[],
        };
        for (s, &m) in a.vtable.iter().enumerate() {
            self.out.fixed.insert(m);
            if let Some(&b) = base.get(s).filter(|&&b| b != m) {
                self.same(Node::Fn(b), Node::Fn(m));
            }
        }
    }

    fn member(&mut self, slot: Node, m: DefId) {
        self.out.fixed.insert(m);
        // A generator's errors are its own: its call throws nothing.
        if matches!(self.p.def(m), Def::Fn(f) if !f.is_generator && !f.is_async) {
            self.same(slot, Node::Fn(m));
        }
    }

    fn same(&mut self, a: Node, b: Node) {
        self.edge(a, b);
        self.edge(b, a);
    }

    fn edge(&mut self, from: Node, to: Node) {
        self.then.entry(from).or_default().push(to);
    }

    fn yes(&mut self, n: Node) {
        if self.yes.insert(n) {
            self.work.push(n);
        }
    }

    fn spread(&mut self) {
        while let Some(n) = self.work.pop() {
            for next in self.then.remove(&n).unwrap_or_default() {
                self.yes(next);
            }
            if let Node::Made(t) = n {
                self.out.values.push(t);
                let (p, all) = (self.p, std::mem::take(&mut self.called));
                for c in all {
                    match alike(p, &p.types, t, c) {
                        true => self.yes(Node::Called(c)),
                        false => self.called.push(c),
                    }
                }
            }
        }
    }

    fn finish(mut self) -> CanThrow {
        self.out.fns = (0..self.p.defs.len() as u32)
            .map(|i| self.yes.contains(&Node::Fn(DefId(i))))
            .collect();
        for n in &self.yes {
            match n {
                Node::Slot(d, s) => _ = self.out.slots.insert((*d, *s)),
                Node::Inits(d) => _ = self.out.inits_throw.insert(*d),
                _ => {}
            }
        }
        self.out.values.sort_unstable();
        self.out
    }
}
