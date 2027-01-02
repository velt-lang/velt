//! The entry point of a check that may use generated functions
//! (docs/internals/design/source-generators.md "Rounds"): [`check_generating`] returns the
//! program, or the instances that have no generated code yet for the driver to generate. Also
//! the thread every check runs on ([`on_sema_thread`]).

use velt_common::{Diagnostic, Diagnostics};

use crate::{check_on_current_thread, generated, hir, CheckOptions, SourceModule};
use crate::{FALLBACK_STACK_BUDGET, SEMA_STACK_BUDGET, SEMA_STACK_BYTES};

/// What [`check_generating`] gives: the program, or the instances of generated functions that
/// have no generated code yet (docs/internals/design/source-generators.md "Rounds").
#[derive(Debug)]
pub enum Checked {
    Program(Box<hir::Program>),
    Demand(generated::Demand),
    /// Nothing: each error the check reports was found in the program's own code before any
    /// generated code was read, so they are the program's whatever was generated for it
    /// (`crate::rounds::refused`).
    Refused,
    /// Code generated during the check needs a check of its own (`generated::phase`
    /// `needs_rewrite`): the driver checks again with everything generated so far.
    Again,
}

/// [`crate::check_with`] of a program that may use generated functions, with the code generated
/// for them so far (`gen`). With `generate`, the check asks the driver for the code of the
/// instances that have none and adds it to itself (docs/internals/design/source-generators.md
/// §6); without, or when that code needs a check of its own, it returns a [`Checked::Demand`]
/// (or [`Checked::Again`]) and the driver checks again with the code added. With `load`, std modules
/// the program did not load are added when the check finds them needed (`std_load`); without,
/// those stay out and their hooks are not checked.
pub fn check_generating(
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    gen: &generated::GenInput,
    sources: &[SourceModule],
    generate: Option<&generated::GenerateFn>,
    load: Option<crate::Loads>,
) -> (Option<Checked>, Diagnostics) {
    let args = generated::GenArgs {
        input: gen,
        sources,
        generate,
    };
    on_sema_thread(|budget| {
        check_on_current_thread(modules, root, opts, &[], Some(args), load, budget)
    })
}

/// [`check_generating`] that also keeps the check for the dev host when it can (`kept`): a
/// check that checked `modules` themselves gives a
/// [`crate::PendingKept`], for the driver to [`crate::PendingKept::adopt`] with `modules` and the
/// `StdLoads` of `load`.
#[allow(clippy::type_complexity)]
pub fn check_generating_kept(
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    gen: &generated::GenInput,
    sources: &[SourceModule],
    generate: Option<&generated::GenerateFn>,
    load: Option<crate::Loads>,
) -> ((Option<Checked>, Diagnostics), Option<crate::PendingKept>) {
    let args = generated::GenArgs {
        input: gen,
        sources,
        generate,
    };
    on_sema_thread(|budget| {
        let _request = crate::kept::request(modules);
        let out = check_on_current_thread(modules, root, opts, &[], Some(args), load, budget);
        (out, crate::kept::take())
    })
}

/// Give a new `Ctx` of a check the code generated so far (`gen`), and the driver's generator:
/// the generated modules given apart from the program's and those the generator made during
/// an earlier `Ctx` of the check are added to it (`Ctx::add_module`).
pub(crate) fn install<'m>(
    cx: &mut crate::ctx::Ctx<'m>,
    gen: Option<generated::GenArgs<'m>>,
    generator: Option<&'m generated::Generator<'m>>,
) {
    let Some(gen) = gen else {
        return;
    };
    let mut input = gen.input.clone();
    // std's unit in a check by units holds no generated module, not even one generated for a
    // std module's declarations: what it holds would then depend on what was built before
    // (`units::Order`). The app's copies of it get them, installed again for the app.
    let std_unit = cx.makes_unit();
    if !std_unit {
        add_sources(cx, Some(gen));
    }
    if let Some(generator) = generator {
        input.extend(generator.state.borrow().input.clone());
        for m in generator.kept().filter(|_| !std_unit) {
            add_generated(cx, m, &input);
        }
    }
    cx.gen.input = Some(std::rc::Rc::new(input));
    cx.gen.generate = generator;
}

