//! Checking order: field defaults, module constants, parameter defaults, then every function
//! body. Bodies are checked on demand (`ensure_body`) because a `catch (e)` needs the thrown
//! types of the functions called in its `try`, which are only known once their bodies are.

use velt_common::Diagnostic;
use velt_syntax::ast;

use super::{literal_locals, promise_in_state, recheck, recursion, FnCx, Frame, LocalKind, Want};
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, FnSource, RetSource};
use crate::hir::{self, Def, DefId, ExprKind as H, TyId};
use crate::resolve::TyEnv;

#[path = "driver_fields.rs"]
mod fields;
#[path = "self_typed.rs"]
mod self_typed;
use self_typed::set_global_state;

pub(super) use fields::{check_field_defaults, field_init};

/// How many times a body is checked again for the types of its locals declared from literals
/// (`literal_locals`): one decision may let another local be decided.
const LITERAL_PASSES: usize = 3;

pub(crate) fn check_bodies(cx: &mut Ctx) {
    super::lazy_std::plan(cx);
    super::added_bodies::check_bodies_from(cx, 0);
    crate::timings::pass("expansive_types::check_early", || {
        crate::expansive_types::check_early(cx)
    });
    if cx.objects.endless {
        return;
    }
    finish_bodies(cx, 0);
}

/// What follows checking the bodies: deferred std reached, deferred returns, the checks of what
/// the bodies recorded. Also after the app's bodies in a check by units (`crate::units`).
pub(crate) fn finish_bodies(cx: &mut Ctx, from: u32) {
    crate::view_refusal::early_fills::decide(cx);
    // What the checked code refers to of the standard library's deferred definitions.
    super::recheck::once_done::check_left(cx);
    super::lazy_std::reach(cx);
    super::returns::check_deferred(cx);
    static_copy_uses(cx);
    super::once_errors::report_dropped(cx);
    crate::field_inference::report_errors(cx);
    super::expr::iface_from_object::check_unwraps(cx);
    super::inline_markers::check(cx, from);
}

/// The errors of copies of static methods (`Ctx::copy_diags`) that the program uses, each once.
/// Any other copy with one may still be called through a class held as `any`
/// (`expr::class_statics`), and stops there ([`stop_copy`]).
fn static_copy_uses(cx: &mut Ctx) {
    if cx.copy_diags.is_empty() {
        return;
    }
    let mut used: rustc_hash::FxHashSet<DefId> = rustc_hash::FxHashSet::default();
    loop {
        let before = used.len();
        for &(from, copy) in &cx.copy_uses {
            let live =
                from.is_none_or(|f| !cx.static_copy_of.contains_key(&f) || used.contains(&f));
            if live {
                used.insert(copy);
            }
        }
        if used.len() == before {
            break;
        }
    }
    let (mut seen, mut stopped) = (rustc_hash::FxHashSet::default(), used.clone());
    for (copy, d) in std::mem::take(&mut cx.copy_diags) {
        if !used.contains(&copy) {
            if stopped.insert(copy) {
                stop_copy(cx, copy);
            }
            continue;
        }
        let key = (
            format!("{:?}", d.labels.first().map(|l| l.span)),
            d.message.clone(),
        );
        if seen.insert(key) {
            cx.error(d);
        }
    }
}

/// The copy `copy` of a static method, which has an error the program doesn't see, ends the
/// program when it is called: `TypeError: `C.name` …`.
fn stop_copy(cx: &mut Ctx, copy: DefId) {
    let (never, str_) = (cx.ty.never, cx.ty.str_);
    // `Base.inc` for `Sub`: `Sub.inc`.
    let method = (cx.static_copy_of.get(&copy)).map(|&m| cx.fn_info(m).name.clone());
    let class = (cx.static_this.get(&copy)).and_then(|&d| cx.adt(d));
    let (Some(method), Some(class)) = (method, class.map(|a| a.name.clone())) else {
        return;
    };
    let method = method.rsplit('.').next().unwrap_or(&method);
    let Some(Def::Fn(f)) = &mut cx.defs[copy.0 as usize] else {
        return;
    };
    let span = f.span;
    let msg = format!(
        "TypeError: `{class}.{method}` of a class held as `any` is not supported yet (#5478)"
    );
    let e = |kind, ty| hir::Expr { kind, ty, span };
    let msg = e(H::Lit(hir::Lit::Str(msg)), str_);
    let stop = H::Call {
        callee: hir::Callee::Intrinsic(hir::Intrinsic::Panic),
        args: vec![msg],
    };
    let kind = hir::StmtKind::Expr(e(stop, never));
    f.body.block.stmts.insert(0, hir::Stmt { kind, span });
}

