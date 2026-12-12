//! Exclusive access (https://veltlang.com/docs/reference/memory/ "Exclusive access"): within one call, a place the callee
//! may modify is reachable through no other argument. Checked over the final HIR (after
//! ownership / mutation inference and the move analysis, so pass modes and clones are settled).
//!
//! Per call (`Call`, `New`), each argument's [`uses`] are compared pairwise:
//! - a place passed `BorrowMut` (an argument or receiver the callee is inferred to modify, a
//!   variable a closure argument modifies, the receiver of `Mutex.with` unless it is a
//!   `shared` handle) must not overlap any place another argument borrows, mutably borrows,
//!   moves or captures, except a whole variable a closure argument captures when the call runs
//!   no code it is given (`hs.push(() => hs.length)`): the closure is only kept, and holds a
//!   share ([`stored`]);
//! - a place passed `Borrow` must not overlap a place another argument moves;
//! - no argument may mutate or move (while being evaluated) a place another argument passes by
//!   reference, except change the inside of a class instance or an array passed so (the callee
//!   sees the change as JavaScript's would: `this.set(this.src.get(1))`), or change it before
//!   that argument is evaluated, outside a closure (`console.log(xs.shift(), xs)`, #748).
//!
//! An argument that only reads a value JavaScript does not hold by reference (a string, a union,
//! an object type, `any`) gets a reference of its own instead of a conflict
//! ([`share_value_reads`]): the callee keeps what was read, as in JavaScript.
//!
//! Places overlap when one is a prefix of the other (`a` / `a.f`, `xs` / `xs[i]`; `xs[i]` and
//! `xs[j]` always overlap, `a.f` and `a.g` never do); borrowing pattern bindings count as
//! the part of the place they borrow from (`t[0]` for `a` in `const [a, b] = t`). The non-Copy params of closures and of named functions used as
//! values may alias each other (calls through a function value don't check their arguments
//! against each other), so there they count as one place, unless their types cannot be one
//! value (instances of unrelated classes, an array and a class instance). Guarantees for code generation: during a call, memory reachable
//! from a `BorrowMut` parameter is not reachable from any other parameter (including the
//! captures of a closure argument), and `Borrow` parameters may alias each other but never a
//! `BorrowMut` or `Owned` one.

mod conflict;
mod groups;
mod intrinsic_code;
mod iteration;
mod let_borrow;
mod method_setter;
mod runs_code;
pub(crate) use runs_code::code_written;
mod share_value_reads;
mod stored;
mod stores;
mod this_alias;
mod uses;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{
    Callee, Capture, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalDef, LocalId,
    PassMode, Pat, PatKind, Stmt, StmtKind as S, TyKind, UseMode,
};
use crate::ownership::validate::place_text;
use crate::visit::{self, VisitMut};

use conflict::first_conflict;
use stored::{has_lent_capture, runs_given_code, take_stored_captures};

/// The note of a conflict at a call of a function that lends a function value its other
/// arguments only as it takes them (`FnInfo::lent_fn_params`).
const LENT_NOTE: &str = "the function value this call gets runs while the call reads its other \
    arguments: it may read them through what it captures, not change them (a `JSON.stringify` \
    replacer may read the value being written, not change it); change them before or after \
    the call";
use groups::alias_groups;
use uses::{Access, Aliases, Collector, Place, Proj, Use};

use super::closure_names::Closures;
use super::soft::make_share;

