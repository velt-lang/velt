//! The edited functions of a reload as a unit of their own over the kept program
//! (docs/internals/design/dev-warm-front-end.md, "D. Per-function passes"): the kept context,
//! finished as std's unit is (`crate::units`), with the edited functions checked again in place, so
//! that the passes after the bodies go through them alone and read the finished results of every
//! other definition.

mod facts;
mod fields;

use crate::body::recheck::Bodies;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnSource};
use crate::hir::{Def, DefId, Program};
use crate::kept_reload::Code;

/// What a reload checks its functions alone in: the kept check's context `cx` as a finished unit,
/// with what its `program` got as it was finished (`done`), and the program, to be the new one.
pub(crate) fn copy(
    cx: &Ctx<'static>,
    done: &Ctx<'static>,
    program: &Program,
) -> (Ctx<'static>, Program) {
    let mut unit = crate::timings::pass("unit: copy", || cx.clone());
    crate::timings::pass("unit: finish", || finish(&mut unit, done));
    let program = crate::timings::pass("unit: program", || program.clone());
    (unit, program)
}

/// `unit` and `program` ([`copy`], of what `done` finished) with the edited functions checked
/// again alone: the program after the edit and its diagnostics, or why the edit concerns more.
/// `swap` gives the context the edited modules; `assumed`: what the kept check's last round began
/// with.
pub(crate) fn reload(
    unit: &mut Ctx<'static>,
    (program, done): (Program, &Ctx<'static>),
    before: &Ctx<'static>,
    (edited, swap): (&[(DefId, Code<'static>)], impl FnOnce(&mut Ctx<'static>)),
    mut assumed: crate::body::lazy_std::Assumed,
) -> Result<(Program, velt_common::Diagnostics), String> {
    if done.for_reload.on_workers {
        return Err("the program installs values on the workers".into());
    }
    swap(unit);
    let was = check(unit, before, edited)?;
    // What the whole check would make another round for: an error may be left to that one.
    if let Some(why) = crate::rounds::unfinished(unit, &mut assumed) {
        return Err(why.into());
    }
    if unit.checked_again(false).is_some() {
        return Err("another round".into());
    }
    let out = crate::timings::pass("unit: replace", || replace(unit, done, program, &was))?;
    Ok((out, std::mem::take(&mut unit.diags)))
}

/// The kept check's context `cx` as a finished unit, which nothing writes any more, with the types
/// and definitions its program got as it was finished (`done`): a type or definition an edit
/// makes comes after them.
pub(crate) fn finish<'m>(cx: &mut Ctx<'m>, done: &Ctx<'m>) {
    cx.ty = done.ty.clone();
    for i in cx.info.len()..done.info.len() {
        cx.info.push(done.info[i].clone());
        cx.def_spans.push(done.def_spans[i]);
        cx.defs.push(done.defs[i].clone());
    }
    // What std's stage leaves open for a program's code to answer, this program has answered.
    let (frozen_reads, sites) = (cx.frozen_reads, &cx.fn_sites);
    let sites = (
        sites.any_calls,
        sites.fn_methods,
        sites.takes_errors,
        sites.any_promises,
    );
    let members = cx.any.as_ref().is_some_and(|a| a.members);
    cx.unit_sums.module_edges = done.unit_sums.module_edges.clone();
    crate::units::finish_std(cx);
    cx.frozen_reads = frozen_reads;
    let s = &mut cx.fn_sites;
    (s.any_calls, s.fn_methods, s.takes_errors, s.any_promises) = sites;
    if let Some(a) = &mut cx.any {
        a.members = members;
    }
    crate::body::lazy_std::adopt_walk(cx);
    cx.body_records = None;
    cx.units = true;
    cx.units_stage = crate::units::Stage::App;
}

/// What an edit leaves of the bodies as they were.
pub(crate) struct Was {
    bodies: Bodies,
    /// The closures the new bodies have no longer.
    closures: Vec<DefId>,
    /// The deferred types reduced before it.
    reduced: rustc_hash::FxHashSet<crate::hir::TyId>,
}

/// The bodies of `edited` (each function with its new declaration) checked again in `cx`
/// ([`finish`]), as the unit after it, and the passes after the bodies over them. `before` is the
/// kept check's context from before those passes, whose records the functions start from. `Err`
/// says why the edit concerns more than its functions; `Ok` gives what is gone.
pub(crate) fn check<'m>(
    cx: &mut Ctx<'m>,
    before: &Ctx<'m>,
    edited: &[(DefId, Code<'m>)],
) -> Result<Was, String> {
    cx.stack_base = crate::stack_address();
    let kept = cx.info.len();
    let was: Vec<_> = (edited.iter()).map(|&(d, _)| interface(cx, d)).collect();
    // What the bodies reported as they were goes with them.
    let ids: Vec<DefId> = edited.iter().map(|e| e.0).collect();
    let bodies = Bodies::of(before, &ids);
    // Its functions carry the place of its first use, which moves with the edit.
    let methods = (cx.iface_adapters.values())
        .flat_map(|a| cx.impls[a.impl_index as usize].methods.iter())
        .filter(|m| (m.0 as usize) < before.info.len())
        .filter_map(|&m| before.try_fn(m));
    if methods.into_iter().any(|f| bodies.holds(&f.span)) {
        return Err(
            "the function is the first to need an interface at other type arguments".into(),
        );
    }
    cx.diags.retain(|d| {
        let at = d.labels.first().map(|l| l.span);
        !at.is_some_and(|s| bodies.holds(&s))
    });
    facts::forget_answers(cx);
    let reduced = cx.type_level.reduced.keys().copied().collect();
    crate::body::recheck::forget_places(cx, &bodies);
    let inside = |s: &velt_common::Span| bodies.holds(s);
    cx.arrow_defaults.retain(|(s, ..)| !inside(s));
    cx.literal_orders.retain(|(s, _)| !inside(s));
    (edited.iter()).for_each(|&(d, _)| crate::body::recheck::forget_notes(cx, d));
    // Walked from the functions as they were: a walk begun at some functions finds a little more
    // than the kept one did from the program's roots, which is not the edit's doing.
    crate::timings::pass("unit: live code before", || {
        crate::body::lazy_std::reach_edited(cx, &ids)
    });
    let orders = cx.key_orders.len();
    let from = cx.diags.len();
    let mut closures = vec![];
    let values: Vec<DefId> = cx.generator_values.values().map(|v| v.0).collect();
    let settled = crate::timings::pass("unit: modes", || facts::written_modes(cx, before, &ids));
    crate::timings::pass("unit: bodies", || {
        for &(d, code) in edited {
            let gone = crate::units::glue::edit(cx, d, |cx| {
                let mut info = before.info[d.0 as usize].clone();
                match (&mut info, code) {
                    (DefInfo::Fn(f), Code::Fn(decl)) => {
                        f.set_source(Some(FnSource::Decl(decl)));
                        f.state = BodyState::Unchecked;
                    }
                    (DefInfo::Global(g), Code::Init(e)) => {
                        let stored = crate::collect::stored_from_start(before, g);
                        (g.ty, g.weak, g.stored, g.init) = (cx.ty.error, false, stored, None);
                        g.src.init = Some(e);
                        g.state = BodyState::Unchecked;
                        cx.defs[d.0 as usize] = None;
                    }
                    _ => return,
                }
                cx.info[d.0 as usize] = info;
            });
            closures.extend(gone);
        }
    });
    for (d, modes) in settled {
        facts::set_modes(cx.fn_info_mut(d), &modes);
    }
    if closures.iter().any(|c| values.contains(c)) {
        return Err("the edit names a generator no longer whose value others read".into());
    }
    let glue = &cx.unit_glue;
    (cx.closure_changes).retain(|d, _| !glue.contains(d) && !closures.contains(d));
    let mut unit: Vec<DefId> = edited.iter().map(|e| e.0).collect();
    unit.extend(cx.unit_glue.iter().copied());
    unit.extend((kept..cx.info.len()).map(|i| DefId(i as u32)));
    let more = crate::timings::pass("unit: live code", || {
        crate::body::lazy_std::reach_edited(cx, &unit)
    });
    if more {
        return Err("the edit reaches std code the kept check did not check or load".into());
    }
    crate::body::lazy_std::adopt_walk(cx);
    let sums = &(cx.unit_sums.clone(), cx.for_reload.reach_state.clone());
    cx.for_reload.any_dropped = false;
    crate::timings::pass("unit: passes", || crate::analysis::analyze_after_phase(cx));
    if cx.for_reload.any_dropped {
        return Err("a call through `any` hides what else the edited function throws".into());
    }
    if let Some(d) = cx.diags.get(from) {
        return Err(format!("it reports something: {}", d.message));
    }
    if let Some(what) = edited.iter().find_map(|e| facts::tells_more(cx, sums, e.0)) {
        return Err(format!("the edit changes {what}"));
    }
    // The same ones are found again, which the program has once.
    let (kept_orders, found) = cx.key_orders.split_at(orders);
    if found.iter().any(|o| !kept_orders.contains(o)) {
        return Err("the edit adds a key order".into());
    }
    if let Some(what) = raised(cx, kept) {
        return Err(format!("the edit changes {what} of other definitions"));
    }
    for (&(d, _), was) in edited.iter().zip(was) {
        if interface(cx, d) != was {
            return Err(format!(
                "the edit changes what callers see of `{}`",
                cx.try_fn(d).map_or("a constant", |f| &f.name)
            ));
        }
    }
    Ok(Was {
        bodies,
        closures,
        reduced,
    })
}

/// What other definitions' passes read of function `d`: its signature as the passes finished it.
fn interface(cx: &Ctx, d: DefId) -> String {
    if let Some(g) = cx.global(d) {
        return format!("{:?} {} {}", g.ty, g.weak, g.stored);
    }
    // Field by field: a new one fails to build until it is decided here.
    let crate::defs::FnInfo {
        this,
        params,
        ret,
        throws,
        soft_params,
        modified_params,
        written_params,
        known_params,
        lent_fn_params,
        inherits_this,
        is_async,
        inline_marker,
        // Of its declaration, which an edit of its body leaves.
        name: _,
        name_span: _,
        span: _,
        module: _,
        kind: _,
        generics: _,
        ret_span: _,
        ret_source: _,
        fixed_modes: _,
        declared_throws: _,
        owner: _,
        host: _,
        c: _,
        intrinsic: _,
        unsafe_intrinsic: _,
        rest: _,
        sig_unsafe: _,
        generator: _,
        extern_sig: _,
        is_generator: _,
        is_async_gen: _,
        is_private: _,
        is_getter: _,
        variant: _,
        ret_this: _,
        // Read by its own passes alone.
        source: _,
        state: _,
        throw_srcs: _,
        local_kinds: _,
        soft_moves: _,
        // Of closures, which are never edited by themselves.
        escaping: _,
        keeps_fn_params: _,
        modified_captures: _,
        written_captures: _,
        known_captures: _,
        mutated_captures: _,
        mutated_through: _,
        assigns_capture: _,
    } = cx.fn_info(d);
    let params: Vec<_> = params.iter().map(|p| (p.ty, p.mode)).collect();
    let this = this.as_ref().map(|t| t.mode);
    let inline = inline_marker.as_ref().map(|m| m.0);
    format!(
        "{params:?} {this:?} {ret:?} {throws:?} {soft_params:?} {modified_params:?} \
         {written_params:?} {known_params:?} {lent_fn_params:?} {inherits_this:?} {is_async:?} \
         {inline:?}"
    )
}

/// What the passes would write of a definition of the kept program, if anything.
fn raised(cx: &Ctx, kept: usize) -> Option<&'static str> {
    let r = &cx.unit_sums.raised;
    let of_kept = |d: &DefId| (d.0 as usize) < kept && !cx.unit_glue.contains(d);
    if r.fns.keys().any(of_kept) || !r.slots.is_empty() || r.demoted.keys().any(of_kept) {
        return Some("the parameter modes");
    }
    if r.throws.keys().any(of_kept) {
        return Some("the errors");
    }
    (!r.vtables.is_empty() || !r.added.is_empty() || !r.added_fills.is_empty())
        .then_some("the method tables")
}

/// The kept program, `out`, with the functions checked again in `cx` ([`check`]) in place of theirs,
/// finished as `crate::program` finished the rest from `done`. `Err` says what of the program the
/// edit adds to or changes besides.
pub(crate) fn replace(
    cx: &mut Ctx,
    done: &Ctx,
    mut out: Program,
    was: &Was,
) -> Result<Program, String> {
    let kept = out.defs.len();
    if !facts::same_layouts(cx, done) {
        return Err("the edit widens another object layout".into());
    }
    let places = done.for_reload.places.clone();
    // Their text is in the bodies that ask for it, printed when the whole program is finished.
    if !cx.gpu.marked.is_empty() {
        return Err("the program has code for the graphics card".into());
    }
    // The variables of the error sets are what they were, and erased types have their solutions.
    let solved = |(t, s): (&crate::hir::TyId, &crate::hir::TyId)| {
        done.fn_sites.solved.get(t).is_none_or(|was| was == s)
    };
    if !cx.fn_sites.solved.iter().all(solved) {
        return Err("the edit changes the solution of an error set".into());
    }
    let new = done.ty.table.len() as u32..cx.ty.table.len() as u32;
    if !done.fn_sites.vars.is_empty() && (new.map(crate::hir::TyId)).any(|t| cx.mentions_err_var(t))
    {
        return Err("the edit makes a type of an error set that is solved".into());
    }
    if let Some(what) = facts::grown(cx, done) {
        return Err(format!("the edit changes {what}"));
    }
    let mut ids: Vec<usize> = cx.unit_glue.iter().map(|d| d.0 as usize).collect();
    ids.extend(was.closures.iter().map(|d| d.0 as usize));
    ids.extend(kept..cx.info.len());
    ids.sort_unstable();
    let code = |i: usize| match cx.info[i] {
        DefInfo::Fn(_) => true,
        DefInfo::Global(_) => i < kept,
        _ => false,
    };
    if let Some(&i) = ids.iter().find(|&&i| !code(i)) {
        let name = match &cx.info[i] {
            DefInfo::Fn(f) => &f.name,
            DefInfo::Global(g) => &g.name,
            DefInfo::Adt(a) => &a.name,
            DefInfo::Enum(e) => &e.name,
            DefInfo::Iface(f) => &f.name,
        };
        return Err(format!("the edit makes `{name}`"));
    }
    cx.thaw_defs();
    crate::union_views::finish_in(cx, Some(ids.clone()));
    cx.erasure = done.erasure.clone();
    if let Some(which) = facts::reduce(cx, &was.reduced, &mut out) {
        return Err(format!("the edit changes the types reduced: {which}"));
    }
    for i in ids {
        if let Some(g) = cx.global(DefId(i as u32)) {
            let mut init = g.init.clone();
            if let (Some(p), Some(e)) = (&places, &mut init) {
                crate::visit::expr(e, &mut p.renumber(&cx.ty));
            }
            (init.iter_mut()).for_each(|e| cx.erase_expr(e));
            match (&mut out.defs[i], init) {
                (Def::Global(g), Some(e)) if same_value(&g.init, &e) => g.init = e,
                _ => return Err("the edit changes the value of a constant itself".into()),
            }
            continue;
        }
        crate::finalize::finish_fn(cx, i);
        let Some(Def::Fn(mut f)) = cx.defs[i].clone() else {
            return Err("a function the edit left without a body".into());
        };
        if let Some(p) = &places {
            crate::visit::block(&mut f.body.block, &mut p.renumber(&cx.ty));
        }
        cx.erase_fn(&mut f);
        // One the edit removed has no code, but the helpers lowering made for it still name what it
        // captured.
        let gone = was.closures.contains(&DefId(i as u32));
        if let Some(Def::Fn(old)) = out.defs.get(i).filter(|_| gone) {
            (f.captures, f.body.locals) = (old.captures.clone(), old.body.locals.clone());
        }
        match i < kept {
            true => out.defs[i] = Def::Fn(f),
            false => out.defs.push(Def::Fn(f)),
        }
    }
    facts::adopt(cx, &mut out, &was.bodies, &was.closures);
    out.types = cx.ty.table.clone();
    Ok(out)
}

/// Is the value of a constant what it was, but for the bodies of its functions? The passes put it
/// where it is read, so another one, or code of it that moved, concerns more than the constant.
fn same_value(was: &crate::hir::Expr, now: &crate::hir::Expr) -> bool {
    let read = |e| {
        let (text, spans) = crate::kept_literals::cut_spans(&format!("{e:?}"))?;
        Some((text, spans.iter().map(|s| s.lo).collect::<Vec<_>>()))
    };
    let was = read(was);
    was.is_some() && was == read(now)
}