/// A checker for an expression outside any function body (defaults, constants).
pub(super) fn detached<'a, 'm>(
    cx: &'a mut Ctx<'m>,
    module: usize,
    generics: &[String],
) -> FnCx<'a, 'm> {
    let env = TyEnv::new(module, generics);
    let mut fcx = FnCx::new(cx, module, env, Frame::new(FnKind::Free, None));
    fcx.detached = true;
    fcx
}

/// Can values of type `t` be printed / formatted (`FnCx::printable`), checked outside a body?
pub(crate) fn printable(cx: &mut Ctx, t: TyId) -> bool {
    detached(cx, 0, &[]).printable(t)
}

/// Check a module-level constant (on first use or in declaration order).
pub(crate) fn ensure_global(cx: &mut Ctx, d: DefId) {
    let Some(g) = cx.global(d) else { return };
    let (state, unknown) = (g.state, g.ty == cx.ty.error);
    match state {
        BodyState::Unchecked if !self_typed::stays_unknown(cx, d) => {}
        BodyState::Done | BodyState::Unchecked => return,
        BodyState::InProgress => {
            if unknown || cx.rec.typing_in_part.contains(&d) {
                recheck::read_global(cx, d);
            }
            let Some(g) = cx.global(d) else { return };
            // Read in a function value of its own initializer (`const r: R = { m() { return r; } }`):
            // the function runs once the constant is initialized, as in Node, so the constant is
            // kept in the module state (a read before its initialization throws Node's
            // `ReferenceError`), of its written or inferred type.
            if cx.fn_value_depth > 0 && (g.ty != cx.ty.error || cx.typing_globals.contains(&d)) {
                if let DefInfo::Global(g) = &mut cx.info[d.0 as usize] {
                    g.stored = true;
                }
                return;
            }
            let span = g.span;
            // The function bodies being checked lead from the initializer back to the constant.
            let chain: Vec<String> = (cx.checking.iter())
                .map(|&f| {
                    let n = &cx.fn_info(f).name;
                    format!("`{}`", n.rsplit("::").next().unwrap_or(n))
                })
                .collect();
            let through = format!(" through {}", chain.join(" -> "));
            // Also through the functions a closure calls (`closure_error`): they run with it (#3310).
            if cx.fn_value_depth > 0 {
                let (name, how) = (g.name.clone(), if chain.is_empty() { "" } else { &through });
                let keyword = if g.mutable { "let" } else { "const" };
                cx.error(self_typed::needs_type(&name, keyword, how, span));
                cx.global_cycles += 1;
                return;
            }
            let what = match g.name.starts_with(crate::module_destructure::HIDDEN) {
                true => "this destructuring declaration".to_string(),
                false => format!("module constant `{}`", g.name),
            };
            let msg = match chain.is_empty() {
                false => format!("{what} depends on itself{through}"),
                true => "module-level constant refers to itself".to_string(),
            };
            cx.err(msg, span);
            cx.global_cycles += 1;
            return;
        }
    }
    let Some(g) = cx.global(d) else { return };
    let (module, qual, owner, mutable) = (g.module, g.qual_name.clone(), g.src.owner, g.mutable);
    // A `const` kept in module state from the start (`module_chunks`), like a `let`.
    let kept = g.stored;
    let (ann, init_expr, decl_span) = (g.src.ann, g.src.init, g.src.span);
    // `static table = new Map([["a", 1]])`: its type arguments come from the initializer.
    let lacks = |t: &ast::TypeExpr, e| crate::field_inference::lacks_args(cx, module, t, e);
    let ann = ann.filter(|t| owner.is_none() || !init_expr.is_some_and(|e| lacks(t, e)));
    set_global_state(cx, d, BodyState::InProgress);
    cx.literal_hosts.in_constants += 1;
    let depth = std::mem::take(&mut cx.fn_value_depth);
    let saved = std::mem::take(&mut cx.display_params);
    recheck::enter(cx);
    let mark = recheck::Mark::here(cx);
    let closures = (qual.clone(), cx.closure_counts.get(&qual).copied());
    // One of the root file's slots may await: its initializer runs in the generated `main`.
    let awaits = (cx.global(d)).is_some_and(|g| crate::module_scripts::awaits(cx, g));
    let mut fcx = detached(cx, module, &[]);
    fcx.f.is_async = awaits;
    fcx.f.top_level = awaits;
    fcx.fn_name = qual;
    fcx.owner = owner;
    fcx.any_uses.decided = fcx.cx.any_uses.get(&d).cloned().unwrap_or_default();
    fcx.decided_before(d);
    // Where its type is written, for the sites in it (`throws::promise_sites`).
    let written = ann.or(init_expr.and_then(crate::throws::written_init_type));
    if let (Some(w), DefInfo::Global(g)) = (written, &fcx.cx.info[d.0 as usize]) {
        let at = g.span;
        fcx.cx.note_written_type(at, w.span);
    }
    // A module `let` declared `weak` holds its target's slot (body/weak_globals.rs).
    let (ann, weak) = fcx.global_annotation(ann, module, (mutable, owner.is_some()));
    let ann = ann.map(|t| fcx.flat_type(t, decl_span).unwrap_or(t));
    if let (Some(t), DefInfo::Global(g)) = (ann, &mut fcx.cx.info[d.0 as usize]) {
        g.ty = t;
        g.weak = weak;
    }
    let made = fcx.cx.made_init(d, ann);
    let init = match (init_expr, ann) {
        _ if made.is_some() => made,
        // A closure created as its value throws into the sites of its written type, and what
        // its promises reject with goes there (`throws::fn_flows`, `throws::promise_sites`).
        (Some(e), Some(t)) => {
            let at = fcx.cx.global(d).map(|g| g.span);
            let site = at.and_then(|at| fcx.cx.store_site(at, t));
            let outer = fcx.set_target(site);
            let h = fcx.expr_coerce(e, t, super::weak_globals::init_want(weak));
            fcx.set_target(outer);
            if matches!(h.kind, hir::ExprKind::Closure(_)) {
                fcx.flow_into(&h, site);
            }
            Some(h)
        }
        (Some(e), None) => {
            self_typed::self_typed(&mut fcx, d, e);
            fcx.note_key_use(e, super::expr::KeyUse::Inferred);
            let h = fcx.untyped_global_init(e, mutable);
            self_typed::report_unknown(&mut fcx, d, h.ty);
            Some(h)
        }
        (None, Some(t)) if weak => Some(fcx.weak_global_null(t, decl_span)),
        // `let x: T | undefined;` and `static x: T | undefined;` start as `undefined`, as in
        // JavaScript.
        (None, Some(t))
            if (mutable || owner.is_some()) && crate::any_defaults::takes_undefined(fcx.cx, t) =>
        {
            let u = ast::Expr {
                id: ast::NodeId(u32::MAX),
                kind: ast::ExprKind::Lit(ast::Lit::Undefined),
                span: decl_span,
            };
            Some(fcx.expr_coerce(&u, t, Want::Move))
        }
        (None, _) => {
            let what = if owner.is_some() {
                "static fields must be initialized"
            } else if mutable {
                "a module-level `let` must be initialized"
            } else {
                "`const` declarations must be initialized"
            };
            fcx.cx.err(what, decl_span);
            None
        }
    };
    let any_found = std::mem::take(&mut fcx.any_uses.found);
    fcx.late_returns_done(d);
    fcx.flat_done(d);
    cx.fn_value_depth = depth;
    // Checked again with the uses of an `any` it found that take another type (`any_fallback`),
    // and the `catch`es of its closures that take an error (`late_returns`).
    if !any_found.is_empty() {
        cx.any_uses_found.insert(d, any_found);
    }
    let failed = mark.own_errors(cx);
    let any_uses = super::any_fallback::decide(cx, d, failed);
    let keys = super::expr::key_reads_decide(cx, d, failed);
    let again = super::late_returns::decide(cx, d, failed) || any_uses || keys;
    if again || super::flat_uses::decide(cx, d, failed) {
        mark.rollback(cx);
        recheck::leave_undone(cx);
        cx.display_params = saved;
        cx.literal_hosts.in_constants -= 1;
        set_global_state(cx, d, BodyState::Unchecked);
        return ensure_global(cx, d);
    }
    let ty = ann.or(init.as_ref().map(|i| i.ty)).unwrap_or(cx.ty.error);
    if let (Some(i), false) = (&init, cx.scopes[module].is_std) {
        cx.note_made_of(crate::extra_keys::named::Constant::Global(d), i, None);
    }
    // Kept as well when a function value in the initializer reads the constant.
    let mut stored = mutable || kept || cx.global(d).is_some_and(|g| g.stored);
    // A top-level constant that reads a module `let` (or a property of `globalThis`) holds
    // the value it had when Node evaluated the constant, once: evaluated at each use, it would
    // see later writes. Kept in the module state, it is evaluated in Node's order instead.
    if let (Some(i), false) = (&init, stored) {
        let top_level = !cx.modules[module].is_std;
        if top_level && ty != cx.ty.error && crate::module_state::reads_state(cx, i) {
            stored = true;
        }
    }
    // An object, array or map an `any` in the constant holds is changed through the `any`, which
    // no use of the constant shows (`ctx.m = v`, `const o = ctx.inner; o.x = 1`): evaluated at
    // each use, the change would go to an object of its own.
    if let (Some(i), false) = (&init, stored) {
        if !cx.modules[module].is_std && super::pure_init::boxes_object(cx, i) {
            stored = true;
        }
    }
    // A constant holding an `Atomic` is one word the program changes in place (atomics.md):
    // evaluated at each use, every use would change a new one. `new Atomic<T>(literal)` is
    // that word in the program's data instead, with no module state (a static atomic).
    let static_atomic = !mutable
        && owner.is_none()
        && init
            .as_ref()
            .is_some_and(|i| super::expr::static_atomic_init(cx, i));
    if let (Some(_), false) = (&init, stored || static_atomic) {
        if !cx.modules[module].is_std && ty != cx.ty.error && cx.holds_atomic(ty) {
            stored = true;
        }
    }
    if let (Some(i), false) = (&init, stored) {
        let name = cx.global(d).map(|g| g.name.clone()).unwrap_or_default();
        let cycles = cx.global_cycles;
        let mut own = Vec::new();
        super::pure_init::check_init(cx, &name, i, ty, &mut own);
        // A module `const` that is not a constant is evaluated once per process, as Node evaluates
        // it once (#802): kept in the module state instead of being an error. So is a function
        // from a call, whose identity shows. Only `check_init`'s own diagnostics go then: those
        // of the functions it calls (checked on the way) stay.
        let top_level = !cx.modules[module].is_std;
        let function = super::pure_init::has_call(i)
            && matches!(
                cx.ty.kind(ty),
                crate::hir::TyKind::FnPtr { .. } | crate::hir::TyKind::Closure(_)
            );
        // A constant that depends on itself stays an error (its value is never known).
        // So does one that is async: module state is initialized where nothing can await. One
        // that may throw is kept: an error it throws ends the process while the module state
        // is initialized, as Node stops at an error thrown while it evaluates a module.
        let cycle = cx.global_cycles != cycles || own.iter().any(|o| o.fatal);
        if top_level && (!own.is_empty() || function) && !cycle && ty != cx.ty.error {
            stored = true;
        } else {
            // A top-level constant whose type is already an error (reported where it arose)
            // would be module state otherwise: only an async initializer stays worth reporting.
            let errored = top_level && ty == cx.ty.error;
            let own = own.into_iter().filter(|o| o.fatal || !errored);
            cx.diags.extend(own.map(|o| o.diag));
        }
    }
    if stored && ty != cx.ty.error {
        promise_in_state(cx, d, ty, decl_span);
    }
    cx.display_params = saved;
    cx.literal_hosts.in_constants -= 1;
    if let DefInfo::Global(g) = &mut cx.info[d.0 as usize] {
        g.ty = ty;
        g.init = init;
        g.stored = stored;
        g.state = BodyState::Done;
    }
    super::once_errors::global_done(cx, d, mark.diags());
    recheck::leave_global(cx, d, closures);
    super::expr::finish_class_objects(cx);
}

