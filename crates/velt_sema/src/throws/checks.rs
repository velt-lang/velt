//! After inference: written `throws` clauses must allow what the bodies throw, implementations
//! what their interface (or base) method declares, and the error types sema committed to while
//! checking bodies ([`ThrowCheck`]) must agree with the final ones.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use super::groups::Groups;
use super::infer::{member_final, own_final, src_final};
use super::ThrowCheck;
use crate::ctx::Ctx;
use crate::defs::{FnKind, ThrowSrc};
use crate::hir::{DefId, TyId, TyKind};

/// The functions the late-found walks of one pass of checks went through
/// ([`slots_found_late`], [`Ctx::recursion_found_late`]): each walks a function once between
/// all the checks, so the checks of a deep chain walk it once, not once each.
#[derive(Default)]
struct LateWalks {
    slots: FxHashSet<DefId>,
    recursion: FxHashSet<DefId>,
}

pub(super) fn check_all(cx: &mut Ctx, fns: &[DefId], groups: &Groups) {
    // The error-set variables (`vars`): closures created for a site's type throw into its
    // variable; then the sets are solved, and the checks below see solved error types.
    let vars = cx.fn_sites.use_vars && !cx.fn_sites.vars.is_empty();
    let mut into_vars = rustc_hash::FxHashSet::default();
    let mut solved_ok = true;
    let mut late = LateWalks::default();
    if vars {
        for &d in fns {
            if let Some(decl) = cx.fn_info(d).declared_throws {
                let own = own_final(cx, d);
                cx.note_thrown(decl.ty, own);
                if cx.throw_into_vars(decl.ty, own) {
                    into_vars.insert(d);
                }
            }
        }
        solved_ok = cx.solve_err_vars();
        write_solved(cx, fns);
    } else if cx.seed_trap_vars() {
        // By units, a round without variables still has std's trap variables in std's types:
        // they stand for the seeded sets now.
        write_solved(cx, fns);
    }
    for &d in fns {
        if let Some(decl) = cx.fn_info(d).declared_throws {
            if into_vars.contains(&d) {
                continue;
            }
            let own = own_final(cx, d);
            let own = solved(cx, own);
            // By units, a trap of a proxy is held to the variable std's frozen type of it has.
            let allowed = solved(cx, decl.ty);
            let outside = match super::common::common().types {
                true if decl.from_body => None,
                // `own_clauses` below.
                true if super::common::common().rules => None,
                true => cx.clause_broken(d, decl, own),
                false => cx.error_outside(allowed, own),
            };
            match outside {
                Some(m) if decl.from_body => {
                    let srcs = cx.fn_info(d).throw_srcs.clone();
                    if !slots_found_late(cx, &srcs, &mut late.slots)
                        && !cx.recursion_found_late(&srcs, &mut late.recursion)
                    {
                        closure_too_early(cx, d, m);
                    }
                }
                Some(m) => {
                    let m = reported_member(cx, d, (decl.ty, own), m);
                    // Only this function's reads lose a proxy trap's error (`proxy_field_fns`).
                    let at = cx.def_spans[d.0 as usize];
                    cx.fn_sites.proxy_refused.insert(at);
                    clause_violation(cx, d, m, decl.ty, decl.span)
                }
                None => {}
            }
        }
    }
    super::own_clauses::check(cx, fns);
    for g in &groups.list {
        match &g.bound {
            Some(b) => {
                super::own_clauses::check_members(cx, b, &g.members);
                for &m in &g.members {
                    let own = member_final(cx, m);
                    let own = solved(cx, own);
                    let allowed = super::groups::member_bound(cx, b, m);
                    if let Some(bad) = cx.error_outside(allowed, own) {
                        bound_violation(cx, m, bad, b);
                    }
                }
            }
            None => generic_group(cx, &g.members),
        }
        super::conventions::check_group(cx, g);
    }
    super::slot_generators::check(cx, groups, solved);
    let mut checks = std::mem::take(&mut cx.throw_checks);
    cx.own_catches.clear();
    checks.append(&mut cx.object_impls.throw_checks);
    for c in checks {
        observed(cx, &c, &mut late);
    }
    for (d, what) in std::mem::take(&mut cx.iface_generators) {
        iface_generator(cx, d, &what);
    }
    cx.flush_structural();
    cx.seed_loose_promises();
    // What these gave the sites goes on to the ones their values are stored into, in a program
    // that is checked again: the next check would find it only at its end.
    if !vars && cx.fn_sites.again() {
        cx.bring_value_stores();
    }
    // The program is checked again with the solved sets also when this check grew a set
    // the variables don't hold (a closure's error a site's type can't keep): the next check
    // has no variables, and starts from what they found.
    let holds = solved_ok && cx.assumptions_hold();
    if vars && (!holds || (cx.fn_sites.sites_grew && cx.fn_sites.again())) {
        cx.var_seeds();
    }
}

