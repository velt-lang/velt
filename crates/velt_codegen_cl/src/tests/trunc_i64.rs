//! `Intrinsic::TruncI64` (#4315), JIT-compiled for the host: exact in `i64`'s range, and for
//! `NaN` and out of range the value the LLVM backend's code gives on the same target (vir.rs
//! invariant 12): x86-64's `cvttsd2si` gives `i64::MIN`, elsewhere the conversion saturates.

use cranelift_jit::{JITBuilder, JITModule};
use velt_vir::vir::{Intrinsic, Program, Rvalue, Terminator, Ty};

use super::{copy_local, FuncBuilder, ProgramBuilder};

/// `trunc_f64(x)` and `trunc_f32(x)`, in that order.
fn program() -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    for (name, ty, f32) in [("trunc_f64", Ty::F64, false), ("trunc_f32", Ty::F32, true)] {
        let mut fb = FuncBuilder::internal(name, &[ty], Ty::I64);
        let r = fb.local(Ty::I64);
        let b = fb.block();
        let x = copy_local(fb.param(0));
        fb.assign(
            b,
            r,
            Rvalue::Intrinsic(Intrinsic::TruncI64 { f32 }, vec![x]),
        );
        fb.term(b, Terminator::Return(copy_local(r)));
        pb.add(fb.finish());
    }
    pb.p
}

/// What the LLVM backend's code gives for `x` on the host.
fn expected(x: f64) -> i64 {
    match Intrinsic::trunc_i64(x) {
        Some(i) => i,
        None if cfg!(target_arch = "x86_64") => i64::MIN,
        // Saturating, `NaN` to 0: Rust's `as`.
        None => x as i64,
    }
}

fn doubles() -> Vec<f64> {
    let mut xs = vec![
        0.0,
        -0.0,
        0.5,
        -0.5,
        -1.5,
        1e300,
        -1e300,
        f64::MAX,
        f64::MIN,
        5e-324,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        -f64::NAN,
    ];
    for e in [31, 52, 53, 62, 63, 64] {
        let p = 2f64.powi(e);
        let below = f64::from_bits(p.to_bits() - 1);
        let above = f64::from_bits(p.to_bits() + 1);
        for x in [p, below, above, p + 0.5, p - 1.0] {
            xs.extend([x, -x]);
        }
    }
    xs
}

type F2I = extern "C" fn(f64) -> i64;
type S2I = extern "C" fn(f32) -> i64;

#[test]
fn trunc_i64_gives_what_the_llvm_backend_gives() {
    for optimize in [false, true] {
        let isa = crate::isa::make_isa(&crate::host_triple(), None, optimize, true).expect("ISA");
        let mut jb = JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names());
        for (name, p) in super::jit::stub_symbols() {
            jb.symbol(name, p);
        }
        let mut module = JITModule::new(jb);
        let program = program();
        let built = crate::module::build_module(
            &mut module,
            &*isa,
            &program,
            &crate::module::Naming::Program,
        )
        .expect("build");
        module.finalize_definitions().expect("finalize");
        let code = |k: usize| module.get_finalized_function(built.funcs[k].expect("defined"));
        // SAFETY: the finalized functions of `program`, of these signatures.
        let (f64s, f32s) = unsafe {
            use std::mem::transmute;
            (
                transmute::<*const u8, F2I>(code(0)),
                transmute::<*const u8, S2I>(code(1)),
            )
        };
        let mut bad = vec![];
        for x in doubles() {
            let got = f64s(x);
            if got != expected(x) {
                bad.push(format!("f64 {x:e}: {got}, want {}", expected(x)));
            }
            let s = x as f32;
            let got = f32s(s);
            if got != expected(f64::from(s)) {
                bad.push(format!("f32 {s:e}: {got}, want {}", expected(f64::from(s))));
            }
        }
        unsafe { module.free_memory() };
        assert!(bad.is_empty(), "optimize={optimize}:\n{}", bad.join("\n"));
    }
}
