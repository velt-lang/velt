//! A call an inlined body brings into a loop, passing a static, keeps the loop limit in
//! later rounds (#4336): passed directly, through a local, by a local's address, or as a
//! `string` literal's value.

use super::*;

#[test]
fn a_nested_call_passing_a_static_keeps_the_loop_limit() {
    // As above, but `outer` passes `leaf` a static (a literal key): its copy in the loop is
    // inlined, since the callee folds what it tests of the key.
    nested_call_passing_a_static(Key::Direct);
}

#[test]
fn a_nested_call_passing_a_local_holding_a_static_keeps_the_loop_limit() {
    // The static is stored in a local first, which the call passes.
    nested_call_passing_a_static(Key::Local);
}

#[test]
fn a_nested_call_passing_the_address_of_a_local_holding_a_static_keeps_the_loop_limit() {
    // An `any` key's shape: the static is the second half of a pair in a local, and the call
    // passes the pair's address.
    nested_call_passing_a_static(Key::Address);
}

#[test]
fn a_nested_call_passing_a_string_literal_keeps_the_loop_limit() {
    // A `string` literal's shape: a value `{ static as u64, length, 0 }` built in a local, whose
    // address the call passes (`Lexer.at("//")`, #4336).
    nested_call_passing_a_static(Key::Literal);
}

/// How `outer` passes the static to `leaf` in [`nested_call_passing_a_static`].
#[derive(Clone, Copy)]
enum Key {
    Direct,
    Local,
    Address,
    Literal,
}

/// `leaf(x, key)`, past `NESTED_LOOP_COST` and under `LOOP_COST`, called twice by `outer` with a
/// static passed as `how` says; the loop's copy of `outer` must have both calls inlined.
fn nested_call_passing_a_static(how: Key) {
    let mut pb = ProgramBuilder::new();
    let key = pb.stat(b"key", 1);
    let pair = pb.agg("pair", 16, 8, &[(Ty::I64, 0), (Ty::Ptr, 8)]);
    let text = pb.agg("text", 24, 8, &[(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16)]);
    let mut fb = FuncBuilder::new("leaf", &[Ty::I64, Ty::Ptr], Ty::I64, Linkage::Internal);
    let x = fb.param(0);
    let b = fb.block();
    for _ in 0..NESTED_LOOP_COST + 50 {
        fb.assign(b, x, bin(BinOp::Add, copy_local(x), int(1, Ty::I64)));
    }
    fb.ret(b, copy_local(x));
    let leaf = pb.add(fb.finish());
    let mut fb = FuncBuilder::new("outer", &[Ty::I64], Ty::I64, Linkage::Internal);
    let acc = fb.param(0);
    let mut at = fb.block();
    let stat = Operand::Const(Const::Static(key), Ty::Ptr);
    let arg = match how {
        Key::Direct => stat,
        Key::Local => {
            let k = fb.local(Ty::Ptr);
            fb.assign(at, k, Rvalue::Use(stat));
            copy_local(k)
        }
        Key::Address => {
            let pr = fb.local(Ty::Agg(pair));
            fb.push(at, Stmt::Assign(field(pr, 1), Rvalue::Use(stat)));
            let a = fb.local(Ty::Ptr);
            fb.assign(at, a, Rvalue::AddrOf(velt_vir::vir::Place::local(pr)));
            copy_local(a)
        }
        Key::Literal => {
            let addr = fb.local(Ty::U64);
            fb.assign(at, addr, Rvalue::Cast(stat, Ty::U64));
            let s = fb.local(Ty::Agg(text));
            let fields = vec![copy_local(addr), int(3, Ty::U64), int(0, Ty::U64)];
            fb.assign(at, s, Rvalue::Aggregate(text, fields));
            let a = fb.local(Ty::Ptr);
            fb.assign(at, a, Rvalue::AddrOf(velt_vir::vir::Place::local(s)));
            copy_local(a)
        }
    };
    // Two calls, so `leaf` is not called once (that rule would take it into `outer` first).
    for _ in 0..2 {
        at = fb.call(
            at,
            Callee::Func(leaf),
            vec![copy_local(acc), arg.clone()],
            Some(acc),
        );
    }
    fb.ret(at, copy_local(acc));
    let outer = pb.add(fb.finish());
    pb.add(caller_named("other", &[outer], 1, Linkage::Export));
    let looping = pb.add(looping_caller(&[outer]));
    let mut p = pb.finish();
    inline(&mut p);
    let main = &p.funcs[looping.0 as usize];
    assert_eq!(
        calls_to(&p.funcs[outer.0 as usize], leaf),
        2,
        "outer keeps its calls"
    );
    assert_eq!(calls_to(main, outer), 0, "the loop's own call");
    assert_eq!(calls_to(main, leaf), 0, "the nested calls passing a static");
}