/// `t` with its error-set variables solved (`vars`), when the check has them (or, by units,
/// std's trap variables stand for the seeded sets: `Ctx::seed_trap_vars`).
fn solved(cx: &mut Ctx, t: Option<TyId>) -> Option<TyId> {
    if cx.fn_sites.solved.is_empty() {
        return t;
    }
    let t = t.map(|t| cx.solved_type(t));
    cx.canon_error(t)
}

/// The passes after inference see the solved error types: the functions', and what the app's
/// passes raised of a finished unit's throws (`units::raised`).
fn write_solved(cx: &mut Ctx, fns: &[DefId]) {
    for &d in fns {
        let t = cx.fn_info(d).throws;
        cx.fn_info_mut(d).throws = solved(cx, t);
    }
    cx.raise_trap_closures();
    let raised: Vec<_> = (cx.unit_sums.raised.throws.iter())
        .map(|(d, t)| (*d, *t))
        .collect();
    for (d, t) in raised {
        let t = solved(cx, t);
        cx.unit_sums.raised.throws.insert(d, t);
    }
}

/// Generator method `d` implements interface method `what` with an inferred error type: the
/// interface fixed its iterator's `E` as `never` (the result as written), so the body must not
/// throw.
fn iface_generator(cx: &mut Ctx, d: DefId, what: &str) {
    // A call through a function type that is a site throws its error-set variable, which holds
    // nothing where nothing that throws is stored there.
    let own = own_final(cx, d);
    let own = match super::common::common().types {
        true => None,
        false => solved(cx, own),
    };
    let Some(m) = cx.error_outside(None, own) else {
        return;
    };
    let (name_span, ret) = (cx.fn_info(d).name_span, cx.fn_info(d).ret);
    // Calls through `any` may throw it: off in this method in the next check (`any_call_fns`).
    cx.fn_sites.proxy_refused.insert(cx.def_spans[d.0 as usize]);
    let at = site_of(cx, d, m);
    let en = cx.display(m);
    let want = cx.with_generator_error(ret, m);
    let wn = cx.display(want);
    let iface = what.split('.').next().unwrap_or(what);
    cx.error(
        Diagnostic::error(
            format!("this generator throws `{en}`, which its result type does not declare"),
            at,
        )
        .with_label(name_span, format!("implements `{what}` here"))
        .with_note(format!(
            "the error type of an interface's iterator is part of its type, which is fixed before bodies are checked; declare it in the result: `{wn}` (and as the error type of the `{iface}` it implements), or catch the error in the generator"
        )),
    );
}

/// Where in `d`'s body the error `m` comes from.
pub(super) fn site_of(cx: &mut Ctx, d: DefId, m: TyId) -> Span {
    let srcs = cx.fn_info(d).throw_srcs.clone();
    first_site(cx, &srcs, m).unwrap_or(cx.fn_info(d).name_span)
}

fn first_site(cx: &mut Ctx, srcs: &[ThrowSrc], m: TyId) -> Option<Span> {
    for s in srcs {
        // A call through a function type that is a site throws its error-set variable, which
        // holds `m` once solved (`vars`).
        let t = src_final(cx, s).map(|t| cx.solved_type(t));
        if t.is_some_and(|t| cx.error_members(t).contains(&m)) {
            return Some(s.span());
        }
    }
    None
}