/// Check `def`'s body now unless it is already checked or being checked. A body whose
/// inferred return type was needed before it was known is checked again (`body::recursion`).
pub(crate) fn ensure_body(cx: &mut Ctx, def: DefId) {
    crate::entries::take(cx, def);
    let f = cx.fn_info(def);
    if f.state != BodyState::Unchecked {
        return;
    }
    velt_common::stop::here();
    let Some(src) = f.source.get() else {
        cx.fn_info_mut(def).state = BodyState::Done;
        return;
    };
    let inferred = f.ret_source == RetSource::Body;
    // A copy of a static method (`collect::static_this`) reports only what the method's own
    // check doesn't.
    let copy_of = cx.static_copy_of.get(&def).copied();
    if let Some(m) = copy_of {
        ensure_body(cx, m);
    }
    cx.fn_info_mut(def).state = BodyState::InProgress;
    recheck::enter(cx);
    let mark = recheck::Mark::new(cx, def);
    let (mut fndef, recursive) = check_inferring(cx, def, src, &mark);
    // Locals declared from literals that the body uses as one integer type: checked again
    // with that type (`literal_locals`); each check may decide more of them.
    for pass in 0..super::any_fallback::PASSES {
        let literals = pass < LITERAL_PASSES && literal_locals::decide(cx, def);
        // And the uses of an `any` that take the type it remembers (`any_fallback`).
        let failed = mark.own_errors(cx);
        // And the `catch`es a later `return` lets take an error (`late_returns`).
        let late = super::late_returns::decide(cx, def, failed);
        let late = super::expr::key_reads_decide(cx, def, failed) || late;
        let again = super::any_fallback::decide(cx, def, failed) || literals || late;
        let late = late || !again && super::flat_uses::decide(cx, def, failed);
        if !again && !late {
            break;
        }
        mark.rollback_own(cx);
        // A `catch` that takes an error may give the result another type (`late_returns`), which
        // a call of the function in its own body has too.
        if inferred && (late || !recursive) {
            cx.fn_info_mut(def).ret_source = RetSource::Body;
        }
        (fndef, _) = check_inferring(cx, def, src, &mark);
    }
    literal_locals::finish(cx, def, mark.diags());
    if copy_of.is_some() {
        drop_repeated_diags(cx, def);
    }
    super::once_errors::body_done(cx, def, &mark);
    recheck::leave_body(cx, def, &mark, inferred);
    cx.defs[def.0 as usize] = Some(Def::Fn(fndef));
    cx.fn_info_mut(def).state = BodyState::Done;
    recheck::settle_throws(cx, def);
    super::expr::finish_class_objects(cx);
}

