//! The members glue calls (#4948), as edges of [`super`]'s expansion graph. A value made `any`
//! has glue made for its type: its getters, and the methods the program calls through `any` by
//! name, get code of their own, instantiated at the type's arguments. A call by a computed key
//! (`o[k]()`) reads the member and calls the value: it calls no method from glue. A call through `any` gives its result back as an `any`, so the glue of the result's
//! type (and of the classes inside it, which reads through `any` reach) is made too.
//!
//! Two kinds of edges come of it ([`super::Kind`]). A generic function that makes an `any` of a
//! value of its parameters' types reaches the members glue calls (`Glue`): with a call whose
//! arguments grow, `f<T>` holding a `Box<T>` as `any` and `Box<T>`'s method calling `f<T[]>` has
//! infinitely many instantiations, an error as for other growing recursion. A member glue calls
//! reaches the members of its result's types (`Result`): `Box<T>`'s `wrap` returning a
//! `Box<{ value: T }>` asks for the glue of ever deeper types, which lowering makes only to a
//! bound (`velt_vir`'s `any_ready.rs`), past which a call stops the program with a `TypeError`
//! (#924) where Node goes on. A cycle that grows only through results is that: a warning at
//! each such member, where the program is written rather than partway through a run.

use rustc_hash::FxHashSet;

use velt_common::Diagnostic;

use super::{call_edges, Edge, Kind};
use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};
use crate::types::children;

/// How deeply a type is searched for the classes inside it (and lowering's bound, as messages
/// give it).
const MAX_DEPTH: u32 = 16;

/// The members glue calls: every getter, and the methods with the names the program calls
/// through `any` (all of them for a call whose key is not a literal, which lowering takes as
/// every name).
pub(super) struct Reach {
    names: FxHashSet<String>,
    all: bool,
}

impl Reach {
    /// What glue calls, when the program uses members of an `any` (else glue calls none).
    pub(super) fn of(cx: &Ctx) -> Option<Reach> {
        cx.any.filter(|a| a.members)?;
        // The keys lowering notes for the calls through `any` (`any_call_op`), not every read by
        // a computed key: such a read calls no method from glue (#4954 review).
        let facts = &cx.method_facts;
        let names = facts.call_names.iter().chain(&facts.glue_keys);
        let names = names.cloned().collect();
        let all = facts.computed_glue;
        Some(Reach { names, all })
    }

    fn calls(&self, cx: &Ctx, key: &str, def: DefId) -> bool {
        self.all || self.names.contains(key) || cx.fn_info(def).is_getter
    }
}

/// The members the glue of a value of type `t` calls (of the classes inside it too), with their
/// type arguments.
pub(super) fn glue_calls(cx: &mut Ctx, reach: &Reach, t: TyId) -> Vec<(DefId, Vec<TyId>)> {
    let mut found = vec![];
    adts_in(cx, t, 0, &mut found);
    let mut out = vec![];
    for (c, args) in found {
        out.extend(members(cx, c, args, reach));
    }
    out
}

/// The edges from each member glue calls, of the program's own generic classes, to the members
/// the glue of its result calls.
pub(super) fn result_edges(cx: &mut Ctx, reach: &Reach, out: &mut Vec<Edge>) {
    // In the app's stage of a check by units, std's classes come before `unit_base`: reading
    // one decodes it.
    let from = match cx.units_stage == crate::units::Stage::App {
        true => cx.unit_base as usize,
        false => 0,
    };
    let classes = crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT);
    for i in classes.into_iter().filter(|&i| i >= from) {
        let d = DefId(i as u32);
        let Some(a) = cx.adt(d) else { continue };
        let n = a.generics.names.len();
        if n == 0 || cx.scopes[a.module].is_std {
            continue;
        }
        let own: Vec<TyId> = (0..n as u32).map(|p| cx.ty.param(p)).collect();
        for (m, targs) in members(cx, d, own, reach) {
            // An inherited member is its base class's, walked there.
            if targs
                .iter()
                .enumerate()
                .any(|(p, t)| *t != cx.ty.param(p as u32))
            {
                continue;
            }
            let info = cx.fn_info(m);
            let (ret, span) = (info.ret, info.ret_span.unwrap_or(info.name_span));
            for (g, gargs) in glue_calls(cx, reach, ret) {
                call_edges(cx, (m, g), &gargs, (span, 0, Kind::Result), out);
            }
        }
    }
}

