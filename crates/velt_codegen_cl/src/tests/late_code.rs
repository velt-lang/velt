//! Code that is made while the program runs (dev/late.rs): what calls a function without code waits for it, with
//! its arguments as they were, and the version is then what one is whose code was made at once.

use velt_vir::vir::Ty::*;

use super::hot_swap::{entry_fn, program, Edit, V1};
use super::hot_swap_tables;
use super::jit::{call_capturing, stub_symbols};
use super::*;
use crate::{called_as, DevSession, Reload};

/// A process has one session, and one queue of what is waited for: here one test at a time has it.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `program`, of which only the functions `first` have code as it starts, and makes the rest once it waits
/// for one that has none. The session, `velt_main`, and what it returned and printed.
fn run(program: &Program, first: &[&str]) -> (DevSession, extern "C" fn() -> i32, (i32, String)) {
    let mut session = DevSession::new(&stub_symbols());
    let loaded = session.load_called(program, |s| first.contains(&s), &mut vec![]);
    let main = loaded.expect("load").main();
    assert!(session.has_rest());
    let called = session.called();
    let before: Vec<u64> = first.iter().map(|s| called_as(s)).collect();
    let runs = std::thread::spawn(move || call_capturing(main));
    // (A function is noted as called before its caller waits for it.)
    let waits = || called.now().iter().any(|f| !before.contains(f));
    while !waits() && !runs.is_finished() {
        std::thread::yield_now();
    }
    session.make_rest(program).expect("the rest");
    assert!(!session.has_rest());
    (session, main, runs.join().expect("the program"))
}

#[test]
fn a_call_waits_for_the_code_it_needs() {
    let _alone = alone();
    let said = "1\n1\n7\n".to_string();
    for first in [&[][..], &["main"], &["main", "answer"], &["answer", "task"]] {
        for packed in [false, true] {
            let mut p = program(&V1);
            if packed {
                p.funcs.iter_mut().for_each(Function::pack);
            }
            let (mut session, main, ran) = run(&p, first);
            assert_eq!(ran, (0, said.clone()), "{first:?}");
            // The version is compared and swapped as any.
            let same = session.reload(&p);
            assert_eq!(same, Ok(Reload::Swapped { functions: 0 }));
            let next = session.reload(&program(&Edit { value: 2, ..V1 }));
            assert_eq!(next, Ok(Reload::Swapped { functions: 1 }), "{first:?}");
            assert_eq!(call_capturing(main).1, "2\n2\n7\n");
            let poll = session.reload(&program(&Edit {
                value: 2,
                poll: 8,
                ..V1
            }));
            assert_eq!(poll, Ok(Reload::Swapped { functions: 2 }), "{first:?}");
        }
    }
}

/// What a start says it called is what the next one makes first, and that one waits for nothing.
#[test]
fn a_start_says_what_it_called() {
    let _alone = alone();
    let p = program(&V1);
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&p).expect("load").main();
    let called = session.called();
    assert!(called.now().is_empty());
    call_capturing(main);
    // Its slot points at the code itself after the first call: no later one takes the way through the note.
    let slot = session.words("answer");
    let load = std::sync::atomic::Ordering::Acquire;
    assert_eq!(slot.entry.load(load), slot.code.load(load));
    let mut now = called.now();
    now.sort_unstable();
    let mut all = ["main", "answer", "task"].map(called_as);
    all.sort_unstable();
    assert_eq!(now, all);
    let mut next = DevSession::new(&stub_symbols());
    let main = (next.load_called(&p, |s| now.contains(&called_as(s)), &mut vec![])).expect("load");
    assert_eq!(call_capturing(main.main()), (0, "1\n1\n7\n".to_string()));
    let rest = next.make_rest(&p).expect("the rest");
    assert_eq!(rest.functions, 0, "nothing is left");
}

/// A type's table has one address, whichever piece the code that names it is in.
#[test]
fn a_table_is_the_same_in_every_piece() {
    let _alone = alone();
    let p = hot_swap_tables::program(0, 0, 2);
    let whole = DevSession::new(&stub_symbols()).load(&p).expect("load");
    let same = whole.main()();
    for first in [&[][..], &["made"], &["told"], &["run", "made"]] {
        let (mut session, _, (ran, _)) = run(&p, first);
        assert_eq!(ran, same, "{first:?}");
        // An edit of either still finds the one there is.
        let next = session.reload(&hot_swap_tables::program(1, 0, 2));
        assert_eq!(next, Ok(Reload::Swapped { functions: 1 }), "{first:?}");
    }
}