pub(crate) fn check_exclusive(cx: &mut Ctx) {
    let fns: Vec<DefId> = cx.unit_fns();
    // Which closure a local names, for the closures and functions used as values of the
    // program (`Checker::relaxed_callee`): built once, when the first of them is checked, while
    // every body is in place.
    let mut closures: Option<Closures> = None;
    let stores = stores::param_stores(cx);
    let value_params = {
        let cx = &*cx;
        // In a check by units, std's code the program has (`lazy_std::walks`, made ready by
        // `param_stores`), asked before a definition is read (reading decodes it).
        let walked = crate::body::lazy_std::walked(cx, cx.defs.len());
        let fns = walked.into_iter().filter_map(|i| match &cx.defs[i] {
            Some(Def::Fn(f)) => Some((DefId(i as u32), f)),
            _ => None,
        });
        crate::value_params::compute(fns, &let_borrow::Checking(cx))
    };
    for d in fns {
        if closures.is_none() && !cx.modules[cx.fn_info(d).module].is_std && as_value(cx, d) {
            closures = Some(Closures::of(cx));
        }
        let Some(Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        // By-reference `const`s that the rest of their block would invalidate become shares
        // first, so the call checks below see what lowering will do.
        let mut errors = vec![];
        let shared: Vec<bool> = f
            .body
            .locals
            .clone()
            .iter()
            .map(|l| cx.is_shared_value(l.ty))
            .collect();
        // A constructor's `this` is a new object, which no param can be.
        let ctor = cx.fn_info(d).kind == FnKind::Ctor;
        let groups = alias_groups(cx, &f, !ctor, true);
        let aliases = aliasing_params(cx, d, &f);
        let held = crate::ownership::held_closures(cx, &f.body.block);
        let col = Collector {
            cx,
            locals: &f.body.locals,
            aliases: &aliases,
            held: &held,
            value_params: &value_params,
            stores: &stores,
            params: &groups,
        };
        let_borrow::check_body(
            &col,
            &f.body.locals,
            &shared,
            &mut f.body.block,
            &mut errors,
        );
        let aliases = aliasing_params(cx, d, &f);
        let params: Vec<(LocalId, LocalId)> = aliases.iter().map(|(l, p)| (*l, p.root)).collect();
        let soft: FxHashSet<Span> = cx.fn_info(d).soft_moves.iter().copied().collect();
        let mut checker = Checker {
            cx,
            locals: &f.body.locals,
            aliases,
            params,
            at: (d, &f.captures),
            closures: closures.as_ref(),
            held: &held,
            value_params: &value_params,
            stores: &stores,
            soft: &soft,
            param_groups: &groups,
            errors: vec![],
            shares: vec![],
        };
        visit::block(&mut f.body.block, &mut checker);
        errors.extend(checker.errors);
        let shares = checker.shares;
        // A closure that modifies or takes over what it captured keeps its conflict: the call
        // would see it change under the borrow.
        let (mut kept, mut conflicts) = (vec![], vec![]);
        for (c, outer, err) in shares {
            match err {
                Some(err) if modifies_capture(cx, c, outer, 0) => conflicts.push(err),
                _ => kept.push((c, outer)),
            }
        }
        errors.extend(conflicts);
        let shares = kept;
        cx.diags.extend(errors);
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        for (c, outer) in shares {
            share_capture(cx, c, outer);
        }
    }
}

/// Is `e` already a share?
fn iter_is_shared(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            ..
        }
    )
}

/// Does closure `c` modify or take over what it captured of enclosing variable `outer`? Through
/// the captured name or any name for (a part of) it: a binding initialized from it (`const a =
/// cap`, `const row = cap[0]`, destructuring), the elements of a loop or the bindings of a
/// `match` over it (unless each is an object of its own: a class instance, an interface or
/// `any` value), a share of it passed anywhere, or a closure it creates. Unknown cases count as
/// modifying.
fn modifies_capture(cx: &Ctx, c: DefId, outer: LocalId, depth: u32) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return true;
    };
    let Some(cap) = f.captures.iter().find(|k| k.outer == outer) else {
        return false;
    };
    if depth > 8 {
        return true;
    }
    let mut block = f.body.block.clone();
    // The names for the capture, until no binding adds one.
    let mut aliases = Aliasing {
        cx,
        f,
        names: FxHashSet::from_iter([cap.inner]),
        inits: FxHashSet::default(),
        grew: false,
    };
    loop {
        aliases.grew = false;
        visit::block(&mut block, &mut aliases);
        if !aliases.grew {
            break;
        }
    }
    if aliases
        .names
        .iter()
        .any(|l| f.body.locals[l.0 as usize].mutable)
    {
        return true;
    }
    let mut scan = Changes {
        cx,
        names: &aliases.names,
        inits: &aliases.inits,
        depth,
        hit: false,
    };
    visit::block(&mut block, &mut scan);
    scan.hit
}