/// Does error `m` of generated function `d` come from its call of a class's `toJSON` or
/// `toString`? A hook that throws is reported at the method (`hooks::check_throws`): the code
/// generated to call it is not blamed for that error.
fn from_hook_in_generated(cx: &mut Ctx, d: DefId, m: TyId) -> bool {
    if !cx.in_generated_file(cx.fn_info(d).name_span) {
        return false;
    }
    let srcs = cx.fn_info(d).throw_srcs.clone();
    for s in &srcs {
        let t = src_final(cx, s);
        if t.is_some_and(|t| cx.error_members(t).contains(&m)) {
            return matches!(s, ThrowSrc::Call(f, ..) if crate::hooks::is_hook_method(cx, *f));
        }
    }
    false
}

/// Which of the errors function `d` throws outside its `throws` clause (`allowed`; what it
/// throws: `own`) to report, `first` being the first of them. One a store into a function type
/// it calls through is known to have added (`store_origin`), directly before by shape, then by
/// name: the report names that store, and doesn't depend on the order the error types were
/// built in. Without such a store, `first`.
fn reported_member(
    cx: &mut Ctx,
    d: DefId,
    (allowed, own): (Option<TyId>, Option<TyId>),
    first: TyId,
) -> TyId {
    let Some(own) = own else {
        return first;
    };
    let mut best: Option<(bool, String, TyId)> = None;
    for m in cx.error_members(own) {
        if cx.ty.is_bottom(m) || cx.error_outside(allowed, Some(m)).is_none() {
            continue;
        }
        let at = site_of(cx, d, m);
        let Some((_, _, by_shape)) = store_origin(cx, at, m) else {
            continue;
        };
        let key = (by_shape, cx.display(m), m);
        if best.as_ref().is_none_or(|b| (key.0, &key.1) < (b.0, &b.1)) {
            best = Some(key);
        }
    }
    best.map_or(first, |(_, _, m)| m)
}

