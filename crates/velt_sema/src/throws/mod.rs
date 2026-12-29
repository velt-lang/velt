//! Typed errors (https://veltlang.com/docs/reference/errors/): what every function, `try` block and function value can
//! throw.
//!
//! - A function's error type is the canonical union of the types it `throw`s outside a `try`
//!   with a `catch`, and of what the functions it calls there throw ([`sets`]). It is written
//!   with a `throws` clause or inferred over the whole call graph (a fixpoint, so recursion
//!   works; [`infer`]). A written clause bounds the body and fixes the error type.
//! - Functions dispatched through one entry (interface slots, vtable slots) share one error type
//!   ([`groups`]); closures get the error type of the function type they are created for (or,
//!   without one, what their body throws), because a function value's type carries it
//!   (`TyKind::FnPtr::throws`); a promise's type carries its rejection type.
//! - While bodies are checked, types that depend on errors (a `catch` variable, a function
//!   value's type, a promise's type) are computed from what is known ([`throws_now`], checking
//!   callee bodies on demand; a cycle counts as not throwing yet). They are re-checked against
//!   the final inference ([`checks`]): recursion may need a `throws` clause.

mod any_call_fns;
pub(crate) mod any_calls;
mod any_generators;
pub(crate) mod any_missed;
mod checks;
pub(crate) mod common;
mod conventions;
mod fn_flows;
pub use fn_flows::closure_site_defs;
mod fn_types;
mod generator_sites;
pub(crate) mod given_fns;
mod groups;
mod held_generators;
mod held_params;
mod hints;
mod infer;
mod inits;
mod kept_errors;
mod method_sites;
mod object_sites;
mod one_promise;
mod open_catches;
pub(crate) mod own_clauses;
mod own_errors;
mod package_vars;
mod promise_flows;
mod promise_sites;
mod promise_vars;
mod proxy_field_fns;
mod proxy_fields;
mod recheck;
mod record_views;
pub(crate) mod recursive_types;
mod sets;
mod site_twins;
pub(crate) mod slot_generators;
mod slot_reads;
mod source_sites;
mod std_callers;
mod std_values;
mod store_origins;
mod tdz_stops;
pub(crate) mod thrown_sets;
mod traps;
mod type_sizes;
mod union_names;
mod value_args;
mod value_origins;
mod var_known;
mod vars;
mod walk;
#[cfg(test)]
mod walk_tests;
mod wrappers;
mod written_args;
pub(crate) use wrappers::{gives_wrappers, Found as WrapperSource, Wrapped, Wraps};
mod written_params;

use rustc_hash::FxHashSet;

use velt_common::Span;

pub(crate) use checks::closure_type;
pub(crate) use fn_types::FnSites;
pub(crate) use fn_types::FnTypeSeeds;
pub(crate) use groups::{operator_methods, Groups};
pub(crate) use infer::{infer_all, slot_group_final as slot_throws, srcs_final};
pub(crate) use inits::InitsSeen;
pub(crate) use promise_sites::written_init_type;
pub(crate) use recheck::{adds_errors, first_check_only};
pub(crate) use value_origins::{Origins, ValueStore};

use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{DefId, TyId};

/// What a resolution of throw sources has already counted.
struct Visited {
    /// Functions whose bodies' sources are counted (in their own generic context).
    fns: FxHashSet<DefId>,
    /// Entries of `Ctx::provisional_slots` counted.
    provisional: FxHashSet<usize>,
    inits: InitsSeen,
    /// The stack address below which the walk continues on the heap ([`walk::on_heap`]).
    heap_below: usize,
}

impl Visited {
    fn new(cx: &Ctx) -> Visited {
        Visited {
            fns: FxHashSet::default(),
            provisional: FxHashSet::default(),
            inits: InitsSeen::default(),
            heap_below: cx.stack_base.saturating_sub(cx.stack_budget),
        }
    }
}

