//! std's functions whose bodies sema writes for the program (`hir::Program::glue_bodies`): a
//! dispatch over the program's classes (`String(x)`, `x + ""`, `x.constructor`,
//! `Object.prototype.toString` of an `any`, `speciesNew`), or a call through `any` made for the
//! program, which throws when the program's do (`throws::any_calls`). std's unit is checked before any of
//! those classes is known, so its copies dispatch over std's alone; the check of the program
//! checks the ones its code reaches again, over every class, as a whole-program check has them
//! (#2943). So are std's functions that do what they do because a program may have `Proxy` where
//! the program's answer is not the one std's stage checked them with: std's unit has most as a
//! program without `Proxy` does, as most are (`FnCx::uses_proxy`). The unit keeps their source for it ([`sources`]), which it keeps of no other body.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::{BodyState, FnSource};
use crate::hir::DefId;

/// The declarations, by address, whose bodies std's unit keeps: those of its functions that are
/// the program's glue or ask for `Proxy`, and of those whose types name what their calls throw (a
/// `catch` variable's, a `Promise<T, E>`'s), which are the program's when it makes them throw
/// more (`Ctx::std_types_grown`).
pub(super) fn sources(cx: &Ctx) -> FxHashSet<usize> {
    (cx.glue_bodies.iter())
        .chain(cx.unit_sums.typed_throws.keys())
        .chain(&cx.unit_sums.proxy_bodies)
        .filter_map(|&d| match cx.try_fn(d)?.source.get()? {
            FnSource::Decl(decl) => Some(decl as *const _ as usize),
            FnSource::Default(..) => None,
        })
        .collect()
}

/// Check std's bodies that are the program's glue and that its code reaches, once the bodies of
/// the program (the definitions from `app` on) are checked. A body checked here may reach
/// others.
pub(super) fn check(cx: &mut Ctx, app: u32) {
    check_from(cx, app, true);
}

/// [`check`]; `again`: a body checked already is checked again when the walk loads more std
/// modules (the dispatches are over the classes of those), else only the bodies the walk
/// reaches anew are. Whether any was checked.
fn check_from(cx: &mut Ctx, app: u32, again: bool) -> bool {
    let proxy: Vec<DefId> = (cx.unit_sums.proxy_bodies.iter())
        .copied()
        .filter(|&d| proxy_differs(cx, d))
        .collect();
    let mut glue: Vec<DefId> = (cx.glue_bodies.iter())
        .chain(&cx.fn_sites.seeds.std_catches)
        .chain(&proxy)
        .copied()
        .filter(|d| d.0 < app)
        .collect();
    glue.sort();
    // The std modules the program loaded when the bodies checked so far were: a dispatch is
    // over the classes of those.
    let mut loaded = vec![];
    let mut any = false;
    loop {
        let live = crate::body::lazy_std::units_live_set(cx);
        if again && cx.lazy.units_loaded_memo != loaded {
            loaded = cx.lazy.units_loaded_memo.clone();
            cx.unit_glue.clear();
        }
        let reached: Vec<DefId> = (glue.iter().copied())
            .filter(|d| live.contains(d) && !cx.unit_glue.contains(d))
            .collect();
        if reached.is_empty() {
            return any;
        }
        any = true;
        for d in reached {
            check_again(cx, d);
        }
        // The walk that found them read the bodies std's unit had.
        crate::body::lazy_std::forget_walk(cx);
    }
}

/// [`check`] again once the generated phase has bound the instances of generated functions
/// (`generated::phase`): std's bodies the program reaches only through an instance's body (the
/// program's `deepEqual` calling std's generated `equalDynamic`) are live only then, as a
/// whole-program check reaches them only from the generated code it checks. Then what the bodies
/// checked here refer to, as `body::check_generated` does.
pub(crate) fn after_generated(cx: &mut Ctx) {
    if !cx.units || cx.units_stage == super::Stage::Std {
        return;
    }
    // Checked as the bodies of [`check`] are: with std's modes as declared, and a body one of them
    // asks what it throws first (`before_throws`), or a `catch` around its call would have the
    // error type of std's unit in every round (`ownToJSON`, which calls `callWith`, below it).
    let app = cx.units_stage == super::Stage::App;
    let declared = std::mem::replace(&mut cx.unit_sums.declared_now, app);
    // A whole-program check checks a std body once, when its walk first reaches it: the ones
    // [`check`] checked are not checked again for the modules the instances load.
    if check_from(cx, cx.unit_base, false) {
        crate::body::lazy_std::reach(cx);
        crate::body::returns::check_deferred(cx);
    }
    cx.unit_sums.declared_now = declared;
}

