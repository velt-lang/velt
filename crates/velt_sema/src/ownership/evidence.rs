//! Evidence of mutation in one checked body (for mutation inference, `super::mutation`):
//! which locals have their contents modified and which are assigned as a whole.
//!
//! - A place used `BorrowMut` (written through, or passed to a param / receiver that is
//!   modified) modifies the local it is rooted at; so does a closure capturing the local
//!   mutably.
//! - `x = v` / `x += v` on a local reassigns it (a param reassigned as a whole is a local
//!   rebinding, JS semantics); it does not modify the caller's value.
//! - Borrowing pattern bindings (`for...of` elements, `match` / destructuring bindings) point into
//!   the matched place: modifying the binding modifies the local that place is rooted at.
//! - A call through a function value may modify what its non-Copy arguments point to. This is
//!   *weak* evidence: an argument that lies in its root's own memory (no array element on the
//!   way, e.g. `p` or `p.inner`) marks the root as possibly written, so the root is never
//!   assumed read-only (`LocalDef::mutable`), but it does not make the root a modified param for
//!   callers: the call site that supplies the function value accounts for what it modifies
//!   (`super::patch`, callback rule). That holds for a function value in a param of the body.
//!   One whose closure the body knows (a local only ever holding it, or a module-level `const`)
//!   is checked by that closure: what it changes counts as a direct call's would. Any other (a
//!   module `let`, a reassigned local, a field, a call's result) may change anything it is given,
//!   as strong evidence too (`FnInfo::modified_params`). Array elements live in the array's heap
//!   buffer, not in the root. A closure capturing a variable weakly passes that on to the enclosing function.
//!
//! Evidence is flow-insensitive: a mutation on any path (one branch, a loop body, a closure)
//! counts.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::body::places::place_root;
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, Expr, ExprKind as E, FnDef, LocalId, PassMode, Pat, PatKind, Stmt,
    StmtKind as S, UseMode,
};
use crate::visit::{self, VisitMut};

/// What one body does to its locals.
#[derive(Default)]
pub(super) struct Evidence {
    /// Locals whose contents are modified in place.
    pub mutated: FxHashSet<LocalId>,
    /// Locals whose memory a function value may write (weak evidence, see the module docs).
    pub weak: FxHashSet<LocalId>,
    /// Locals assigned as a whole, with the first such assignment.
    pub reassigned: FxHashMap<LocalId, Span>,
    /// Locals whose contents a callee modifies through a parameter it owns (a method returning
    /// the `this` it changes): no mode change, but the body modifies them too
    /// (`FnInfo::modified_params`).
    pub modified: FxHashSet<LocalId>,
    /// Locals changed through one of their parts (`o.f.x = 1`) or given to a function that
    /// may change them (`derived`'s held values).
    pub deep: FxHashSet<LocalId>,
    /// Those of `modified` and `weak` with other evidence than being given, as they are, to a
    /// function value (`FnInfo::written_params`).
    pub written: FxHashSet<LocalId>,
    /// Those of `mutated` and `modified` the body is seen to write (`FnInfo::known_params`): not
    /// what only a function value it doesn't know may, nor what a call that passes one borrows
    /// mutably for that (`super::patch`, callback rule).
    pub known: FxHashSet<LocalId>,
}

/// Is local `l` modified before the body rebinds it for good? The rebinding is the first
/// top-level `l = v` statement (runs unconditionally); `None` without one. Modifications after
/// it only touch the callee's own value.
pub(super) fn modified_before_rebind(cx: &mut Ctx, b: &Block, l: LocalId) -> Option<bool> {
    let at = b.stmts.iter().position(|s| match &s.kind {
        S::Expr(Expr {
            kind: E::Assign { place, .. },
            ..
        }) => matches!(place.kind, E::Local(x, _) if x == l),
        _ => false,
    })?;
    let mut prefix = Block {
        stmts: b.stmts[..=at].to_vec(),
        value: None,
        span: b.span,
    };
    // Only `mutated` is read, which no function value changes: every callee counts as a param.
    Some(collect(cx, &mut prefix, 0..usize::MAX).mutated.contains(&l))
}