/// A type sema built from what `srcs` throw at checking time; the final inference must agree
/// (`exact`: equal, for promises whose layout depends on it; else the final type may be smaller).
#[derive(Clone, Debug)]
pub(crate) struct ThrowCheck {
    pub srcs: Vec<ThrowSrc>,
    pub observed: Option<TyId>,
    pub exact: bool,
    pub span: Span,
}

/// What calling `d` with type args `targs` throws, from what is known now.
pub(crate) fn throws_now(cx: &mut Ctx, d: DefId, targs: &[TyId]) -> Option<TyId> {
    let mut visited = Visited::new(cx);
    let t = def_now(cx, d, &mut visited);
    subst_error(cx, t, targs)
}

/// What the throw sources `srcs` throw, from what is known now.
pub(crate) fn srcs_now(cx: &mut Ctx, srcs: &[ThrowSrc]) -> Option<TyId> {
    let mut visited = Visited::new(cx);
    srcs_now_in(cx, srcs, &mut visited)
}

fn srcs_now_in(cx: &mut Ctx, srcs: &[ThrowSrc], visited: &mut Visited) -> Option<TyId> {
    // Every source's error type, joined once at the end: joining each into the union so far
    // sorts the growing union again per source (many trap error classes reaching one site).
    let mut parts = vec![];
    for s in srcs {
        let t = match s {
            ThrowSrc::Direct(t, _) => cx.trap_call_error(*t).unwrap_or(Some(*t)),
            ThrowSrc::Through(..) => None,
            ThrowSrc::AnyCall(_) => cx.any_error().filter(|_| cx.any_calls_now()),
            ThrowSrc::Indirect(t, site, _) => cx.indirect_error(*t, *site),
            ThrowSrc::Call(g, targs, _) => {
                let t = def_now(cx, *g, visited);
                let t = slot_generators::sayable(cx, *g, t, targs);
                subst_error(cx, t, targs)
            }
            ThrowSrc::Slot {
                iface, slot, args, ..
            } => {
                let t = slot_now(cx, *iface, *slot, visited);
                subst_error(cx, t, args)
            }
            ThrowSrc::Defaults(d, args, span) => {
                if !visited.inits.enter(&cx.ty, *d, args) {
                    continue;
                }
                let srcs = defaults_srcs(cx, *d, args, *span);
                let t = srcs_now_in(cx, &srcs, visited);
                visited.inits.leave();
                t
            }
        };
        parts.extend(t);
    }
    cx.error_union(&parts)
}

/// The throw sources of the own field initializers of class `d` (in the context of `args`),
/// as run by a `new` or a constructor at `span`. An initializer may itself construct a class
/// ([`ThrowSrc::Defaults`]); resolving those with a visited set computes a cycle's errors as a
/// fixpoint (the union over every class reachable from `d`).
pub(crate) fn defaults_srcs(cx: &mut Ctx, d: DefId, args: &[TyId], span: Span) -> Vec<ThrowSrc> {
    crate::body::field_defaults(cx, d);
    let Some(a) = cx.adt(d) else {
        return vec![];
    };
    let redefined = a.redefined.iter().flat_map(|r| r.throws.iter().cloned());
    let own: Vec<ThrowSrc> = a.fields[a.own_fields_start..]
        .iter()
        .flat_map(|f| f.default_throws.iter().cloned())
        .chain(redefined)
        .collect();
    own.iter()
        .map(|s| s.used_at(span, |t| cx.subst(t, args)))
        .collect()
}

fn subst_error(cx: &mut Ctx, t: Option<TyId>, targs: &[TyId]) -> Option<TyId> {
    let t = t.map(|t| cx.subst(t, targs));
    cx.canon_error(t)
}

/// `d`'s error type in its own generic context.
fn def_now(cx: &mut Ctx, d: DefId, visited: &mut Visited) -> Option<TyId> {
    let f = cx.try_fn(d)?;
    if let Some(decl) = f.declared_throws {
        return decl.ty;
    }
    if cx.throw_groups().group_of(d).is_some() {
        // Object literals may add members to its group (`body::literal_hosts`).
        let f = cx.fn_info(d);
        let name = f
            .name
            .rsplit(['.', ':'])
            .next()
            .unwrap_or(&f.name)
            .to_string();
        crate::body::literal_hosts::ensure_named(cx, &name);
    }
    let Some(g) = cx.throw_groups().group_of(d) else {
        return own_now(cx, d, visited);
    };
    match cx.throw_groups().list[g].bound.clone() {
        Some(b) => groups::member_bound(cx, &b, d),
        None => group_now(cx, g, visited),
    }
}

