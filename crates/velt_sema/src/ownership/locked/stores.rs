//! Stores across the lock boundary in a `with` callback (super module docs). A store into a
//! place rooted at a local that reaches one region (`super::regions`), of a value that may
//! reach the other, is wrapped in `Intrinsic::Transfer`: an assignment, or an argument a call
//! may store into another argument or into the function value it calls (`super::summary`:
//! `out.push(v.inner)`, `stash(out, v.inner)`). A borrowed argument is passed as a
//! transferred copy there; one the callee also modifies cannot be, and that call is an error
//! (`v.addTo(out)` where `addTo` changes `this` and pushes a part of it into `out`). A store
//! into a fresh local only grows what the local reaches, and one into a place whose type
//! cannot hold a shared value (`out: i64[]`) crosses nothing.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::handles::is_handle;
use super::links::{link_of, Link};
use super::read_parts::read_part;
use super::regions::{crosses, holds_shared, Regions, IN, OUT};
use super::stored_parts::stored_parts;
use super::summary::{call_flows, outer_mode, Summaries};
use crate::body::places::{is_place, place_root};
use crate::ctx::Ctx;
use crate::fresh_returns::fresh_value;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Pat, Stmt, StmtKind as S,
    TyKind, UseMode,
};
use crate::visit::{self, VisitMut};

mod into;
pub(super) use into::grow;

/// One pass over body `f` (of `def`): grow the regions (`rewrite: false`, repeated to a
/// fixpoint), or insert the transfers (`rewrite: true`, once, with the final regions).
/// Returns the calls that would share a part of one side with the other and cannot be fixed,
/// the captured variables stored into the value, and the closures stored into the value
/// (`rewrite` only).
pub(super) fn visit(
    cx: &mut Ctx,
    r: &mut Regions,
    s: &Summaries,
    def: DefId,
    f: &mut FnDef,
    rewrite: bool,
) -> Visited {
    let mut w = Stores {
        cx,
        r,
        s,
        def,
        rewrite,
        unfixable: vec![],
        inward: vec![],
        stored_fns: vec![],
        carried: FxHashMap::default(),
    };
    visit::block(&mut f.body.block, &mut w);
    (w.unfixable, w.inward, w.stored_fns)
}

/// What [`visit`] found.
pub(super) type Visited = (
    Vec<Unfixable>,
    Vec<(LocalId, Span, bool)>,
    Vec<(DefId, Span)>,
);

/// A store across the lock that cannot be made a copy.
pub(super) struct Unfixable {
    pub(super) span: Span,
    pub(super) kind: Cross,
}

/// Why a store across the lock cannot be made a copy.
pub(super) enum Cross {
    /// The call also changes the argument (`inward`: an outside object stored into the
    /// value; else a part of the value stored outside).
    Changed { inward: bool },
    /// A function value whose body is not visible is given both sides.
    Opaque,
    /// The part owns a resource without `clone()`.
    Resource,
    /// An outside object of this type owning a resource without `clone()`, stored into the
    /// value from a field or an element (it stays there too).
    ResourceInPlace(crate::hir::TyId),
    /// A part of the value an `RwLock`'s `read` callback reads, stored outside the callback
    /// (`returned`: returned by the callback): JavaScript would share it.
    ReadPart { returned: bool },
    /// A closure made in a `read` callback changes a variable of the callback bound to a call's
    /// result.
    CallAlias,
    /// A `read` returns an object it also stored into the caller's containers.
    ReturnStored,
    /// A change through an element of an object the callback made that holds the caller's
    /// objects (`h.rows[0].push(5)`).
    CaughtPart,
    /// What may be the caller's object goes into an object the callback made after that object
    /// went into the caller's containers.
    AfterStored,
}

struct Stores<'a, 'r, 's, 'm> {
    cx: &'a mut Ctx<'m>,
    r: &'r mut Regions,
    s: &'s Summaries,
    def: DefId,
    rewrite: bool,
    unfixable: Vec<Unfixable>,
    /// Captured variables (in the function making the callback) stored into the value, with
    /// where, and whether as themselves (a resource without `clone()`) rather than as copies.
    inward: Vec<(LocalId, Span, bool)>,
    /// Closures (literals) stored into the value, with where: what they capture is used by
    /// other threads too (a weak collection cannot be, `crate::weak_threads`).
    stored_fns: Vec<(DefId, Span)>,
    /// Captured resources without `clone()` (their variables in the function making the
    /// callback) that went into an object a local of the callback's bodies holds (`p.a = r`,
    /// `const p = new P(r)`): storing that object into the value stores them as themselves.
    carried: FxHashMap<(DefId, LocalId), Vec<LocalId>>,
}

