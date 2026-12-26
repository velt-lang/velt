//! Unit tests of the allocator calls becoming calls of std's hooks, on hand-built VIR.

use super::*;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;

fn hook(name: &str, params: &[Ty], ret: Ty) -> Function {
    let mut fb = FuncBuilder::internal(&velt_vir::mangle::mangle(name), params, ret);
    let b = fb.block();
    let out = match ret {
        Ty::Unit => Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit),
        _ => copy_local(fb.param(0)),
    };
    fb.ret(b, out);
    fb.finish()
}

/// `main(n)` allocates 16 bytes, grows them, frees them and allocates `n` bytes through the
/// runtime's externs; with `hooks` the program has std's hooks too (functions 0 to 2).
fn program(hooks: bool) -> Program {
    let mut pb = ProgramBuilder::new();
    let alloc = pb.ext("velt_heap_alloc", &[Ty::U64, Ty::U64], Ty::Ptr, false);
    let realloc = pb.ext(
        "velt_heap_realloc",
        &[Ty::Ptr, Ty::U64, Ty::U64, Ty::U64],
        Ty::Ptr,
        false,
    );
    let free = pb.ext(
        "velt_heap_free",
        &[Ty::Ptr, Ty::U64, Ty::U64],
        Ty::Unit,
        false,
    );
    if hooks {
        let u = Ty::U64;
        pb.add(hook(velt_common::std_hook!(heap_alloc), &[u, u], u));
        pb.add(hook(
            velt_common::std_hook!(heap_free),
            &[u, u, u],
            Ty::Unit,
        ));
        let realloc = velt_common::std_hook!(heap_realloc);
        pb.add(hook(realloc, &[u, u, u, u], u));
    }
    let mut fb = FuncBuilder::export("main", &[Ty::U64], Ty::Unit);
    let n = fb.param(0);
    let p = fb.local(Ty::Ptr);
    let b = fb.block();
    let args = vec![int(16, Ty::U64), int(8, Ty::U64)];
    let b = fb.call(b, Callee::Extern(alloc), args, Some(p));
    let args = vec![
        copy_local(p),
        int(16, Ty::U64),
        int(8, Ty::U64),
        int(64, Ty::U64),
    ];
    let b = fb.call(b, Callee::Extern(realloc), args, Some(p));
    let args = vec![copy_local(p), int(64, Ty::U64), int(8, Ty::U64)];
    let b = fb.call(b, Callee::Extern(free), args, None);
    let args = vec![copy_local(n), int(8, Ty::U64)];
    let b = fb.call(b, Callee::Extern(alloc), args, Some(p));
    fb.ret(b, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
    pb.add(fb.finish());
    pb.finish()
}

fn callees(f: &Function) -> Vec<Callee> {
    f.blocks
        .iter()
        .filter_map(|b| match &b.term {
            Terminator::Call { callee, .. } => Some(callee.clone()),
            _ => None,
        })
        .collect()
}

fn func<'p>(p: &'p Program, symbol: &str) -> (FuncId, &'p Function) {
    let i = p.funcs.iter().position(|f| f.symbol == symbol).unwrap();
    (FuncId(i as u32), &p.funcs[i])
}

#[test]
fn each_allocator_call_becomes_its_hooks() {
    let mut p = program(true);
    assert!(run(&mut p, true));
    assert_valid(&p);
    let (alloc, alloc_wrapper) = func(&p, ALLOC_WRAPPER);
    let (realloc, realloc_wrapper) = func(&p, REALLOC_WRAPPER);
    let (_, main) = func(&p, "main");
    // The constant size and the free call their hooks; the growth and the run-time size the
    // wrappers.
    assert_eq!(
        callees(main),
        [
            Callee::Func(FuncId(0)),
            Callee::Func(realloc),
            Callee::Func(FuncId(1)),
            Callee::Func(alloc),
        ]
    );
    // The pointer argument of the free and the first allocation's result, cast.
    let casts = |f: &Function| {
        (f.blocks.iter().flat_map(|b| &b.stmts))
            .filter(|s| matches!(s, Stmt::Assign(_, Rvalue::Cast(..))))
            .count()
    };
    assert_eq!(casts(main), 2);
    // Each wrapper has its runtime function's signature, stays out of line, and calls the
    // hook with its pointers cast: the result, and the block to grow.
    for (w, ext, hook, n) in [(alloc_wrapper, 0, 0, 1), (realloc_wrapper, 1, 2, 2)] {
        let e = &p.externs[ext];
        assert_eq!((&w.params, w.ret), (&e.params, e.ret), "{}", w.symbol);
        assert_eq!(w.inline, Inline::Never);
        assert_eq!(w.linkage, Linkage::Internal);
        assert_eq!(callees(w), [Callee::Func(FuncId(hook))], "{}", w.symbol);
        assert_eq!(casts(w), n, "{}", w.symbol);
    }
    // Nothing left to do.
    assert!(!run(&mut p, true));
    assert_eq!(p.funcs.len(), 6);
}

