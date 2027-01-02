//! Lifetimes of locals in the IR (`function/lifetimes.rs`): between them LLVM gives two locals one
//! place on the stack.

use super::builder::*;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

/// A main with `n` texts one after another, each given to `use_text` by its address.
fn texts(n: usize) -> Program {
    let mut pb = ProgramBuilder::new();
    let sink = pb.ext("use_text", &[Ptr], Unit, false);
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let mut b = fb.block();
    for _ in 0..n {
        let (text, at) = (fb.local(Agg(STR_AGG)), fb.local(Ptr));
        let words = (1..=3).map(|w| int(w, U64)).collect();
        fb.assign(b, text, Rvalue::Aggregate(STR_AGG, words));
        fb.assign(b, at, Rvalue::AddrOf(Place::local(text)));
        b = fb.call(b, Callee::Extern(sink), vec![copy_local(at)], None);
    }
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

/// Each text lives from its write to the end of the call it is given to, in a block of its own.
#[test]
fn a_large_function_s_texts_live_one_after_another() {
    let ir = crate::emit_ir(&texts(60), "x86_64-unknown-linux-gnu").unwrap();
    let mut alive = 0;
    let (mut begun, mut most) = (0, 0);
    for line in ir.lines() {
        if line.contains("call void @llvm.lifetime.start.p0(i64 -1, ptr %l") {
            (alive, begun) = (alive + 1, begun + 1);
            most = most.max(alive);
        } else if line.contains("call void @llvm.lifetime.end.p0(i64 -1, ptr %l") {
            alive -= 1;
        }
    }
    assert_eq!((begun, alive, most), (60, 0, 1), "{ir}");
}

/// A function with little on its stack is compiled as before.
#[test]
fn a_small_function_has_no_lifetimes() {
    let ir = crate::emit_ir(&texts(40), "x86_64-unknown-linux-gnu").unwrap();
    assert!(!ir.contains("llvm.lifetime"), "{ir}");
}

/// Texts that a called function writes through its out-pointer, in a loop: each lives from its call to
/// the next one's, not on through the loop, also where that function's body is put away
/// (`emit_objects_packing`). Its callers go by the name of its last parameter.
#[test]
fn a_packed_callee_s_out_pointer_is_known() {
    let mut pb = ProgramBuilder::new();
    let sink = pb.ext("use_text", &[Ptr], Unit, false);
    let more = pb.ext("more", &[], Bool, false);
    let mut callee = FuncBuilder::internal("fill", &[Ptr], Unit);
    let b = callee.block();
    callee.ret(b, Operand::Const(Const::Unit, Unit));
    let mut callee = callee.finish();
    callee.locals[0].set_name(Some("ret.out".into()));
    let callee = pb.add(callee);
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let (entry, first, end) = (fb.block(), fb.block(), fb.block());
    fb.goto(entry, first);
    let mut b = first;
    for _ in 0..60 {
        let (text, at) = (fb.local(Agg(STR_AGG)), fb.local(Ptr));
        fb.assign(b, at, Rvalue::AddrOf(Place::local(text)));
        b = fb.call(b, Callee::Func(callee), vec![copy_local(at)], None);
        b = fb.call(b, Callee::Extern(sink), vec![copy_local(at)], None);
    }
    let again = fb.local(Bool);
    b = fb.call(b, Callee::Extern(more), vec![], Some(again));
    fb.branch(b, again, first, end);
    fb.ret(end, int(0, I32));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let print = |p: &Program| {
        let target = crate::target::normalize("x86_64-unknown-linux-gnu").unwrap();
        crate::module::emit_module(p, &target, true).unwrap()
    };
    let whole = print(&p);
    let ends = whole.matches("call void @llvm.lifetime.end.p0(").count();
    assert_eq!(ends, 60, "{whole}");
    let callee = p.funcs.iter_mut().find(|f| f.symbol == "fill");
    callee.expect("it is there").pack();
    assert_eq!(print(&p), whole);
}