/// Checks `def`'s body; one that decides `def`'s result twice where the second check learns from
/// it: the body of a recursive function (`recursion`; whether it is), and a generator's, which is
/// then checked as if the result had been written (`yield_infer`). `mark`: the body's start.
fn check_inferring<'m>(
    cx: &mut Ctx<'m>,
    def: DefId,
    src: FnSource<'m>,
    mark: &recheck::Mark,
) -> (hir::FnDef, bool) {
    let f = cx.fn_info(def);
    let yields = f.is_generator && f.ret_source == RetSource::Body;
    let fndef = check_body(cx, def, src);
    let recursive = recursion::needs_second_pass(cx, def, mark);
    let again = recursive || yields && !cx.ty.has_error(cx.fn_info(def).ret);
    if !again {
        return (fndef, recursive);
    }
    if !recursive {
        mark.rollback_own(cx);
    }
    (check_body(cx, def, src), recursive)
}

/// The body of `d`, a function of module `m`: decoded when the loader kept it encoded
/// (`crate::lazy_bodies`).
pub(super) fn decl_body<'a>(m: &crate::SourceModule, d: &'a ast::FnDecl) -> DeclBody<'a> {
    match m.lazy_bodies.at(d.body.span.lo) {
        Some(lazy) if d.body.stmts.is_empty() => DeclBody::Decoded(lazy.block(m.file)),
        _ => DeclBody::Read(&d.body),
    }
}