/// The evidence of `f`'s body, also through what `for…of` loops walk (`Ctx::loop_roots`): a loop's bindings are not bound into its source (a map's
/// cursor loop, the iterator protocol), so a change to an element (also through a closure, an
/// alias or an element of an element) counts as a change of the source's local, for
/// `FnInfo::modified_params`.
pub(super) fn collect_in(cx: &mut Ctx, d: crate::hir::DefId, f: &mut FnDef) -> Evidence {
    let params = f.captures.len()..f.params.len();
    // A body creating no closure has no local holding one: it is not walked for them.
    let closures = match cx.kept_fns.closure_free.contains(&d) {
        true => Closures::default(),
        false => closure_locals(cx, &mut f.body.block),
    };
    let (mut ev, aliases) = collect_aliased(cx, &mut f.body.block, params, closures);
    // Std's own bodies change only what they write directly: its containers never change
    // what they hold or walk (`Map.set`'s value goes into an array the map then changes, an
    // iterator steps over its source). Their edges are not even collected.
    if cx.modules[cx.fn_info(d).module].is_std {
        return ev;
    }
    let edges = super::derived::edges(cx, f);
    let mut changed: FxHashSet<LocalId> = ev.mutated.iter().copied().collect();
    changed.extend(ev.modified.iter().copied());
    changed.extend(ev.weak.iter().copied());
    let mut deep: FxHashSet<LocalId> = ev.deep.iter().copied().collect();
    // Bounded: each round adds a local.
    for _ in 0..=f.body.locals.len() {
        let mut grew = false;
        for e in &edges {
            let Some(x) = e.src else { continue };
            let through = match e.held {
                true => deep.contains(&e.bound),
                false => changed.contains(&e.bound),
            };
            if through {
                // A change to what was projected out of `x` (`q = a[0]; q.v = 1`) is a change
                // through `x`, of what it holds.
                ev.modified.insert(x);
                ev.written.insert(x);
                if ev.known.contains(&e.bound) {
                    grew |= ev.known.insert(x);
                }
                grew |= changed.insert(x);
                grew |= deep.insert(x);
            }
        }
        if !grew {
            break;
        }
        ev.modified = through_aliases(&ev.modified, &aliases, false, &mut ev.written);
        known_aliases(&mut ev, &aliases);
        changed.extend(ev.modified.iter().copied());
    }
    ev
}

/// Collect the evidence of body `b`.
pub(super) fn collect(cx: &mut Ctx, b: &mut Block, params: std::ops::Range<usize>) -> Evidence {
    let closures = closure_locals(cx, b);
    collect_aliased(cx, b, params, closures).0
}

/// [`collect`] with the body's `closure_locals`, and the aliases it found.
fn collect_aliased(
    cx: &mut Ctx,
    b: &mut Block,
    params: std::ops::Range<usize>,
    closures: Closures,
) -> (Evidence, Aliases) {
    let mut v = Collector {
        cx,
        ev: Evidence::default(),
        aliases: FxHashMap::default(),
        skip: FxHashSet::default(),
        doubted: FxHashSet::default(),
        closures,
        params,
    };
    visit::block(b, &mut v);
    let Collector {
        mut ev, aliases, ..
    } = v;
    ev.mutated = through_aliases(&ev.mutated, &aliases, false, &mut ev.written);
    ev.weak = through_aliases(&ev.weak, &aliases, true, &mut ev.written);
    if !ev.modified.is_empty() {
        ev.modified = through_aliases(&ev.modified, &aliases, false, &mut ev.written);
    }
    known_aliases(&mut ev, &aliases);
    (ev, aliases)
}

/// `set` plus the roots its borrowing bindings point into (only through bindings into their
/// root's own memory when `in_memory`). Those roots are added to `written` too.
fn through_aliases(
    set: &FxHashSet<LocalId>,
    aliases: &Aliases,
    in_memory: bool,
    written: &mut FxHashSet<LocalId>,
) -> FxHashSet<LocalId> {
    let mut out = set.clone();
    for &start in set {
        let mut l = start;
        // Bounded: alias chains follow declaration order, so they cannot cycle.
        for _ in 0..aliases.len() {
            match aliases.get(&l) {
                Some(&(root, inside)) if root != l && (inside || !in_memory) => {
                    out.insert(root);
                    written.insert(root);
                    l = root;
                }
                _ => break,
            }
        }
    }
    out
}

/// `Evidence::known` plus the roots its borrowing bindings point into.
fn known_aliases(ev: &mut Evidence, aliases: &Aliases) {
    if !ev.known.is_empty() {
        ev.known = through_aliases(&ev.known, aliases, false, &mut FxHashSet::default());
    }
}