/// The local at the root of place `e`, through shares and conversions (`None` for a value that
/// is not a place, or a copy: `clone()`).
fn alias_root(e: &Expr) -> Option<LocalId> {
    let mut x = e;
    loop {
        match &x.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => x = &args[0],
            E::Upcast(inner) | E::Downcast(inner) | E::WrapSome(inner) | E::Cast(inner) => {
                x = inner
            }
            E::Field { base, .. }
            | E::Index { base, .. }
            | E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. } => x = base,
            E::Local(l, _) => return Some(*l),
            _ => return None,
        }
    }
}

/// Collects the names for a capture (`modifies_capture`).
struct Aliasing<'a, 'm> {
    cx: &'a Ctx<'m>,
    f: &'a FnDef,
    names: FxHashSet<LocalId>,
    /// Spans of the initializers that bind a name (a share there is that name's).
    inits: FxHashSet<Span>,
    grew: bool,
}

impl Aliasing<'_, '_> {
    fn from(&mut self, init: &Expr) -> bool {
        alias_root(init).is_some_and(|l| self.names.contains(&l))
    }

    fn bind(&mut self, l: LocalId) {
        let ty = self.f.body.locals[l.0 as usize].ty;
        let own = self.cx.class_of(ty).is_some() || matches!(self.cx.ty.kind(ty), TyKind::Dyn(..));
        if !own && self.names.insert(l) {
            self.grew = true;
        }
    }

    fn bind_pat(&mut self, p: &Pat) {
        let mut ls = vec![];
        pat_locals(p, &mut ls);
        for l in ls {
            self.bind(l);
        }
    }
}

impl VisitMut for Aliasing<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } if self.from(init) => {
                self.inits.insert(init.span);
                self.bind(*local);
            }
            S::LetPat { pat, init } if self.from(init) => {
                self.inits.insert(init.span);
                self.bind_pat(pat);
            }
            S::ForOf { binding, iter, .. } if self.from(iter) => self.bind_pat(binding),
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let E::Match { scrutinee, arms } = &e.kind {
            if self.from(scrutinee) {
                for a in arms {
                    self.bind_pat(&a.pat);
                }
            }
        }
    }
}

/// Finds a change through one of the names (`modifies_capture`).
struct Changes<'a, 'm> {
    cx: &'a Ctx<'m>,
    names: &'a FxHashSet<LocalId>,
    inits: &'a FxHashSet<Span>,
    depth: u32,
    hit: bool,
}

impl VisitMut for Changes<'_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        let named = |x: &Expr| alias_root(x).is_some_and(|l| self.names.contains(&l));
        match &e.kind {
            E::Local(l, UseMode::BorrowMut | UseMode::Move) if self.names.contains(l) => {
                self.hit = true
            }
            E::Field {
                mode: UseMode::BorrowMut | UseMode::Move,
                ..
            }
            | E::Index {
                mode: UseMode::BorrowMut | UseMode::Move,
                ..
            }
            | E::UnwrapSome(_, UseMode::BorrowMut | UseMode::Move)
            | E::UnwrapVariant {
                mode: UseMode::BorrowMut | UseMode::Move,
                ..
            } if named(e) => self.hit = true,
            // Another reference to it, kept anywhere but a name the scan follows.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                ..
            } if named(e) && !self.inits.contains(&e.span) => self.hit = true,
            E::Closure(nc) => {
                for &l in self.names.iter() {
                    if modifies_capture(self.cx, *nc, l, self.depth + 1) {
                        self.hit = true;
                    }
                }
            }
            _ => {}
        }
    }
}

/// The variables pattern `p` binds.
fn pat_locals(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().for_each(|p| pat_locals(p, out))
        }
        PatKind::Array { elems, .. } => elems.iter().for_each(|p| pat_locals(p, out)),
        PatKind::Adt { fields } => fields.iter().for_each(|(_, p)| pat_locals(p, out)),
        PatKind::Some(p) => pat_locals(p, out),
        _ => {}
    }
}

/// Closure `c` shares enclosing variable `outer` instead of taking it over.
fn share_capture(cx: &mut Ctx, c: DefId, outer: LocalId) {
    if let Some(Def::Fn(f)) = &mut cx.defs[c.0 as usize] {
        for cap in f.captures.iter_mut().filter(|cap| cap.outer == outer) {
            cap.share = true;
        }
    }
}

