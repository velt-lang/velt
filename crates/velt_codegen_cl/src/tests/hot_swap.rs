//! `DevSession::reload` (docs/internals/design/hot-reload.md, phase 3) on hand-built versions of one
//! program: which edits swap and which restart, and that code already running (the first
//! version's `velt_main`) reaches the new code through direct calls, function addresses and a
//! pinned state machine's entry.

use velt_vir::vir::Ty::*;

use super::jit::{call_capturing, stub_symbols};
use super::*;
use crate::{DevSession, Reload};

/// One version of the test program.
#[derive(Clone)]
pub(super) struct Edit {
    /// What `answer` returns (plus `helper()`'s 100 when there is a helper).
    pub value: i64,
    /// `answer` takes an (unused) parameter: a signature change.
    pub param: bool,
    /// Fields of the `Point` layout `answer` uses.
    pub point_fields: u32,
    /// `velt_main` prints one more line: an edit of `main`.
    pub main_extra: bool,
    /// A new function `helper` that `answer` calls, inserted first (shifting every `FuncId`).
    pub helper: bool,
    /// `helper` takes what it returns.
    pub helper_takes: bool,
    /// What the pinned `task$poll` returns.
    pub poll: i64,
    /// `answer` takes the address of a function of std's with so many parameters, and there is a layout
    /// `Held` of so many fields.
    pub std: Option<(usize, u32)>,
}

pub(super) const V1: Edit = Edit {
    value: 1,
    param: false,
    point_fields: 1,
    main_extra: false,
    helper: false,
    helper_takes: false,
    poll: 7,
    std: None,
};

/// `answer`, `task` (returns `task$poll`'s address, like an async entry storing it in a future
/// header), `main`, which prints `answer()`, `(&answer)()` and `task()(0, 0)`, and
/// `velt_main`.
pub(super) fn program(e: &Edit) -> Program {
    numbered(e, false)
}

/// The same, where `poll_first` with other numbers: another build of the same sources has them.
fn numbered(e: &Edit, poll_first: bool) -> Program {
    let (mut pb, rt) = ProgramBuilder::new();
    let helper = e.helper.then(|| {
        pb.add(match e.helper_takes {
            true => same_fn("helper"),
            false => constant_fn("helper", 100),
        })
    });
    let early = poll_first.then(|| pb.add(poll_fn(e.poll)));
    let point = pb.agg(AggLayout {
        name: "Point".into(),
        size: 8 * e.point_fields,
        align: 8,
        fields: (0..e.point_fields).map(|i| (I64, 8 * i)).collect(),
    });
    let of_std = e.std.map(|(params, fields)| {
        pb.agg(AggLayout {
            name: "Held".into(),
            size: 8 * fields,
            align: 8,
            fields: (0..fields).map(|i| (I64, 8 * i)).collect(),
        });
        let mut fb = FuncBuilder::internal("_V3stdN4text", &vec![I64; params], I64);
        let b = fb.block();
        fb.term(b, Terminator::Return(int(5, I64)));
        pb.add(fb.finish())
    });
    let answer = pb.add(answer_fn(e, point, helper, of_std));
    let poll = early.unwrap_or_else(|| pb.add(poll_fn(e.poll)));
    let task = pb.add(task_fn(poll));
    let main = pb.add(main_fn(e, &rt, answer, task));
    pb.add(entry_fn(main));
    pb.p
}

fn constant_fn(symbol: &str, value: i64) -> Function {
    let mut fb = FuncBuilder::internal(symbol, &[], I64);
    let b = fb.block();
    fb.term(b, Terminator::Return(int(value.into(), I64)));
    fb.finish()
}

/// Returns the number it takes.
fn same_fn(symbol: &str) -> Function {
    let mut fb = FuncBuilder::internal(symbol, &[I64], I64);
    let b = fb.block();
    fb.term(b, Terminator::Return(copy_local(Local(0))));
    fb.finish()
}

