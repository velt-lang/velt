//! std's functions whose bodies sema writes for the program (`hir::Program::glue_bodies`): a
//! dispatch over the program's classes (`String(x)`, `x + ""`, `x.constructor`,
//! `Object.prototype.toString` of an `any`, `speciesNew`), or a call through `any` made for the
//! program, which throws when the program's do (`throws::any_calls`). std's unit is checked before any of
//! those classes is known, so its copies dispatch over std's alone; the check of the program
//! checks the ones its code reaches again, over every class, as a whole-program check has them
//! (#2943). So are std's functions whose check asked something of the whole program that this
//! program answers otherwise ([`super::asked`]). The unit keeps their source for it ([`sources`]),
//! which it keeps of no other body of std's.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnSource};
use crate::hir::DefId;

/// The declarations, by address, whose bodies std's unit keeps: those of its functions that are
/// the program's glue or ask something of the program, and of those whose types name what their calls throw (a
/// `catch` variable's, a `Promise<T, E>`'s), which are the program's when it makes them throw
/// more (`Ctx::std_types_grown`). With packages in the unit, those of all their functions, classes
/// and interfaces: the passes over the program's own code read them as they read the program's
/// (`collect::static_this::uses_this`).
pub(super) fn sources(cx: &Ctx) -> FxHashSet<usize> {
    let package = |m: usize| !cx.modules[m].is_std;
    let of_packages = cx.info.iter().filter_map(|d| match d {
        DefInfo::Fn(f) if package(f.module) => f.source.get().map(address),
        DefInfo::Adt(a) if package(a.module) => a.decl.get().map(|d| std::ptr::from_ref(d).addr()),
        DefInfo::Iface(i) if package(i.module) => {
            i.decl.get().map(|d| std::ptr::from_ref(d).addr())
        }
        _ => None,
    });
    (cx.glue_bodies.iter())
        .chain(cx.unit_sums.typed_throws.keys())
        .chain(cx.unit_sums.asked.keys())
        .filter_map(|&d| cx.try_fn(d)?.source.get().map(address))
        .chain(of_packages)
        .collect()
}

/// Is `d` a function of std's unit whose body may be checked again for a program: glue, one that asked
/// something of the whole program, or one that gave a type the errors of its calls? No other is
/// ([`check_again`]), and what relies on a unit's body asks this (`ownership::by_program`).
pub(crate) fn may_check_again(cx: &Ctx, d: DefId) -> bool {
    cx.unit_sums.asked.contains_key(&d)
        || cx.glue_bodies.contains(&d)
        || cx.unit_sums.typed_throws.contains_key(&d)
}

impl Ctx<'_> {
    /// Library function `d`, whose body is being checked, dispatches over the program's classes: it is
    /// the program's glue.
    pub(crate) fn note_dispatch(&mut self, d: DefId) {
        self.glue_bodies.insert(d);
        if self.makes_unit() {
            self.unit_sums.dispatches.insert(d);
        }
    }
}

/// The program has more modules of std than when the bodies of `Ctx::unit_glue` were checked: those
/// that depend on it are to be checked again. A dispatch does, over the classes of those modules, and
/// so may what a body asked (`asked`). A body that is glue for its calls through `any` alone
/// does not: whether they throw is told by the program's own code (`throws::any_calls`).
fn forget_for_modules(cx: &mut Ctx, asked: &[DefId]) {
    let stays = |d: &DefId| {
        cx.glue_bodies.contains(d)
            && !cx.unit_sums.dispatches.contains(d)
            && asked.binary_search(d).is_err()
    };
    let mut kept: FxHashSet<DefId> = cx.unit_glue.iter().copied().filter(stays).collect();
    let closures: Vec<DefId> = kept.iter().flat_map(|&d| closures_of(cx, d)).collect();
    kept.extend(closures.into_iter().filter(|c| cx.unit_glue.contains(c)));
    cx.unit_glue = kept;
}

/// Where the declaration is whose body `source` has.
fn address(source: FnSource) -> usize {
    match source {
        FnSource::Decl(decl) => std::ptr::from_ref(decl).addr(),
        FnSource::Default(_, body) => std::ptr::from_ref(body).addr(),
    }
}