/// Closures and functions used as values: their non-Copy declared params may alias each other,
/// so they all stand for the first one.
fn aliasing_params(cx: &mut Ctx, d: DefId, f: &FnDef) -> Aliases {
    let mut out = Aliases::default();
    if !as_value(cx, d) {
        return out;
    }
    for (l, root) in alias_groups(cx, f, false, false) {
        out.insert(l, Place { root, proj: vec![] });
    }
    out
}

/// Is `d` a closure or a function used as a value?
fn as_value(cx: &Ctx, d: DefId) -> bool {
    cx.fn_info(d).kind == FnKind::Closure || cx.fn_values.iter().any(|(v, ..)| *v == d)
}

struct Checker<'a, 'm> {
    cx: &'a Ctx<'m>,
    locals: &'a [LocalDef],
    aliases: Aliases,
    /// The params `aliases` makes one place ([`aliasing_params`]), each with that place.
    params: Vec<(LocalId, LocalId)>,
    /// The function checked, and its captures.
    at: (DefId, &'a [Capture]),
    /// Which closure a local names; `None` before a program's closure is checked.
    closures: Option<&'a Closures>,
    /// Non-escaping closures held in a local (`crate::ownership::held_closures`).
    held: &'a FxHashMap<LocalId, DefId>,
    /// The params of each function that may reach a function value.
    value_params: &'a crate::value_params::ValueParams,
    /// What each function may replace below its params (`stores`).
    stores: &'a stores::Stores,
    /// The declared params that may be the same value, each with the first ([`alias_groups`]).
    param_groups: &'a FxHashMap<LocalId, LocalId>,
    /// The function's soft moves (`FnInfo::soft_moves`).
    soft: &'a FxHashSet<Span>,
    errors: Vec<Diagnostic>,
    /// Captures that may share their variable ([`share_borrowed_captures`]), with the error
    /// to report if the closure modifies it (`None`: shared whatever it does, `method_setter`).
    shares: Vec<(DefId, LocalId, Option<Diagnostic>)>,
}

/// The argument uses of one call: `(direct, nested)` per argument.
type ArgUses = Vec<(Vec<Use>, Vec<Use>)>;

impl Checker<'_, '_> {
    fn collector(&self) -> Collector<'_, '_> {
        Collector {
            cx: self.cx,
            locals: self.locals,
            aliases: &self.aliases,
            held: self.held,
            value_params: self.value_params,
            stores: self.stores,
            params: self.param_groups,
        }
    }

    /// Borrowing bindings of `pat` point into `place`: each into the part it matches (the
    /// element of a tuple or array, the field of an object), so bindings of distinct parts are
    /// distinct places (`for (const [name, raw] of cases) run(name, () => raw)`, #1873). An
    /// array pattern's rest is a new array. Under `flat` (the payload of a union or the
    /// alternatives of an or-pattern, where one binding may match different parts) a binding
    /// points to all of `place`.
    fn bind(&mut self, pat: &Pat, place: &Place, flat: bool) {
        let part = |step: Proj| {
            let mut p = place.clone();
            if !flat {
                p.proj.push(step);
            }
            p
        };
        match &pat.kind {
            PatKind::Binding(l, UseMode::Borrow | UseMode::BorrowMut) => {
                self.aliases.insert(*l, place.clone());
            }
            PatKind::Tuple(ps) => (ps.iter().enumerate())
                .for_each(|(i, p)| self.bind(p, &part(Proj::Field(i as u32)), flat)),
            PatKind::Array { elems, .. } => (elems.iter().enumerate())
                .for_each(|(i, p)| self.bind(p, &part(Proj::Elem(i as u32)), flat)),
            PatKind::Adt { fields } => {
                (fields.iter()).for_each(|(i, p)| self.bind(p, &part(Proj::Field(*i)), flat))
            }
            PatKind::Variant { args: ps, .. } | PatKind::Or(ps) => {
                ps.iter().for_each(|p| self.bind(p, place, true))
            }
            PatKind::Some(p) => self.bind(p, place, flat),
            _ => {}
        }
    }