fn answer_fn(e: &Edit, point: AggId, helper: Option<FuncId>, of_std: Option<FuncId>) -> Function {
    let params: &[Ty] = if e.param { &[I64] } else { &[] };
    let mut fb = FuncBuilder::internal("answer", params, I64);
    let pt = fb.local(Agg(point));
    let r = fb.local(I64);
    let b = fb.block();
    let field = place(pt, vec![Proj::Field(0)]);
    fb.push(
        b,
        Stmt::Assign(field.clone(), Rvalue::Use(int(e.value.into(), I64))),
    );
    fb.assign(b, r, Rvalue::Use(copy_place(field)));
    if let Some(f) = of_std {
        let held = fb.local(Ptr);
        fb.assign(b, held, Rvalue::Use(Operand::Const(Const::Func(f), Ptr)));
    }
    let b = match helper {
        Some(h) => {
            let got = fb.local(I64);
            let args = e.helper_takes.then(|| int(200, I64)).into_iter().collect();
            let next = fb.call(b, Callee::Func(h), args, Some(Place::local(got)));
            let sum = Rvalue::Binary(BinOp::Add, copy_local(r), copy_local(got));
            fb.assign(next, r, sum);
            next
        }
        None => b,
    };
    fb.term(b, Terminator::Return(copy_local(r)));
    fb.finish()
}

fn poll_fn(value: i64) -> Function {
    let mut fb = FuncBuilder::internal("task$poll", &[Ptr, Ptr], U32);
    let b = fb.block();
    fb.term(b, Terminator::Return(int(value.into(), U32)));
    fb.finish()
}

fn task_fn(poll: FuncId) -> Function {
    let mut fb = FuncBuilder::internal("task", &[], Ptr);
    let b = fb.block();
    let address = Operand::Const(Const::Func(poll), Ptr);
    fb.term(b, Terminator::Return(address));
    fb.finish()
}

fn main_fn(e: &Edit, rt: &Rt, answer: FuncId, task: FuncId) -> Function {
    let mut fb = FuncBuilder::internal("main", &[], Unit);
    let b = fb.block();
    let args = if e.param { vec![int(0, I64)] } else { vec![] };
    let (direct, pointer, f, state) = (fb.local(I64), fb.local(I64), fb.local(Ptr), fb.local(U32));
    let mut cur = fb.call(
        b,
        Callee::Func(answer),
        args.clone(),
        Some(Place::local(direct)),
    );
    fb.assign(
        cur,
        f,
        Rvalue::Use(Operand::Const(Const::Func(answer), Ptr)),
    );
    let params = if e.param { vec![I64] } else { vec![] };
    let callee = Callee::ptr(copy_local(f), params, I64);
    cur = fb.call(cur, callee, args, Some(Place::local(pointer)));
    cur = fb.call(cur, Callee::Func(task), vec![], Some(Place::local(f)));
    let poll = Callee::ptr(copy_local(f), vec![Ptr, Ptr], U32);
    let null = || int(0, Ptr);
    cur = fb.call(cur, poll, vec![null(), null()], Some(Place::local(state)));
    let mut out = Out {
        fb: &mut fb,
        rt,
        cur,
    };
    out.line(copy_local(direct), I64);
    out.line(copy_local(pointer), I64);
    out.line(copy_local(state), U32);
    if e.main_extra {
        out.line(int(0, I64), I64);
    }
    let cur = out.cur;
    fb.term(cur, Terminator::Return(Operand::Const(Const::Unit, Unit)));
    fb.finish()
}

/// `velt_main`: calls the user `main`.
pub(super) fn entry_fn(main: FuncId) -> Function {
    let (mut fb, b) = main_fb();
    let cur = fb.call(b, Callee::Func(main), vec![], None);
    finish_main(fb, cur, 0)
}

/// Load `V1`, check its output, then reload `edit`: the outcome and, after a swap, what the
/// first version's `main` prints now.
fn reload(edit: Edit) -> (Reload, String) {
    let mut session = DevSession::new(&stub_symbols());
    let loaded = session.load(&program(&V1)).expect("load v1");
    assert_eq!(call_capturing(loaded.main()), (0, "1\n1\n7\n".to_string()));
    let outcome = session.reload(&program(&edit)).expect("reload");
    let (_, stdout) = call_capturing(loaded.main());
    (outcome, stdout)
}