impl Stores<'_, '_, '_, '_> {
    fn mentions(&mut self, e: &Expr) -> u8 {
        self.r.mentions(self.cx, self.def, e)
    }

    /// What a store into `place` reaches: its root local's regions, or (a place in a call's
    /// result) what the place expression mentions.
    fn dest(&mut self, place: &Expr) -> (Option<LocalId>, u8) {
        match place_root(place) {
            Some(root) => (Some(root), self.r.get(self.def, root)),
            None => (None, self.mentions(place)),
        }
    }

    /// `place = value`.
    fn assign(&mut self, place: &Expr, value: &mut Expr) {
        let b = self.mentions(value);
        let (root, dest) = self.dest(place);
        self.r.enter(self.def, value.span, (dest, b));
        let rebind = matches!(place.kind, E::Local(..))
            && root.is_some_and(|l| !self.r.is_home(self.def, l));
        if let (true, Some(root)) = (self.rewrite, root) {
            self.carry(root, value);
        }
        if self.rewrite && !rebind {
            self.note_stored_fn(value, dest);
            self.note_made(value, dest, false);
            self.note_order(root, value, (dest, b), true);
        }
        if rebind || dest == 0 || !crosses(dest, b) {
            if let (false, Some(root)) = (self.rewrite, root) {
                self.r.add(self.def, root, b);
            }
            if !self.rewrite {
                match (&place.kind, rebind) {
                    (E::Local(l, _), true) => {
                        let to = self.sources(value);
                        self.r.relate(self.def, *l, link_of(value), self.def, &to);
                    }
                    // Into the object the place is a field or an element of.
                    (E::Field { base, .. } | E::Index { base, .. }, _) => {
                        let base = (**base).clone();
                        let value = value.clone();
                        self.stored(&base, true, &value, b);
                    }
                    _ => {}
                }
            }
        } else if self.rewrite {
            let span = value.span;
            if read_part(self.cx, self.r, self.def, value, (dest, b)) {
                let kind = Cross::ReadPart { returned: false };
                self.unfixable.push(Unfixable { span, kind });
                return;
            }
            if let Err(kind) = self.transfer_owned(value, dest) {
                self.unfixable.push(Unfixable { span, kind });
            }
        }
    }