/// Each class, struct or object type `t` is made of (`Adt`), with its arguments, to
/// [`MAX_DEPTH`] levels: through type arguments, elements and payloads, and an object type's
/// fields (`{ inner: Box<T[]> }`). Each type is visited once, at its shallowest level: a type
/// made of the same part many times (`[X, X, X]` of `[X, X, X]`…) would be walked per path.
fn adts_in(cx: &mut Ctx, t: TyId, depth: u32, out: &mut Vec<(DefId, Vec<TyId>)>) {
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut work = std::collections::VecDeque::from([(t, depth)]);
    while let Some((t, depth)) = work.pop_front() {
        if depth > MAX_DEPTH || !seen.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t).clone();
        let mut parts = children(&kind);
        if let TyKind::Adt(d, args) = &kind {
            if !out.iter().any(|(c, a)| c == d && a == args) {
                out.push((*d, args.clone()));
            }
            let fields: Vec<TyId> = (cx.adt(*d).filter(|a| a.kind == AdtKind::Anon))
                .map(|a| a.fields.iter().map(|f| f.ty).collect())
                .unwrap_or_default();
            for f in fields {
                parts.push(cx.subst(f, args));
            }
        }
        work.extend(parts.into_iter().map(|p| (p, depth + 1)));
    }
}

/// The instance methods and getters of class `d` at `args`, own or inherited, that glue calls,
/// with their owners' type arguments. A generic method (type parameters of its own) is not
/// called from glue.
fn members(cx: &mut Ctx, d: DefId, args: Vec<TyId>, reach: &Reach) -> Vec<(DefId, Vec<TyId>)> {
    let (mut d, mut args) = (d, args);
    let mut seen: FxHashSet<String> = FxHashSet::default();
    let mut out = vec![];
    for _ in 0..64 {
        let Some(a) = cx.adt(d) else { break };
        let base = a.base;
        let own: Vec<(String, DefId)> = (a.methods.iter())
            .filter(|(_, r)| !r.is_static)
            .map(|(k, r)| (k.clone(), r.def))
            .collect();
        for (key, m) in own {
            // An override hides the base class's member of its name.
            if !seen.insert(key.clone()) || !reach.calls(cx, &key, m) {
                continue;
            }
            if cx.fn_info(m).generics.names.len() == args.len() {
                out.push((m, args.clone()));
            }
        }
        let Some(base) = base else { break };
        let base = cx.subst(base, &args);
        let Some(next) = cx.class_of(base) else { break };
        (d, args) = next;
    }
    out
}

/// The warning at member `m`, whose results grow its own types through `any`.
pub(super) fn warn(cx: &mut Ctx, m: DefId) {
    let info = cx.fn_info(m);
    let names = info.generics.names.clone();
    let (span, ret, getter) = (
        info.ret_span.unwrap_or(info.name_span),
        info.ret,
        info.is_getter,
    );
    let full = info.name.clone();
    let name = full.rsplit(['.', ':']).next().unwrap_or(&full).to_string();
    let ret = cx.display_in(ret, &names);
    let (access, what) = match getter {
        true => ("read", "a read"),
        false => ("called", "a call"),
    };
    let msg = format!(
        "`{name}` returns `{ret}`, whose members return deeper types again: {what} of \
         `{name}` through `any` stops the program with a `TypeError` once its result's types \
         are {MAX_DEPTH} levels deep"
    );
    let note = format!(
        "a value held as `any` has code made for its type, and each deeper type needs its own; \
         Node goes on. Call `{name}` on a typed value, or bound how often it is {access} \
         through `any`"
    );
    cx.error(Diagnostic::warning(msg, span).with_note(note));
}