/// Borrowing binding → (the local its matched place is rooted at, the place lies in that
/// local's own memory).
type Aliases = FxHashMap<LocalId, (LocalId, bool)>;

struct Collector<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    ev: Evidence,
    aliases: Aliases,
    /// Whole-local assignment targets (not modifications of the local's contents).
    skip: FxHashSet<*const Expr>,
    /// Places given to a call that isn't seen to write them (`Evidence::known`).
    doubted: FxHashSet<*const Expr>,
    /// Locals holding a closure literal (`closure_locals`).
    closures: Closures,
    /// The body's declared params (after a closure's captures, which are its first params): a
    /// function value in one is the caller's to check; a captured one is not.
    params: std::ops::Range<usize>,
}

impl Collector<'_, '_> {
    fn bind(&mut self, p: &Pat, scrutinee: &Expr) {
        let Some(root) = place_root(scrutinee) else {
            return;
        };
        let inside = in_root_memory(scrutinee);
        let mut bindings = vec![];
        borrowing_bindings(p, &mut bindings);
        for l in bindings {
            self.aliases.insert(l, (root, inside));
        }
    }

    /// Arguments of a call through a function value `callee` (see the module docs): one whose
    /// closure this body knows (a local only ever holding it, or a module-level `const`) changes
    /// what that closure changes, as a direct call would (#1836: `poke(this)` changes `this`);
    /// any other may change anything it is given (weakly).
    fn indirect_args(&mut self, callee: &Expr, args: &[Expr]) {
        let known = match &callee.kind {
            E::Local(l, _) => self.closures.get(l).copied(),
            E::Global(g) if self.cx.frozen_reads => global_closure(self.cx, *g),
            _ => None,
        };
        let bits = known.map(|c| closure_changes(self.cx, c));
        let writes = known.map_or(0, |c| self.cx.fn_info(c).written_params);
        let seen = known.map_or(0, |c| self.cx.fn_info(c).known_params);
        // A function value in a param is the caller's to check (the callback rule, so std's
        // `forEach` keeps reading what it walks); any other this body can't resolve to one
        // closure may change whatever it is given (#1836).
        let param = matches!(&callee.kind, E::Local(l, _) if self.params.contains(&(l.0 as usize)));
        let strong = bits.is_some() || !param;
        for (i, a) in args.iter().enumerate() {
            let known_unchanged = bits.is_some_and(|b| i >= 64 || b & (1 << i) == 0);
            if known_unchanged || self.cx.is_copy(a.ty) {
                continue;
            }
            if strong {
                // Also what a call's result holds (`g(s.m.get(k)!)` changes `s`).
                let r = super::derived::roots(self.cx, a).locals;
                self.ev.deep.extend(r.iter().copied());
                self.given(a, i, writes, &r);
                if i < 64 && seen & (1 << i) != 0 {
                    self.ev.known.extend(r.iter().copied());
                }
                self.ev.modified.extend(r);
            }
            // Weak evidence in every program, a known closure's changes aside: what reads
            // `mutable` must not depend on whether the program reads a `shared` (`mutation`).
            if bits.is_some() || !in_root_memory(a) {
                continue;
            }
            if let Some(l) = place_root(a) {
                self.given(a, i, writes, &[l]);
                self.ev.weak.insert(l);
            }
        }
    }

    /// Is argument `a` a function or closure seen to write a parameter?
    fn writes_given(&self, a: &Expr) -> bool {
        let mut f = a;
        while let E::Upcast(x) | E::Cast(x) = &f.kind {
            f = x;
        }
        let d = match &f.kind {
            E::FnRef(d, _) => Some(*d),
            _ => callback(self.cx, &self.closures, f),
        };
        d.is_some_and(|d| self.cx.fn_info(d).known_params != 0)
    }

