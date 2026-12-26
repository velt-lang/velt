//! Which values of a program may be one object ([`Objects`]): the flow of [`super::CopyFlow`]
//! followed back from a value, over every body, with what comes out of the heap.

use super::*;

/// Which values may be one object: the flow followed back from each.
pub(crate) struct Objects {
    /// The object literals and instances of the program's own code.
    pub(crate) made: CopyIndex,
    /// The stores each one may get its value from.
    from: FxHashMap<Store, Vec<Store>>,
}

impl Objects {
    /// `made`: the span and the type of each object made. `looks`: the places of the values that the
    /// program only looks at, which keep none (`console.log(x)`).
    pub(crate) fn new(cx: &Ctx, made: &[(Span, TyId)], looks: &FxHashSet<Span>) -> Objects {
        let made = CopyIndex::new(made.iter().copied());
        let mut from: FxHashMap<Store, Vec<Store>> = FxHashMap::default();
        for (s, to) in graph(cx, &made, looks) {
            for t in to {
                from.entry(t).or_default().push(s);
            }
        }
        Objects { made, from }
    }

    /// Every store a value from `srcs` may have been in.
    pub(crate) fn origins(&self, srcs: &[Store]) -> FxHashSet<Store> {
        let mut seen: FxHashSet<Store> = FxHashSet::default();
        let mut work = srcs.to_vec();
        while let Some(s) = work.pop() {
            if seen.insert(s) {
                work.extend(self.from.get(&s).into_iter().flatten().copied());
            }
        }
        seen
    }
}

/// The flow edges of the program with the objects of `index`: the possible destinations of each
/// store. `looks`: the places of values that are only looked at.
fn graph(cx: &Ctx, index: &CopyIndex, looks: &FxHashSet<Span>) -> FxHashMap<Store, Vec<Store>> {
    let mut params: FxHashMap<DefId, Vec<LocalId>> = FxHashMap::default();
    let mut captures: Vec<(DefId, LocalId, LocalId)> = vec![];
    let mut out = Out {
        f: GLOBAL,
        locals: vec![],
        values: FxHashSet::default(),
        outer: FxHashMap::default(),
    };
    let fns: Vec<(DefId, &crate::hir::FnDef)> = crate::body::lazy_std::walked(cx, cx.defs.len())
        .into_iter()
        .filter_map(|i| match &cx.defs[i] {
            Some(Def::Fn(f)) => Some((DefId(i as u32), f)),
            _ => None,
        })
        .collect();
    for &(d, f) in &fns {
        params.insert(d, f.params.iter().map(|p| p.local).collect());
        captures.extend(f.captures.iter().map(|c| (d, c.outer, c.inner)));
        out.f = d;
        visit::block(&f.body.block, &mut out);
        // Methods may be called virtually or through an interface.
        if f.self_ty.is_some() {
            out.values.insert(d);
        }
    }
    let (key_readers, proxy_readers) = (key_readers(cx), proxy_readers(cx));
    let this = index.this_of(cx);
    let mut edges = Edges {
        f: GLOBAL,
        copies: index,
        params: &params,
        key_readers: &key_readers,
        proxy_readers: &proxy_readers,
        looks,
        this: &this,
        to: FxHashMap::default(),
        seen: FxHashSet::default(),
    };
    for &(d, f) in &fns {
        edges.f = d;
        visit::block(&f.body.block, &mut edges);
        if let Some(v) = &f.body.block.value {
            edges.flow(v, Store::Ret(d));
        }
    }
    edges.f = GLOBAL;
    out.f = GLOBAL;
    for &(d, f) in &fns {
        if f.self_ty.is_some() {
            edges.defaults(cx, d);
        }
    }
    for i in crate::body::lazy_std::walked(cx, cx.info.len()) {
        for e in crate::inst_sites::inits_of(&cx.info[i]) {
            visit::expr(e, &mut edges);
            edges.flow(e, Store::Heap);
            visit::expr(e, &mut out);
        }
    }
    let mut link = |from: Store, to: Store| edges.to.entry(from).or_default().push(to);
    for &l in &out.locals {
        link(Store::Heap, l);
    }
    // One used as a value is called through it: its parameters and its result are the heap's.
    for &d in &out.values {
        link(Store::Ret(d), Store::Heap);
        for &p in params.get(&d).into_iter().flatten() {
            link(Store::Heap, Store::Local(d, p));
        }
    }
    // A closure's captures are its enclosing function's variables: both ways.
    for (c, o, inner) in captures {
        match out.outer.get(&c) {
            Some(&f) => {
                link(Store::Local(f, o), Store::Local(c, inner));
                link(Store::Local(c, inner), Store::Local(f, o));
            }
            None => link(Store::Heap, Store::Local(c, inner)),
        }
    }
    edges.to
}

