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

#[test]
fn a_hook_keeps_its_body_while_its_extern_is_called() {
    let mut p = program(true);
    let live = crate::dead_funcs::live_functions(&p);
    crate::dead_funcs::drop_bodies(&mut p, &live);
    assert!(
        p.funcs.iter().all(|f| f.has_body()),
        "heap_calls calls them"
    );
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

/// `program(true)`, a small function of std's and `user`, which calls it and allocates 16 bytes.
fn with_a_user() -> Program {
    let mut p = program(true);
    let u = Ty::U64;
    let small = FuncId(p.funcs.len() as u32);
    let mut fb = FuncBuilder::internal("_V3stdP2fs3one", &[u], u);
    let b = fb.block();
    fb.ret(b, copy_local(fb.param(0)));
    p.funcs.push(fb.finish());
    let mut fb = FuncBuilder::export("user", &[u], u);
    let (n, block) = (fb.local(u), fb.local(Ty::Ptr));
    let b = fb.block();
    let args = vec![copy_local(fb.param(0))];
    let b = fb.call(b, Callee::Func(small), args, Some(n));
    let args = vec![int(16, u), int(8, u)];
    let b = fb.call(b, Callee::Extern(ExternId(0)), args, Some(block));
    fb.ret(b, copy_local(n));
    p.funcs.push(fb.finish());
    p
}

type PutAway = fn(&mut Function);

/// The functions `velt dev` puts away come out of its debug pipeline as the others do, and each is read
/// as it stays. Not read: one whose calls need a wrapper, which is made last, and the hooks.
#[test]
fn bodies_put_away_are_optimized_as_the_others_and_read_as_they_stay() {
    let kept = |put_away: PutAway| {
        let mut p = with_a_user();
        p.funcs.iter_mut().for_each(put_away);
        let (mut t, mut running) = (crate::PassTimings::new(), crate::DevParams::default());
        fn read(_: &Program) -> crate::Reader<'_, String> {
            Box::new(|_, f| format!("{f:?}"))
        }
        let (_, read) =
            crate::optimize_debug_kept(&mut p, &mut t, &mut running, &Default::default(), read)
                .unwrap();
        p.unpack();
        assert_valid(&p);
        (p, read)
    };
    let (out, none) = kept(|_| ());
    assert!(none.iter().all(Option::is_none), "nothing was put away");
    let (away, read) = kept(Function::pack);
    let (noted, read_noted) = kept(Function::pack_noting);
    assert_eq!(format!("{:?}", noted.funcs), format!("{:?}", out.funcs));
    assert_eq!(read_noted, read);
    assert_eq!(format!("{:?}", away.funcs), format!("{:?}", out.funcs));
    let user = func(&away, "user");
    assert_eq!(
        callees(user.1),
        [Callee::Func(FuncId(0))],
        "std's is inlined"
    );
    let named = |i: usize| away.funcs[i].symbol.as_str();
    let seen: Vec<usize> = (0..read.len()).filter(|&i| read[i].is_some()).collect();
    assert!(seen.contains(&(user.0 .0 as usize)), "{seen:?}");
    for i in seen {
        assert!(i > 2 && named(i) != "main", "`{}` still changes", named(i));
        assert_eq!(
            read[i],
            Some(format!("{:?}", away.funcs[i])),
            "{}",
            named(i)
        );
    }
}

/// What is wrong with a function as it was lowered is the pipeline's answer.
#[test]
fn a_wrong_function_put_away_is_named_before_any_pass() {
    let ways: [PutAway; 3] = [|_| (), Function::pack, Function::pack_noting];
    // `user` calls std's small function, and `main` no such one: named with its calls noted.
    for (put_away, wrong) in ways.into_iter().flat_map(|w| [(w, "user"), (w, "main")]) {
        let mut p = with_a_user();
        let f = p.funcs.iter_mut().find(|f| f.symbol == wrong).unwrap();
        f.blocks.last_mut().unwrap().term = Terminator::Goto(BlockId(99));
        p.funcs.iter_mut().for_each(put_away);
        let (mut t, mut running) = (crate::PassTimings::new(), crate::DevParams::default());
        fn read(_: &Program) -> crate::Reader<'_, ()> {
            Box::new(|_, _| ())
        }
        let errs =
            crate::optimize_debug_kept(&mut p, &mut t, &mut running, &Default::default(), read);
        let Err(errs) = errs else {
            panic!("`{wrong}` is wrong")
        };
        let errs = errs.join("\n");
        assert!(errs.contains(wrong), "{wrong}: {errs}");
    }
}