fn clause_violation(cx: &mut Ctx, d: DefId, m: TyId, allowed: Option<TyId>, clause: Span) {
    if from_hook_in_generated(cx, d, m) {
        return;
    }
    // A typed array's comparator that throws `any`: checked again sorting as an `any[]`'s.
    let (kind, span) = (cx.fn_info(d).kind, cx.fn_info(d).span);
    if kind == FnKind::Closure && cx.any_sort_found(span, m) {
        return;
    }
    // The `any` calls through `any` add (`any_calls::any_call_report`); with one error type the
    // clause was checked against what is certain (`Ctx::clause_broken`).
    if super::common::common().types {
    } else if kind == FnKind::Closure {
        cx.note_clause_any(span, m, allowed);
    } else if cx.any_call_report(span, m, allowed) {
        return;
    }
    // A `ReferenceError` of a `const` read before its declaration: checked again with those
    // reads stopping the program instead (`tdz_stops`): those `d` reaches.
    if cx.is_reference_error(m) {
        let decls = cx.tdz_decls_of(d);
        if cx.seed_tdz_stops(&decls) {
            return;
        }
    }
    let at = site_of(cx, d, m);
    let mn = cx.display(m);
    let f = cx.fn_info(d);
    let d = if f.kind == FnKind::Closure {
        let used_as = closure_type(cx, d, allowed);
        // A function type written without `throws` throws what is stored into it: the program
        // is checked again with this one's errors (`fn_types`), which drops this report.
        let sites = cx.closure_sites_for(d, used_as);
        let site = sites.first().copied();
        let own = own_final(cx, d);
        let stored_at = cx.fn_info(d).span;
        let before = cx.fn_sites.added;
        let mut matched = own.is_some_and(|own| {
            cx.storing_at(stored_at, |cx| seed_sites(cx, d, used_as, own, &sites))
        });
        // With no site of its own it goes by the type's shape. Where that adds nothing, the type
        // takes no more in the next check either: a callback that may not throw (`Mutex.with`),
        // whose shape another function type of the program has. An `any` of calls through `any`
        // is then dropped, as where no type has the shape.
        if sites.is_empty() && cx.fn_sites.added == before && Some(m) == cx.any_error() {
            matched &= !cx.any_calls_flagged();
        }
        // An executor that calls a function value whose set, an error-set variable, holds the
        // `any` of calls through `any`, or an error in a program that counts what a proxy's traps
        // throw: the promise's site takes the solved set. (Any other error is reported, and the
        // program checked again without variables; with the traps' it would be checked again
        // without those, `proxy_fields`.)
        let any = cx.any_calls_flagged() && Some(m) == cx.any_error();
        if !matched && !sites.is_empty() && (any || cx.fn_sites.proxy_fields) {
            matched = solved(cx, own).is_some_and(|own| {
                cx.storing_at(stored_at, |cx| seed_sites(cx, d, used_as, own, &sites))
            });
        }
        // The sites had the `any` in this check already, and the closure's type doesn't: its
        // promise rejects with it, and the errors of that promise are written (an `async` closure
        // stored as a `() => Promise<void, E> | void`). The next check is no different. The report
        // stays unless calls through `any` alone give the `any` (own_errors.rs): one `any`
        // stands for an error of the closure's own that `E` leaves out too.
        if matched && cx.fn_sites.added == before && Some(m) == cx.any_error() {
            matched = !cx.any_calls_flagged()
                || !cx.sites_had(&sites, m)
                || !cx.only_any_calls_beside(d, allowed);
        }
        // A std trap's type in the app's stage of a check by units keeps the error type std's
        // unit resolved it to; this round's seeds for its site already hold what the closure
        // throws, which is the round a whole-program check drops this report in.
        if let Some(seeded) = cx.app_trap_error(site.or_else(|| cx.var_site(used_as))) {
            let own = own_final(cx, d);
            // The closure's own errors as written: a variable it throws into counts as nothing,
            // as in a diagnostic (`vars`).
            let own = own.map(|o| cx.plain_type(o));
            let (seeded, own) = (cx.canon_error(Some(seeded)), cx.canon_error(own));
            if cx.error_outside(seeded, own).is_none() {
                return;
            }
        }
        // A report the next check drops (the function type's set grew) records nothing.
        // A closure calling a value held as `any` as this function type throws what that
        // call does: no caller of the type would catch it otherwise.
        let dynamic = cx.dynamic_fn_closures.contains(&d);
        // An error of its own beside them is still reported: the type's callers don't look for one.
        let named = match matched || dynamic {
            true => None,
            false => cx.named_beside_any(d, m, allowed),
        };
        if !matched && !dynamic && named.is_none() && cx.any_call_report(span, m, allowed) {
            return;
        }
        let (at, mn) = match named {
            Some((t, at)) => (at, cx.display(t)),
            None => (at, mn),
        };
        let inferred = cx.ty.inferred_fns.contains(&used_as);
        // As written: error-set variables (`vars`) allow nothing.
        let never = cx.ty.never;
        let allowed = allowed.map(|t| cx.plain_type(t)).filter(|t| *t != never);
        let what = match allowed {
            Some(t) if !inferred => format!("allows only `{}`", cx.display(t)),
            _ => "does not allow throwing".to_string(),
        };
        let fix = match allowed {
            Some(_) if !inferred => format!("add `{mn}` to the function type's `throws`"),
            _ => format!("write the function type with `throws {mn}`"),
        };
        let used_as = cx.display(used_as);
        let mut diag = Diagnostic::error(
            format!("this function throws `{mn}`, but the function type it is used as {what}"),
            at,
        )
        .with_note(format!("it is used as `{used_as}`"));
        if matched && cx.fn_sites.is_last() {
            diag = diag.with_note(format!(
                "the error types of function types written without `throws` are inferred from what is stored into them; {} ({} checks of the program) here",
                super::proxy_fields::HIT_LIMIT,
                crate::FN_SITE_ROUNDS + 1
            ));
            // Methods written as properties are sites of that inference
            // (`crate::iface_method_writes`): name them, as what was assigned to them is part of it.
            let written = cx.written_methods_shown();
            if !written.is_empty() {
                diag = diag.with_note(format!(
                    "the methods written through interface values take part in it: {}",
                    written.join(", ")
                ));
            }
        } else if inferred || matched {
            diag = diag.with_note(format!(
                "the error types of function types written without `throws` are inferred from what is stored into them, which can't include `{mn}`"
            ));
        }
        diag.with_note(format!("catch the error inside the function, or {fix}"))
    } else {
        let name = short_name(&f.name);
        let mut diag = Diagnostic::error(
            format!("`{name}` throws `{mn}`, which its `throws` clause does not allow"),
            at,
        )
        .with_label(clause, "declared here");
        // A call through a value of a function type written without `throws`, which some store
        // made throw `m`: maybe into another value of that type (an alias's, #4975).
        if let Some((site, store, by_shape)) = store_origin(cx, at, m) {
            let how = match by_shape {
                false => format!("`{mn}` was added to it here"),
                true => format!("this function throws `{mn}`, which every function type of its shape written without `throws` takes"),
            };
            diag = diag
                .with_label(
                    site,
                    format!("the function type called, written without `throws`: it throws what is stored into any value of it, which includes `{mn}`"),
                )
                .with_label(store, how);
        }
        diag.with_note(crate::body::using::clause_note(cx, m, &mn))
    };
    cx.error(d);
}