    /// A call: the arguments it may store into other arguments, or into the function value
    /// it calls (`super::summary::call_flows`).
    fn call(&mut self, span: Span, callee: &Callee, args: &mut [Expr]) {
        let bits: Vec<u8> = args.iter().map(|a| self.mentions(a)).collect();
        let fn_bits = match callee {
            Callee::Indirect(c) => self.mentions(c),
            _ => 0,
        };
        if !self.rewrite {
            // A closure passed to a call is given what the other arguments reach.
            for (i, a) in args.iter().enumerate() {
                if let E::Closure(n) = a.kind {
                    let others = bits.iter().enumerate().filter(|(j, _)| *j != i);
                    let b = others.fold(0, |b, (_, x)| b | x);
                    let params = self.r.params.get(&n).cloned().unwrap_or_default();
                    let mut to = vec![];
                    for (j, x) in args.iter().enumerate() {
                        if j != i && !matches!(x.kind, E::Closure(_)) {
                            to.extend(self.sources(x));
                        }
                    }
                    for p in params {
                        self.r.add(n, p, b);
                        self.r.relate(n, p, Link::Part, self.def, &to);
                    }
                }
            }
        }
        let mut done = FxHashSet::default();
        let flows = match callee {
            // A resolved function value: its closures' bodies are checked; its named functions
            // store what their summaries say.
            Callee::Indirect(c) if self.r.resolved.contains(&c.span) => {
                let named = self.r.named.get(&c.span).cloned().unwrap_or_default();
                let mut flows = vec![];
                for g in named {
                    flows.extend(call_flows(self.s, &Callee::Def(g, vec![]), span, args));
                }
                flows
            }
            _ => call_flows(self.s, callee, span, args),
        };
        // A method of the caller's own object (`all.concat(s.items)`) runs in a `read` callback
        // by the counts outside read mode, keeping what it is given as the caller keeps its
        // objects (velt_vir call.rs `changes_captured`): what may be the value's goes in as a
        // copy, whether or not the method stores it.
        let mut flows = flows;
        // The flows that store (the others give the method a copy it only reads).
        let stores = flows.len();
        // A constructor's `this` is the object its `new` makes, not one of the caller's.
        let made = (self.s.dispatch.ctor(span))
            .is_some_and(|c| matches!(callee, Callee::Def(g, _) if *g == c.0));
        if let (Callee::Def(g, _), Some(recv), false) = (callee, args.first(), made) {
            let method = matches!(
                &self.cx.defs[g.0 as usize],
                Some(Def::Fn(gf)) if gf.self_ty.is_some()
            );
            if method && bits[0] & IN == 0 && self.mentions(recv) & OUT != 0 {
                flows.extend((1..args.len()).map(|a| (a, Some(0))));
            }
        }
        for (k, (a, b)) in flows.into_iter().enumerate() {
            let fn_value = match (b, callee) {
                (None, Callee::Indirect(c)) => Some(c.span),
                (Some(b), _) if is_fn_value(self.cx, &args[b]) => Some(args[b].span),
                _ => None,
            };
            if let Some(at) = fn_value {
                // A function value is never given a copy (it may change what it is given): a
                // closure resolved among the bodies is checked itself, any other one may not be
                // given both sides.
                let dest = b.map_or(fn_bits, |b| self.mentions(&args[b]));
                let cross = crosses(dest, bits[a]) && !self.r.resolved.contains(&at);
                self.r.enter(self.def, span, (dest, bits[a]));
                if !self.rewrite && !cross {
                    self.kept_by(b.map(|b| &args[b]), callee, (&args[a], bits[a]));
                }
                if cross && self.rewrite && done.insert(a) {
                    let kind = Cross::Opaque;
                    self.unfixable.push(Unfixable { span, kind });
                }
                continue;
            }
            let (root, dest) = match b {
                // Its body is checked where it is (`super::regions`).
                Some(b) if matches!(args[b].kind, E::Closure(_)) => continue,
                Some(b) if !holds_shared(self.cx, args[b].ty) => continue,
                Some(b) => self.dest(&args[b]),
                None => continue,
            };
            self.r.enter(self.def, span, (dest, bits[a]));
            if let (false, Some(b), false) = (self.rewrite, b, crosses(dest, bits[a])) {
                // A builtin or std's method keeps what it is given in the object itself.
                let own = match callee {
                    Callee::Def(g, _) => self.cx.scopes[self.cx.fn_info(*g).module].is_std,
                    Callee::Intrinsic(_) => true,
                    _ => false,
                };
                let (place, value) = (args[b].clone(), args[a].clone());
                self.stored(&place, own, &value, bits[a]);
            }
            if dest == 0 {
                if let (false, Some(root)) = (self.rewrite, root) {
                    self.r.add(self.def, root, bits[a]);
                }
                continue;
            }
            if self.rewrite {
                self.note_stored_fn(&args[a], dest);
                if k < stores {
                    // A function of the program's may store a part of the argument only.
                    let whole = match callee {
                        Callee::Def(g, _) => self.cx.scopes[self.cx.fn_info(*g).module].is_std,
                        Callee::Intrinsic(_) => true,
                        _ => false,
                    };
                    self.note_made(&args[a], dest, !whole);
                    self.note_order(root, &args[a], (dest, bits[a]), whole);
                }
                if k < stores && b == Some(0) && self.changes_call_alias(&args[0]) {
                    if done.insert(a) {
                        let kind = Cross::CallAlias;
                        self.unfixable.push(Unfixable { span, kind });
                    }
                    continue;
                }
            }
            if !crosses(dest, bits[a]) || !self.rewrite || !done.insert(a) {
                continue;
            }
            if k < stores && read_part(self.cx, self.r, self.def, &args[a], (dest, bits[a])) {
                let kind = Cross::ReadPart { returned: false };
                let span = args[a].span;
                self.unfixable.push(Unfixable { span, kind });
                continue;
            }
            if let Err(kind) = self.transfer_arg(&mut args[a], dest) {
                self.unfixable.push(Unfixable { span, kind });
            }
        }
    }

