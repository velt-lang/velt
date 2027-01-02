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
//! - closure arguments that are the call's only users of a class instance or an array they
//!   capture whole share it, even when one changes its inside (`mount(() => view(count), () =>
//!   title(count))` with a signal whose `get()` records the read, #4967;
//!   [`share_object_captures`]): each sees the one object, as in JS, and the object is counted;
//!   one that assigns the variable keeps the conflict ([`modifies_capture`]);
//! - a closure argument capturing a whole class instance, array or interface value that another
//!   argument lends the callee to change shares it, as a `const` bound to it first would
//!   (`topic.subscribe((d) => handler(d, topic.name))`, #379; [`changed`]): the object is
//!   counted, so no param of the call is `noalias` for it, and the closure sees what the callee
//!   changed by the time it runs; not a closure that assigns the variable or hands the object
//!   on;
//! - a place passed `Borrow` must not overlap a place another argument moves;
//! - no argument may mutate or move (while being evaluated) a place another argument passes by
//!   reference, except change the inside of a class instance or an array passed so (the callee
//!   sees the change as JavaScript's would: `this.set(this.src.get(1))`, or a method of the
//!   instance itself, `a === a.bump(1)`, #5924), or change it before that argument is evaluated,
//!   outside a closure (`console.log(xs.shift(), xs)`, #748).
//!
//! An argument that only reads a value JavaScript does not hold by reference (a string, a union,
//! an object type, `any`) gets a reference of its own instead of a conflict
//! ([`share_value_reads`]): the callee keeps what was read, as in JavaScript. So does one that is a
//! class instance, an array or an interface value a later argument changes or replaces
//! (`read(g.v, g.set(new O()).n)`, `xs.push(takeLast(xs))`), where the call would be a conflict
//! (`share_changed`).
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

pub(crate) mod again;
mod captures;
mod changed;
mod conflict;
mod cursor_lets;
mod cursor_params;
mod elems_stay;
mod fitting;
mod groups;
mod held_lock;
pub(crate) mod intrinsic_code;
mod iteration;
mod keeps;
mod keeps_types;
mod let_borrow;
mod may_dispose;
pub(super) use may_dispose::Disposes;
mod method_setter;
mod overlap;
mod pattern_borrow;
mod reads;
mod reentrant;
mod runs_code;
pub(crate) use runs_code::code_written;
mod share_value_reads;
mod stored;
mod stores;
mod tables;
mod this_alias;
mod uses;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{
    Callee, Capture, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalDef, LocalId,
    PassMode, Pat, Stmt, StmtKind as S, TyKind,
};
use crate::ownership::validate::place_text;
use crate::visit::{self, VisitMut};

use captures::{alias_root, modifies_capture};
use conflict::first_conflict;
use stored::{
    has_lent_capture, runs_given_code, share_borrowed_captures, share_object_captures,
    take_stored_captures,
};

/// The note of a conflict at a call of a function that lends a function value its other
/// arguments only as it takes them (`FnInfo::lent_fn_params`).
const LENT_NOTE: &str = "the function value this call gets runs while the call reads its other \
    arguments: it may read them through what it captures, not change them (a `JSON.stringify` \
    replacer may read the value being written, not change it); change them before or after \
    the call";
use groups::alias_groups;
use tables::{captured_names, captures_two, Tables};
use uses::{Access, Aliases, Collector, Place, Proj, Use};

use super::closure_names::Closures;
use super::soft::make_share;

/// The params of `f` whose only moves start cursor `let`s: mode inference leaves them borrowed
/// (`cursor_params`).
pub(super) fn cursor_param_moves(cx: &Ctx, disposes: &Disposes, f: &FnDef) -> FxHashSet<LocalId> {
    cursor_params::param_moves(cx, disposes, f)
}