/// Check std's body `d`, the program's glue, for the program. The closures its last check made
/// are made again in the same definitions, under the same names, as one check of a
/// whole-program build makes them: new ones would leave the earlier ones behind, of the
/// program's unit but made by no body (a closure the local-async check then finds no literal
/// of, and takes as reached from anywhere).
/// `VELT_UNITS_GLUE_TRACE`: each such body by name.
fn check_again(cx: &mut Ctx, d: DefId) {
    if std::env::var_os("VELT_UNITS_GLUE_TRACE").is_some() {
        let name = cx.try_fn(d).map_or("?", |f| f.name.as_str());
        eprintln!("velt-units: glue checked again: {name}");
    }
    edit(cx, d, |cx| cx.fn_info_mut(d).state = BodyState::Unchecked);
}

/// Check the body of the finished function (or the value of the constant) `d` again as the later unit's, its record made ready
/// by `reset`: its closures are made again in the definitions they had ([`check_again`]).
/// Gives the definitions of those the new body has no longer, which are empty now.
pub(crate) fn edit<'m>(cx: &mut Ctx<'m>, d: DefId, reset: impl FnOnce(&mut Ctx<'m>)) -> Vec<DefId> {
    cx.thaw_def(d);
    cx.unit_glue.insert(d);
    let mut old = closures_of(cx, d);
    // The functions generators are as values (`gen_value.rs`) belong to no body, but the body that
    // named one first made it, and makes it again.
    let made = crate::body::recheck::generator_values_in(cx, d);
    (cx.generator_values).retain(|_, (c, _)| !made.contains(c));
    old.extend(made);
    if !old.is_empty() {
        for &c in &old {
            cx.thaw_def(c);
            cx.unit_glue.insert(c);
        }
        // Listed again as they are made again (`Ctx::redefine_closure`).
        let set: FxHashSet<DefId> = old.iter().copied().collect();
        cx.fn_defs.retain(|f| !set.contains(f));
        crate::body::recheck::reuse_closures(cx, &old);
    }
    reset(cx);
    match cx.global(d) {
        Some(_) => crate::body::ensure_global(cx, d),
        None => crate::body::ensure_body(cx, d),
    }
    if old.is_empty() {
        return old;
    }
    let made = crate::body::recheck::drop_unmade_closures(cx, &old);
    let gone: Vec<DefId> = (old.into_iter().zip(made))
        .filter_map(|(c, made)| (!made).then_some(c))
        .collect();
    gone.iter().for_each(|c| {
        cx.unit_glue.remove(c);
    });
    gone
}

/// The closures the last check of function `d`'s body made: the closure literals of its body
/// and, transitively, of theirs.
fn closures_of(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let mut out: Vec<DefId> = vec![];
    let mut work = vec![d];
    while let Some(f) = work.pop() {
        let mut found = vec![];
        let mut closure = |e: &crate::hir::Expr| {
            if let crate::hir::ExprKind::Closure(c) = e.kind {
                found.push(c);
            }
        };
        match (cx.global(f), &cx.defs[f.0 as usize]) {
            (Some(g), _) => {
                (g.init.iter()).for_each(|e| crate::visit_ref::exprs_in(e, &mut closure))
            }
            (_, Some(crate::hir::Def::Fn(f))) => {
                crate::visit::exprs(&f.body.block, &mut closure);
            }
            _ => {}
        }
        for c in found {
            if c != d && !out.contains(&c) {
                out.push(c);
                work.push(c);
            }
        }
    }
    out
}

/// What `d` throws is asked while bodies are checked: a std body that is the program's glue
/// throws what the program's classes do, so it is checked first (and again, with the rest, in
/// [`check`]).
pub(crate) fn before_throws(cx: &mut Ctx, d: DefId) {
    if cx.units_stage == super::Stage::App
        && cx.unit_sums.declared_now
        && d.0 < cx.unit_base
        && !cx.unit_glue.contains(&d)
        && (cx.glue_bodies.contains(&d)
            || cx.fn_sites.seeds.std_catches.contains(&d)
            || (cx.unit_sums.proxy_bodies.contains(&d) && proxy_differs(cx, d)))
    {
        check_again(cx, d);
    }
}

/// Did std's stage check body `d`, which asked whether the program has `Proxy`, with another
/// answer than this program's (`FnCx::uses_proxy`, `proxy_in_std_stage`)?
fn proxy_differs(cx: &Ctx, d: DefId) -> bool {
    // The module from the unit's summary: a program asks this of each such body, and reading
    // their records would decode them all.
    let module = match cx.unit_sums.places.get(d.0 as usize) {
        Some(&(super::kind::FN, m)) => Some(m as usize),
        _ => cx.try_fn(d).map(|f| f.module),
    };
    let path = module
        .and_then(|m| cx.modules.get(m))
        .map(|m| m.path.as_str());
    let std_stage = path.is_some_and(crate::body::expr::proxy::proxy_in_std_stage);
    cx.loads_adt("Proxy") != std_stage
}