/// `takes(8 integers, 9 floats)`: more than go in registers anywhere, each printed.
fn takes_many() -> Program {
    let (mut pb, rt) = ProgramBuilder::new();
    let params: Vec<Ty> = [vec![I64; 8], vec![F64; 9]].concat();
    let mut fb = FuncBuilder::internal("takes", &params, F64);
    let cur = fb.block();
    let args: Vec<Local> = (0..params.len() as u32).map(|i| fb.param(i)).collect();
    let mut out = Out {
        fb: &mut fb,
        rt: &rt,
        cur,
    };
    for (arg, ty) in args.iter().zip(&params) {
        out.line(copy_local(*arg), *ty);
    }
    let cur = out.cur;
    fb.term(cur, Terminator::Return(copy_local(args[16])));
    let takes = pb.add(fb.finish());
    let mut fb = FuncBuilder::internal("main", &[], Unit);
    let (b, got) = (fb.block(), fb.local(F64));
    let ints = (0..8).map(|i| int(i + 1, I64));
    let floats = (0..9).map(|i| float(f64::from(i) + 0.5, F64));
    let args = ints.chain(floats).collect();
    let cur = fb.call(b, Callee::Func(takes), args, Some(Place::local(got)));
    let mut out = Out {
        fb: &mut fb,
        rt: &rt,
        cur,
    };
    out.line(copy_local(got), F64);
    let cur = out.cur;
    fb.term(cur, Terminator::Return(Operand::Const(Const::Unit, Unit)));
    let main = pb.add(fb.finish());
    pb.add(entry_fn(main));
    pb.p
}

#[test]
fn a_first_call_keeps_its_arguments() {
    let _alone = alone();
    let p = takes_many();
    let ints = (1..=8).map(|i| format!("{i}\n"));
    let floats = (0..9).map(|i| format!("{i}.5\n"));
    let said: String = ints.chain(floats).chain(["8.5\n".to_string()]).collect();
    // Where it has code, through the note of its first call; and where it waits.
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&p).expect("load").main();
    assert_eq!(call_capturing(main), (0, said.clone()));
    assert_eq!(call_capturing(main), (0, said.clone()));
    assert_eq!(run(&p, &["main"]).2, (0, said));
}

/// `velt_main` returns what `run` does: the sum of `value_0()` to `value_<n>()`, each its number, and the first
/// `more` greater.
fn sums(n: i64, more: i64) -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let values: Vec<FuncId> = (0..n)
        .map(|i| {
            let mut fb = FuncBuilder::internal(&format!("value_{i}"), &[], I64);
            let b = fb.block();
            let value = if i == 0 { more } else { i };
            fb.term(b, Terminator::Return(int(value.into(), I64)));
            pb.add(fb.finish())
        })
        .collect();
    let mut fb = FuncBuilder::internal("run", &[], I32);
    let mut b = fb.block();
    let (sum, got, code) = (fb.local(I64), fb.local(I64), fb.local(I32));
    fb.assign(b, sum, Rvalue::Use(int(0, I64)));
    for f in values {
        b = fb.call(b, Callee::Func(f), vec![], Some(Place::local(got)));
        let add = Rvalue::Binary(BinOp::Add, copy_local(sum), copy_local(got));
        fb.assign(b, sum, add);
    }
    fb.assign(b, code, Rvalue::Cast(copy_local(sum), I32));
    fb.term(b, Terminator::Return(copy_local(code)));
    let run = pb.add(fb.finish());
    let (mut fb, b) = main_fb();
    let code = fb.local(I32);
    let b = fb.call(b, Callee::Func(run), vec![], Some(Place::local(code)));
    fb.term(b, Terminator::Return(copy_local(code)));
    pb.add(fb.finish());
    pb.p
}

/// What is called next goes next too: a program that calls one new function after the other waits for each alone,
/// not for all that nobody waits for in between.
#[test]
fn calls_in_a_row_wait_for_nothing_else() {
    let _alone = alone();
    const N: usize = 60;
    let p = sums(N as i64, 0);
    let waited_for = || {
        let mut session = DevSession::new(&stub_symbols());
        (session.load_called(&p, |_| false, &mut vec![])).expect("load");
        let entries: Vec<_> = (0..N)
            .map(|i| session.entry(&format!("value_{i}")).expect("a trampoline") as usize)
            .collect();
        let called = session.called();
        let runs = std::thread::spawn(move || {
            let call = |entry: usize| {
                // SAFETY: the trampoline of a function that takes nothing and returns an `i64`.
                let f: extern "C" fn() -> i64 = unsafe { std::mem::transmute(entry) };
                f()
            };
            entries.into_iter().map(call).sum::<i64>()
        });
        while called.now().is_empty() {
            std::thread::yield_now();
        }
        let rest = session.make_rest(&p).expect("the rest");
        let sum = runs.join().expect("the program");
        assert_eq!(sum, (N * (N - 1) / 2) as i64);
        rest.waited_for
    };
    // (Most times: a busy machine may make all before the first call waits, or hold up the thread that makes it.)
    let slowly = (0..41).filter(|_| waited_for() > N / 2).count();
    assert!(slowly > 20, "{slowly} of 41");
}

/// A signal's handler and what the exit runs never wait, nor does what they call.
#[test]
fn a_handler_has_code_first() {
    let _alone = alone();
    let mut p = sums(3, 0);
    let run = p.funcs.iter_mut().find(|f| f.symbol == "run").expect("run");
    run.symbol = "std_sched_signal".into();
    let mut session = DevSession::new(&stub_symbols());
    let main = (session.load_called(&p, |_| false, &mut vec![])).expect("load");
    assert_eq!(main.main()(), 3);
    assert_eq!(session.make_rest(&p).expect("the rest").functions, 0);
}