/// The pointer a hook returns is cast back in the block the call goes to when nothing else
/// goes there, not in a new block at the end of the function (`rewrite`): with one per
/// allocation, a value live across them all was live in every one of them, and a debug build
/// of bench/compile/stress.sh's 16,000 objects in one function ran out of memory.
#[test]
fn a_result_is_cast_back_where_the_call_goes() {
    let mut p = program(true);
    let blocks = func(&p, "main").1.blocks.len();
    assert!(run(&mut p, false));
    assert_valid(&p);
    let (_, main) = func(&p, "main");
    assert_eq!(main.blocks.len(), blocks, "no block added");
    let Terminator::Call { next, dest, .. } = &main.blocks[0].term else {
        panic!("main starts with the allocation");
    };
    let Some(Stmt::Assign(to, Rvalue::Cast(Operand::Copy(from), Ty::Ptr))) =
        main.blocks[next.0 as usize].stmts.first()
    else {
        panic!(
            "the next block starts with the cast: {:?}",
            main.blocks[next.0 as usize]
        );
    };
    assert_eq!(
        (Some(from), to),
        (dest.as_ref(), &Place::local(velt_vir::vir::Local(1)))
    );
}

/// Two allocations that go on to one block: each casts its result in a block of its own.
#[test]
fn a_result_is_cast_back_in_a_block_of_its_own_before_a_join() {
    let mut pb = ProgramBuilder::new();
    let alloc = pb.ext("velt_heap_alloc", &[Ty::U64, Ty::U64], Ty::Ptr, false);
    let u = Ty::U64;
    pb.add(hook(velt_common::std_hook!(heap_alloc), &[u, u], u));
    let mut fb = FuncBuilder::export("main", &[Ty::Bool], Ty::Unit);
    let p = fb.local(Ty::Ptr);
    let (entry, then, els, join) = (fb.block(), fb.block(), fb.block(), fb.block());
    fb.branch(entry, fb.param(0), then, els);
    for (b, n) in [(then, 16), (els, 32)] {
        let args = vec![int(n, Ty::U64), int(8, Ty::U64)];
        fb.term(
            b,
            Terminator::Call {
                callee: Callee::Extern(alloc),
                args,
                dest: Some(Place::local(p)),
                next: join,
                unwind: None,
            },
        );
    }
    fb.ret(join, Operand::Const(Const::Unit, Ty::Unit));
    pb.add(fb.finish());
    let mut prog = pb.finish();
    assert!(run(&mut prog, false));
    assert_valid(&prog);
    let (_, main) = func(&prog, "main");
    assert_eq!(main.blocks.len(), 6, "a cast block for each call");
    assert!(main.blocks[join.0 as usize].stmts.is_empty());
    for b in [then, els] {
        let Terminator::Call { next, .. } = &main.blocks[b.0 as usize].term else {
            panic!("an allocation");
        };
        assert_ne!(*next, join);
        assert!(matches!(main.blocks[next.0 as usize].term, Terminator::Goto(j) if j == join));
    }
}

/// `program(true)` whose allocation hook (function 0) calls an always-inline function that
/// calls another, which calls the extern `mi_malloc`, and an out-of-line one.
fn split_hooks() -> Program {
    let mut p = program(true);
    let u = Ty::U64;
    let malloc = ExternId(p.externs.len() as u32);
    p.externs.push(ExternFn {
        symbol: "mi_malloc".into(),
        params: vec![u, u],
        ret: u,
        ..p.externs[0].clone()
    });
    let first = p.funcs.len() as u32;
    // A function of `heapAlloc`'s signature that makes `calls` with its arguments.
    let calls = |name: &str, calls: &[Callee], inline: Inline| {
        let mut fb = FuncBuilder::internal(name, &[u, u], u);
        let out = fb.local(u);
        let mut b = fb.block();
        for c in calls {
            let args = vec![copy_local(fb.param(0)), copy_local(fb.param(1))];
            b = fb.call(b, c.clone(), args, Some(out));
        }
        fb.ret(b, copy_local(out));
        let mut f = fb.finish();
        f.inline = inline;
        f
    };
    let func = |i: u32| Callee::Func(FuncId(first + i));
    let block = calls("block", &[Callee::Extern(malloc)], Inline::Always);
    let checked = calls("checked", &[func(0), func(2)], Inline::Always);
    let cold = calls("cold", &[Callee::Extern(malloc)], Inline::Never);
    let hook = velt_vir::mangle::mangle(velt_common::std_hook!(heap_alloc));
    p.funcs[0] = calls(&hook, &[func(1)], Inline::Always);
    p.funcs.extend([block, checked, cold]);
    p
}

