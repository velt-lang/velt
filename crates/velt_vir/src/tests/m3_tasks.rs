//! A `Mutex`'s `with` in a program sema did not walk, so without std's hooks.

use velt_sema::hir::{AdtKind, BinOp as B, Def, DefId, Intrinsic as I, TyKind};

use super::builder::*;
use super::builder_m2::*;
use super::run;

/// `struct Mutex<T> { lock: u64; value: T }` as the prelude declares it.
fn mutex_def(pb: &mut PB) -> DefId {
    let u64t = pb.ty(TyKind::Int(velt_sema::hir::IntTy::U64));
    let p0 = pb.param(0);
    let mut m = adt(
        "Mutex",
        AdtKind::Struct,
        vec![("lock", u64t, None), ("value", p0, None)],
    );
    m.generics = 1;
    pb.add_def(Def::Adt(m))
}

/// `const m = new Mutex<i64>(1); m.with((v) => { v += 41; }); console.log(m.with((v) => v));` in a
/// program sema did not walk: no runtime has a `Mutex` lock to fall back on (#4079), so a lock
/// without std's hooks demanded is an internal error, not a call to a function that is gone.
#[test]
#[should_panic(expected = "ICE: a Mutex lock in a program sema demanded no Mutex hooks for")]
fn a_mutex_lock_without_its_hooks_is_an_internal_error() {
    let mut pb = PB::new();
    let t = pb.t;
    let mutex = mutex_def(&mut pb);
    let mi = pb.adt_ty(mutex, vec![t.i64]);
    let (inc_ty, get_ty) = (pb.fn_ty(vec![t.i64], t.unit), pb.fn_ty(vec![t.i64], t.i64));
    let inc = closure_def(
        &mut pb,
        "main::{closure#0}",
        t.unit,
        &[],
        &[("v", t.i64)],
        |f, _, ps| vec![se(cassign(B::Add, f.bm(ps[0]), int(41, t.i64), t))],
    );
    let get = closure_def(
        &mut pb,
        "main::{closure#1}",
        t.i64,
        &[],
        &[("v", t.i64)],
        |f, _, ps| vec![ret(Some(f.cp(ps[0])))],
    );
    let mut f = FB::new("main", t.unit);
    let m = f.local("m", mi);
    let body = vec![
        let_(m, intr(I::MutexNew, vec![int(1, t.i64)], mi)),
        se(intr(
            I::MutexWith,
            vec![f.bw(m), closure(inc, inc_ty)],
            t.unit,
        )),
        se(print(
            vec![intr(
                I::MutexWith,
                vec![f.bw(m), closure(get, get_ty)],
                t.i64,
            )],
            t,
        )),
    ];
    pb.add_main(f.build(body));
    run(&pb.finish());
}