/// What comes out of the heap: the walk that finds it.
struct Out {
    /// The function being walked.
    f: DefId,
    /// The variables that take a part of a value, an element or what was thrown.
    locals: Vec<Store>,
    /// The functions used as values.
    values: FxHashSet<DefId>,
    /// The function each closure is made in.
    outer: FxHashMap<DefId, DefId>,
}

impl Out {
    /// `p` binds what it matches, or parts of it.
    fn pattern(&mut self, p: &Pat, each: bool) {
        if each || !matches!(p.kind, PatKind::Binding(..)) {
            let mut ls = vec![];
            bindings(p, &mut ls);
            let f = self.f;
            (self.locals).extend(ls.into_iter().map(|l| Store::Local(f, l)));
        }
    }
}

impl Visit for Out {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::LetPat { pat, .. } => self.pattern(pat, false),
            S::ForOf { binding, .. } => self.pattern(binding, true),
            S::Try {
                catch: Some((Some(l), _)),
                ..
            } => self.locals.push(Store::Local(self.f, *l)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Closure(d) => {
                self.values.insert(*d);
                if self.f != GLOBAL {
                    self.outer.insert(*d, self.f);
                }
            }
            E::FnRef(d, _) => _ = self.values.insert(*d),
            E::Match { arms, .. } => arms.iter().for_each(|a| self.pattern(&a.pat, false)),
            _ => {}
        }
    }
}

impl CopyIndex {
    /// Where the constructors of each class have the instance: their `this`, and the heap where a
    /// field's initializer has or gives it to a function, which may keep it. Nothing where no instance is asked about.
    fn this_of(&self, cx: &Ctx) -> FxHashMap<DefId, Vec<Store>> {
        let mut out: FxHashMap<DefId, Vec<Store>> = FxHashMap::default();
        let made = self.0.keys().filter_map(|k| Some(cx.class_of(k.1)?.0));
        for class in made {
            if out.contains_key(&class) {
                continue;
            }
            let mut stores = vec![];
            let mut at = Some(class);
            while let Some(d) = at {
                let Some(a) = cx.adt(d) else { break };
                if let Some((c, Some(Def::Fn(f)))) = a.ctor.map(|c| (c, &cx.defs[c.0 as usize])) {
                    let this = f.body.locals.iter().position(|l| l.name == "this");
                    stores.extend(this.map(|i| Store::Local(c, LocalId(i as u32))));
                }
                let mut keeps = false;
                for e in crate::inst_sites::inits_of(&cx.info[d.0 as usize]) {
                    // Its only variable is `this`.
                    visit::exprs_in(e, &mut |x| {
                        keeps |= match &x.kind {
                            E::Closure(_) => true,
                            E::Call { args, .. } => {
                                (args.iter()).any(|a| matches!(a.kind, E::Local(..)))
                            }
                            _ => false,
                        }
                    });
                }
                stores.extend(keeps.then_some(Store::Heap));
                at = a.base.and_then(|b| Some(cx.class_of(b)?.0));
            }
            out.insert(class, stores);
        }
        out
    }
}