/// A debug build's hooks and wrappers have the always-inline functions they call inlined, an
/// out-of-line one stays a call, and the program's own allocation stays a call of the hook.
#[test]
fn a_debug_build_flattens_the_hooks() {
    let mut p = split_hooks();
    let (malloc, cold) = (Callee::Extern(ExternId(3)), func(&p, "cold").0);
    assert!(run(&mut p, false));
    assert_valid(&p);
    let flat = [malloc, Callee::Func(cold)];
    assert_eq!(callees(&p.funcs[0]), flat);
    assert_eq!(callees(func(&p, ALLOC_WRAPPER).1), flat);
    assert_eq!(callees(func(&p, "main").1)[0], Callee::Func(FuncId(0)));
    // `velt dev`'s reload runs it again: nothing left to do.
    let again = format!("{:?}", p.funcs);
    assert!(!run(&mut p, false));
    assert_eq!(format!("{:?}", p.funcs), again);

    // An optimized build leaves it to LLVM's inliner.
    let mut p = split_hooks();
    let checked = func(&p, "checked").0;
    assert!(run(&mut p, true));
    assert_eq!(callees(&p.funcs[0]), [Callee::Func(checked)]);
}

#[test]
fn without_the_hooks_only_a_run_time_size_goes_through_a_wrapper() {
    // A debug build: nothing changes.
    let mut p = program(false);
    assert!(!run(&mut p, false));
    assert_eq!(p.funcs.len(), 1, "no wrappers");
    // An optimized one: the run-time size calls the wrapper, which calls the extern; the
    // constant size, the growth and the free stay the runtime's.
    assert!(run(&mut p, true));
    assert_valid(&p);
    let (alloc, wrapper) = func(&p, ALLOC_WRAPPER);
    assert_eq!(wrapper.inline, Inline::Never);
    assert_eq!(callees(wrapper), [Callee::Extern(ExternId(0))]);
    let (_, main) = func(&p, "main");
    assert_eq!(
        callees(main),
        [
            Callee::Extern(ExternId(0)),
            Callee::Extern(ExternId(1)),
            Callee::Extern(ExternId(2)),
            Callee::Func(alloc),
        ]
    );
    assert!(!run(&mut p, true), "nothing left to do");
    assert_eq!(p.funcs.len(), 2);
}