    /// `held`: the call runs a non-escaping closure held in a local, whose borrowed captures
    /// are passed along with the arguments (the first entry of the uses).
    ///
    /// `key_only`: the call is a collection's `has`, `get` or `delete`, whose key argument (the
    /// last) the callee only compares by identity ([`identity_key_call`]).
    fn check_call(
        &mut self,
        args: &mut [Expr],
        mutex_with: bool,
        held: Option<(DefId, Span)>,
        key_only: bool,
        callee: Option<&Callee>,
    ) {
        let col = self.collector();
        let mut uses: ArgUses = vec![];
        if let Some((c, span)) = held {
            let mut caps = vec![];
            col.captures(c, span, false, &mut caps);
            uses.push((caps, vec![]));
        }
        if args.len() + uses.len() < 2 {
            return;
        }
        // A C or host function's buffer is a view of bytes, not a value held by reference: a later
        // argument that changes the array (`h.b.length = 0` beside `h.b.subarray(0, 8)`) would
        // free bytes the view covers, so its arguments keep the strict rule.
        let system = matches!(callee, Some(Callee::Def(d, _))
            if self.cx.try_fn(*d).is_some_and(|f| f.has_buffer_params()));
        for a in args.iter_mut() {
            let (mut direct, mut nested) = (vec![], vec![]);
            col.direct(a, &mut direct, &mut nested);
            if system {
                direct.iter_mut().for_each(|u| u.identity = false);
            }
            uses.push((direct, nested));
        }
        // `m.with(f)`: the callback gets the lock, i.e. mutable access to `m`'s value. Behind a
        // `shared` handle that value is not part of `m`'s place: a closure that only reads what
        // it captured (`this.step` next to `this.m`) reaches it only through the lock again,
        // and one that may change or move the handle still conflicts with the borrow (#459).
        let behind_shared = matches!(self.cx.ty.kind(args[0].ty), TyKind::Shared(_));
        if mutex_with && !behind_shared {
            let first = usize::from(held.is_some());
            for u in &mut uses[first].0 {
                u.access = Access::Unique;
            }
        }
        if key_only && held.is_none() && uses.len() == 2 {
            drop_key_through_receiver(&mut uses);
        }
        share_value_reads::share_value_reads(
            &col,
            args,
            &mut uses,
            usize::from(held.is_some()),
            false,
        );
        if self.method_setter_call(&mut uses, usize::from(held.is_some()), args, callee) {
            return;
        }
        let shared = share_borrowed_captures(&mut uses);
        let stored = match callee {
            Some(c)
                if has_lent_capture(&uses) && !runs_given_code(self.cx, self.stores, c, args) =>
            {
                take_stored_captures(&mut uses)
            }
            _ => vec![],
        };
        // Two whole params passed on to a callee checked with its params as one place
        // (`relaxed_callee`) are what it was checked for. Only such a pair of direct uses: a
        // nested use (a param changed while another argument is evaluated) keeps its conflict.
        let whole = |u: &Use| {
            u.place.proj.is_empty()
                && !u.captured
                && (self.params.iter()).any(|(l, root)| {
                    *root == u.place.root && self.locals[l.0 as usize].name == u.text
                })
        };
        let relaxed = std::cell::OnceCell::new();
        let skip = |u: &Use, w: &Use| {
            whole(u)
                && whole(w)
                && u.text != w.text
                && *relaxed.get_or_init(|| callee.is_some_and(|c| self.relaxed_callee(c)))
        };
        if let Some(mut d) = first_conflict(&uses, &skip) {
            // A function value the callee calls only with values it makes (a `JSON.stringify`
            // replacer) changes another argument only through what it captures (#3943).
            if let Some(Callee::Def(f, _)) = callee {
                if self.cx.fn_info(*f).lent_fn_params != 0 {
                    d = d.with_note(LENT_NOTE);
                }
            }
            self.errors.push(d);
        } else if !shared.is_empty() || !stored.is_empty() {
            // The conflict the shares resolve, for a closure that turns out to modify.
            for &(i, k, ..) in &shared {
                uses[i].0[k].access = Access::Move;
            }
            let mut taken = vec![];
            for (i, u) in stored {
                if let Some(cap) = u.capture {
                    taken.push(cap);
                }
                uses[i].0.push(u);
            }
            if let Some(err) = first_conflict(&uses, &skip) {
                let caps = shared.into_iter().map(|(_, _, c, outer)| (c, outer));
                for (c, outer) in caps.chain(taken) {
                    self.shares.push((c, outer, Some(err.clone())));
                }
            }
        }
    }
}

impl Checker<'_, '_> {
    /// Is `callee` a function checked as if its params may be one value, which assumes no
    /// exclusive access for any of them (a closure, or a function used as a value, whose
    /// modified params are `Borrow`, `finish::demote_fn_values`)? Two whole params of this
    /// function that may be one value (`mount(vnode, container)` passing both on, in a renderer
    /// whose nested functions are closures) are then what that callee was checked for (#1383),
    /// as in JavaScript, where they are one object. Not a part of one with the other (`(a.log,
    /// b)`: the callee was checked with an array and an object it can't contain), nor a param
    /// changed while another argument is evaluated, nor a named function that takes one of them
    /// `BorrowMut`: its body assumes they are not one value.
    fn relaxed_callee(&self, callee: &Callee) -> bool {
        if self.params.is_empty() {
            return false;
        }
        let h = match callee {
            Callee::Def(h, _) => *h,
            Callee::Indirect(c) => match c.kind {
                E::Local(l, _) => {
                    let cx = self.cx;
                    let caps_of = |g: DefId| -> &[Capture] {
                        match &cx.defs[g.0 as usize] {
                            Some(Def::Fn(p)) => &p.captures,
                            _ => &[],
                        }
                    };
                    let Some(closures) = self.closures else {
                        return false;
                    };
                    match closures.resolve(self.at.0, self.at.1, l, caps_of) {
                        Some(h) => h,
                        None => return false,
                    }
                }
                _ => return false,
            },
            _ => return false,
        };
        let info = self.cx.fn_info(h);
        let loose = info.kind == FnKind::Closure || self.cx.fn_values.iter().any(|(v, ..)| *v == h);
        loose && info.this.is_none() && info.params.iter().all(|p| p.mode != PassMode::BorrowMut)
    }
}

/// Is `callee` a `has`, `get` or `delete` of `Map`, `Set`, `WeakMap` or `WeakSet`? Their key
/// is compared by identity when it is an object (a number, `bool` or string is copied, so it is
/// no use here): the callee reads its address, never what it points to.
fn identity_key_call(cx: &Ctx, callee: &Callee) -> bool {
    const METHODS: [&str; 4] = [
        velt_common::std_item!(prelude_map, "Map."),
        velt_common::std_item!(collections_set, "Set."),
        velt_common::std_item!(prelude_weak, "WeakMap."),
        velt_common::std_item!(prelude_weak_set, "WeakSet."),
    ];
    let Callee::Def(d, _) = callee else {
        return false;
    };
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return false;
    };
    METHODS.iter().any(|m| {
        f.name
            .strip_prefix(m)
            .is_some_and(|n| matches!(n, "has" | "get" | "delete"))
    })
}