/// For an error `m` thrown at `at`, a call through a function value: the site of a function
/// type written without `throws` the value's type comes from, and where `m` was added to it: a
/// recorded store (`store_origins`), a closure created for that site that throws `m`, or one
/// of a type the site matches (`Ctx::seed_fn_sites` adds a closure's errors to every site of
/// its shape when it can't tell which one the closure is stored into: `true` then).
fn store_origin(cx: &mut Ctx, at: Span, m: TyId) -> Option<(Span, Span, bool)> {
    let sites = cx.called_sites(at);
    if sites.is_empty() {
        return None;
    }
    // A store recorded into the site itself; one that reached it by shape only if no closure
    // was created for the site with `m`.
    let mut shaped = None;
    for &s in &sites {
        match cx.recorded_store(s, m) {
            Some((store, false)) => return Some((s, store, false)),
            Some((store, true)) => shaped = shaped.or(Some((s, store, true))),
            None => {}
        }
    }
    let throws_m = |cx: &mut Ctx, d: DefId| {
        let own = own_final(cx, d).map(|t| cx.solved_type(t));
        own.is_some_and(|t| cx.error_members(t).contains(&m))
    };
    let mut closures: Vec<(DefId, Span)> = (cx.fn_sites.closure_defs.iter())
        .filter(|(_, s)| sites.contains(s))
        .map(|(d, s)| (*d, *s))
        .collect();
    closures.sort_by_key(|(d, _)| d.0);
    for (d, s) in closures {
        if throws_m(cx, d) {
            return Some((s, cx.fn_info(d).span, false));
        }
    }
    if shaped.is_some() {
        return shaped;
    }
    let typed: Vec<(Span, TyId)> = (cx.fn_sites.sites.iter())
        .filter(|(s, _)| sites.contains(s))
        .copied()
        .collect();
    for i in 0..cx.info.len() {
        let d = DefId(i as u32);
        let Some(f) = cx.try_fn(d) else {
            continue;
        };
        let user = cx.scopes.get(f.module).is_some_and(|m| !m.is_std);
        if f.kind != FnKind::Closure || !user || !throws_m(cx, d) {
            continue;
        }
        let used_as = closure_type(cx, d, None);
        if let Some((s, _)) = typed.iter().find(|(_, g)| cx.site_matches(*g, used_as, 0)) {
            return Some((*s, cx.fn_info(d).span, true));
        }
    }
    None
}

