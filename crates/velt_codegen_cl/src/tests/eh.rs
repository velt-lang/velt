//! Velt's exceptions in the `velt dev` JIT (crate::eh, crate::eh_seh, crate::eh_pads): `velt_eh_catches` is
//! 1 where its landing pads and handlers are registered (unwind/jit_systemv.rs, unwind/jit_windows.rs), as
//! in an object, and a raise runs the pads on its way to the catch. Programs that catch are run by veltc's
//! `unwinding` test, under `velt dev` too.

use cranelift_jit::{JITBuilder, JITModule};
use velt_vir::eh::{self, Catching};
use velt_vir::vir::{Callee, Const, FuncId, Operand, Place, Program, Rvalue, Terminator, Ty};

use super::jit::{call_capturing, stub_symbols};
use super::{copy_local, finish_main, int, main_fb, FuncBuilder, Out, ProgramBuilder, Rt};

/// How code for this machine catches.
fn catching() -> Catching {
    Catching::of_triple(&crate::host_triple())
}

#[test]
fn the_jit_catches_where_it_registers_landing_pads() {
    let (mut pb, _) = ProgramBuilder::new();
    let (params, ret) = velt_vir::eh::catches_signature();
    assert!(params.is_empty());
    let ext = pb.ext(velt_vir::eh::CATCHES, &[], ret, false);
    let mut fb = FuncBuilder::internal("catches", &[], Ty::U64);
    let (r, out) = (fb.local(ret), fb.local(Ty::U64));
    let bb = fb.block();
    let bb = fb.call(bb, Callee::Extern(ext), vec![], Some(Place::local(r)));
    fb.assign(bb, out, Rvalue::Cast(copy_local(r), Ty::U64));
    fb.term(bb, Terminator::Return(copy_local(out)));
    pb.add(fb.finish());
    let program = pb.p;

    let isa = crate::isa::make_isa("", None, false, true).expect("ISA");
    let jb = JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names());
    let mut module = JITModule::new(jb);
    let built = crate::module::build_module(
        &mut module,
        &*isa,
        &program,
        &crate::module::Naming::Program,
    )
    .expect("build");
    module.finalize_definitions().expect("finalize");
    let code = module.get_finalized_function(built.funcs[0].expect("defined"));
    // SAFETY: `catches` was compiled with signature () -> U64 for the host.
    let catches: extern "C" fn() -> u64 = unsafe { std::mem::transmute(code) };
    assert_eq!(catches(), u64::from(catching().catches()));
}

/// The object raised: what the unwinders want of it is its class, and on Windows its own address at 8.
extern "C" fn test_object() -> *mut u64 {
    let object = Box::leak(Box::new([0u64; 16]));
    object[0] = eh::CLASS;
    if catching() == Catching::Seh {
        object[1] = object.as_ptr() as u64;
    }
    object.as_mut_ptr()
}

/// `raise(object)`, which doesn't return.
fn raise(pb: &mut ProgramBuilder) -> FuncId {
    let mut fb = FuncBuilder::internal("raise", &[Ty::Ptr], Ty::I64);
    let object = copy_local(fb.param(0));
    let b = fb.block();
    let (ext, args, dest) = match catching() {
        Catching::Seh => {
            let params = [Ty::U32, Ty::U32, Ty::U32, Ty::Ptr];
            let of = fb.local(Ty::Ptr);
            let at = Rvalue::Binary(velt_vir::vir::BinOp::PtrAdd, object, int(8, Ty::I64));
            fb.assign(b, of, at);
            let number = |n: u32| int(n.into(), Ty::U32);
            let args = vec![number(eh::SEH_CODE), number(1), number(1), copy_local(of)];
            (
                pb.ext("RaiseException", &params, Ty::Unit, false),
                args,
                None,
            )
        }
        _ => {
            let ext = pb.ext("_Unwind_RaiseException", &[Ty::Ptr], Ty::I32, false);
            (ext, vec![object], Some(Place::local(fb.local(Ty::I32))))
        }
    };
    let b = fb.call(b, Callee::Extern(ext), args, dest);
    fb.term(b, Terminator::Return(int(0, Ty::I64)));
    pb.add(fb.finish())
}