impl Ctx<'_> {
    /// Notes, in a check that keeps itself, that somebody goes by what `d`'s body throws: an edit of it
    /// that throws another error may leave no body as it was (`crate::kept_reload::same_signature`).
    pub(crate) fn note_errors_asked(&mut self, d: DefId) {
        if self.body_records.is_some() {
            self.for_reload.errors_asked.insert(d);
        }
    }
}

/// What `d`'s body throws (its body is checked on demand).
fn own_now(cx: &mut Ctx, d: DefId, visited: &mut Visited) -> Option<TyId> {
    if !visited.fns.insert(d) {
        return None;
    }
    cx.note_errors_asked(d);
    if let Some(decl) = cx.try_fn(d).and_then(|f| f.declared_throws) {
        return decl.ty;
    }
    // A call back into a function whose body is being checked (recursion): its sources are not
    // known yet; count what it threw in the previous check, when the program is checked again
    // for it (`Ctx::recursion_found_late`).
    let in_progress = cx.try_fn(d)?.state == crate::defs::BodyState::InProgress;
    if in_progress {
        crate::body::recheck::read_throws(cx, d);
        common::note_open();
    }
    // Of a function of std whose errors are the same in every program, what its unit has.
    if crate::std_known::settled(cx, d) {
        return cx.fn_throws(d);
    }
    crate::units::glue::before_throws(cx, d);
    crate::body::ensure_body(cx, d);
    let srcs = cx.try_fn(d)?.throw_srcs.clone();
    // A chain of calls tens of thousands deep (#3974): once the walk has used the stack budget,
    // the rest of it keeps its frames on the heap ([`walk`]).
    let t = match walk::on_heap(visited) {
        true => walk::srcs(cx, srcs, visited),
        false => srcs_now_in(cx, &srcs, visited),
    };
    if !in_progress {
        return t;
    }
    let hint = cx.recursion_hint(d);
    cx.join_errors(t, hint)
}

fn group_now(cx: &mut Ctx, g: usize, visited: &mut Visited) -> Option<TyId> {
    let group = cx.throw_groups().list[g].clone();
    if let Some(b) = group.bound {
        return b.decl.ty;
    }
    // The methods of object literals being checked, not yet implementations (read before any
    // body is checked here: one may add an implementation, which renumbers the groups).
    let mut provisional: Vec<Vec<ThrowSrc>> = vec![];
    for (k, (i, s, srcs)) in cx.provisional_slots.clone().into_iter().enumerate() {
        if cx.throw_groups().slot_group(i, s) == Some(g) && visited.provisional.insert(k) {
            provisional.push(srcs);
        }
    }
    let mut acc = None;
    for m in group.members {
        let t = own_now(cx, m, visited).filter(|t| !cx.mentions_params(*t));
        acc = cx.join_errors(acc, t);
        if group.promise {
            let t = infer::returned_rejection(cx, m);
            acc = cx.join_errors(acc, t);
        }
    }
    for srcs in provisional {
        let t = srcs_now_in(cx, &srcs, visited).filter(|t| !cx.mentions_params(*t));
        acc = cx.join_errors(acc, t);
    }
    acc
}