/// Each of them is still a function std gives C by that name.
#[test]
fn std_has_the_functions_that_never_wait() {
    fn texts(dir: &std::path::Path, all: &mut String) {
        for e in std::fs::read_dir(dir).expect("std") {
            let path = e.expect("std").path();
            match path.is_dir() {
                true => texts(&path, all),
                false if path.extension().is_some_and(|e| e == "velt") => {
                    all.push_str(&std::fs::read_to_string(&path).expect("std"));
                }
                false => {}
            }
        }
    }
    let mut std = String::new();
    texts(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &mut std,
    );
    for name in crate::dev::late::NEVER_WAIT {
        assert!(std.contains(&format!("@cExport(\"{name}\")")), "{name}");
    }
}

/// Many functions called for the first time by several threads at once, while their code is made and while a
/// save is swapped in: each call runs what its function had before the save or after it.
#[test]
fn first_calls_from_several_threads_and_a_save() {
    first_calls(12);
}

/// The same for minutes, for a machine that orders loads as aarch64 does (`cargo test … -- --ignored`).
#[test]
#[ignore = "takes minutes"]
fn first_calls_thousands_of_times() {
    // Each round has a session of its own, whose notes (dev/notes.rs) are 40 MB of address space. They can't go
    // with it: every function reads their first word as it starts, and the program may run on after its session.
    // A `velt dev` has one; Windows commits them, and has no room for thousands.
    first_calls(if cfg!(windows) { 100 } else { 3000 });
}

fn first_calls(rounds: usize) {
    let _alone = alone();
    const N: i64 = 300;
    let sum = N * (N - 1) / 2;
    let (was, edited) = (sums(N, 0), sums(N, 5));
    for round in 0..rounds {
        let mut session = DevSession::new(&stub_symbols());
        // Half of them have code, whose first calls are noted; the others' callers wait.
        let first = |s: &str| s.ends_with(['0', '2', '4', '6', '8']);
        let main = (session.load_called(&was, first, &mut vec![])).expect("load");
        let main = main.main();
        std::thread::scope(|s| {
            let calls = || {
                let got: Vec<i32> = (0..200).map(|_| main()).collect();
                // The save is seen once and stays.
                let at = got.iter().take_while(|&&n| i64::from(n) == sum).count();
                assert!(
                    got[at..].iter().all(|&n| i64::from(n) == sum + 5),
                    "{got:?}"
                );
            };
            let threads: Vec<_> = (0..6).map(|_| s.spawn(calls)).collect();
            let rest = session.make_rest(&was).expect("the rest");
            // (`run` too.)
            assert_eq!(rest.functions, N as usize / 2 + 1, "round {round}");
            let done = session.reload(&edited);
            assert_eq!(done, Ok(Reload::Swapped { functions: 1 }));
            threads
                .into_iter()
                .for_each(|t| t.join().expect("a thread"));
        });
        assert_eq!(i64::from(main()), sum + 5);
    }
}

/// A first call and a swap at one moment, again and again: the swap stays, whichever comes first.
#[test]
fn a_swap_is_not_undone_by_a_first_call() {
    let _alone = alone();
    use std::sync::atomic::{AtomicUsize, Ordering::*};
    extern "C" fn swapped_in() -> i64 {
        2
    }
    let mut session = DevSession::new(&stub_symbols());
    session.load(&program(&V1)).expect("load");
    let slot = session.words("answer");
    let (old, new) = (slot.code.load(Acquire), swapped_in as *const () as usize);
    let entry = session.entry("answer").expect("a trampoline");
    // SAFETY: `answer`'s trampoline, whose code and `swapped_in` take nothing and return an `i64`.
    let call: extern "C" fn() -> i64 = unsafe { std::mem::transmute(entry) };
    let (go, done) = (&AtomicUsize::new(0), &AtomicUsize::new(0));
    const ROUNDS: usize = 200_000;
    let undone = std::thread::scope(|s| {
        s.spawn(move || {
            for round in 1..=ROUNDS {
                while go.load(Acquire) < round {
                    std::hint::spin_loop();
                }
                // (It failed.)
                if go.load(Acquire) == usize::MAX {
                    return;
                }
                let got = call();
                assert!(got == 1 || got == 2, "{got}");
                done.store(round, Release);
            }
        });
        for round in 1..=ROUNDS {
            slot.starts_with(old);
            go.store(round, Release);
            // (Sooner and later than the call.)
            (0..round % 64).for_each(|_| std::hint::spin_loop());
            slot.set(new);
            while done.load(Acquire) != round {
                std::hint::spin_loop();
            }
            if slot.entry.load(Acquire) != new {
                go.store(usize::MAX, Release);
                return Some(round);
            }
        }
        None
    });
    assert_eq!(undone, None, "the round whose swap a first call undid");
    assert_eq!(call(), 2);
}
