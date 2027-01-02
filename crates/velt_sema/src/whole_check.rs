//! One check of a program on the current thread ([`check_on_current_thread`]): the source rewrites
//! and scans, std's unit where the check goes by units, then the rounds (`crate::rounds`) and the
//! program built from the last one's context.

use super::*;

pub(crate) fn check_on_current_thread(
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    recovered: &[(usize, &str)],
    gen: Option<generated::GenArgs>,
    loads: Option<Loads>,
    stack_budget: usize,
) -> (Option<Checked>, Diagnostics) {
    timings::start();
    if opts.units {
        units::forget_refusal();
    }
    let mut out = timings::pass("check", || {
        script_locals::check(modules, root, |m| {
            class_views::check(m, |m| {
                check_timed(m, root, opts, recovered, gen, loads, stack_budget)
            })
        })
    });
    error_arguments::merge(&mut out.1);
    timings::finish();
    // Errors of the program's own bodies are the same with its packages checked beside it.
    let settled = matches!(out.0, Some(Checked::Refused));
    if opts.units && !settled && out.1.iter().any(|d| d.is_error()) {
        units::at::check_again_for_errors();
    }
    if opts.units {
        ctx::def_table::report();
        ctx::def_table::decoded::report();
    }
    out
}

/// [`check_on_current_thread`], its passes timed (`timings`).
pub(crate) fn check_timed(
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    recovered: &[(usize, &str)],
    gen: Option<generated::GenArgs>,
    loads: Option<Loads>,
    stack_budget: usize,
) -> script_locals::Checked {
    let mut renamed = rustc_hash::FxHashSet::default();
    let check = |renamed: &mut rustc_hash::FxHashSet<String>| {
        check_renaming(
            modules,
            root,
            opts,
            recovered,
            gen,
            loads,
            stack_budget,
            renamed,
        )
    };
    let mut out = check(&mut renamed);
    // One of packages that aren't served over std's unit is made whole, and a program starts from it.
    if units::over::end() {
        renamed.clear();
        out = check(&mut renamed);
    }
    // A parameter `param_copies` renamed is shown by its own name.
    param_copies::source_names(&mut (out.0).1, &renamed);
    out
}