impl<'m> FnCx<'_, 'm> {
    /// The body of the function being checked ([`FnCx::body_def`]); `None` without a source.
    pub(super) fn own_body(&self) -> Option<&ast::Block> {
        let f = self.cx.fn_info(self.body_def?);
        let source = f.source.get()?;
        Some(self.held_body.get_or_init(|| match source {
            FnSource::Decl(d) => decl_body(self.cx.modules[f.module], d),
            FnSource::Default(_, b) => DeclBody::Read(b),
        }))
    }
}

/// A function's body ([`decl_body`]).
#[derive(Clone)]
pub(crate) enum DeclBody<'a> {
    /// In its module's tree.
    Read(&'a ast::Block),
    /// Held by who asked for it.
    Decoded(std::sync::Arc<ast::Block>),
}

impl std::ops::Deref for DeclBody<'_> {
    type Target = ast::Block;

    fn deref(&self) -> &ast::Block {
        match self {
            DeclBody::Read(b) => b,
            DeclBody::Decoded(b) => b,
        }
    }
}

/// Drops the diagnostics of the body being checked at a place reported before (a static method's copy
/// repeats the method's errors, naming the subclass where the method names its own class).
/// The ones kept say which copy they come from.
fn drop_repeated_diags(cx: &mut Ctx, def: DefId) {
    let new = std::mem::take(&mut cx.diags);
    let place = |e: &Diagnostic| e.labels.first().map(|l| l.span);
    let note = super::expr::static_copy::copy_note(cx, def);
    for mut d in new {
        if !cx.all_diags().any(|e| place(e) == place(&d)) {
            if let Some(n) = note.as_ref().filter(|n| !d.notes.contains(n)) {
                d.notes.push(n.clone());
            }
            cx.diags.push(d);
        }
    }
}