pub(super) fn swapped(functions: usize) -> Reload {
    Reload::Swapped { functions }
}

#[test]
fn a_body_edit_swaps_for_calls_and_function_values() {
    let edit = Edit { value: 2, ..V1 };
    assert_eq!(reload(edit), (swapped(1), "2\n2\n7\n".into()));
}

/// The first version is made of bodies put away as of others, and its functions are checked as they
/// are read: every one with a fault is named, and nothing is made.
#[test]
fn a_start_from_bodies_put_away_runs_and_checks_them() {
    let load = |edit: &dyn Fn(&mut Program), packed: bool| {
        let mut p = program(&V1);
        edit(&mut p);
        if packed {
            p.funcs.iter_mut().for_each(Function::pack);
        }
        let mut session = DevSession::new(&stub_symbols());
        let loaded = session.load(&p)?;
        Ok(call_capturing(loaded.main()))
    };
    let faults = |p: &mut Program| {
        for f in
            (p.funcs.iter_mut()).filter(|f| f.symbol.starts_with("task$") || f.symbol == "answer")
        {
            f.blocks[0].term = Terminator::Return(Operand::Const(Const::Unit, Unit));
        }
    };
    for packed in [false, true] {
        assert_eq!(load(&|_| (), packed), Ok((0, "1\n1\n7\n".to_string())));
        let said: String = load(&faults, packed).expect_err("two faults");
        assert!(said.starts_with("invalid VIR:"), "{said}");
        assert!(
            said.contains("answer") && said.contains("task$poll"),
            "{said}"
        );
    }
}

/// Reads the functions of `p` as the passes do that have them out ([`crate::reader`]).
fn read_ahead(p: &Program) -> Vec<Option<crate::FunctionRead>> {
    let read = crate::reader(p);
    let funcs = p.funcs.iter().enumerate();
    funcs.map(|(i, f)| Some(read(i, &f.whole()))).collect()
}

/// A start whose functions were read ahead, all of them or some, and the save after it.
#[test]
fn functions_read_ahead_start_and_swap_as_others() {
    for all in [true, false] {
        let mut p = program(&V1);
        p.funcs.iter_mut().for_each(Function::pack);
        let mut read = read_ahead(&p);
        if !all {
            read.iter_mut().step_by(2).for_each(|r| *r = None);
        }
        let mut session = DevSession::new(&stub_symbols());
        session.knows(read);
        let loaded = session.load(&p).expect("load");
        assert_eq!(call_capturing(loaded.main()), (0, "1\n1\n7\n".to_string()));
        let next = program(&Edit { value: 2, ..V1 });
        assert_eq!(session.reload(&next), Ok(swapped(1)));
        assert_eq!(call_capturing(loaded.main()), (0, "2\n2\n7\n".to_string()));
    }
}

/// What was wrong with a function read ahead is the start's answer.
#[test]
fn a_fault_read_ahead_is_named() {
    let mut p = program(&V1);
    let answer = p.funcs.iter_mut().find(|f| f.symbol == "answer").unwrap();
    answer.blocks[0].term = Terminator::Return(Operand::Const(Const::Unit, Unit));
    let mut session = DevSession::new(&stub_symbols());
    session.knows(read_ahead(&p));
    let Err(said) = session.load(&p) else {
        panic!("a fault")
    };
    assert!(said.contains("answer"), "{said}");
}

/// A function changed after it was read is a fault of the compiler's, which one with debug assertions sees.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "`answer` was changed after it was read")]
fn a_function_changed_after_it_was_read_is_noticed() {
    let read = read_ahead(&program(&V1));
    let mut session = DevSession::new(&stub_symbols());
    session.knows(read);
    let _ = session.load(&program(&Edit { value: 2, ..V1 }));
}

#[test]
fn a_new_function_swaps_in_even_when_every_id_shifts() {
    let edit = Edit { helper: true, ..V1 };
    assert_eq!(reload(edit), (swapped(2), "101\n101\n7\n".into()));
}

#[test]
fn a_changed_pinned_function_recompiles_its_users() {
    let edit = Edit { poll: 8, ..V1 };
    assert_eq!(reload(edit), (swapped(2), "1\n1\n8\n".into()));
}