/// Check std's bodies that are the program's glue and that its code reaches, once the bodies of
/// the program (the definitions from `app` on) are checked. A body checked here may reach
/// others.
pub(super) fn check(cx: &mut Ctx, app: u32) {
    check_from(cx, app, true);
}

/// [`check`]; `again`: a body checked already is checked again when the walk loads more std
/// modules and it depends on them ([`forget_for_modules`]), else only the bodies the walk
/// reaches anew are. Whether any was checked.
fn check_from(cx: &mut Ctx, app: u32, again: bool) -> bool {
    let asked = super::asked::answered_otherwise(cx);
    let mut glue: Vec<DefId> = (cx.glue_bodies.iter())
        .chain(&cx.fn_sites.seeds.std_catches)
        .chain(&asked)
        .copied()
        .filter(|d| d.0 < app)
        .filter(|&d| !(super::at::trial_no_glue() && of_package(cx, d)))
        .collect();
    glue.sort();
    // The std modules the program loaded when the bodies checked so far were: a dispatch is
    // over the classes of those.
    let mut loaded = vec![];
    let mut any = false;
    // Nor what a check of one made before there was a walk ([`before_throws`]): with no walk to
    // tell which classes the program has, its dispatch is over every class of std, and reading it
    // would bring the program all of them.
    if again {
        cx.unit_glue.clear();
    }
    // The walk doesn't read what std's stage made of these bodies, which the program doesn't
    // have: it reads each once it is checked for the program, and goes on from there.
    let held: FxHashSet<DefId> = (glue.iter().copied())
        .filter(|d| !cx.unit_glue.contains(d))
        .collect();
    for &d in &glue {
        if held.contains(&d) {
            let of: Vec<DefId> = [vec![d], closures_of_read(cx, d)].concat();
            crate::body::lazy_std::note_replaced(cx, &of);
        }
    }
    crate::body::lazy_std::hold_bodies(cx, held);
    loop {
        let live = crate::body::lazy_std::units_live_set(cx);
        if again && cx.lazy.units_loaded_memo != loaded {
            loaded = cx.lazy.units_loaded_memo.clone();
            forget_for_modules(cx, &asked);
        }
        let reached: Vec<DefId> = (glue.iter().copied())
            .filter(|d| live.contains(d) && !cx.unit_glue.contains(d))
            .collect();
        if reached.is_empty() {
            crate::body::lazy_std::hold_bodies(cx, FxHashSet::default());
            return any;
        }
        any = true;
        // The walk is told of them once all are checked, and not after each: what it found so far
        // tells the next one which classes the program has.
        cx.units_walk.checked = Some(vec![]);
        for d in reached {
            check_again(cx, d);
        }
        let checked = cx.units_walk.checked.take().unwrap_or_default();
        crate::body::lazy_std::walk_bodies_again(cx, checked);
    }
}