fn check_body<'m>(cx: &mut Ctx<'m>, def: DefId, src: FnSource<'m>) -> hir::FnDef {
    let m = &cx.modules[cx.fn_info(def).module];
    let origin = if m.is_std {
        crate::timings::note_std_body(&cx.fn_info(def).name);
        "bodies: std"
    } else if m.is_dependency() {
        "bodies: packages"
    } else {
        "bodies: program"
    };
    crate::timings::own(origin, || check_body_timed(cx, def, src))
}

fn check_body_timed<'m>(cx: &mut Ctx<'m>, def: DefId, src: FnSource<'m>) -> hir::FnDef {
    velt_common::give_up::point();
    cx.checking.push(def);
    let in_return = std::mem::take(&mut cx.rec.in_return);
    let names = cx.fn_info(def).generics.names.clone();
    let saved = std::mem::replace(&mut cx.display_params, names);
    let asked = crate::units::asked::begin(cx);
    let fndef = velt_common::ice::noting(
        cx,
        |cx| check_fn(cx, def, src),
        |cx| velt_common::ice::Place {
            doing: "checking",
            name: cx.fn_info(def).name.clone(),
            span: cx.fn_info(def).name_span,
        },
    );
    crate::units::asked::end(cx, def, asked);
    cx.display_params = saved;
    cx.rec.in_return = in_return;
    cx.checking.pop();
    fndef
}