/// What a call through slot `slot` of `iface` throws, in the interface's terms.
fn slot_now(cx: &mut Ctx, iface: DefId, slot: u32, visited: &mut Visited) -> Option<TyId> {
    if let Some(t) = slot_clause(cx, iface, slot) {
        return t;
    }
    if let Some(t) = foreign_bound_slot(cx, iface, slot) {
        return t.ok().flatten();
    }
    // Object literals may add implementations of the slot (`body::literal_hosts`).
    if let Some(name) = slot_name(cx, iface, slot) {
        crate::body::literal_hosts::ensure_named(cx, &name);
    }
    let now = match cx.throw_groups().slot_group(iface, slot) {
        Some(g) => group_now(cx, g, visited),
        None => None,
    };
    // Implementations found after a body read the slot, in the previous check.
    match cx.slot_hint(iface, slot) {
        Some(h) => cx.join_errors(now, Some(h)),
        None => now,
    }
}

/// A slot without a `throws` clause whose dispatch group is bounded by a clause in another
/// interface's type parameters (`class C implements Iterator<i64, E>, Pull` where
/// `Pull.next()` declares none): that clause means nothing in `iface`'s terms (`iface` does not
/// extend the other interface, or it would have inherited the clause), and each member's error
/// is fixed by it. A call through the slot throws what `iface`'s implementations throw when
/// they agree on one type; `Err` with them when they do not (finalize.rs reports it). `None`:
/// not such a slot.
#[allow(clippy::type_complexity)]
pub(crate) fn foreign_bound_slot(
    cx: &mut Ctx,
    iface: DefId,
    slot: u32,
) -> Option<Result<Option<TyId>, Vec<(DefId, Option<TyId>)>>> {
    let g = cx.throw_groups().slot_group(iface, slot)?;
    let b = cx.throw_groups().list[g].bound.clone()?;
    if b.iface == Some(iface) || !b.decl.ty.is_some_and(|t| cx.mentions_params(t)) {
        return None;
    }
    let mut members: Vec<DefId> = cx
        .impls
        .iter()
        .filter(|imp| imp.iface == iface)
        .filter_map(|imp| imp.methods.get(slot as usize).copied())
        .collect();
    members.extend(cx.iface(iface)?.methods.get(slot as usize)?.default);
    let errors: Vec<(DefId, Option<TyId>)> = members
        .into_iter()
        .map(|m| (m, throws_now(cx, m, &[])))
        .collect();
    let first = errors.first().and_then(|e| e.1);
    let agree = errors
        .iter()
        .all(|e| e.1 == first && !e.1.is_some_and(|t| cx.mentions_params(t)));
    Some(if agree { Ok(first) } else { Err(errors) })
}

/// The member name of slot `slot` of `iface`: a method's (a setter's without `set `), or a
/// field's (the slots after the methods).
fn slot_name(cx: &Ctx, iface: DefId, slot: u32) -> Option<String> {
    let i = cx.iface(iface)?;
    let slot = slot as usize;
    let name = match i.methods.get(slot) {
        Some(m) => m.name.strip_prefix("set ").unwrap_or(&m.name),
        None => &i.fields.get(slot - i.methods.len())?.name,
    };
    Some(name.to_string())
}

/// The `throws` clause of interface method `slot` of `iface` (in the interface's terms, also
/// for an inherited method), when written: what a call through the slot throws.
pub(crate) fn slot_clause(cx: &Ctx, iface: DefId, slot: u32) -> Option<Option<TyId>> {
    let m = cx.iface(iface)?.methods.get(slot as usize)?;
    m.throws.map(|t| t.ty)
}

impl Ctx<'_> {
    /// The dispatch groups (built on first use; interfaces, impls and vtables are known once
    /// declarations are collected).
    pub(crate) fn throw_groups(&mut self) -> &Groups {
        if self.groups.is_none() {
            let g = crate::finalize::known_reports::counted(self, groups::build);
            self.groups = Some(g);
        }
        self.groups.as_ref().expect("ICE: groups built")
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    ThrowCheck {
        srcs, observed, exact, span,
    }
}

/// Is `t` a result type written `Promise<T>`, without an error type?
pub(crate) fn written_promise(t: &velt_syntax::ast::TypeExpr) -> bool {
    matches!(&t.kind, velt_syntax::ast::TypeExprKind::Named { path, args }
        if path.len() == 1 && path[0].name == "Promise" && args.len() == 1)
}