/// `name(object)`: calls `quiet()`, then `inner(object)`, each with a pad that prints a number (the
/// first -1, the second `says`, held across the call in a local) and resumes.
fn passes(
    pb: &mut ProgramBuilder,
    rt: &Rt,
    name: &str,
    quiet: FuncId,
    inner: (FuncId, i64),
) -> FuncId {
    let (params, ret) = eh::resume_signature();
    let resume = pb.ext(eh::RESUME, &params, ret, true);
    let mut fb = FuncBuilder::internal(name, &[Ty::Ptr], Ty::I64);
    let object = copy_local(fb.param(0));
    let (says, got) = (fb.local(Ty::I64), fb.local(Ty::I64));
    let mut at = fb.block();
    fb.assign(at, says, Rvalue::Use(int(inner.1.into(), Ty::I64)));
    let calls = [
        (quiet, vec![], int(-1, Ty::I64)),
        (inner.0, vec![object], copy_local(says)),
    ];
    for (callee, args, number) in calls {
        let (next, pad) = (fb.block(), fb.block());
        fb.term(
            at,
            Terminator::Call {
                callee: Callee::Func(callee),
                args,
                dest: Some(Place::local(got)),
                next,
                unwind: Some(pad),
            },
        );
        let mut out = Out {
            fb: &mut fb,
            rt,
            cur: pad,
        };
        out.line(number, Ty::I64);
        let end = out.cur;
        let end = fb.call(end, Callee::Extern(resume), vec![], None);
        fb.term(end, Terminator::Unreachable);
        at = next;
    }
    fb.term(at, Terminator::Return(copy_local(got)));
    pb.add(fb.finish())
}

/// `velt_main` catches what `outer` lets pass from `inner` from `raise`, twice, and prints whether it
/// got the object.
fn catches_twice() -> Program {
    let (mut pb, rt) = ProgramBuilder::new();
    let (params, ret) = eh::try_signature();
    let try_ = pb.ext(eh::TRY, &params, ret, false);
    let object_ = pb.ext("test_object", &[], Ty::Ptr, false);
    let raise = raise(&mut pb);
    let mut quiet = FuncBuilder::internal("quiet", &[], Ty::I64);
    let b = quiet.block();
    quiet.term(b, Terminator::Return(int(7, Ty::I64)));
    let quiet = pb.add(quiet.finish());
    let inner = passes(&mut pb, &rt, "inner", quiet, (raise, 1));
    let outer = passes(&mut pb, &rt, "outer", quiet, (inner, 2));
    let mut code = FuncBuilder::internal("code", &[Ty::Ptr], Ty::Unit);
    let b = code.block();
    let object = copy_local(code.param(0));
    let got = Place::local(code.local(Ty::I64));
    let b = code.call(b, Callee::Func(outer), vec![object], Some(got));
    code.term(b, Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)));
    let code = pb.add(code.finish());

    let (mut fb, mut cur) = main_fb();
    let (object, got) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr));
    let (same, number) = (fb.local(Ty::Bool), fb.local(Ty::I64));
    for _ in 0..2 {
        cur = fb.call(
            cur,
            Callee::Extern(object_),
            vec![],
            Some(Place::local(object)),
        );
        let code = Operand::Const(Const::Func(code), Ty::Ptr);
        let args = vec![code, copy_local(object)];
        cur = fb.call(cur, Callee::Extern(try_), args, Some(Place::local(got)));
        let equal = Rvalue::Binary(
            velt_vir::vir::BinOp::Eq,
            copy_local(got),
            copy_local(object),
        );
        fb.assign(cur, same, equal);
        fb.assign(cur, number, Rvalue::Cast(copy_local(same), Ty::I64));
        let mut out = Out {
            fb: &mut fb,
            rt: &rt,
            cur,
        };
        out.line(copy_local(number), Ty::I64);
        cur = out.cur;
    }
    pb.add(finish_main(fb, cur, 0));
    pb.p
}

/// Each frame's pad runs once per raise, with its own values back, and a call that returns runs none.
#[test]
fn a_raise_runs_the_pads_up_to_the_catch() {
    if !catching().catches() {
        return;
    }
    let mut symbols = stub_symbols().to_vec();
    symbols.push(("test_object", test_object as *const u8));
    let mut session = crate::DevSession::new(&symbols);
    let loaded = session.load(&catches_twice()).expect("load");
    let want = "1\n2\n1\n1\n2\n1\n";
    assert_eq!(call_capturing(loaded.main()), (0, want.to_string()));
}