/// Without the hooks, a constant size above 1 MiB can fail too: it takes the wrapper, and a
/// constant of 1 MiB stays the runtime's.
#[test]
fn without_the_hooks_a_large_constant_size_goes_through_the_wrapper() {
    let mut pb = ProgramBuilder::new();
    let alloc = pb.ext("velt_heap_alloc", &[Ty::U64, Ty::U64], Ty::Ptr, false);
    let mut fb = FuncBuilder::export("main", &[], Ty::Unit);
    let p = fb.local(Ty::Ptr);
    let b = fb.block();
    let at = |n: i128| vec![int(n, Ty::U64), int(8, Ty::U64)];
    let b = fb.call(b, Callee::Extern(alloc), at(1 << 20), Some(p));
    let b = fb.call(b, Callee::Extern(alloc), at((1 << 20) + 8), Some(p));
    fb.ret(b, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
    pb.add(fb.finish());
    let mut p = pb.finish();
    assert!(run(&mut p, true));
    assert_valid(&p);
    let (wrapper, _) = func(&p, ALLOC_WRAPPER);
    let (_, main) = func(&p, "main");
    assert_eq!(
        callees(main),
        [Callee::Extern(alloc), Callee::Func(wrapper)]
    );
}

#[test]
fn unused_functions_keep_a_hook_while_its_extern_is_called() {
    let mut p = program(true);
    crate::dead_funcs::run(&mut p);
    assert_eq!(p.funcs.len(), 4, "the hooks stay for heap_calls");
    run(&mut p, true);
    crate::dead_funcs::run(&mut p);
    assert_eq!(p.funcs.len(), 6, "the hooks and the wrappers are called");
    assert_valid(&p);
}

/// A program in which only a function kept from an earlier build, `kept` (its code isn't here),
/// allocates a size known at run time, and only it calls `helper`, which calls `leaf`.
fn with_a_kept_function() -> (Program, KeptCalls) {
    let mut pb = ProgramBuilder::new();
    let u = Ty::U64;
    pb.add(hook(velt_common::std_hook!(heap_alloc), &[u, u], u));
    pb.add(hook(velt_common::std_hook!(heap_realloc), &[u, u, u, u], u));
    let leaf = pb.add(hook("leaf", &[u], u));
    let mut fb = FuncBuilder::internal("helper", &[u], u);
    let x = fb.param(0);
    let b = fb.block();
    let b = fb.call(b, Callee::Func(leaf), vec![copy_local(x)], Some(x));
    fb.ret(b, copy_local(x));
    let helper = pb.add(fb.finish());
    assert_eq!(helper.0, 3);
    pb.add(hook("unused", &[u], u));
    let kept = pb.add(Function::new("kept".into(), vec![u], u, Linkage::Internal));
    let mut fb = FuncBuilder::export("main", &[u], u);
    let n = fb.param(0);
    let b = fb.block();
    let b = fb.call(b, Callee::Func(kept), vec![copy_local(n)], Some(n));
    fb.ret(b, copy_local(n));
    pb.add(fb.finish());
    let calls = [ALLOC_WRAPPER, REALLOC_WRAPPER, "helper"].map(str::to_string);
    let kept = [("kept".to_string(), calls.to_vec())];
    (
        pb.finish(),
        KeptCalls {
            calls: kept.into_iter().collect(),
            ..Default::default()
        },
    )
}

/// What a kept function calls stays, with what that calls in turn, and the wrappers it calls are
/// made, though no code here allocates.
#[test]
fn a_kept_function_has_what_it_calls() {
    let (mut p, kept) = with_a_kept_function();
    let passed = crate::Passed::by(&p);
    crate::optimize_debug_noting(&mut p, &kept, passed, &mut crate::PassTimings::new());
    let name = |hook| velt_vir::mangle::mangle(hook);
    let hooks = [
        name(velt_common::std_hook!(heap_alloc)),
        name(velt_common::std_hook!(heap_realloc)),
    ];
    for (wrapper, hook) in [ALLOC_WRAPPER, REALLOC_WRAPPER].into_iter().zip(&hooks) {
        let (_, w) = func(&p, wrapper);
        let [Callee::Func(called)] = callees(w)[..] else {
            panic!("{wrapper} calls {:?}", callees(w));
        };
        assert_eq!(&p.funcs[called.0 as usize].symbol, hook);
    }
    let left: Vec<&str> = p.funcs.iter().map(|f| f.symbol.as_str()).collect();
    for symbol in ["helper", &name("leaf"), "kept", "main"] {
        assert!(left.contains(&symbol), "{symbol} is gone: {left:?}");
    }
    assert!(!left.contains(&name("unused").as_str()), "{left:?}");
}

/// Without a kept function that calls them, none of it is there.
#[test]
fn a_program_without_kept_functions_has_no_wrappers() {
    let (mut p, _) = with_a_kept_function();
    let passed = crate::Passed::by(&p);
    crate::optimize_debug_noting(
        &mut p,
        &KeptCalls::default(),
        passed,
        &mut crate::PassTimings::new(),
    );
    let left: Vec<&str> = p.funcs.iter().map(|f| f.symbol.as_str()).collect();
    assert_eq!(left, ["kept", "main"]);
    assert!(p.externs.is_empty());
}

/// The passes add to a function's lists one entry at a time (a rewritten call's casts here); an
/// optimized program holds them without spare room, as lowering gave them.
#[test]
fn an_optimized_program_keeps_no_spare_room() {
    for level in [crate::OptLevel::None, crate::OptLevel::Speed] {
        let mut p = program(true);
        crate::optimize(&mut p, level);
        assert_valid(&p);
        for f in &p.funcs {
            let full = f.blocks.iter().all(|b| b.stmts.capacity() == b.stmts.len());
            assert!(
                full,
                "{level:?}: `{}`'s statements have spare room",
                f.symbol
            );
            assert_eq!(f.blocks.capacity(), f.blocks.len(), "{level:?}");
            assert_eq!(f.locals.capacity(), f.locals.len(), "{level:?}");
        }
    }
}