fn check_fn<'m>(cx: &mut Ctx<'m>, def: DefId, src: FnSource<'m>) -> hir::FnDef {
    // An unannotated override takes the result of the method it overrides.
    let declared = match cx.fn_info(def).ret_source {
        RetSource::Body => None,
        _ => Some(super::returns::ret_of(cx, def, cx.fn_info(def).name_span)),
    };
    let f = cx.fn_info(def).clone();
    if let FnSource::Decl(d) = src {
        cx.note_fn_length(d.sig.span, &d.sig.params);
    }
    let mut env = TyEnv::new(f.module, &f.generics.names);
    env.this_ty = f.this_type();
    if let FnSource::Decl(d) = src {
        cx.error_params(&d.sig, &mut env, None);
    }
    // An async body returns the promise's payload, which is also the HIR `ret` (the signature,
    // `FnInfo::ret`, and the type of a call stay `Promise<T>`); `None` while it is inferred.
    let body_ret = declared.map(|r| if f.is_async { cx.ty.async_result(r) } else { r });
    // A generator's body yields `T` of its declared `Generator<T>` and returns nothing; the HIR
    // `ret` stays the declared result (hir_encodings.md "Generators"). Without one, `T` is what
    // the `yield`s give (`yield_infer`).
    let yields = f.is_generator && declared.is_none();
    let yield_ty = f.is_generator.then(|| {
        cx.generator_result(f.ret)
            .and_then(|(_, a)| a.first().copied())
            .unwrap_or(cx.ty.error)
    });
    let frame_ret = if yield_ty.is_some() {
        Some(cx.ty.unit)
    } else {
        body_ret
    };
    let mut frame = Frame::new(f.kind, frame_ret);
    frame.is_async = f.is_async || f.is_async_gen;
    frame.top_level = f.is_async
        && f.module == cx.root
        && (f.name == "main" || f.name == velt_syntax::SCRIPT_MAIN)
        && f.name_span.lo == f.name_span.hi;
    frame.yield_ty = yield_ty;
    frame.infer_yields = yields.then(Default::default);
    if yield_ty.is_some() {
        let n = cx.generator_next_ty(f.ret);
        frame.next_ty = (!cx.ty.is_bottom(n)).then_some(n);
    }
    let enclosing_locals = cx
        .nested_locals
        .get(&def)
        .or_else(|| f.owner.and_then(|o| cx.nested_locals.get(&o)))
        .cloned()
        .unwrap_or_default();
    // Held to the end of the check, which asks for it again ([`FnCx::own_body`]).
    let held = match src {
        FnSource::Decl(d) => decl_body(cx.modules[f.module], d),
        FnSource::Default(_, b) => DeclBody::Read(b),
    };
    let body = &*held;
    frame.scopes[0].hi = match src {
        // A program's top level, whose last line may be one that is being typed (`face.`).
        FnSource::Decl(d) if velt_syntax::is_script_main(&d.sig.name) => u32::MAX,
        _ => body.span.hi,
    };
    let defaults = match src {
        FnSource::Decl(d) => d
            .sig
            .params
            .iter()
            .filter_map(|p| p.default.as_deref())
            .collect(),
        FnSource::Default(..) => vec![],
    };
    frame.assign_ends = super::assign_ends::assignment_ends(&body.stmts, defaults.clone());
    if f.returns_this() {
        let names = super::assigned::assigned_but_this(&body.stmts);
        frame.assigned_but_this = Some(names.into_keys().map(String::from).collect());
        frame.destructured_only = super::this_patterns::destructured_only(body);
    }
    let assigned = super::assigned::assigned_by_closures(&body.stmts, defaults);
    frame.closure_assigned = super::closure_assigned::owned(assigned);
    frame.record_writes = super::record_writes::record_writes(&body.stmts);
    let decided = cx.literal_types.get(&def).cloned().unwrap_or_default();
    let mut fcx = FnCx::new(cx, f.module, env, frame);
    fcx.literal.decided = decided;
    fcx.any_uses.decided = fcx.cx.any_uses.get(&def).cloned().unwrap_or_default();
    fcx.decided_before(def);
    fcx.bounds = f.generics.bounds.clone();
    fcx.constraints = f.generics.constraints.clone();
    fcx.fn_name = f.name.clone();
    fcx.owner = f.owner;
    fcx.body_def = Some(def);
    _ = fcx.held_body.set(held.clone());
    fcx.gated_body(def);
    fcx.static_this = fcx.cx.static_this.get(&def).map(|&this| {
        let method = fcx.cx.static_copy_of.get(&def).copied().unwrap_or(def);
        (this, fcx.cx.static_this[&method])
    });
    fcx.this_primitive = super::expr::primitive_this(fcx.cx, def);
    fcx.enclosing_locals = enclosing_locals;
    fcx.generic_arrow = fcx.cx.generic_arrow_fns.contains(&f.name_span);
    let params = fcx.declare_params(&f);
    let mut stmts = fcx.fn_never_prologue(src, &f);
    if let (FnKind::Ctor, FnSource::Decl(d)) = (f.kind, src) {
        fcx.ctor_begin(&f, d);
    }
    let diags_before = fcx.cx.diags.len();
    let sig_params = &crate::body::defaults::fn_sig_ast(src).params;
    if !f.is_generator {
        fcx.default_prologue(
            sig_params
                .iter()
                .zip(&f.params)
                .map(|(p, q)| (&p.name, p.default.as_deref(), p.optional, Some(&p.ty), q.ty)),
            &mut stmts,
        );
    }
    fcx.flat_names(
        sig_params.iter().map(|p| p.name.name.as_str()),
        &|u| u.of_fn(sig_params.iter().filter_map(|p| p.default.as_deref()), body),
        &mut stmts,
    );
    fcx.destructure_params(
        sig_params
            .iter()
            .map(|p| (&p.name, p.pattern.as_deref(), p.optional)),
        &mut stmts,
    );
    fcx.stmts_into(&body.stmts, &mut stmts);
    fcx.generated_placeholder(src, &f, &mut stmts);
    let mut block = hir::Block {
        stmts,
        value: None,
        span: body.span,
    };
    fcx.reused_assign_targets(&mut block);
    if f.kind == FnKind::Ctor {
        fcx.check_ctor(def, &f, &block);
    }
    if yields {
        fcx.inferred_gen_ret(def, &mut block);
    }
    let frame_ret = match frame_ret {
        Some(r) => r,
        None => fcx.inferred_fn_ret(def, &mut block),
    };
    let written = crate::body::defaults::fn_sig_ast(src).ret.is_some();
    fcx.check_returns(&f.name, frame_ret, f.name_span, &mut block, false, written);
    // A method that hands back its receiver returns nothing (`crate::hand_back`).
    let hands_back = crate::hand_back::hands_back(fcx.cx, def);
    if hands_back {
        fcx.hand_back_returns(&mut block);
    }
    fcx.wrap_adopted(&mut block);
    fcx.drop_unread_wholes(&fcx.f.typed_cases, &mut block);
    fcx.cx.drop_same_widenings(&mut block);
    super::stored_all::inline_stored_joins(fcx.cx, f.is_async, &mut block);
    super::tuple_cast_reads::copy_where_read(fcx.cx, &mut block);
    // The body lives through lowering: no room beyond its statements (#5249).
    block.stmts.shrink_to_fit();
    fcx.rec_frame_scopes();
    fcx.finish_using_shares();
    fcx.note_refused_facts(diags_before);
    let frame = std::mem::replace(&mut fcx.f, Frame::new(f.kind, None));
    let any_found = std::mem::take(&mut fcx.any_uses.found);
    fcx.late_returns_done(def);
    fcx.flat_done(def);
    let found = fcx.literal_take();
    cx.literal_found.insert(def, found);
    if !any_found.is_empty() {
        cx.any_uses_found.insert(def, any_found);
    }
    let info = cx.fn_info_mut(def);
    info.local_kinds = frame.kinds;
    info.soft_moves = frame.soft_moves;
    super::expr::set_throw_srcs(cx, def, frame.uncaught);
    hir::FnDef {
        name: f.name.clone(),
        generics: f.generics.len() as u32,
        params,
        ret: match hands_back {
            true => cx.ty.unit,
            false => body_ret.unwrap_or(frame_ret),
        },
        is_async: f.is_async || f.is_async_gen,
        is_generator: f.is_generator,
        // A function's `this` parameter is no method's receiver.
        self_ty: f
            .this
            .as_ref()
            .filter(|_| !f.has_this_param())
            .map(|t| t.ty),
        captures: vec![],
        shares_captures: false,
        let_go: vec![],
        body: hir::Body {
            locals: frame.locals,
            block,
        },
        throws: None,
        span: f.span,
    }
}