    /// Notes the places call `e` is given and isn't seen to write, whatever their use mode says.
    fn doubt_args(&mut self, e: &Expr) {
        let (seen, args) = match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(_),
                ..
            } => return,
            E::Call { callee, args } => match super::patch::call_target(self.cx, callee, args) {
                Some(super::patch::Target::Fn(d)) => (self.cx.fn_info(d).known_params, args),
                _ => (0, args),
            },
            E::New { args, .. } => (0, args),
            _ => return,
        };
        // A function given along that is seen to write what it is called with.
        if args.iter().any(|a| self.writes_given(a)) {
            return;
        }
        for (i, a) in args.iter().enumerate() {
            if i < 64 && seen & (1 << i) != 0 {
                continue;
            }
            let mut a = a;
            loop {
                let (base, mode) = match &a.kind {
                    E::Local(_, mode) => (None, *mode),
                    E::Field { base, mode, .. }
                    | E::Index { base, mode, .. }
                    | E::UnwrapSome(base, mode)
                    | E::UnwrapVariant {
                        expr: base, mode, ..
                    } => (Some(base), *mode),
                    E::Upcast(base) | E::Downcast(base) => (Some(base), UseMode::Borrow),
                    _ => break,
                };
                if mode == UseMode::BorrowMut {
                    self.doubted.insert(a as *const Expr);
                }
                let Some(base) = base else { break };
                a = base;
            }
        }
    }

    /// The locals `roots` may change through argument `i`, `a`, of a callee that itself writes
    /// the params `writes`: [`Evidence::written`], unless the argument is the variable as it is
    /// and only a function value the callee gives it to may write it.
    fn given<'r>(
        &mut self,
        a: &Expr,
        i: usize,
        writes: u64,
        roots: impl IntoIterator<Item = &'r LocalId>,
    ) {
        if i >= 64 || writes & (1 << i) != 0 || !is_whole(a) {
            self.ev.written.extend(roots);
        }
    }
}

/// Is `a` a variable as it is, no part of it?
pub(super) fn is_whole(a: &Expr) -> bool {
    match &a.kind {
        E::Local(..) => true,
        E::Upcast(x) | E::Cast(x) => is_whole(x),
        _ => false,
    }
}

/// The closure a module-level `const` is initialized with (`const poke = (o) => …`).
pub(super) fn global_closure(cx: &Ctx, g: crate::hir::DefId) -> Option<crate::hir::DefId> {
    let crate::defs::DefInfo::Global(info) = &cx.info[g.0 as usize] else {
        return None;
    };
    if info.mutable {
        return None;
    }
    let init = match &cx.defs[g.0 as usize] {
        Some(Def::Global(gd)) => &gd.init,
        _ => info.init.as_ref()?,
    };
    let mut e = init;
    while let E::Upcast(x) | E::Cast(x) = &e.kind {
        e = x;
    }
    match e.kind {
        E::Closure(c) => Some(c),
        _ => None,
    }
}

/// Is place `e` part of its root local's own memory (no array element on the way)?
pub(super) fn in_root_memory(e: &Expr) -> bool {
    match &e.kind {
        E::Local(..) => true,
        E::Field { base, .. }
        | E::UnwrapSome(base, _)
        | E::UnwrapVariant { expr: base, .. }
        | E::Downcast(base) => in_root_memory(base),
        _ => false,
    }
}

pub(super) fn borrowing_bindings(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, UseMode::Borrow | UseMode::BorrowMut) => out.push(*l),
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().for_each(|q| borrowing_bindings(q, out))
        }
        PatKind::Array { elems, .. } => elems.iter().for_each(|q| borrowing_bindings(q, out)),
        PatKind::Adt { fields } => fields.iter().for_each(|(_, q)| borrowing_bindings(q, out)),
        PatKind::Some(q) => borrowing_bindings(q, out),
        _ => {}
    }
}