/// Is a key of type `t` compared by identity (a class instance, an object, an interface value,
/// an array or a function)? Not a value `struct`, whose fields are compared, nor a tuple.
fn by_identity(cx: &Ctx, t: crate::hir::TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Adt(d, _) => cx.adt(*d).is_some_and(|a| match a.kind {
            crate::hir::AdtKind::Class | crate::hir::AdtKind::Anon => true,
            // A fields-only interface; not a Velt `struct`, a value type.
            crate::hir::AdtKind::Struct => a.decl.is_none(),
        }),
        TyKind::Dyn(..) | TyKind::Array(_) | TyKind::FnPtr { .. } => true,
        _ => false,
    }
}

/// `link.dep.subs.delete(effect)` with `link` an element of `effect.deps`: the receiver is
/// reached through the borrowed key, but the callee reads only the key's address, so the
/// key's borrow of the object (a strict prefix of the receiver's place) is no use of the
/// receiver. A key inside the receiver (`for (const x of s) s.delete(x)`) keeps its use.
fn drop_key_through_receiver(uses: &mut ArgUses) {
    let receiver: Vec<Place> = uses[0].0.iter().map(|u| u.place.clone()).collect();
    uses[1].0.retain(|k| {
        let through = receiver
            .iter()
            .any(|r| k.place.proj.len() < r.proj.len() && k.place.overlaps(r));
        !(k.access == Access::Shared && k.capture.is_none() && through)
    });
}