#[test]
fn an_unchanged_program_swaps_nothing() {
    assert_eq!(reload(V1), (swapped(0), "1\n1\n7\n".into()));
}

#[test]
fn restarts_say_why() {
    let cases = [
        (
            Edit { param: true, ..V1 },
            "the signature of answer changed",
        ),
        (
            Edit {
                point_fields: 2,
                ..V1
            },
            "Point gained a field",
        ),
        (
            Edit {
                main_extra: true,
                ..V1
            },
            "main changed (it already ran)",
        ),
    ];
    for (edit, reason) in cases {
        let (outcome, stdout) = reload(edit);
        assert_eq!(outcome, Reload::Restart(reason.into()));
        assert_eq!(
            stdout, "1\n1\n7\n",
            "a restart decision leaves the code alone"
        );
    }
}

/// A version that is no edit, but what the running one's sources give: `main` stays as it runs, all else is
/// swapped in. The next one is an edit again.
#[test]
fn the_same_sources_leave_main_as_it_runs() {
    let mut session = DevSession::new(&stub_symbols());
    let loaded = session.load(&program(&V1)).expect("load v1");
    let other = Edit {
        value: 2,
        main_extra: true,
        ..V1
    };
    session.same_sources();
    assert_eq!(session.reload(&program(&other)), Ok(swapped(1)));
    assert_eq!(call_capturing(loaded.main()), (0, "2\n2\n7\n".into()));
    let ran = Ok(Reload::Restart("main changed (it already ran)".into()));
    let out = session.reload(&program(&Edit { value: 3, ..V1 }));
    assert_eq!(out, ran);
    // Also after one that wasn't looked at: two of its functions have one symbol.
    let mut invalid = program(&other);
    invalid.funcs.push(invalid.funcs[0].clone());
    session.same_sources();
    assert!(session.reload(&invalid).is_err());
    let out = session.reload(&program(&Edit { value: 3, ..V1 }));
    assert_eq!(out, ran);
}

#[test]
fn repeated_swaps_keep_redirecting_old_code() {
    let mut session = DevSession::new(&stub_symbols());
    let loaded = session.load(&program(&V1)).expect("load v1");
    for value in 2..6 {
        let edit = Edit { value, ..V1 };
        assert_eq!(session.reload(&program(&edit)), Ok(swapped(1)));
        let want = format!("{value}\n{value}\n7\n");
        assert_eq!(call_capturing(loaded.main()), (0, want));
    }
}

/// Version `generation` of a program whose `velt_main` returns `run()`, which returns
/// `answer()`: `answer` calls
/// `helper_<generation>`, a function new in this version (its own new slot and trampoline),
/// which returns `generation`. Earlier helpers stay, so every version is a swap.
fn growing(generation: i64) -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    // `answer` comes before the helper it newly calls: its slot is set first.
    let answer = pb.reserve();
    let helpers: Vec<FuncId> = (1..=generation)
        .map(|g| pb.add(constant_fn(&format!("helper_{g}"), g)))
        .collect();
    let mut fb = FuncBuilder::internal("answer", &[], I64);
    let r = fb.local(I64);
    let b = fb.block();
    let next = fb.call(
        b,
        Callee::Func(helpers[helpers.len() - 1]),
        vec![],
        Some(Place::local(r)),
    );
    fb.term(next, Terminator::Return(copy_local(r)));
    pb.set(answer, fb.finish());
    // `velt_main` and what it calls count as `main` (never swapped): `run` keeps `answer` out.
    let mut fb = FuncBuilder::internal("run", &[], I64);
    let r = fb.local(I64);
    let b = fb.block();
    let next = fb.call(b, Callee::Func(answer), vec![], Some(Place::local(r)));
    fb.term(next, Terminator::Return(copy_local(r)));
    let run = pb.add(fb.finish());
    let (mut fb, b) = main_fb();
    let got = fb.local(I64);
    let next = fb.call(b, Callee::Func(run), vec![], Some(Place::local(got)));
    let code = Rvalue::Cast(copy_local(got), I32);
    let ret = fb.local(I32);
    fb.assign(next, ret, code);
    fb.term(next, Terminator::Return(copy_local(ret)));
    pb.add(fb.finish());
    pb.p
}