/// [`check_timed`], with the parameters `param_copies` renamed put in `renamed`.
#[allow(clippy::too_many_arguments)]
fn check_renaming(
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    recovered: &[(usize, &str)],
    gen: Option<generated::GenArgs>,
    loads: Option<Loads>,
    stack_budget: usize,
    renamed: &mut rustc_hash::FxHashSet<String>,
) -> script_locals::Checked {
    // Outlives every `Ctx` below, with the modules the driver generates during the check.
    let generator = gen.and_then(|g| g.generate).map(generated::Generator::new);
    let input = modules;
    if opts.std_stubs && error_message::may_have_getters(input) {
        error_message::refuse_unit();
        return ((None, vec![]), Default::default());
    }
    // With std's unreached modules as stubs, what the rewrites read of std comes from the facts
    // kept with std's unit; without them the check is refused (`CheckOptions::std_stubs`).
    let std_facts = match opts.std_stubs {
        true => match units::std_facts::path(opts).and_then(|p| units::std_facts::read(&p)) {
            Some(f) => Some(f),
            None => {
                units::refuse_stubs("no facts of std kept for these sources");
                return ((None, vec![]), Default::default());
            }
        },
        false => None,
    };
    let rewrite_start = std::time::Instant::now();
    let rewritten = source_rewrites::of(modules, root, std_facts.as_ref());
    // What `call_sigs` reads std's function names from (`units::std_facts::of`).
    let call_sigs_input = rewritten.call_sigs_input(input);
    let modules = rewritten.modules(input);
    let (brands, global_ns) = (&rewritten.brands, &rewritten.global_ns);
    let (lifted, overloaded) = (&rewritten.lifted, &rewritten.overloaded);
    let closures = &rewritten.closures;
    if let Some(c) = &rewritten.copied {
        renamed.extend(c.renamed.iter().cloned());
    }
    let Some(root_mod) = modules.get(root) else {
        let d = Diagnostic::error("no root module to check", Span::DUMMY);
        return ((None, vec![d]), Default::default());
    };
    timings::record("source rewrites", rewrite_start.elapsed());
    let source_scans::Found {
        null_proto,
        ctor_reads,
        record_accessors,
        gen_throw,
        void_members_kept: voids,
        in_keys,
    } = timings::pass("source scans", || source_scans::program(modules));
    // What a kept check's reload compares with the edited program's: `kept_probe` stops here.
    let facts = kept_probe::wants_facts(input).then(|| {
        let lifted = lifted
            .as_ref()
            .map(|l| (&l.local_fns, &l.all_fns, &l.unsafe_fns));
        // (The members' code is the edited function's: a reload gives it the new one.)
        let of = |g: &nested_closures::ClosureGroup| {
            let places = (g.name_spans.clone(), g.arrow_spans.clone());
            (g.names.clone(), places, g.captures.clone())
        };
        let closures = (closures.as_ref()).map(|c| {
            let groups: Vec<_> = c.groups.iter().map(of).collect();
            (&c.diags, &c.kept, groups)
        });
        let rest: [&dyn std::fmt::Debug; 16] = [
            &null_proto,
            &ctor_reads,
            &record_accessors,
            &(gen_throw, voids, &in_keys),
            &rewritten.diags,
            &global_ns,
            &rewritten.ns_private,
            &rewritten.alias_blocked,
            &lifted,
            &overloaded.as_ref().map(|o| &o.found.methods),
            &brands,
            &rewritten.global_props,
            &rewritten.chunks.promoted,
            &rewritten.asserted.rmw,
            &closures,
            &root,
        ];
        std::sync::Arc::new(kept_reload::Facts::of(modules, &rest))
    });
    let groups = closures.as_ref().map_or(&[][..], |c| &c.groups);
    if kept_probe::probed(facts.as_ref(), modules, groups) {
        return ((None, vec![]), Default::default());
    }
    let answers = facts
        .as_ref()
        .map(|_| source_answers::OfModule::each(modules));
    let answers = std::sync::Arc::new(answers.unwrap_or_default());
    // What a round found it needed once it was too late to demand or check it.
    let assumed = std::cell::RefCell::new(body::lazy_std::Assumed::default());
    // A check by units with std as a check of its own (`units::stage2`): the stage the next
    // round checks, and std's frozen unit the app's rounds start from.
    let stage = std::cell::Cell::new(units::Stage::Both);
    // std's modules first, which std's unit is checked over alone, then the app's.
    let mut order = (opts.units && units::stage2()).then(|| units::Order::of(modules, root));
    let found = [null_proto, record_accessors, ctor_reads, gen_throw, voids];
    // Where std's unit is kept on disk (`units::disk`), unless the program shapes std's stage.
    let digests = units::disk::Digests::default();
    let path = |order: &Option<units::Order>| {
        let shaped =
            || units::disk::shaped_by_program(input, brands, global_ns, std_facts.as_ref());
        order.as_ref().filter(|_| !shaped())?;
        units::disk::path(opts, voids, modules, &digests)
    };
    let mut disk = path(&order);
    // No check waits for the unit with the program's packages to be made: until it is on disk
    // they are checked with the program, over std's unit.
    let packages = |o: &Option<units::Order>| o.as_ref().is_some_and(|o| o.has_packages(modules));
    let kept = disk.as_ref().is_some_and(|p| p.is_file());
    if packages(&order) && units::at::making() {
        disk.iter().for_each(|p| units::made::makes_packages(p));
    }
    if packages(&order) && !kept && !units::at::making() {
        disk.iter().for_each(|p| units::made::miss_packages(p));
        let part =
            (disk.as_ref()).and_then(|all| units::disk::part(all, opts, voids, modules, &digests));
        // What is left outside the unit is the program's then, and may shape what is in it.
        order = order.map(|_| units::Order::of(modules, root));
        disk = path(&order).filter(|_| part.is_some());
        match (&part, &disk) {
            (Some(part), Some(_)) => units::at::units_say(format_args!(
                "a unit on disk has {} modules of the program's packages: the others are checked with it",
                part.len()
            )),
            _ => {
                units::at::units_say(format_args!(
                    "no unit on disk with the program's packages: checked over std's unit"
                ));
                units::at::leave_out_packages();
                order = order.map(|_| units::Order::of(modules, root));
                disk = path(&order);
            }
        }
    }
    // A check without units is one made in the middle of another (std's error table, a generator).
    if opts.units {
        units::at::note_packages(packages(&order));
    }
    if opts.std_stubs && disk.is_none() {
        units::refuse_stubs("std's unit is not this program's");
        return ((None, vec![]), Default::default());
    }
    let std_snap: std::cell::RefCell<Option<ctx::Ctx>> = Default::default();
    // The bytes of std's unit when it is on disk (loaded or kept): the app's first round takes
    // `std_snap` itself, and a later one decodes these again instead of copying it.
    let std_bytes: std::cell::RefCell<Option<units::disk::OnDisk>> = Default::default();
    // What the program calls and reads that a body of a unit before it asks (`units::asked`): in the
    // unit's own check nothing.
    let ask_of_program = |cx: &mut ctx::Ctx| {
        #[cfg(test)]
        let all = opts.units && units::codec::hook::program_facts();
        #[cfg(not(test))]
        let all = false;
        let of = |found: bool| all || found && cx.units_stage != units::Stage::Std;
        cx.gen_throw = of(gen_throw);
        cx.void_members_kept = of(voids);
        cx.objects.null_proto_records = of(null_proto);
        cx.objects.record_accessors = of(record_accessors);
        cx.objects.ctor_reads = of(ctor_reads);
    };
    // What every context of this check holds of the program, which a unit does not save
    // (`units::codec::unit`'s `skip`): the rewrites' facts, the generator, the loads. Installed in
    // a fresh context and in std's unit loaded from disk.
    let install = on_cx(|cx| {
        if opts.eager_std {
            cx.lazy.on = false;
        }
        cx.units = opts.units;
        cx.wasm32 = opts.wasm32;
        cx.library = opts.library;
        cx.whole_panics = opts.whole_panics;
        cx.lazy.jit = opts.jit;
        cx.lazy.supervised = opts.supervised;
        cx.lazy.regex_images = opts.regex_images;
        cx.lazy.check_only = opts.check_only;
        std_known::install(cx, loads, opts, (input, brands, global_ns, found));
        generating::install(cx, gen, generator.as_ref());
        cx.stack_budget = stack_budget;
        // A check that keeps itself records its bodies, for the kept check to check them again.
        cx.body_records = kept::wanted(input).then(Default::default);
        cx.for_reload.source_facts = facts.clone();
        cx.for_reload.answers = answers.clone();
        rewritten.install(cx, std_facts.as_ref());
        ask_of_program(cx);
        cx.in_keys = in_keys.clone();
        cx.recovered = (recovered.iter())
            .map(|&(m, src)| (m, collect::exports::words(src)))
            .collect();
    });
    // The rewrites' diagnostics: the program's, taken by the app's copy, not by std's unit.
    let rewrite_diags = on_cx(|cx| {
        rewritten.note_diags(cx);
    });
    // The unit with the packages is made over std's finished one where it can be (`units::over`): `over` is where
    // it goes, and what follows loads std's.
    let mut over = None;
    if units::over::wanted() && packages(&order) && units::at::making() && !kept {
        let alone = units::disk::path(opts, voids, &[], &digests)
            .filter(|p| p.is_file() || units::over::forced());
        if let (Some(alone), Some(all)) = (alone, disk.clone()) {
            order = order.map(|o| o.over_std(modules));
            over = Some(all);
            disk = Some(alone);
        }
    }
    // std's unit from disk, with the program's facts installed as in a fresh context. Its AST
    // lives as long as the process: the program built from the check keeps references to it.
    let loaded_std = match (&disk, order.take()) {
        (Some(path), Some(o)) => {
            // The arena of a unit that loads is never freed: left as the raw pointer it is read
            // through, so the box is not moved while the context borrows from it.
            let arena = Box::into_raw(Box::<units::codec::Arena>::default());
            // SAFETY: `arena` is the box made above, alive for the load and, when the unit
            // loads, for the rest of the process.
            let loaded = unsafe { units::disk::load(path, &*arena, &o.std_modules(modules)) };
            let why = match (&loaded, path.exists()) {
                (Some(_), _) => "std's check read keys the program writes".into(),
                (None, true) => "std's unit on disk does not load".into(),
                (None, false) => units::disk::missing(found),
            };
            let missed = loaded.is_none();
            // A unit whose check read the program's direct writes is not this program's.
            let loaded = loaded.filter(|(cx, ..)| !units::disk::direct_writes_differ(cx, brands));
            match loaded {
                Some((mut cx, at, bytes)) => {
                    *std_bytes.borrow_mut() = Some(bytes);
                    let o = o.reorder_std(&at);
                    // std's stage first: `install` adds no generated module to std's unit.
                    cx.units_stage = units::Stage::Std;
                    install(&mut cx);
                    units::remap_module_facts(&mut cx, &|m| o.in_std(m));
                    cx.unit_base = cx.defs.len() as u32;
                    order = Some(o);
                    Some(cx)
                }
                None => {
                    // SAFETY: a unit that does not load gives no context, and one refused
                    // above was dropped there, so nothing borrows the arena: the box made above
                    // is taken back and dropped, with whatever nodes it decoded.
                    drop(unsafe { Box::from_raw(arena) });
                    if opts.std_stubs {
                        if missed {
                            units::made::miss(path);
                        }
                        units::refuse_stubs(&why);
                        return ((None, vec![]), Default::default());
                    }
                    order = Some(o);
                    None
                }
            }
        }
        (_, o) => {
            order = o;
            None
        }
    };
    let rounds = timings::Rounds::default();
    // What the first round that asked found out about views (`view_refusal/early.rs`).
    let found_views = std::cell::RefCell::new(None);
    let new_cx = |round: &'static str,
                  held_borrows: bool,
                  seeds: &throws::FnTypeSeeds,
                  last: bool,
                  views: &union_views::Families| {
        rounds.start(round);
        let from_std = match stage.get() {
            units::Stage::App => timings::pass("units: copy std", || {
                match (std_bytes.borrow_mut().as_mut(), &order) {
                    (Some(bytes), Some(o)) => Some(match std_snap.borrow_mut().take() {
                        Some(cx) => cx,
                        None => {
                            let mut cx = bytes.decode(o.std_modules(modules));
                            cx.units_stage = units::Stage::Std;
                            install(&mut cx);
                            units::remap_module_facts(&mut cx, &|m| o.in_std(m));
                            cx.unit_base = cx.defs.len() as u32;
                            cx
                        }
                    }),
                    _ => std_snap.borrow().clone(),
                }
            }),
            _ => None,
        };
        let fresh = from_std.is_none();
        let mut cx = match (from_std, &order) {
            (Some(cx), _) => cx,
            (None, Some(o)) if stage.get() == units::Stage::Std => {
                ctx::Ctx::over(o.std_modules(modules), 0)
            }
            (None, _) => ctx::Ctx::new(modules, root),
        };
        cx.units_stage = stage.get();
        if !fresh {
            cx.union_views.assumed = views.clone();
            cx.fn_sites.reseed(seeds.clone(), last);
            cx.held_borrows = held_borrows;
            // The app's modules after std's unit, with what the rewrites found of them.
            if let Some(o) = &order {
                if o.has_packages(modules) {
                    cx.note_package_vars();
                }
                o.add_app(&mut cx, modules);
                let base = o.app_base(&cx);
                ask_of_program(&mut cx);
                cx.global_props = rewritten.global_props.clone();
                cx.objects.brands = brands.clone();
                cx.ns_private = rewritten.ns_private.clone();
                cx.global_namespaces = global_ns.clone();
                overloads::note(&mut cx, overloaded.as_ref(), std_facts.as_ref());
                cx.recovered = (recovered.iter())
                    .map(|&(m, src)| (m, collect::exports::words(src)))
                    .collect();
                units::remap_module_facts(&mut cx, &|m| o.in_app(m, base));
                rewrite_diags(&mut cx);
                // The generated modules std's unit lacks, as a fresh context gets them: those
                // handed in apart, and the earlier rounds' with their instances (else made again).
                generating::install(&mut cx, gen, generator.as_ref());
            }
        }
        if fresh {
            cx.units_stage = stage.get();
            install(&mut cx);
            body::lazy_std::assume(&mut cx, &assumed.borrow());
            cx.union_views.assumed = views.clone();
            cx.fn_sites = throws::FnSites::new(seeds.clone(), last);
            cx.held_borrows = held_borrows;
            if stage.get() != units::Stage::Std {
                rewrite_diags(&mut cx);
            }
        }
        rounds::assume(&mut cx, &assumed.borrow());
        if let (true, Some(o), units::Stage::Std) = (fresh, &order, stage.get()) {
            units::remap_module_facts(&mut cx, &|m| o.in_std(m));
        }
        let cx_root = cx.root;
        cx.views_early = view_refusal::early::Early::after(found_views.take());
        #[cfg(test)]
        units::codec::hook::assume_facts(&mut cx);
        let entry = timings::pass(round, || analyze(&mut cx, cx_root, root_mod, opts));
        found_views.replace(cx.views_early.found());
        global_this::drop_site_errors(&mut cx);
        rewritten.check_overloads(&mut cx);
        std_load::report_added(&mut cx);
        body::expr::species::in_source_order(&mut cx.diags);
        (cx, entry)
    };
    // A check with error-set variables that reports anything is checked again without them,
    // for its diagnostics (`FnSites::doubted`); not one that refuses script variables it then
    // moves into `main`, which is checked again anyway (`script_locals`).
    let given = rewritten.diags.len() + closures.as_ref().map_or(0, |c| c.diags.len());
    let doubt = |cx: &ctx::Ctx| {
        let moves = script_locals::moves_more(cx, &cx.modules[cx.root].ast);
        cx.diags.len() > given && !moves && !throws::first_check_only()
    };
    // The check checked again, kept while that one runs: when that one reports an error this
    // one did not, this one's diagnostics stay the program's (`throws::adds_errors`).
    if opts.units && units::stage2() {
        // The facts kept in the directory of units say that std's own unit is there too. With only
        // one `with_packages` there, as a toolchain has std's, every program without those packages
        // would look for it there and find none.
        let facts_stay = |with_packages: bool| {
            let std_alone = || units::disk::path(opts, voids, &[], &digests);
            !with_packages || std_alone().is_some_and(|p| p.is_file())
        };
        let std_cx = match loaded_std {
            Some(cx) => {
                // Loaded by a check of all of std: the facts kept with the unit are missing or
                // damaged, or the check would have had stubs.
                if !opts.std_stubs && facts_stay(packages(&order)) {
                    let methods = overloaded.as_ref().and_then(|o| o.std_methods.as_ref());
                    units::std_facts::keep(opts, call_sigs_input, input, methods);
                }
                cx
            }
            None => {
                stage.set(units::Stage::Std);
                let run = rounds::run(&new_cx, &|_: &ctx::Ctx| false, &assumed, false, None);
                let mut std_cx = match run {
                    Ok((cx, _, _)) => cx,
                    Err(stopped) => {
                        // Checked without the program, so no edit of it takes the errors away.
                        let ((_, diags), _) = &*stopped;
                        if packages(&order) && diags.iter().any(|d| d.is_error()) {
                            let why = "one of them has errors".to_string();
                            units::made::refuse(units::made::Refused::ForThem(why));
                        }
                        return *stopped;
                    }
                };
                // Packages whose own check found what the program would have to begin with.
                if order.as_ref().is_some_and(|o| o.has_packages(modules)) {
                    let found = units::fit::unknown_to_packages(&std_cx, &assumed.borrow());
                    if let Some(what) = found {
                        units::at::refuse_packages(format_args!("one of them {what}"));
                    }
                    if units::at::again() {
                        return ((None, vec![]), Default::default());
                    }
                }
                units::finish_std(&mut std_cx);
                let with_packages = packages(&order);
                if let Some(path) = disk.as_ref().filter(|_| units::made::keeps(with_packages)) {
                    let differs = units::disk::direct_writes_differ(&std_cx, brands);
                    if differs && with_packages {
                        let why = units::over::WRITES.into();
                        units::made::refuse(units::made::Refused::ForTheProgram(why));
                    }
                    if !differs {
                        *std_bytes.borrow_mut() = Some(units::disk::save(path, &std_cx));
                        // What a check with stubs of std's modules reads before the unit loads:
                        // this program changes nothing of std's rewrites (`shaped_by_program`).
                        // Not without the unit (a full disk), which checks would look for then.
                        if path.is_file() && facts_stay(with_packages) {
                            let methods = overloaded.as_ref().and_then(|o| o.std_methods.as_ref());
                            units::std_facts::keep(opts, call_sigs_input, input, methods);
                        }
                    }
                }
                std_cx
            }
        };
        if let Some(to) = &over {
            units::over::begin(&std_cx);
            *std_snap.borrow_mut() = Some(std_cx);
            stage.set(units::Stage::App);
            let ended = rounds::run(&new_cx, &|_: &ctx::Ctx| false, &assumed, false, None);
            // What a check of both together says of packages counts, also of their errors: this one may
            // know less.
            let made = match ended {
                Ok((cx, _, _)) => units::over::finish(cx, &assumed.borrow(), brands, to),
                Err(_) => Err("they have errors".into()),
            };
            if let Err(why) = made {
                units::over::refuse(&why);
            }
            return ((None, vec![]), Default::default());
        }
        // The program itself is nobody's to check now, nor its generators to run.
        if units::made::makes_only_packages() {
            return ((None, vec![]), Default::default());
        }
        *std_snap.borrow_mut() = Some(std_cx);
        stage.set(units::Stage::App);
    }
    units::take_late_errors();
    let (cx, entry, generated) = match rounds::run(
        &new_cx,
        &doubt,
        &assumed,
        !recovered.is_empty(),
        generator.as_ref(),
    ) {
        Ok(done) => done,
        Err(stopped) => {
            if opts.units {
                let ((out, diags), _) = &*stopped;
                units::note_late_errors(out.as_ref(), diags);
            }
            return *stopped;
        }
    };
    if order.as_ref().is_some_and(|o| o.has_packages(modules)) {
        if let Some(what) = units::fit::unknown_to_packages(&cx, &assumed.borrow()) {
            units::at::check_again(format_args!("it {what}"));
            return ((None, vec![]), Default::default());
        }
    }
    // Not with std as a unit of its own: a kept check reloads over the load's module order.
    let kept = (kept::wanted(input) && order.is_none()).then(|| kept::detach(cx.clone()));
    let checked = (modules.as_ptr(), modules.len());
    let wanted = class_views::wanted(&cx);
    let (program, diags) = program::build_checked(cx, entry, generated, opts.ends);
    if opts.ends {
        std::mem::forget((std_bytes.take(), std_snap.take()));
    }
    if let Some(kept) = kept {
        let stages = rewritten.into_stages();
        let loads = loads.map(|l| l.kept.id());
        let sources = gen.map_or(&[][..], |g| g.sources);
        let made = generator.map_or(vec![], generated::Generator::into_modules);
        kept::offer(
            kept,
            input,
            (sources, made),
            checked,
            stages,
            loads,
            assumed.borrow().clone(),
        );
    }
    ((Some(Checked::Program(Box::new(program))), diags), wanted)
}

/// `f`, a function of one check's contexts (their modules' lifetime fixed: a closure's own
/// parameter would get a lifetime of its own).
fn on_cx<'m, F: Fn(&mut ctx::Ctx<'m>)>(f: F) -> F {
    f
}