    /// For a `read` callback, where variables of its bodies go into the caller's containers, and
    /// where what may be the caller's objects go into variables of its bodies
    /// (`super::stored_then_given`).
    fn note_order(
        &mut self,
        root: Option<LocalId>,
        value: &Expr,
        (dest, bits): (u8, u8),
        whole: bool,
    ) {
        if self.r.read.is_none() {
            return;
        }
        let x = unshared(value);
        if let (true, E::Local(l, _)) = (whole && dest & OUT != 0, &x.kind) {
            let l = *l;
            if !self.r.is_home(self.def, l) {
                for (d, l) in self.r.same_object(self.def, l) {
                    self.r.outed.push((d, l, value.span));
                }
            }
        }
        let Some(root) = root.filter(|&r| !self.r.is_home(self.def, r)) else {
            return;
        };
        let counted = self.cx.is_shared_value(value.ty) && !self.cx.is_string_value(value.ty);
        if bits & OUT != 0 && counted && !is_copy(self.cx, x) {
            for (d, l) in self.r.same_object(self.def, root) {
                self.r.inbound.push((d, l, value.span));
            }
        }
    }

    /// Does a change through `recv` (a call changing it) reach an element of an object the
    /// `read` callback made that may hold the caller's objects (`h.rows[0].push(5)`)? At run
    /// time the callback cannot tell such an element from the value's own.
    fn writes_caller_part(&mut self, recv: &Expr) -> bool {
        if self.r.read.is_none() || outer_mode(recv) != Some(UseMode::BorrowMut) {
            return false;
        }
        let mut x = recv;
        let mut indexed = false;
        loop {
            match &x.kind {
                E::Index { base, .. } => {
                    indexed = true;
                    x = base;
                }
                E::Field { base, .. } | E::UnwrapSome(base, _) => x = base,
                _ => break,
            }
        }
        let E::Local(l, _) = x.kind else {
            return false;
        };
        indexed && self.r.made_locals.contains(&(self.def, l)) && self.r.get(self.def, l) & OUT != 0
    }

    /// Does a closure made in a `read` callback change, through `recv`, a variable of the
    /// callback bound to a call's result (`const g = first(mine)`)? It may name the caller's
    /// object or the callback's own, which a closure cannot tell apart.
    fn changes_call_alias(&mut self, recv: &Expr) -> bool {
        if self.r.read.is_none() || self.def == self.r.callback {
            return false;
        }
        let Some(root) = place_root(recv) else {
            return false;
        };
        let k = self.r.key((self.def, root));
        k.0 == self.r.callback
            && self.r.call_locals.contains(&k)
            && outer_mode(recv) == Some(UseMode::BorrowMut)
    }