/// Swaps while other threads keep calling the running code (#880): every call runs whole
/// code of some version (no fault, no torn state), and a call that starts after a swap
/// returned runs that version or a newer one. Ordered by what the callers observe: each
/// reads the published generation before its call.
#[test]
fn swaps_under_concurrent_calls() {
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
    const GENERATIONS: i64 = 120;
    const CALLERS: usize = 4;
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&growing(1)).expect("load").main();
    let published = AtomicI64::new(1);
    let done = AtomicBool::new(false);
    let calling = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let callers: Vec<_> = (0..CALLERS)
            .map(|_| {
                s.spawn(|| {
                    let mut calls = 0u64;
                    while !done.load(Ordering::Acquire) {
                        let at_least = published.load(Ordering::Acquire);
                        let got = i64::from(main());
                        assert!(
                            (at_least..=GENERATIONS).contains(&got),
                            "a call after swap {at_least} returned {got}"
                        );
                        if calls == 0 {
                            calling.fetch_add(1, Ordering::AcqRel);
                        }
                        calls += 1;
                    }
                })
            })
            .collect();
        /// Stops the callers however the swaps end (a failed assertion included).
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let stop = Stop(&done);
        // Swap only once every caller is calling.
        while calling.load(Ordering::Acquire) < CALLERS {
            std::thread::yield_now();
        }
        for generation in 2..=GENERATIONS {
            let outcome = session.reload(&growing(generation));
            assert_eq!(outcome, Ok(swapped(2)), "generation {generation}");
            published.store(generation, Ordering::Release);
        }
        drop(stop);
        for caller in callers {
            caller.join().expect("caller");
        }
    });
    assert_eq!(i64::from(main()), GENERATIONS);
}

/// A value that is dragged is a swap of one function many times over: the program goes on.
#[test]
fn many_small_swaps_need_no_restart() {
    let mut session = DevSession::new(&stub_symbols());
    session.set_debug_info(false);
    session.load(&program(&V1)).expect("load");
    for value in 2..=251 {
        let next = session.reload(&program(&Edit { value, ..V1 }));
        assert_eq!(next, Ok(Reload::Swapped { functions: 1 }), "{value}");
    }
}

/// A swap counts by the memory it keeps: that of a large function by its code.
#[test]
fn a_large_function_counts_as_more_than_a_small_one() {
    let sized = |statements: usize, value: i64| {
        let (mut pb, _) = ProgramBuilder::new();
        let mut fb = FuncBuilder::internal("work", &[], I64);
        let r = fb.local(I64);
        let b = fb.block();
        fb.assign(b, r, Rvalue::Use(int(value.into(), I64)));
        for _ in 0..statements {
            let sum = Rvalue::Binary(BinOp::Add, copy_local(r), int(3, I64));
            fb.assign(b, r, sum);
        }
        fb.term(b, Terminator::Return(copy_local(r)));
        let work = pb.add(fb.finish());
        let mut fb = FuncBuilder::internal("main", &[], Unit);
        let got = fb.local(I64);
        let b = fb.block();
        let next = fb.call(b, Callee::Func(work), vec![], Some(Place::local(got)));
        fb.term(next, Terminator::Return(Operand::Const(Const::Unit, Unit)));
        let main = pb.add(fb.finish());
        pb.add(entry_fn(main));
        pb.p
    };
    let kept = |statements: usize| {
        let mut session = DevSession::new(&stub_symbols());
        session.load(&sized(statements, 1)).expect("load");
        assert_eq!(session.kept_by_swaps(), 0);
        assert_eq!(session.reload(&sized(statements, 2)), Ok(swapped(1)));
        session.kept_by_swaps()
    };
    let (small, large) = (kept(10), kept(20_000));
    assert!(large > small + 20_000, "{small} and {large}");
}