impl FnCx<'_, '_> {
    /// `this` and the declared params as the first locals of the body.
    fn declare_params(&mut self, f: &crate::defs::FnInfo) -> Vec<hir::Param> {
        let mut params = vec![];
        if let Some(t) = &f.this {
            let l = self.new_local("this", t.ty, false, f.name_span, LocalKind::This);
            self.f.scopes[0].names.insert("this".into(), l);
            params.push(hir::Param {
                local: l,
                ty: t.ty,
                mode: t.mode,
            });
        }
        for p in &f.params {
            // `mutable` is set when the body assigns or modifies the param (`mark_mutated`).
            let l = self.new_local(&p.name, p.ty, false, p.span, LocalKind::Param);
            if let Some(crate::defs::FnSource::Decl(d)) = f.source.get() {
                let written = d.sig.params.iter().find(|q| q.name.name == p.name);
                self.note_marks(l, written.map(|q| &q.ty), None);
            }
            self.f.scopes[0].names.entry(p.name.clone()).or_insert(l);
            self.rec_local_decl(l);
            params.push(hir::Param {
                local: l,
                ty: p.ty,
                mode: p.mode,
            });
        }
        if let Some(crate::defs::FnSource::Decl(d)) = f.source.get() {
            self.rec_predicate(d.sig.ret.as_ref());
        }
        params
    }

    /// The result of function `def` inferred from its checked body `block`, recorded as its
    /// signature (`Promise<T>` for an async function).
    fn inferred_fn_ret(&mut self, def: DefId, block: &mut hir::Block) -> hir::TyId {
        let ret = self.finish_inferred_ret(block);
        let sig = if self.f.is_async {
            self.cx.ty.promise(ret)
        } else {
            ret
        };
        let info = self.cx.fn_info_mut(def);
        info.ret = sig;
        info.ret_source = RetSource::Known;
        ret
    }
}