    /// A closure a `read` callback made, given to the caller's containers while the callback
    /// still holds it (not moved): the store gets a copy of what it captures
    /// (`super::made_copied`). So does an object it made (not an array) given to a function or
    /// method of the program's (`user_call`) that moves its parts into the caller's containers
    /// (velt_vir call.rs). An object it made stored there stays itself (velt_vir
    /// glue/transfer.rs `keep_made_unshared`).
    fn note_made(&mut self, value: &Expr, dest: u8, user_call: bool) {
        if self.r.read.is_none() || dest & OUT == 0 {
            return;
        }
        let mut x = unshared(value);
        while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
            x = unshared(inner);
        }
        // A closure, written there, in a variable or in an object made there: what it reaches
        // is checked once the bodies are back (`super::wrapped::wrapped_changers`).
        let mut closures = vec![];
        stored_closures(x, &mut closures);
        for n in closures {
            self.r.stored_literals.push((self.def, n, value.span));
        }
        if let E::Local(l, _) = x.kind {
            if let Some(&n) = self.r.made_fns.get(&(self.def, l)) {
                self.r.stored_literals.push((self.def, n, value.span));
            }
        }
        if matches!(x.kind, E::Closure(_)) {
            return;
        }
        let Some(l) = place_root(x).filter(|_| is_place(x)) else {
            return;
        };
        let closure = matches!(
            self.cx.ty.kind(value.ty),
            TyKind::Closure(_) | TyKind::FnPtr { .. }
        );
        // A type the value can hold is kept as the same object (velt_vir caller_stores.rs).
        let object = user_call
            && !matches!(self.cx.ty.kind(x.ty), TyKind::Array(_))
            && !self.r.lock_tys.contains(&x.ty)
            && holds_shared(self.cx, x.ty);
        if !(closure || object)
            || outer_mode(x) == Some(UseMode::Move)
            || !self.r.made_locals.contains(&(self.def, l))
            || self.r.is_home(self.def, l)
        {
            return;
        }
        self.r.made_stored.push((self.def, l, value.span));
    }

    /// A closure literal stored into the value (`v.f = () => r.deref()`).
    fn note_stored_fn(&mut self, value: &Expr, dest: u8) {
        if dest & IN == 0 {
            return;
        }
        let mut x = unshared(value);
        while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
            x = unshared(inner);
        }
        if let E::Closure(n) = x.kind {
            self.stored_fns.push((n, value.span));
        }
    }

    /// Wrap an owned value in `Transfer`.
    fn transfer_owned(&mut self, e: &mut Expr, dest: u8) -> Result<(), Cross> {
        let borrowed = is_place(e) && outer_mode(e) != Some(UseMode::Move);
        if self.transferable(e, dest)? && !borrowed {
            self.note_inward(e, dest, false);
            wrap(e, Intrinsic::Transfer);
        }
        Ok(())
    }

    /// An outside variable the callback captured, stored into the value as a copy (or, `itself`,
    /// as the same object): a later use of the variable would not see the value's copy, or
    /// would share it with other threads (reported by `super::later`).
    fn note_inward(&mut self, e: &Expr, dest: u8, itself: bool) {
        if dest & IN == 0 {
            return;
        }
        // An explicit `.clone()` is a fresh object: nothing to report. A variable stored into
        // an optional or wider place (`v.r = r`, `r: R` into `R | null`) is still the variable.
        let mut x = unshared(e);
        while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
            x = unshared(inner);
        }
        // A struct of plain fields (a handle) behaves the same as its copy here, and so does
        // one that also holds `shared` values: its copy reaches the same shared objects.
        // A record with named members is a brand of its record.
        let ty = self.cx.brand_base(x.ty).unwrap_or(x.ty);
        let identity = self.cx.class_of(ty).is_some()
            || matches!(self.cx.ty.kind(ty), TyKind::Array(_))
            || (holds_shared(self.cx, ty) && !is_handle(self.cx, self.s, ty, 0));
        let outer = place_root(x).and_then(|l| self.r.captured_var(self.def, l));
        if let (Some(outer), true) = (outer, identity) {
            self.inward.push((outer, e.span, itself));
        }
    }

    /// A call argument crossing the boundary: an owned one is transferred, a borrowed place
    /// is passed as a transferred copy. A mutably borrowed one cannot be (the callee changes
    /// it).
    fn transfer_arg(&mut self, e: &mut Expr, dest: u8) -> Result<(), Cross> {
        if !self.transferable(e, dest)? {
            return Ok(());
        }
        if outer_mode(e) != Some(UseMode::BorrowMut) {
            self.note_inward(e, dest, false);
        }
        match outer_mode(e) {
            Some(UseMode::Borrow) if is_place(e) => {
                wrap(e, Intrinsic::Share);
                wrap(e, Intrinsic::Transfer);
            }
            Some(UseMode::BorrowMut) if is_place(e) => {
                return Err(Cross::Changed {
                    inward: dest & IN != 0,
                })
            }
            Some(UseMode::Copy) if is_place(e) => {}
            _ => wrap(e, Intrinsic::Transfer),
        }
        Ok(())
    }

    /// Values that may reach a counted object (strings keep atomic counts; a promise is never
    /// shared, and making one there is an error, `super::promises`). A resource without
    /// `clone()` cannot be copied: stored out of the value that is an error, and stored into
    /// it, it stays shared (a callback cannot move a variable it captured; the design notes'
    /// known gaps). So it must not stay usable outside: a later use of the variable is an
    /// error (`super::later`), and so is a store from a field or an element, which stays
    /// where it is (#458).
    fn transferable(&mut self, e: &Expr, dest: u8) -> Result<bool, Cross> {
        if !self.cx.is_shared_value(e.ty) || self.cx.is_string_value(e.ty) {
            return Ok(false);
        }
        if !self.cx.owns_uncopyable(e.ty) {
            return Ok(true);
        }
        if dest & IN == 0 {
            return Err(Cross::Resource);
        }
        // What the stored value holds as itself: the value, or what a value built here from
        // its parts stores (`new Wrap(r)`, `[r]`, `{ r }`, `r` into a wider union).
        let mut parts = vec![];
        stored_parts(self.cx, e, e.ty, &mut parts);
        for (p, at) in parts {
            if !self.cx.owns_uncopyable(p.ty) && !self.cx.owns_uncopyable(at) {
                continue;
            }
            let x = unshared(p);
            // A narrowed variable (`r` of `R | null` after `r != null`) is the variable itself.
            let mut root = x;
            while let E::UnwrapSome(inner, _) | E::Downcast(inner) = &root.kind {
                root = inner;
            }
            if is_place(x) && !matches!(root.kind, E::Local(..)) {
                return Err(Cross::ResourceInPlace(p.ty));
            }
            self.note_inward(p, dest, true);
            // An object of the callback's that a captured resource went into.
            if let (true, E::Local(l, _)) = (dest & IN != 0, &root.kind) {
                let carried = self.carried.get(&(self.def, *l)).cloned();
                for outer in carried.unwrap_or_default() {
                    self.inward.push((outer, e.span, true));
                }
            }
        }
        Ok(false)
    }

    /// `root` (a local of the callback's bodies, not a captured one) is given `value`: the
    /// captured resources without `clone()` it holds as themselves go with it ([`Self::carried`]).
    fn carry(&mut self, root: LocalId, value: &Expr) {
        if self.r.captured_var(self.def, root).is_some() || self.r.is_home(self.def, root) {
            return;
        }
        let mut parts = vec![];
        stored_parts(self.cx, value, value.ty, &mut parts);
        let mut outers = vec![];
        for (p, at) in parts {
            if !self.cx.owns_uncopyable(p.ty) && !self.cx.owns_uncopyable(at) {
                continue;
            }
            let mut x = unshared(p);
            while let E::UnwrapSome(inner, _) | E::Downcast(inner) = &x.kind {
                x = inner;
            }
            let E::Local(l, _) = x.kind else {
                continue;
            };
            match self.r.captured_var(self.def, l) {
                Some(outer) => outers.push(outer),
                None => outers.extend(
                    self.carried
                        .get(&(self.def, l))
                        .cloned()
                        .unwrap_or_default(),
                ),
            }
        }
        if !outers.is_empty() {
            self.carried
                .entry((self.def, root))
                .or_default()
                .extend(outers);
        }
    }
}