/// Closures among `fns` used as values of a function type that does not allow what they throw
/// now: add their errors to the sites the type may come from (`fn_types`), so calls through
/// those sites throw them in this inference too. True when a site's set grew.
pub(super) fn seed_stored(cx: &mut Ctx, fns: &[DefId]) -> bool {
    if cx.fn_sites.user_vars {
        return false;
    }
    let before = cx.fn_sites.added;
    for &d in fns {
        let f = cx.fn_info(d);
        let Some(decl) = f.declared_throws.filter(|t| !t.from_body) else {
            continue;
        };
        if f.kind != FnKind::Closure {
            continue;
        }
        let own = own_final(cx, d);
        if let (Some(own), Some(_)) = (own, cx.error_outside(decl.ty, own)) {
            let used_as = closure_type(cx, d, decl.ty);
            let sites = cx.closure_sites_for(d, used_as);
            let stored_at = cx.fn_info(d).span;
            cx.storing_at(stored_at, |cx| seed_sites(cx, d, used_as, own, &sites));
        }
    }
    cx.fn_sites.added > before
}

/// Add `own`, what closure `d` of type `used_as` throws, to `sites`, those it throws into
/// (`Ctx::closure_sites_for`), or with none known to the sites `used_as` matches
/// (`Ctx::seed_fn_sites`). True when a site takes them.
fn seed_sites(cx: &mut Ctx, d: DefId, used_as: TyId, own: TyId, sites: &[Span]) -> bool {
    // What the call of a function returning a generator throws goes to the call's site of a
    // function type written without `throws` (#4470).
    if let Some(call) = cx.call_var_site(used_as) {
        return cx.seed_fn_sites(used_as, own, Some(call), None);
    }
    // A closure that is neither `async` nor a generator throws its own errors from its call:
    // for a function type returning a promise or a generator, that is the call's site, not the
    // one its promise rejects with (an `async` closure's errors are its promise's).
    let f = cx.fn_info(d);
    let plain = !f.is_async && !f.is_generator && !f.is_async_gen;
    let call = plain
        && matches!(cx.ty.kind(used_as), TyKind::FnPtr { ret, .. }
            if cx.rejection_error(*ret).is_some());
    if sites.is_empty() {
        if call {
            return cx.seed_fn_call_sites(used_as, own);
        }
        return cx.seed_fn_sites(used_as, own, None, None);
    }
    let mut seeded = false;
    for &s in sites {
        let s = match call && !super::fn_types::is_call_site(s) {
            true => super::fn_types::call_site(s),
            false => s,
        };
        seeded |= cx.seed_fn_sites(used_as, own, Some(s), None);
    }
    seeded
}

/// The function type closure `d` has (with the errors it may throw).
pub(crate) fn closure_type(cx: &mut Ctx, d: DefId, allowed: Option<TyId>) -> TyId {
    let f = cx.fn_info(d);
    let (params, ret, is_async) = (
        f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
        f.ret,
        f.is_async,
    );
    let never = cx.ty.never;
    let err = allowed.unwrap_or(never);
    let (ret, throws) = match cx.ty.promise_payload(ret).filter(|_| is_async) {
        Some(v) => (cx.ty.promise_rejecting(v, err), never),
        None => (ret, err),
    };
    let rest = crate::body::defaults::has_rest(cx, d) || cx.fn_sites.rest_closures.contains(&d);
    cx.ty.intern(crate::hir::TyKind::FnPtr {
        params,
        ret,
        throws,
        rest,
    })
}

/// A closure created without an expected error type took what its body was known to throw;
/// a call inside it reaches a function still being checked (recursion).
fn closure_too_early(cx: &mut Ctx, d: DefId, m: TyId) {
    let at = site_of(cx, d, m);
    let mn = cx.display(m);
    cx.error(
        Diagnostic::error(
            format!("the error type of this function is not known yet: it can throw `{mn}` through a recursive call"),
            at,
        )
        .with_note(format!("write its error type (`(x: T): R throws {mn} => ...`), or add a `throws` clause to the recursive function")),
    );
}