/// [`check`] again once the generated phase has bound the instances of generated functions
/// (`generated::phase`): std's bodies the program reaches only through an instance's body (the
/// program's `deepEqual` calling std's generated `equalDynamic`) are live only then, as a
/// whole-program check reaches them only from the generated code it checks. Then what the bodies
/// checked here refer to, as `body::check_generated` does.
pub(crate) fn after_generated(cx: &mut Ctx) {
    if !cx.units || cx.makes_unit() {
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
    debug_assert!(
        cx.units_stage != super::Stage::App || may_check_again(cx, d),
        "ICE: `{}` is checked again, which its unit doesn't know may be",
        cx.fn_info(d).name
    );
    cx.thaw_def(d);
    cx.unit_glue.insert(d);
    let old = closures_of(cx, d);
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
    cx.fn_info_mut(d).state = BodyState::Unchecked;
    let before = cx.diags.len();
    crate::body::ensure_body(cx, d);
    // One checked a second time says again what it said the first (a package's error).
    let at = |e: &velt_common::Diagnostic| e.labels.first().map(|l| l.span);
    for e in cx.diags.split_off(before) {
        let said = |x: &velt_common::Diagnostic| x.message == e.message && at(x) == at(&e);
        if !cx.diags.iter().any(said) {
            cx.diags.push(e);
        }
    }
    if !old.is_empty() {
        let made = crate::body::recheck::drop_unmade_closures(cx, &old);
        for (c, made) in old.into_iter().zip(made) {
            if !made {
                cx.unit_glue.remove(&c);
            }
        }
    }
    // Here and not where it is asked for: a body is checked again on the way to another too
    // ([`before_throws`]). One checked a second time has at least what it had: a dispatch is over
    // the classes of more modules.
    let checked = [vec![d], closures_of(cx, d)].concat();
    match &mut cx.units_walk.checked {
        Some(all) => all.extend(checked),
        None => crate::body::lazy_std::walk_bodies_again(cx, checked),
    }
}

/// A function of the unit being checked makes closure `d`, of whose captures the move check knows
/// nothing. It is one the unit doesn't list ([`Ctx::of_unit`]) or one whose body has an error; the
/// first is a fault of the compiler: a variable that two such closures take over would be let go of
/// twice. A debug compiler stops; a released one checks the program again whole.
pub(crate) fn check_listed(cx: &Ctx, d: DefId) {
    if cx.of_unit(d) {
        return;
    }
    let name = cx.try_fn(d).map_or("?", |f| f.name.as_str());
    let what = format!("closure `{name}` is made by the program's unit, which doesn't list it");
    if cfg!(debug_assertions) && !unlisted_planted() {
        panic!("ICE: {what}");
    }
    super::refuse_stubs(&what);
}

/// A fault to plant in a debug compiler, which then goes on as a released one does
/// (`veltc/tests/units_unlisted.rs`): with `VELT_UNITS_UNLISTED` the closures made again after a
/// check was rolled back are not listed.
pub(crate) fn unlisted_planted() -> bool {
    static PLANTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(debug_assertions)
        && *PLANTED.get_or_init(|| std::env::var_os("VELT_UNITS_UNLISTED").is_some())
}

/// [`closures_of`], for the self-check of the walk alone, which reads no body otherwise.
fn closures_of_read(cx: &Ctx, d: DefId) -> Vec<DefId> {
    match crate::body::lazy_std::walk_check() {
        true => closures_of(cx, d),
        false => vec![],
    }
}

/// The closures the last check of function `d`'s body made: the closure literals of its body
/// and, transitively, of theirs.
fn closures_of(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let mut out: Vec<DefId> = vec![];
    let mut work = vec![d];
    while let Some(f) = work.pop() {
        let Some(crate::hir::Def::Fn(def)) = &cx.defs[f.0 as usize] else {
            continue;
        };
        let mut found = vec![];
        crate::visit::exprs(&def.body.block, &mut |e| {
            if let crate::hir::ExprKind::Closure(c) = e.kind {
                found.push(c);
            }
        });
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
        && !(super::at::trial_no_glue() && of_package(cx, d))
        && (cx.glue_bodies.contains(&d)
            || cx.fn_sites.seeds.std_catches.contains(&d)
            || super::asked::is_answered_otherwise(cx, d))
    {
        check_again(cx, d);
    }
}

/// Did std's stage check body `d`, which asked whether the program has `Proxy`, with another
/// answer than this program's (`FnCx::uses_proxy`, `proxy_in_std_stage`)?
pub(super) fn proxy_differs(cx: &Ctx, d: DefId) -> bool {
    // The module from the unit's summary: a program asks this of each such body, and reading
    // their records would decode them all.
    let module = match cx.unit_sums.places.get(d.0 as usize) {
        Some((super::kind::FN, m)) => Some(m as usize),
        _ => cx.try_fn(d).map(|f| f.module),
    };
    let path = module
        .and_then(|m| cx.modules.get(m))
        .map(|m| m.path.as_str());
    let std_stage = path.is_some_and(crate::body::expr::proxy::proxy_in_std_stage);
    cx.loads_adt("Proxy") != std_stage
}

/// TRIAL.
pub(crate) fn of_package(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_some_and(|f| !cx.modules[f.module].is_std)
}