/// Is `x` an explicit copy (`x.clone()`, `structuredClone(x)`)?
pub(super) fn is_copy(cx: &Ctx, x: &Expr) -> bool {
    match &x.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Clone),
            ..
        } => true,
        E::Call {
            callee: Callee::Def(g, _),
            ..
        } => Some(*g) == cx.prelude_fn("structuredClone"),
        _ => false,
    }
}

/// Is `x` the result of a function or method call (not a share, copy or transfer)?
fn is_call_result(x: &Expr) -> bool {
    match &x.kind {
        E::Call {
            callee: Callee::Intrinsic(i),
            ..
        } => !matches!(i, Intrinsic::Share | Intrinsic::Clone | Intrinsic::Transfer),
        E::Call { .. } => true,
        _ => false,
    }
}

/// Is the object type `d` the standard library's?
pub(super) fn std_def(cx: &Ctx, d: DefId) -> bool {
    let module = match cx.info.get(d.0 as usize) {
        Some(crate::defs::DefInfo::Adt(a)) => a.module,
        _ => return false,
    };
    cx.modules.get(module).is_some_and(|m| m.is_std)
}

/// `e` without the shares around it.
pub(super) fn unshared(mut e: &Expr) -> &Expr {
    while let E::Call {
        callee: Callee::Intrinsic(Intrinsic::Share),
        args,
    } = &e.kind
    {
        match args.as_slice() {
            [a] => e = a,
            _ => break,
        }
    }
    e
}