fn bound_violation(cx: &mut Ctx, d: DefId, m: TyId, b: &super::groups::GroupBound) {
    let allowed = super::groups::member_bound(cx, b, d);
    cx.fn_sites.proxy_refused.insert(cx.def_spans[d.0 as usize]);
    if cx.any_call_report(cx.fn_info(d).span, m, allowed) {
        return;
    }
    let at = site_of(cx, d, m);
    let mn = cx.display(m);
    let name = short_name(&cx.fn_info(d).name);
    let mut diag = Diagnostic::error(
        format!(
            "`{name}` throws `{mn}`, but `{}` does not allow it",
            short_name(&b.owner)
        ),
        at,
    )
    .with_label(b.decl.span, "the allowed errors are declared here")
    .with_note(
        "implementations and overrides may throw only what the method they implement declares",
    );
    // `throws E` of a generic interface: the implementation's interface arguments choose `E`.
    let param = b.decl.ty.filter(|t| cx.mentions_params(*t));
    if let (Some(iface), Some(p)) = (b.iface.and_then(|i| cx.iface(i)), param) {
        let iname = iface.name.clone();
        let pn = match cx.ty.kind(p) {
            crate::hir::TyKind::Param(i) => iface.generics.names.get(*i as usize).cloned(),
            _ => None,
        };
        if let Some(pn) = pn {
            diag = diag.with_note(format!(
                "`{pn}` is a type argument of `{iname}`: implement `{iname}` with `{mn}` as `{pn}`"
            ));
        }
    }
    cx.error(diag);
}

/// An inferred group error type must not depend on type parameters.
fn generic_group(cx: &mut Ctx, members: &[DefId]) {
    for &m in members {
        let own = member_final(cx, m);
        if own.is_some_and(|t| cx.mentions_params(t)) {
            let name = short_name(&cx.fn_info(m).name);
            let span = cx.fn_info(m).name_span;
            cx.error(
                Diagnostic::error(
                    format!("`{name}` throws an error whose type depends on a type parameter"),
                    span,
                )
                .with_note("it is called through an interface or a vtable, which needs one error type: declare `throws` on the interface (or base) method"),
            );
            return;
        }
    }
}

/// A type sema built while checking bodies must agree with the final inference.
fn observed(cx: &mut Ctx, c: &ThrowCheck, late: &mut LateWalks) {
    let mut fin = super::infer::srcs_final(cx, &c.srcs);
    let mut obs = cx.canon_error(c.observed);
    // A `catch` variable's type assumed the variables in it have the sets known then
    // (`var_known`): that is checked when the sets are solved, and the types are compared
    // solved.
    if cx.fn_sites.use_vars {
        fin = solved(cx, fin);
        obs = solved(cx, obs);
    } else if cx.units {
        // A check by units: std's unit keeps the variables its traps had in std's check, also
        // in the app's rounds without variables, where a whole-program check has none: compared
        // as written, a trap's variable counts as nothing (what the round's seeds give its site
        // is in the types already).
        let plain_fin = fin.map(|t| cx.plain_type(t));
        fin = cx.canon_error(plain_fin);
        let plain_obs = obs.map(|t| cx.plain_type(t));
        obs = cx.canon_error(plain_obs);
    }
    cx.note_catch(c, fin);
    let ok = if c.exact && !super::common::common().types {
        fin == obs
    } else {
        cx.error_outside(obs, fin).is_none()
    };
    if ok
        || slots_found_late(cx, &c.srcs, &mut late.slots)
        || cx.recursion_found_late(&c.srcs, &mut late.recursion)
    {
        return;
    }
    // A named function as a typed array's comparator that throws `any` (`any_sort_found`).
    let outside = cx.error_outside(obs, fin);
    if !c.exact && outside.is_some_and(|m| cx.any_sort_found(c.span, m)) {
        return;
    }
    let fs = fin.map_or("nothing".to_string(), |t| {
        format!("`{}`", shown_errors(cx, t))
    });
    // A call through an interface value: its error type is the interface method's.
    let slot = c.srcs.iter().find_map(|s| match s {
        ThrowSrc::Slot { iface, slot, .. } => Some((*iface, *slot)),
        _ => None,
    });
    let note = match slot.and_then(|(i, s)| slot_signature(cx, i, s, fin)) {
        Some((i, m, sig)) => {
            format!("add a `throws` clause to interface method `{i}.{m}` (`{sig}`)")
        }
        None => {
            "add a `throws` clause to the functions in the recursion (`function f(): T throws E`)"
                .into()
        }
    };
    cx.error(
        Diagnostic::error(
            format!(
                "the error type here is not known yet: it is {fs}, found through a recursive call"
            ),
            c.span,
        )
        .with_note(note),
    );
}

