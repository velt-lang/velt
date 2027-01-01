//! Functions translate and compile on several threads (parallel.rs): the object must be the same
//! bytes whatever the number of threads, including the C library functions declared on first
//! use, and the line tables and unwind info of every function.

use super::*;
use crate::CodegenOptions;
use crate::{bodies, compile_functions, emit_object_from, emit_object_on, emit_ready, module};

/// A program of `n` functions of very different sizes (so threads finish out of order), some
/// taking float remainders (`fmod`, `fmodf`: declared when a function first needs them), with
/// source locations (line tables), all called from `velt_main`.
fn many_functions(n: u32) -> Program {
    let (mut pb, _rt) = ProgramBuilder::new();
    pb.p.files = vec!["many.velt".into()];
    let mut ids = Vec::new();
    for i in 0..n {
        let mut fb = FuncBuilder::internal(&format!("f{i}"), &[Ty::F64], Ty::F64);
        let x = fb.param(0);
        let mut b = fb.block();
        let acc = fb.local(Ty::F64);
        fb.assign(b, acc, Rvalue::Use(copy_local(x)));
        // Sizes from 1 to ~400 statements, the large ones early.
        let len = 1 + (n - i) * 7 % 400;
        for k in 0..len {
            let op = match (i % 5, k % 3) {
                (1, 0) => BinOp::Rem,
                _ => BinOp::Add,
            };
            let next = fb.local(Ty::F64);
            let rv = Rvalue::Binary(op, copy_local(acc), float(f64::from(k + 1), Ty::F64));
            fb.assign(b, next, rv);
            fb.assign(b, acc, Rvalue::Use(copy_local(next)));
            if k % 50 == 49 {
                let c = fb.block();
                fb.term(b, Terminator::Goto(c));
                b = c;
            }
        }
        if i % 7 == 3 {
            // An f32 remainder: `fmodf`.
            let a = fb.local(Ty::F32);
            fb.assign(b, a, Rvalue::Cast(copy_local(acc), Ty::F32));
            let r = fb.local(Ty::F32);
            let rv = Rvalue::Binary(BinOp::Rem, copy_local(a), float(3.0, Ty::F32));
            fb.assign(b, r, rv);
            fb.assign(b, acc, Rvalue::Cast(copy_local(r), Ty::F64));
        }
        fb.term(b, Terminator::Return(copy_local(acc)));
        let mut f = fb.finish();
        let stmts: Vec<usize> = f.blocks.iter().map(|b| b.stmts.len()).collect();
        f.locs = located(i, &stmts);
        ids.push(pb.add(f));
    }
    let (mut fb, mut cur) = main_fb();
    let v = fb.local(Ty::F64);
    for id in ids {
        cur = fb.call(
            cur,
            Callee::Func(id),
            vec![float(1.5, Ty::F64)],
            Some(Place::local(v)),
        );
    }
    pb.add(finish_main(fb, cur, 0));
    pb.p
}

/// Source locations for a function's statements and terminators: line `i + 1` of file 0.
fn located(i: u32, stmts: &[usize]) -> Vec<Vec<Option<SrcLoc>>> {
    let loc = SrcLoc {
        file: 0,
        line: i + 1,
        col: 1,
    };
    stmts.iter().map(|&n| vec![Some(loc); n + 1]).collect()
}

#[test]
fn objects_are_the_same_on_any_number_of_threads() {
    let program = many_functions(300);
    velt_vir::verify(&program).unwrap_or_else(|e| panic!("invalid VIR: {e:?}"));
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "aarch64-apple-darwin",
    ] {
        let opts = CodegenOptions {
            target: target.into(),
            optimize: false,
            cpu: None,
            library: false,
        };
        let emit = |jobs| {
            emit_object_on(&program, &opts, None, &mut Vec::new(), jobs)
                .unwrap()
                .0
        };
        let one = emit(1);
        for jobs in [2, 3, 8, 32] {
            assert!(
                emit(jobs) == one,
                "{target}: {jobs} threads made another object"
            );
        }
        // Each C library function is imported once.
        let file = object::File::parse(&*one).unwrap();
        use object::{Object, ObjectSymbol};
        for lib in ["fmod", "fmodf"] {
            let name = super::objects::obj_name(file.format(), lib);
            let n = file.symbols().filter(|s| s.name() == Ok(&name)).count();
            assert_eq!(n, 1, "{target}: `{lib}` symbols");
        }
    }
}