impl VisitMut for Collector<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &s.kind {
            S::ForOf {
                binding,
                iter,
                consume: false,
                ..
            } => self.bind(binding, iter),
            S::LetPat { pat, init } => self.bind(pat, init),
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if self.skip.remove(&(e as *const Expr)) {
            return;
        }
        let doubted = self.doubted.remove(&(e as *const Expr));
        self.doubt_args(e);
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let E::Local(l, _) = place.kind {
                    self.ev.reassigned.entry(l).or_insert(e.span);
                    self.skip.insert(&**place as *const Expr);
                } else {
                    // `i.v = 1` on any local (an owned one too), `st.m.get(k)!.v = 1` through
                    // what a method of `st` returned.
                    // Through a part (`o.f.x = 1`, not `o.f = 1`): a change of what `o` holds.
                    // A slot of a new container (`xs.slice()[0] = x`) is no one else's.
                    let fresh_slot = matches!(&place.kind, E::Field { base, .. } | E::Index { base, .. } if super::derived::fresh(self.cx, base));
                    let r = match fresh_slot {
                        true => vec![],
                        false => super::derived::roots(self.cx, place).locals,
                    };
                    let own_slot = matches!(&place.kind, E::Field { base, .. } | E::Index { base, .. } if matches!(base.kind, E::Local(..)));
                    if !own_slot {
                        self.ev.deep.extend(r.iter().copied());
                    }
                    self.ev.written.extend(r.iter().copied());
                    self.ev.known.extend(r.iter().copied());
                    self.ev.modified.extend(r);
                    // The place's own node is assigned, not changed in place.
                    self.skip.insert(&**place as *const Expr);
                }
            }
            E::Field {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::Index {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::UnwrapSome(_, UseMode::BorrowMut) => {
                // The object at the place changes in place (`o.tags.push(x)`): a change
                // through `o`, of what it holds.
                let r = super::derived::roots(self.cx, e).locals;
                self.ev.deep.extend(r.iter().copied());
                self.ev.written.extend(r.iter().copied());
                if !doubted {
                    self.ev.known.extend(r.iter().copied());
                }
                self.ev.modified.extend(r);
            }
            E::Local(l, UseMode::BorrowMut) => {
                if !doubted {
                    self.ev.known.insert(*l);
                }
                self.ev.mutated.insert(*l);
            }
            E::Match { scrutinee, arms } => {
                for a in arms {
                    self.bind(&a.pat, scrutinee);
                }
            }
            E::Closure(def) => {
                // A closure assigning a variable it captures by reference reassigns it (a
                // borrowed parameter then owns its value: the old one may be freed).
                let by_ref: Vec<(LocalId, LocalId)> = match &self.cx.defs[def.0 as usize] {
                    Some(Def::Fn(c)) => (c.captures.iter())
                        .filter(|c| c.mode == PassMode::BorrowMut)
                        .map(|c| (c.outer, c.inner))
                        .collect(),
                    _ => vec![],
                };
                for (outer, inner) in by_ref {
                    if closure_reassigns(self.cx, *def, inner, 0) {
                        self.ev.reassigned.entry(outer).or_insert(e.span);
                    }
                }
                if let Some(Def::Fn(c)) = &self.cx.defs[def.0 as usize] {
                    let info = self.cx.fn_info(*def);
                    let (changes, writes) = (info.modified_captures, info.written_captures);
                    let known = info.known_captures;
                    for (i, cap) in c.captures.iter().enumerate() {
                        let written = c.body.locals[cap.inner.0 as usize].mutable;
                        // What the closure changes of a captured object, as a call would
                        // (`() => { hook(this); }` changes `this`, #1836).
                        let changed = i < 64 && changes & (1 << i) != 0;
                        if i >= 64 || writes & (1 << i) != 0 {
                            self.ev.written.insert(cap.outer);
                        }
                        if i < 64 && known & (1 << i) != 0 {
                            self.ev.known.insert(cap.outer);
                        }
                        match cap.mode {
                            PassMode::BorrowMut => {
                                self.ev.mutated.insert(cap.outer);
                            }
                            PassMode::Borrow => {
                                if changed {
                                    self.ev.deep.insert(cap.outer);
                                    self.ev.modified.insert(cap.outer);
                                }
                                if written {
                                    self.ev.weak.insert(cap.outer);
                                }
                            }
                            // A closure sharing an object it changes changes the outer
                            // variable's object too (`FnInfo::modified_params`).
                            PassMode::Owned if written || changed => {
                                self.ev.modified.insert(cap.outer);
                            }
                            _ => {}
                        }
                    }
                }
            }
            E::Call {
                callee: Callee::Indirect(callee),
                args,
            } => self.indirect_args(callee, args),
            // What the callee changes of its arguments (`FnInfo::modified_params`). Virtual
            // calls don't reach a value read out of one (no class with subclasses is).
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => {
                let bits = self.cx.fn_info(*d).modified_params;
                let writes = self.cx.fn_info(*d).written_params;
                let seen = self.cx.fn_info(*d).known_params;
                let std = self.cx.modules[self.cx.fn_info(*d).module].is_std;
                // A callback changing what it is given (`xs.forEach((x) => { x.v = 1; })`)
                // changes what the call's other arguments hold (`[x].forEach(…)` changes `x`).
                if changing_callback(self.cx, &self.closures, *d, args) {
                    let seen = writing_callback(self.cx, &self.closures, *d, args);
                    for a in
                        (args.iter()).filter(|a| callback(self.cx, &self.closures, a).is_none())
                    {
                        let mut r = super::derived::roots(self.cx, a).locals;
                        r.extend(super::derived::elem_roots(self.cx, a).locals);
                        self.ev.deep.extend(r.iter().copied());
                        self.ev.written.extend(r.iter().copied());
                        if seen {
                            self.ev.known.extend(r.iter().copied());
                        }
                        self.ev.modified.extend(r);
                    }
                }
                for (i, a) in args.iter().enumerate().take(64) {
                    if bits & (1 << i) != 0 && !self.cx.is_copy(a.ty) {
                        // Also what a call's result holds (`bump(s.m.get(k)!)` changes `s`).
                        let r = super::derived::roots(self.cx, a).locals;
                        if !std {
                            self.ev.deep.extend(r.iter().copied());
                        }
                        self.given(a, i, writes, &r);
                        if seen & (1 << i) != 0 {
                            self.ev.known.extend(r.iter().copied());
                        }
                        self.ev.modified.extend(r);
                    }
                    // Std's containers change their own slots, never what they hold.
                    if let (E::Local(l, UseMode::BorrowMut), false) = (&a.kind, std) {
                        self.ev.deep.insert(*l);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The locals of a body that only ever hold one closure literal (`const g = (x) => …`).
pub(super) type Closures = FxHashMap<LocalId, crate::hir::DefId>;

/// The `Closures` of body `b` (none in a program that reads no `shared`: only its rules ask).
/// A local assigned anywhere, also by a closure capturing it, holds other values too.
pub(super) fn closure_locals(cx: &Ctx, b: &mut Block) -> Closures {
    if !cx.frozen_reads {
        return Closures::default();
    }
    struct V<'a, 'm> {
        cx: &'a Ctx<'m>,
        found: Closures,
        assigned: FxHashSet<LocalId>,
        /// A nested closure being inferred (its def taken out): what it assigns is unknown.
        unknown: bool,
    }
    impl VisitMut for V<'_, '_> {
        fn stmt(&mut self, s: &mut Stmt) {
            if let S::Let {
                local,
                init: Some(init),
            } = &s.kind
            {
                let mut e = init;
                while let E::Upcast(x) | E::Cast(x) = &e.kind {
                    e = x;
                }
                if let E::Closure(c) = e.kind {
                    self.found.insert(*local, c);
                }
            }
        }
        fn expr(&mut self, e: &mut Expr) {
            match &e.kind {
                E::Assign { place, .. } => {
                    if let E::Local(l, _) = place.kind {
                        self.assigned.insert(l);
                    }
                }
                E::Closure(d) => {
                    // Any capture but a copy may become one by reference or in a shared cell
                    // (capture modes are inferred with this): the closure may assign it.
                    match &self.cx.defs[d.0 as usize] {
                        Some(Def::Fn(c)) => {
                            let assigns =
                                c.captures.iter().filter(|cap| cap.mode != PassMode::Copy);
                            self.assigned.extend(assigns.map(|cap| cap.outer));
                        }
                        _ => self.unknown = true,
                    }
                }
                _ => {}
            }
        }
    }
    let mut v = V {
        cx,
        found: FxHashMap::default(),
        assigned: FxHashSet::default(),
        unknown: false,
    };
    visit::block(b, &mut v);
    let V {
        mut found,
        assigned,
        unknown,
        ..
    } = v;
    found.retain(|l, _| !unknown && !assigned.contains(l));
    found
}

/// What closure `c` may change of its params (bit `k`: param `k`): what its body changes
/// (`FnInfo::modified_params`), and what it gives a function value to (weak evidence, which
/// sets `LocalDef::mutable`).
fn closure_changes(cx: &Ctx, c: crate::hir::DefId) -> u64 {
    let mut bits = cx.fn_info(c).modified_params;
    if let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] {
        let params = f.params.iter().skip(f.captures.len()).take(64);
        for (k, p) in params.enumerate() {
            if f.body.locals[p.local.0 as usize].mutable {
                bits |= 1 << k;
            }
        }
    }
    bits
}

/// The closure argument `a` is (a literal, or a variable holding one).
pub(super) fn callback(cx: &Ctx, closures: &Closures, a: &Expr) -> Option<crate::hir::DefId> {
    callback_of(cx, closures, a).map(|(c, _)| c)
}

/// What a closure argument `a` may change of what it is given (`callback`): a literal what its
/// body changes, as a direct call would, a variable also what it gives a function value.
fn callback_changes(cx: &Ctx, closures: &Closures, a: &Expr) -> Option<u64> {
    callback_of(cx, closures, a).map(|(c, literal)| match literal {
        true => cx.fn_info(c).modified_params,
        false => closure_changes(cx, c),
    })
}

/// `callback`, and whether `a` is the closure literal itself.
fn callback_of(cx: &Ctx, closures: &Closures, a: &Expr) -> Option<(crate::hir::DefId, bool)> {
    let mut a = a;
    while let E::Upcast(x) | E::Cast(x) = &a.kind {
        a = x;
    }
    match (&a.kind, cx.ty.kind(a.ty)) {
        (E::Closure(c), _) => Some((*c, true)),
        (_, crate::hir::TyKind::Closure(c)) => Some((*c, false)),
        (E::Local(l, _), _) => closures.get(l).map(|&c| (c, false)),
        // An adapter to the parameters a std callback takes (`{ let f = g; (x, i) => f(x) }`):
        // the closure it calls, whose parameters come first in the same order.
        (E::Block(b), _) => callback_of(cx, closures, super::fn_values::converted(cx, b)?),
        _ => None,
    }
}

/// Does a closure argument of the call of `d` change what it is given: for std's `reduce`,
/// the element, not the accumulator?
pub(super) fn changing_callback(
    cx: &Ctx,
    closures: &Closures,
    d: crate::hir::DefId,
    args: &[Expr],
) -> bool {
    changed_by_callback(cx, d, args, |a| callback_changes(cx, closures, a))
}

/// [`changing_callback`], for what a closure argument is seen to write (`FnInfo::known_params`).
fn writing_callback(cx: &Ctx, closures: &Closures, d: crate::hir::DefId, args: &[Expr]) -> bool {
    changed_by_callback(cx, d, args, |a| {
        callback(cx, closures, a).map(|c| cx.fn_info(c).known_params)
    })
}

/// Do the bits `changes` has for an argument of the call of `d` name a value the callee calls it
/// with, which isn't its own?
fn changed_by_callback(
    cx: &Ctx,
    d: crate::hir::DefId,
    args: &[Expr],
    changes: impl Fn(&Expr) -> Option<u64>,
) -> bool {
    let name = &cx.fn_info(d).name;
    let elem = match name.starts_with(velt_common::std_modules::CANONICAL_PREFIX)
        && [".reduce", ".reduceRight"]
            .iter()
            .any(|m| name.ends_with(m))
    {
        true => 1 << 1,
        false => u64::MAX,
    };
    // A function value the callee calls only with values it makes changes none of the others.
    let own = cx.fn_info(d).lent_fn_params;
    (args.iter().enumerate())
        .filter(|(i, _)| *i >= 64 || own & (1 << i) == 0)
        .filter_map(|(_, a)| changes(a))
        .any(|bits| bits & elem != 0)
}

/// Does closure `def` (or one nested in it, through captures by reference) assign its local
/// `l` as a whole?
pub(super) fn closure_reassigns(
    cx: &mut Ctx,
    def: crate::hir::DefId,
    l: LocalId,
    depth: u32,
) -> bool {
    if depth > 16 {
        return true;
    }
    let Some(Some(Def::Fn(f))) = cx.defs.get(def.0 as usize) else {
        return false;
    };
    let mut found = false;
    let mut nested = vec![];
    visit::exprs(&f.body.block, &mut |e: &Expr| match &e.kind {
        E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
            found |= matches!(place.kind, E::Local(x, _) if x == l);
        }
        E::Closure(d) => nested.push(*d),
        _ => {}
    });
    found
        || nested.into_iter().any(|d| {
            let inner: Vec<LocalId> = match &cx.defs[d.0 as usize] {
                Some(Def::Fn(c)) => (c.captures.iter())
                    .filter(|c| c.outer == l && c.mode == PassMode::BorrowMut)
                    .map(|c| c.inner)
                    .collect(),
                _ => vec![],
            };
            inner
                .into_iter()
                .any(|i| closure_reassigns(cx, d, i, depth + 1))
        })
}
