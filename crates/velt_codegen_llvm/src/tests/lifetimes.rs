//! Marks on the locals kept in the frame (`function/lifetimes.rs`): where each starts and ends.

use super::builder::*;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

use crate::emit_ir;

/// `two_strings` has `fill` write its local 1 and `read` read it, then the same with local 2. With
/// `kept`, the address of local 1 is stored in memory between the two; with `c`, `read` is a C
/// function the program declares.
fn two_strings(kept: bool, c: bool) -> String {
    let mut pb = ProgramBuilder::new();
    let fill = pb.ext("velt_test_fill", &[Ptr], Unit, false);
    let read = pb.ext("velt_test_read", &[Ptr], Unit, false);
    if c {
        pb.p.externs[read.0 as usize].c_decl = Some("main.velt:1:1".into());
    }
    let mut fb = FuncBuilder::export("two_strings", &[Ptr], Unit);
    let mut b = fb.block();
    let out = fb.param(0);
    let strings = [fb.local(Agg(STR_AGG)), fb.local(Agg(STR_AGG))];
    for (i, s) in strings.into_iter().enumerate() {
        let at = fb.local(Ptr);
        for f in [fill, read] {
            fb.assign(b, at, Rvalue::AddrOf(Place::local(s)));
            b = fb.call(b, Callee::Extern(f), vec![copy_local(at)], None);
        }
        if kept && i == 0 {
            fb.assign(b, at, Rvalue::AddrOf(Place::local(s)));
            fb.push(
                b,
                Stmt::Assign(deref(out, Ptr), Rvalue::Use(copy_local(at))),
            );
        }
    }
    fb.ret(b, Operand::Const(Const::Unit, Unit));
    pb.add(fb.finish());
    let mut main = FuncBuilder::export("velt_main", &[], I32);
    let b = main.block();
    main.ret(b, int(0, I32));
    pb.add(main.finish());
    emit_ir(&pb.finish(), "x86_64-unknown-linux-gnu").expect("emit_ir")
}

/// The marks and calls of `ir`, in order: `+1` starts local 1, `-1` ends it.
fn order(ir: &str) -> Vec<String> {
    (ir.lines())
        .filter(|l| !l.starts_with("declare"))
        .filter_map(|l| {
            let slot = || l.rsplit("%l").next().unwrap_or("").trim_end_matches(')');
            match l {
                _ if l.contains("lifetime.start") => Some(format!("+{}", slot())),
                _ if l.contains("lifetime.end") => Some(format!("-{}", slot())),
                _ if l.contains("velt_test_fill") => Some("fill".into()),
                _ if l.contains("velt_test_read") => Some("read".into()),
                _ => None,
            }
        })
        .collect()
}

#[test]
fn a_local_is_marked_from_its_first_write_to_its_last_read() {
    let ir = two_strings(false, false);
    assert_eq!(
        order(&ir),
        ["+1", "fill", "read", "-1", "+2", "fill", "read", "-2"],
        "{ir}"
    );
}

#[test]
fn a_local_whose_address_is_kept_has_no_marks() {
    let ir = two_strings(true, false);
    assert_eq!(
        order(&ir),
        ["fill", "read", "+2", "fill", "read", "-2"],
        "{ir}"
    );
}

#[test]
fn a_local_a_c_function_was_given_has_no_marks() {
    let ir = two_strings(false, true);
    assert_eq!(order(&ir), ["fill", "read", "fill", "read"], "{ir}");
}