pub(crate) fn check_exclusive(cx: &mut Ctx) {
    let fns: Vec<DefId> = cx.unit_fns();
    let tables = Tables::of(cx, &fns);
    let two = captures_two(cx, &fns);
    check_fns(cx, &fns, &tables, two);
}

/// Checks the functions `fns`, in which each closure is with the function that makes it. `two`:
/// [`captures_two`] of the program. Those whose check asked about function values or hooks it doesn't
/// name ([`stores::Stores::looked_around`]).
fn check_fns(cx: &mut Ctx, fns: &[DefId], tables: &Tables, two: bool) -> Vec<DefId> {
    // Which closure a local names, for the closures and functions used as values of the
    // program (`Checker::relaxed_callee`): built once, when the first of them is checked, while
    // every body is in place.
    let mut closures: Option<Closures> = None;
    let Tables {
        stores,
        value_params,
        replaced,
        written,
        again: _,
    } = tables;
    let disposes = Disposes::default();
    let captured = match two {
        true => captured_names(cx, fns, value_params, stores),
        false => FxHashMap::default(),
    };
    let mut around = vec![];
    for &d in fns {
        velt_common::give_up::point();
        stores.looked_around.set(false);
        if closures.is_none() && !cx.modules[cx.fn_info(d).module].is_std && as_value(cx, d) {
            closures = Some(Closures::of(cx, fns));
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
        let mut aliases = aliasing_params(cx, d, &f);
        aliases.extend(
            captured
                .get(&d)
                .into_iter()
                .flatten()
                .map(|(l, p)| (*l, p.clone())),
        );
        let held = match crate::ownership::creates_no_closure(cx, d) {
            true => Default::default(),
            false => crate::ownership::held_closures(cx, &f.body.block),
        };
        let col = Collector {
            cx,
            locals: &f.body.locals,
            aliases: &aliases,
            held: &held,
            value_params,
            stores,
            params: &groups,
            names: false,
        };
        let_borrow::check_fn(&col, d, &shared, &mut f.body.block, &mut errors);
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
            value_params,
            stores,
            replaced,
            disposes: &disposes,
            written,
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
        for (c, outer, err, inside, counted) in shares {
            match err {
                Some(err) if modifies_capture(cx, c, outer, 0, inside) => conflicts.push(err),
                _ => kept.push((c, outer, counted)),
            }
        }
        errors.extend(conflicts);
        let shares = kept;
        // A std body no live code reaches never runs, and what it calls may be unchecked: a constructor
        // that keeps two closures counts as one that only calls them, and they seem to clash. It may be
        // live by a later pass, which needs what this one shares: only the report goes.
        let std = cx.modules[cx.fn_info(d).module].is_std;
        if !std || crate::body::lazy_std::is_live(cx, d) {
            cx.diags.extend(errors);
        }
        cursor_lets::mark(cx, &disposes, &mut f);
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        for (c, outer, counted) in shares {
            share_capture(cx, c, outer, counted);
        }
        if stores.looked_around.get() {
            around.push(d);
        }
    }
    around
}

/// Is `w`'s place inside an object that is an element of the array `u` is (`queue` and
/// `queue[i].next[j]`)?
fn in_element(u: &Use, w: &Use) -> bool {
    let n = u.place.proj.len();
    u.place.root == w.place.root
        && w.place.proj.len() > n + 1
        && w.place.proj.starts_with(&u.place.proj)
        && w.place.proj[n] == Proj::Index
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

/// Closure `c` shares enclosing variable `outer` instead of taking it over. `counted`: a
/// capture by reference (a closure the callee only runs) becomes one that shares the value too
/// (`changed`), as the capture of a `const` bound to it would be: the object is then counted,
/// so no param of its type is `noalias` while the closure reads it (semantics.md, "`noalias`,
/// `readonly` and exclusivity").
fn share_capture(cx: &mut Ctx, c: DefId, outer: LocalId, counted: bool) {
    if let Some(Def::Fn(f)) = &mut cx.defs[c.0 as usize] {
        for cap in f.captures.iter_mut().filter(|cap| cap.outer == outer) {
            match cap.mode {
                PassMode::Owned => cap.share = true,
                PassMode::Borrow | PassMode::BorrowMut if counted => {
                    cap.mode = PassMode::Owned;
                    cap.share = true;
                }
                _ => {}
            }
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

/// The methods of `a` that run without a call that names them.
pub(crate) fn hooks_of(a: &crate::defs::AdtInfo) -> Vec<DefId> {
    use crate::collect::{ASYNC_DISPOSE, DISPOSE};
    (runs_code::hook_names().chain([DISPOSE, ASYNC_DISPOSE, "clone"]))
        .filter_map(|m| a.methods.get(m))
        .map(|m| m.def)
        .collect()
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
    /// What code not known where it runs may replace (`overlap`).
    replaced: &'a overlap::Replaced,
    /// Which types' drops may run code (`may_dispose`).
    disposes: &'a Disposes,
    /// What code that changes what it only borrows may write (`overlap::share_written`).
    written: &'a runs_code::CodeWritten,
    /// The declared params that may be the same value, each with the first ([`alias_groups`]).
    param_groups: &'a FxHashMap<LocalId, LocalId>,
    /// The function's soft moves (`FnInfo::soft_moves`).
    soft: &'a FxHashSet<Span>,
    errors: Vec<Diagnostic>,
    /// Captures that may share their variable ([`share_borrowed_captures`]), with the error
    /// to report if the closure modifies it (`None`: shared whatever it does, `method_setter`),
    /// and whether a change inside the object it holds is allowed ([`share_object_captures`]:
    /// the closures are the call's only users of it), and whether a capture by reference
    /// becomes a counted share too ([`changed`]).
    shares: Vec<(DefId, LocalId, Option<Diagnostic>, bool, bool)>,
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
            names: false,
        }
    }

    /// Borrowing bindings of `pat` point into `place`: each into the part it matches (the
    /// element of a tuple or array, the field of an object), so bindings of distinct parts are
    /// distinct places (`for (const [name, raw] of cases) run(name, () => raw)`, #1873). An
    /// array pattern's rest is a new array. Under `flat` (the payload of a union or the
    /// alternatives of an or-pattern, where one binding may match different parts) a binding
    /// points to all of `place`.
    fn bind(&mut self, pat: &Pat, place: &Place, flat: bool) {
        uses::bind_aliases(&mut self.aliases, pat, place, flat);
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
        new_of: Option<DefId>,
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
        if mutex_with && behind_shared {
            let first = usize::from(held.is_some());
            held_lock::hold(&col, args, &mut uses, first);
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
        let first = usize::from(held.is_some());
        overlap::share_written(&col, callee, new_of, args, &mut uses, first, self.written);
        if overlap::call_runs_code(self.cx, self.stores, callee, new_of, args) {
            let first = usize::from(held.is_some());
            overlap::share_overlapping(&col, args, &mut uses, first, self.replaced);
        }
        if self.method_setter_call(&mut uses, usize::from(held.is_some()), args, callee) {
            return;
        }
        let before = uses.clone();
        let by_reference = |l: LocalId| {
            let ty = self.locals[l.0 as usize].ty;
            self.cx.class_of(ty).is_some() || matches!(self.cx.ty.kind(ty), TyKind::Array(_))
        };
        let iface = |l: LocalId| {
            let ty = self.locals[l.0 as usize].ty;
            matches!(self.cx.ty.kind(ty), TyKind::Dyn(..))
        };
        let objects = share_object_captures(&mut uses, by_reference);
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
        // `queue.push(nb)` with `nb` read from inside an object in `queue` (a BFS's
        // `cur.next[i]`, `const cur = queue[head]`): the push moves the element pointers, not
        // the objects (`iteration::through_pushed`).
        let pushes_objects = matches!(callee, Some(Callee::Intrinsic(Intrinsic::ArrayPush)))
            && matches!(self.cx.ty.kind(args[0].ty),
                TyKind::Array(t) if self.cx.class_of(*t).is_some());
        let skip = |u: &Use, w: &Use| {
            (pushes_objects && (in_element(u, w) || in_element(w, u)))
                || whole(u)
                    && whole(w)
                    && u.text != w.text
                    && *relaxed.get_or_init(|| callee.is_some_and(|c| self.relaxed_callee(c)))
        };
        // An intrinsic works on its operand in place: a closure may not put another there meanwhile.
        let in_place = matches!(callee, Some(Callee::Intrinsic(_)));
        let instance =
            |l: LocalId| !in_place && (self.cx.class_of(self.locals[l.0 as usize].ty)).is_some();
        let mut conflict = first_conflict(&uses, &skip);
        let mut changed_shares = vec![];
        if let Some(d) = &conflict {
            // A closure capturing an object another argument lends the callee to change shares
            // it, as a `const` bound to it first would (`changed`).
            let object = |l: LocalId| by_reference(l) || iface(l);
            let data = |l: LocalId| changed::data_object(self.cx, self.locals[l.0 as usize].ty);
            let kept = callee.is_some_and(|c| keeps_closure(self.cx, c));
            let mut tried = uses.clone();
            if let Some(caps) = changed::share_changed_captures(&mut tried, kept, object, data) {
                if first_conflict(&tried, &skip).is_none() {
                    for (c, outer) in caps {
                        // The closure may call the interface value's own methods, which change it
                        // (`ctx.onMounted(() => ctx.onUnmounted(f))`, #6517), and a class instance's.
                        let inside =
                            !data(outer) && (kept || !by_reference(outer) || instance(outer));
                        changed_shares.push((c, outer, Some(d.clone()), inside, true));
                    }
                    uses = tried;
                    conflict = None;
                }
            }
        }
        if let Some(d) = conflict.as_ref().filter(|_| !system) {
            // A closure argument that changes a class instance shares it as well.
            let mut tried = uses.clone();
            if let Some(caps) = changed::share_changing_captures(&mut tried, instance) {
                if first_conflict(&tried, &skip).is_none() {
                    let shares = caps.into_iter();
                    changed_shares.extend(shares.map(|(c, l)| (c, l, Some(d.clone()), true, true)));
                    uses = tried;
                    conflict = None;
                }
            }
        }
        if conflict.is_some() && !system {
            // An object a later argument changes or puts another in the place of (`share_changed`).
            let (mut shared, mut tried) = (args.to_vec(), uses.clone());
            let first = usize::from(held.is_some());
            if share_value_reads::share_changed(&self.collector(), &mut shared, &mut tried, first)
                && first_conflict(&tried, &skip).is_none()
            {
                args.clone_from_slice(&shared);
                uses = tried;
                conflict = None;
            }
        }
        if let Some(mut d) = conflict {
            // A function value the callee calls only with values it makes (a `JSON.stringify`
            // replacer) changes another argument only through what it captures (#3943).
            if let Some(Callee::Def(f, _)) = callee {
                if self.cx.fn_info(*f).lent_fn_params != 0 {
                    d = d.with_note(LENT_NOTE);
                }
            }
            self.errors.push(d);
            return;
        }
        // The conflict the object shares resolve, for a closure that turns out to reassign or
        // take over the variable.
        let object_err = match objects.is_empty() {
            true => None,
            false => first_conflict(&before, &skip),
        };
        if !shared.is_empty() || !stored.is_empty() {
            // The conflict the shares resolve, for a closure that turns out to modify.
            for &(at, ..) in &shared {
                at.of(&mut uses).access = Access::Move;
            }
            let mut taken = vec![];
            for (i, u) in stored {
                if let Some(cap) = u.capture {
                    taken.push(cap);
                }
                uses[i].0.push(u);
            }
            if let Some(err) = first_conflict(&uses, &skip) {
                // A closure may change an interface value or an instance of a class the callee only
                // reads, as one bound to a `const` first may (`ctx.run(() => ctx.add(2))`, #6517;
                // `box.match({ ready: () => box.bump() })`): the object is counted then. One that
                // only reads the instance leaves it as it is. Not an array, whose elements the
                // callee may be walking.
                for (_, c, outer) in shared {
                    let ty = self.locals[outer.0 as usize].ty;
                    let changed = || modifies_capture(self.cx, c, outer, 0, false);
                    let inside = iface(outer) || self.cx.class_of(ty).is_some() && changed();
                    self.shares
                        .push((c, outer, Some(err.clone()), inside, inside));
                }
                // A closure the call only keeps runs after it, so it may change the object it
                // captured (`this.subs.push(() => { this.n++; })`, #5850), as one bound to a
                // `const` first may.
                for (c, outer) in taken {
                    let inside = by_reference(outer) || iface(outer);
                    self.shares
                        .push((c, outer, Some(err.clone()), inside, false));
                }
            }
        }
        if let Some(err) = object_err {
            for (c, outer) in objects {
                self.shares.push((c, outer, Some(err.clone()), true, false));
            }
        }
        self.shares.extend(changed_shares);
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

/// Is `callee` a method of std's that only keeps a closure it is given: an array's `push` and
/// `unshift`, a map's `set` ([`crate::closure_sites::STORING`]), a write of a record's key
/// (`this.on["add"] = () => { this.n++; }`; a proxy's trap, which might run it, gets the object the
/// closure shares)?
fn keeps_closure(cx: &Ctx, callee: &Callee) -> bool {
    let d = match callee {
        Callee::Def(d, _) => d,
        c => return matches!(c, Callee::Intrinsic(Intrinsic::ArrayPush)),
    };
    let info = cx.fn_info(*d);
    if !cx.modules[info.module].is_std || info.this.is_none() {
        return false;
    }
    let name = crate::hir::declared_fn_name(&info.name);
    crate::closure_sites::STORING.contains(&name)
        || crate::record_traps::record_method(&info.name).is_some_and(|m| {
            m == velt_common::std_key!(record_set) || m == velt_common::std_key!(record_set_keyed)
        })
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
            crate::hir::AdtKind::Struct => a.decl.get().is_none(),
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

impl VisitMut for Checker<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            S::ForOf {
                binding,
                iter,
                body,
                consume,
                share_elems,
                elems_stay,
                ..
            } => {
                if let Some((mut p, _)) = self.collector().place_of(iter) {
                    if !*consume {
                        if let TyKind::Array(elem) = self.cx.ty.kind(iter.ty).clone() {
                            *elems_stay =
                                elems_stay::elems_stay(self.cx, self.disposes, body, elem);
                        }
                        let text = place_text(self.cx, self.locals, iter);
                        let col = self.collector();
                        iteration::share_moved_iterated(&col, &p, self.soft, body);
                        let uses = iteration::body_uses(&col, body);
                        let hit = iteration::modified_while_iterating(&uses, &p, &text, iter.span);
                        *share_elems = iteration::replaces_bound(&uses, &p, binding)
                            || iteration::replaced_through_names(&col, &p, binding, body);
                        self.errors.extend(hit);
                        // The array or what owns it given to a function value, which may empty it
                        // or replace it: the loop holds the array itself, and shares each element.
                        let col = self.collector();
                        let handed = let_borrow::handed_to_function_value(&col, body, &p, true)
                            .is_some()
                            || overlap::loop_handed(&col, body, &p, iter, self.replaced);
                        if handed && !iter_is_shared(iter) {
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
                self.check_call(args, mutex_with, held, key_only, Some(callee), None);
            }
            E::New { def, args, .. } => {
                let def = *def;
                self.check_call(args, false, None, false, None, Some(def))
            }
            _ => {}
        }
    }
}