/// A version that can't be compiled is not what the next one is compared with, though its changed
/// functions alone were: here one calls a C function nobody has.
#[test]
fn a_version_that_failed_to_compile_never_ran() {
    let first = program(&Edit { helper: true, ..V1 });
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&first).expect("load").main();
    session.keep_running(&first);
    let index = |name: &str| first.funcs.iter().position(|f| f.symbol == name).unwrap();
    let (helper, answer) = (index("helper"), index("answer"));
    let mut next = first.clone();
    next.funcs[helper] = constant_fn("helper", 200);
    let mut fails = next.clone();
    let missing = ExternId(fails.externs.len() as u32);
    fails.externs.push(ExternFn {
        symbol: "no_library_has_this".into(),
        params: vec![],
        ret: I64,
        c_decl: Some("a.velt:1:1".into()),
        ..first.externs[0].clone()
    });
    let mut fb = FuncBuilder::internal("answer", &[], I64);
    let r = fb.local(I64);
    let b = fb.block();
    let b = fb.call(b, Callee::Extern(missing), vec![], Some(Place::local(r)));
    fb.term(b, Terminator::Return(copy_local(r)));
    fails.funcs[answer] = fb.finish();
    let why = session.reload_changed(
        &fails,
        &velt_vir::Changed::functions_of(&fails, vec![helper, answer]),
        &mut vec![],
    );
    assert!(why.unwrap_err().contains("no_library_has_this"));
    let outcome = session.reload_changed(
        &next,
        &velt_vir::Changed::functions_of(&next, vec![helper, answer]),
        &mut vec![],
    );
    assert_eq!(outcome, Ok(swapped(1)));
    assert!(call_capturing(main).1.contains("201"));
}

/// A save of `first`'s `answer`, which called `helper` and no longer does, once `first` was kept as the
/// running version: what refers to what is told by the numbers `first` has.
fn next_save_swaps(session: &mut DevSession, first: &Program, main: extern "C" fn() -> i32) {
    session.keep_running(first);
    let answer = (first.funcs.iter()).position(|f| f.symbol == "answer");
    let mut next = first.clone();
    next.funcs[answer.unwrap()] = answer_fn(&Edit { value: 3, ..V1 }, AggId(0), None, None);
    let outcome = session.reload_changed(
        &next,
        &velt_vir::Changed::functions_of(&next, vec![answer.unwrap()]),
        &mut vec![],
    );
    assert_eq!(outcome, Ok(swapped(1)));
    assert!(call_capturing(main).1.contains('3'));
    // And the one after it, compared with what the first left.
    next.funcs[answer.unwrap()] = answer_fn(&Edit { value: 5, ..V1 }, AggId(0), None, None);
    session.keep_running(&next);
    let outcome = session.reload_changed(
        &next,
        &velt_vir::Changed::functions_of(&next, vec![answer.unwrap()]),
        &mut vec![],
    );
    assert_eq!(outcome, Ok(swapped(1)));
    assert!(call_capturing(main).1.contains('5'));
}

/// A process that was handed its version builds that version again once it runs, and goes on from what it
/// built: the same code, with other numbers.
#[test]
fn a_version_built_again_is_known_by_its_new_numbers() {
    let sources = Edit { helper: true, ..V1 };
    let (handed, built) = (numbered(&sources, false), numbered(&sources, true));
    let symbols = |p: &Program| p.funcs.iter().map(|f| f.symbol.clone()).collect::<Vec<_>>();
    assert_ne!(symbols(&handed), symbols(&built));
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&handed).expect("load").main();
    let same = session.is_running(&built, &crate::Whole::of(&handed));
    assert_eq!(same, Ok(()));
    next_save_swaps(&mut session, &built, main);
}