/// The slots `srcs` call through, without a `throws` clause, whose implementations were found
/// after the reading body was checked (an object literal converted to the interface by code
/// checked later): when what they throw is new, the program is checked again with it known from the
/// start (`FnTypeSeeds::slots`), and the diagnostic is dropped. The slots read by
/// the functions `srcs` call count too, through any depth of calls: an `async` function that
/// reads the slot after an `await` is checked before the conversion, and its promise's error
/// type with it.
///
/// `seen` holds the functions an earlier call of the same throw checks walked: the slots they
/// read, through any depth of calls, are kept already, and keeping them again finds nothing new.
fn slots_found_late(cx: &mut Ctx, srcs: &[ThrowSrc], seen: &mut FxHashSet<DefId>) -> bool {
    let mut again = false;
    let mut todo: Vec<ThrowSrc> = srcs.to_vec();
    while let Some(s) = todo.pop() {
        match s {
            ThrowSrc::Call(d, ..) => {
                let Some(f) = cx.try_fn(d) else {
                    continue;
                };
                if f.declared_throws.is_some() || !seen.insert(d) {
                    continue;
                }
                #[cfg(test)]
                super::walk_tests::count_late();
                todo.extend(f.throw_srcs.iter().cloned());
            }
            ThrowSrc::Slot { iface, slot, .. } => {
                if super::slot_clause(cx, iface, slot).is_some() {
                    continue;
                }
                if let Some(t) = super::infer::slot_group_final(cx, iface, slot) {
                    again |= cx.record_slot_hint(iface, slot, t);
                }
            }
            _ => {}
        }
    }
    again
}

/// Interface `iface`'s name, slot `slot`'s name and its declaration with `throws fin` (`get
/// value(): string throws TypeError;`), for a note.
fn slot_signature(
    cx: &mut Ctx,
    iface: DefId,
    slot: u32,
    fin: Option<TyId>,
) -> Option<(String, String, String)> {
    let i = cx.iface(iface)?;
    let m = i.methods.get(slot as usize)?;
    let (iname, mname, getter) = (i.name.clone(), m.name.clone(), m.is_getter);
    let (params, ret) = (m.params.clone(), m.ret);
    let names = i.generics.names.clone();
    let saved = std::mem::replace(&mut cx.display_params, names);
    let params: Vec<String> = params
        .iter()
        .map(|p| format!("{}: {}", p.name, cx.display(p.ty)))
        .collect();
    let e = fin.map_or("E".to_string(), |t| shown_errors(cx, t));
    let ret = cx.display(ret);
    cx.display_params = saved;
    let sig = match mname.strip_prefix("set ") {
        Some(n) => format!("set {n}({}) throws {e};", params.join(", ")),
        None if getter => format!("get {mname}(): {ret} throws {e};"),
        None => format!("{mname}({}): {ret} throws {e};", params.join(", ")),
    };
    Some((iname, mname, sig))
}

/// How many members of an error union a message shows.
const SHOWN_ERRORS: usize = 8;

/// An error type for a message: a long union (growing generic initializers can produce
/// dozens of members, each longer than the last) shows its first members and a count.
fn shown_errors(cx: &mut Ctx, t: TyId) -> String {
    let Some(ms) = cx.union_members(t).filter(|ms| ms.len() > SHOWN_ERRORS) else {
        return cx.display(t);
    };
    let shown: Vec<String> = ms[..SHOWN_ERRORS].iter().map(|m| cx.display(*m)).collect();
    format!(
        "{} | … ({} more)",
        shown.join(" | "),
        ms.len() - SHOWN_ERRORS
    )
}

/// `a.b::C.m` → `C.m`.
pub(super) fn short_name(n: &str) -> String {
    n.rsplit("::").next().unwrap_or(n).to_string()
}