/// Is `e` a function value (not a closure literal, whose body is checked where it is)?
fn is_fn_value(cx: &Ctx, e: &Expr) -> bool {
    matches!(cx.ty.kind(e.ty), TyKind::FnPtr { .. } | TyKind::Closure(_))
        && !matches!(e.kind, E::Closure(_))
}

impl VisitMut for Stores<'_, '_, '_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        if self.rewrite {
            if let S::Let {
                local,
                init: Some(init),
            } = &s.kind
            {
                let (local, init) = (*local, init.clone());
                self.carry(local, &init);
            }
            return;
        }
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } => {
                let x = unshared(init);
                if matches!(x.kind, E::New { .. } | E::AdtLit { .. } | E::Closure(_)) {
                    self.r.made_locals.insert((self.def, *local));
                }
                if let E::Closure(d) = x.kind {
                    self.r.made_fns.insert((self.def, *local), d);
                }
                if let (true, Some(root)) = (is_place(x), place_root(x)) {
                    self.r.link(self.def, *local, root);
                }
                if is_call_result(x) {
                    self.r.call_locals.insert((self.def, *local));
                }
                let link = match link_of(x) {
                    Link::Part if !is_place(x) && fresh_value(self.cx, x) => Link::Holds,
                    link => link,
                };
                let to = self.sources(x);
                self.r.relate(self.def, *local, link, self.def, &to);
                let b = self.mentions(init);
                self.r.add(self.def, *local, b);
            }
            S::LetPat { pat, init } => {
                let b = self.mentions(init);
                self.bind(pat, b, init);
            }
            S::ForOf { binding, iter, .. } => {
                let b = self.mentions(iter);
                self.bind(binding, b, iter);
            }
            S::Try {
                body,
                catch: Some((Some(l), _)),
                ..
            } if self.r.read.is_some() => {
                self.r.caught(self.cx, self.def, *l, body);
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        let span = e.span;
        match &mut e.kind {
            E::Assign { place, value } => {
                let place = (**place).clone();
                self.assign(&place, value);
            }
            // The transfers inserted here are not stores.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Transfer | Intrinsic::Share),
                ..
            } => {}
            E::Call { callee, args } => {
                let callee = callee.clone();
                if self.rewrite && args.first().is_some_and(|a| self.writes_caller_part(a)) {
                    let kind = Cross::CaughtPart;
                    self.unfixable.push(Unfixable { span: e.span, kind });
                }
                self.call(span, &callee, args);
            }
            // A `new` is the call by name of its constructor (`Dispatch::as_ctor_call`).
            E::New { args, .. } => {
                let s = self.s;
                let held = s.held(span, args.len());
                s.dispatch
                    .with_ctor_call(span, args, &held, |c, all| self.call(span, c, all));
            }
            E::Match { scrutinee, arms } if !self.rewrite => {
                let b = self.mentions(scrutinee);
                let of = (**scrutinee).clone();
                let pats: Vec<Pat> = arms.iter().map(|a| a.pat.clone()).collect();
                for p in &pats {
                    self.bind(p, b, &of);
                }
            }
            _ => {}
        }
    }
}

/// `e` becomes `op(e)`.
pub(super) fn wrap(e: &mut Expr, op: Intrinsic) {
    let (ty, span) = (e.ty, e.span);
    let unit = Expr {
        kind: E::Lit(crate::hir::Lit::Unit),
        ty,
        span,
    };
    let inner = std::mem::replace(e, unit);
    *e = Expr {
        kind: E::Call {
            callee: Callee::Intrinsic(op),
            args: vec![inner],
        },
        ty,
        span,
    };
}

/// The closure literals `e` is or builds (an argument of a `new`, a field of an object literal,
/// an element of an array or a tuple).
fn stored_closures(e: &Expr, out: &mut Vec<DefId>) {
    match &e.kind {
        E::Closure(n) => out.push(*n),
        E::New { args: xs, .. } | E::ArrayLit(xs) | E::Tuple(xs) => {
            xs.iter().for_each(|x| stored_closures(x, out))
        }
        E::AdtLit { fields, .. } => fields.iter().for_each(|x| stored_closures(x, out)),
        E::Upcast(x) | E::WrapSome(x) => stored_closures(x, out),
        _ => {}
    }
}