/// A version the session refuses leaves what it knows of the running one, however it was compared: whole
/// or by its changed functions, before or after something was kept of the running one.
#[test]
fn a_refused_version_leaves_what_is_known_of_the_running_one() {
    let sources = Edit { helper: true, ..V1 };
    let first = numbered(&sources, true);
    let other_main = |poll_first| {
        let main_extra = true;
        let of = Edit {
            main_extra,
            ..sources.clone()
        };
        numbered(&of, poll_first)
    };
    let main_at = (first.funcs.iter()).position(|f| f.symbol == "main");
    for (kept, changed) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut session = DevSession::new(&stub_symbols());
        let main = session.load(&first).expect("load").main();
        if kept {
            session.keep_running(&first);
        }
        // A cold build of the refused one has numbers of its own.
        let refused = other_main(changed);
        let outcome = match changed {
            true => session.reload_changed(
                &refused,
                &velt_vir::Changed::functions_of(&refused, vec![main_at.unwrap()]),
                &mut vec![],
            ),
            false => session.reload(&refused),
        };
        assert!(matches!(outcome, Ok(Reload::Restart(_))), "{outcome:?}");
        next_save_swaps(&mut session, &first, main);
    }
}

/// A version that was checked cold and taken in is the one the next save is compared with, with its own
/// numbers.
#[test]
fn a_cold_version_brings_its_own_numbers() {
    let sources = Edit { helper: true, ..V1 };
    for kept in [false, true] {
        let first = numbered(&sources, false);
        let mut session = DevSession::new(&stub_symbols());
        let main = session.load(&first).expect("load").main();
        if kept {
            session.keep_running(&first);
        }
        let cold = Edit {
            poll: 8,
            ..sources.clone()
        };
        let cold = numbered(&cold, true);
        assert!(matches!(session.reload(&cold), Ok(Reload::Swapped { .. })));
        next_save_swaps(&mut session, &cold, main);
    }
}

/// Given a program that isn't the running version, the session keeps nothing of it, and compares the next
/// version whole, whatever functions it is told changed.
#[test]
fn nothing_is_kept_of_another_program() {
    let sources = Edit { helper: true, ..V1 };
    let first = numbered(&sources, false);
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&first).expect("load").main();
    let other = numbered(&sources, true);
    session.keep_running(&other);
    let next = Edit {
        value: 3,
        poll: 8,
        ..sources
    };
    let next = numbered(&next, true);
    // Told of one change of two: `answer` alone.
    let answer = (next.funcs.iter()).position(|f| f.symbol == "answer");
    let outcome = session.reload_changed(
        &next,
        &velt_vir::Changed::functions_of(&next, vec![answer.unwrap()]),
        &mut vec![],
    );
    let whole = {
        let mut session = DevSession::new(&stub_symbols());
        session.load(&first).expect("load");
        session.reload(&next)
    };
    assert_eq!(outcome, whole);
    assert_ne!(outcome, Ok(swapped(1)));
    let out = call_capturing(main).1;
    assert!(out.contains("103") && out.contains('8'), "{out}");
}

/// A save that is built and not taken in (its C library can't be loaded, say) may be put away before the next
/// one (`vir::Packed`), whose changes have those of both. What its functions refer to is known by their code
/// all the same: `task`, an async function that such a save lowered, awaits one of another file. A later save
/// changes that one alone, and the program prints what the new one gives, as `task` is compiled with it.
#[test]
fn what_a_version_not_taken_in_changed_is_known_by_its_code() {
    let first = program(&V1);
    let at = |symbol: &str| (first.funcs.iter()).position(|f| f.symbol == symbol);
    let [task, answer, poll] = ["task", "answer", "task$poll"].map(|s| at(s).unwrap());
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&first).expect("load").main();
    session.keep_running(&first);
    let mut save = |edit: &Edit, away: &[usize], changed: Vec<usize>| {
        let mut next = program(edit);
        away.iter().for_each(|&i| next.funcs[i].pack());
        let outcome = session.reload_changed(
            &next,
            &velt_vir::Changed::functions_of(&next, changed),
            &mut vec![],
        );
        (outcome, call_capturing(main).1)
    };
    // `task` is of the version not taken in: lowered again, to what it was.
    let both = save(&Edit { value: 2, ..V1 }, &[task], vec![task, answer]);
    let polls = Edit {
        value: 2,
        poll: 8,
        ..V1
    };
    let polled = save(&polls, &[], vec![poll]);
    // What the program prints, and then that no more than needed was compiled.
    assert_eq!([both.1, polled.1], ["2\n2\n7\n", "2\n2\n8\n"]);
    assert_eq!([both.0, polled.0], [Ok(swapped(1)), Ok(swapped(2))]);
}