/// A caller that is done with the program gets the same object, though each function's code is
/// freed once it is compiled (also one compiled again, after its first `fmod`), and nothing of
/// the code or the statics is left in the program.
#[test]
fn freeing_the_program_on_the_way_gives_the_same_object() {
    for target in ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"] {
        let opts = CodegenOptions {
            target: target.into(),
            optimize: false,
            cpu: None,
            library: false,
        };
        let program = many_functions(300);
        let kept = emit_object_on(&program, &opts, None, &mut Vec::new(), 4).unwrap();
        for jobs in [1, 4] {
            let mut freed = program.clone();
            let whole = bodies::Program::Freeing(&mut freed);
            let how = module::How {
                cache: None,
                kept: None,
                ready: None,
                used: None,
                jobs,
            };
            let emitted = emit_object_from(whole, &opts, how, &mut Vec::new()).unwrap();
            assert!(emitted.0 == kept.0, "{target}: {jobs} threads");
            assert!(freed.statics.iter().all(|s| s.bytes.is_empty()));
            for (f, before) in freed.funcs.iter().zip(&program.funcs) {
                assert!(f.blocks.is_empty() && f.locs.is_empty(), "{}", f.symbol);
                assert_eq!(f.locals.len(), f.params.len(), "{}", f.symbol);
                assert_eq!((&f.symbol, f.ret), (&before.symbol, before.ret));
            }
        }
    }
}

/// Functions compiled before the module is declared (ready.rs), some then removed from the program
/// and the others renumbered: the object of the program without them. What the caller does with a
/// function first is in its code, and its error stops the build at the first such function.
#[test]
fn functions_compiled_ahead_give_the_same_object() {
    for target in ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"] {
        let opts = CodegenOptions {
            target: target.into(),
            optimize: false,
            cpu: None,
            library: false,
        };
        let program = many_functions(300);
        // One more function before the others, so that every number changes, with an extern that
        // only it calls.
        let mut more = program.clone();
        for block in more.funcs.iter_mut().flat_map(|f| &mut f.blocks) {
            if let Terminator::Call {
                callee: Callee::Func(id),
                ..
            } = &mut block.term
            {
                id.0 += 1;
            }
        }
        let only = velt_vir::vir::ExternId(more.externs.len() as u32);
        more.externs.push(velt_vir::vir::ExternFn {
            symbol: "only_the_removed_one".into(),
            params: vec![],
            ret: Ty::Unit,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        });
        let mut fb = FuncBuilder::internal("removed", &[], Ty::Unit);
        let b = fb.block();
        let b = fb.call(b, Callee::Extern(only), vec![], None);
        fb.term(b, Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)));
        more.funcs.insert(0, fb.finish());
        let wanted = emit_object_on(&program, &opts, None, &mut Vec::new(), 4).unwrap();
        let mut ready = compile_functions(&mut more, &opts, None, &Refusing(&[])).unwrap();
        assert!(more.funcs.iter().all(|f| f.blocks.is_empty()));
        assert_eq!(ready.notes().len(), more.funcs.len());
        assert_eq!(ready.notes()[0].extern_calls, [only]);
        more.funcs.remove(0);
        let to = (0..=more.funcs.len() as u32).map(|i| i.checked_sub(1).map(FuncId));
        ready.renumbered(to.collect());
        let emitted = emit_ready(&mut more, &opts, ready, &mut Vec::new()).unwrap();
        assert!(emitted.0 == wanted.0, "{target}");

        let refused = compile_functions(&mut program.clone(), &opts, None, &Refusing(&[7, 250]));
        assert_eq!(refused.err().as_deref(), Some("function 7 is refused"));
    }
}

/// Leaves every function as it is, and refuses these.
struct Refusing(&'static [u32]);

impl crate::Prepare for Refusing {
    fn change(&self, _: &Program, _: FuncId, _: &mut Function) {}

    fn check(&self, _: &Program, id: FuncId, _: &Function) -> Result<(), String> {
        match self.0.contains(&id.0) {
            true => Err(format!("function {} is refused", id.0)),
            false => Ok(()),
        }
    }
}