/// Add generated module `m` (one of `input`'s) to `cx`, after the module it was generated for,
/// found by its path: a module's index is not the same in every context of a check. A std
/// module loaded on demand (`std_load`) is not in a fresh context: what was generated for one
/// waits until it is ([`add_waiting`]).
fn add_generated<'m>(
    cx: &mut crate::ctx::Ctx<'m>,
    m: &'m SourceModule,
    input: &generated::GenInput,
) {
    let Some(gm) = input.modules.iter().find(|gm| gm.path == m.path) else {
        return;
    };
    match cx.modules.iter().position(|d| d.path == gm.declaring) {
        Some(d) => _ = cx.add_module(m, d),
        None => cx.gen.waiting.push((m, gm.declaring.clone())),
    }
}

/// Add the generated modules that waited for the module they were generated for
/// ([`add_generated`]), when the check has loaded it by now.
pub(crate) fn add_waiting(cx: &mut crate::ctx::Ctx) {
    for (m, declaring) in std::mem::take(&mut cx.gen.waiting) {
        match cx.modules.iter().position(|d| d.path == declaring) {
            Some(d) => _ = cx.add_module(m, d),
            None => cx.gen.waiting.push((m, declaring)),
        }
    }
}

/// Add the generated modules given apart from the program's (`GenArgs::sources`) to `cx`, each
/// after the module it was generated for: in a fresh context ([`install`]), and in the app's
/// copies of std's unit in a check by units, which holds none.
fn add_sources<'m>(cx: &mut crate::ctx::Ctx<'m>, gen: Option<generated::GenArgs<'m>>) {
    let Some(gen) = gen else {
        return;
    };
    for m in gen.sources {
        add_generated(cx, m, gen.input);
    }
}

impl<'m> crate::ctx::Ctx<'m> {
    /// Add module `m`, a generated module made during the check (`generated::phase`), with the
    /// import targets of the module it was generated for (`declaring`): its index.
    pub(crate) fn add_module(&mut self, m: &'m SourceModule, declaring: usize) -> usize {
        let i = self.modules.len();
        self.modules.push(m);
        self.scopes.push(crate::ctx::ModuleScope {
            is_std: m.is_std,
            is_library: m.is_std || m.is_dependency(),
            ..Default::default()
        });
        let targets = self.import_targets[declaring].clone();
        self.import_targets.push(targets);
        self.lazy.add_module();
        i
    }
}

/// What the check gives when the driver's generator stopped it: nothing when the generator
/// failed (it reported why), [`Checked::Again`] when it made code this check could not add.
pub(crate) fn stopped(generator: Option<&generated::Generator>) -> Option<Option<Checked>> {
    let state = generator?.state.borrow();
    match (state.failed, state.restart) {
        (true, _) => Some(None),
        (false, true) => Some(Some(Checked::Again)),
        _ => None,
    }
}

/// The program of a check whose caller runs no generators: demand is an error at each call.
pub(crate) fn program_or_demand_error(
    out: Option<Checked>,
    mut diags: Diagnostics,
) -> (Option<hir::Program>, Diagnostics) {
    match out {
        Some(Checked::Program(p)) => (Some(*p), diags),
        Some(Checked::Again | Checked::Refused) => (None, diags),
        Some(Checked::Demand(d)) => {
            for r in &d.requests {
                diags.push(Diagnostic::error(
                    format!(
                        "`{}` is a generated function, and this command does not run generators",
                        d.functions[r.function].function
                    ),
                    r.at,
                ));
            }
            (None, diags)
        }
        None => (None, diags),
    }
}

/// `check(budget)` on a thread with sema's stack ([`crate::SEMA_STACK_BUDGET`]), or on this thread
/// with [`crate::FALLBACK_STACK_BUDGET`] when no thread can be made.
pub(crate) fn on_sema_thread<T: Send>(check: impl Fn(usize) -> T + Sync) -> T {
    use velt_common::give_up;
    let (token, behind) = (give_up::token(), velt_common::behind::now());
    std::thread::scope(|s| {
        let spawned = std::thread::Builder::new()
            .name("velt-sema".into())
            .stack_size(SEMA_STACK_BYTES)
            .spawn_scoped(s, || {
                velt_common::behind::starts(behind);
                give_up::go_on(token, || check(SEMA_STACK_BUDGET))
            });
        match spawned {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(_) => check(FALLBACK_STACK_BUDGET),
        }
    })
}