/// A closure argument that takes over a variable another argument of the call only borrows
/// (`derive(parts, () => parts.length)`) shares it instead, as JavaScript refers to one value
/// from both: the call's borrow stays valid, and the variable stays the caller's. Not when an
/// argument may modify the variable, or takes it over too. Returns the captures to share, with
/// where their uses are (argument, index).
fn share_borrowed_captures(uses: &mut ArgUses) -> Vec<(usize, usize, DefId, LocalId)> {
    let mut out = vec![];
    for i in 0..uses.len() {
        for k in 0..uses[i].0.len() {
            let u = &uses[i].0[k];
            let Some((c, outer)) = u.capture else {
                continue;
            };
            if u.access != Access::Move || !u.place.proj.is_empty() || u.place.root != outer {
                continue;
            }
            let others = (uses.iter().enumerate())
                .filter(|(j, _)| *j != i)
                .flat_map(|(_, (direct, nested))| direct.iter().chain(nested))
                .filter(|w| w.place.overlaps(&u.place));
            let mut borrowed = false;
            let mut only_borrows = true;
            for w in others {
                borrowed = true;
                only_borrows &= w.access == Access::Shared;
            }
            if borrowed && only_borrows {
                uses[i].0[k].access = Access::Shared;
                out.push((i, k, c, outer));
            }
        }
    }
    out
}

impl VisitMut for Checker<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            S::ForOf {
                binding,
                iter,
                body,
                consume,
                share_elems,
                ..
            } => {
                if let Some((mut p, _)) = self.collector().place_of(iter) {
                    if !*consume {
                        let text = place_text(self.cx, self.locals, iter);
                        let col = self.collector();
                        iteration::share_moved_iterated(&col, &p, self.soft, body);
                        let uses = iteration::body_uses(&col, body);
                        let hit = iteration::modified_while_iterating(&uses, &p, &text, iter.span);
                        self.errors.extend(hit);
                        *share_elems = iteration::replaces_bound(&uses, &p, binding);
                        // The array or what owns it given to a function value, which may empty it
                        // or replace it: the loop holds the array itself, and shares each element.
                        let col = self.collector();
                        let handed = let_borrow::handed_to_function_value(&col, body, &p, true);
                        if handed.is_some() && !iter_is_shared(iter) {
                            make_share(iter);
                        }
                    }
                    p.proj.push(Proj::Index);
                    self.bind(binding, &p, false);
                }
            }
            S::LetPat { pat, init } => {
                if let Some((p, _)) = self.collector().place_of(init) {
                    self.bind(pat, &p, false);
                }
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            E::Match { scrutinee, arms } => {
                if let Some((p, _)) = self.collector().place_of(scrutinee) {
                    for a in arms.iter() {
                        self.bind(&a.pat, &p, false);
                    }
                }
            }
            E::Call { callee, args } => {
                let mutex_with = matches!(
                    callee,
                    Callee::Intrinsic(Intrinsic::MutexWith | Intrinsic::LockRead)
                );
                // `((v) => { s = v; })(s)`: nothing else reads the closure's captures.
                if let Callee::Indirect(c) = &*callee {
                    if let E::Closure(def) = c.kind {
                        let col = self.collector();
                        share_value_reads::immediately_called(&col, def, e.span, args);
                    }
                }
                let held = self.collector().held_call(callee).map(|c| (c, e.span));
                let key_only = args.len() == 2
                    && by_identity(self.cx, args[1].ty)
                    && identity_key_call(self.cx, callee);
                self.check_call(args, mutex_with, held, key_only, Some(callee));
            }
            E::New { args, .. } => self.check_call(args, false, None, false, None),
            _ => {}
        }
    }
}
