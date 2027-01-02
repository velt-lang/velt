//! std's `strEquals` in a release module (strings.rs `hook_fast_path`, inlining.rs
//! `Caps::left_out`): every call becomes the `velt.str_eq` helper, so the body is left out,
//! unless something takes the function's address, which the helper can't stand for.

use super::builder::*;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

/// An exported `probe` calling `strEquals` once; `taken`: also its address, in a static (a table
/// entry, `true`) or as a value in `probe` (`false`).
fn program(taken: Option<bool>) -> Program {
    let mut pb = ProgramBuilder::new();
    let symbol = velt_vir::mangle::mangle(velt_vir::math::STR_EQUALS);
    let eq = {
        let mut fb = FuncBuilder::internal(&symbol, &[Ptr, Ptr], Bool);
        let b = fb.block();
        fb.ret(b, Operand::Const(Const::Bool(true), Bool));
        pb.add(fb.finish())
    };
    let table = (taken == Some(true)).then(|| pb.stat_with(&[0; 8], 8, vec![(0, Const::Func(eq))]));
    let mut fb = FuncBuilder::export("probe", &[Ptr, Ptr], I32);
    let b = fb.block();
    let r = fb.local(Bool);
    let args = vec![copy_local(fb.param(0)), copy_local(fb.param(1))];
    let b = fb.call(b, Callee::Func(eq), args, Some(r));
    if let Some(t) = table {
        let v = fb.local(Ptr);
        fb.assign(b, v, Rvalue::Use(Operand::Const(Const::Static(t), Ptr)));
    }
    if taken == Some(false) {
        let v = fb.local(Ptr);
        fb.assign(b, v, Rvalue::Use(Operand::Const(Const::Func(eq), Ptr)));
    }
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

fn defines_str_equals(ir: &str) -> bool {
    let symbol = velt_vir::mangle::mangle(velt_vir::math::STR_EQUALS);
    ir.lines()
        .any(|l| l.starts_with("define") && l.contains(&symbol))
}

#[test]
fn a_str_equals_only_called_is_left_out() {
    let ir = crate::emit_ir(&program(None), "x86_64-unknown-linux-gnu").unwrap();
    assert!(ir.contains("@velt.str_eq("), "{ir}");
    assert!(!defines_str_equals(&ir), "{ir}");
}

#[test]
fn a_str_equals_whose_address_is_taken_keeps_its_body() {
    for (how, taken) in [("in a static", true), ("as a value", false)] {
        let ir = crate::emit_ir(&program(Some(taken)), "x86_64-unknown-linux-gnu").unwrap();
        assert!(
            defines_str_equals(&ir),
            "address taken {how}, body left out:\n{ir}"
        );
        assert!(ir.contains("@velt.str_eq("), "{ir}");
    }
}

/// The entry of a prebuilt object is declared with what its definition says of its strings'
/// addresses, which a call across objects can't see: a copy is then written where it is wanted.
#[test]
fn a_prebuilt_string_hook_is_declared_with_its_attributes() {
    let mut pb = ProgramBuilder::new();
    let clone = pb.ext("velt_hook_str_clone", &[Ptr, Ptr], Unit, false);
    let append = pb.ext("velt_hook_str_append", &[Ptr, Ptr], Unit, false);
    let mut fb = FuncBuilder::export("ex_texts", &[Ptr, Ptr], Unit);
    let b = fb.block();
    let (from, to) = (fb.param(0), fb.param(1));
    let args = || vec![copy_local(from), copy_local(to)];
    let b = fb.call(b, Callee::Extern(clone), args(), None);
    let b = fb.call(b, Callee::Extern(append), args(), None);
    fb.ret(b, Operand::Const(Const::Unit, Unit));
    pb.add(fb.finish());
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    let ir = crate::emit_ir(&pb.finish(), "x86_64-unknown-linux-gnu").unwrap();
    let (lent, size) = ("ptr nocapture readonly nonnull", "dereferenceable(24)");
    for declared in [
        format!("@\"velt_hook_str_clone\"({lent} {size}, ptr noalias nocapture nonnull {size})"),
        format!("@\"velt_hook_str_append\"(ptr nocapture nonnull {size}, {lent} {size})"),
    ] {
        assert!(ir.contains(&declared), "{declared}\n{ir}");
    }
}
