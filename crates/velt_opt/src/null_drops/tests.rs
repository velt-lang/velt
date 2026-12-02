//! Unit tests of the null drop entries of environments in the frame.

use super::*;
use crate::testkit::builder::*;
use velt_vir::vir::{BinOp, ExternId, FuncId};

/// What the test changes in the function of [`env`].
#[derive(Clone, Copy, PartialEq)]
enum With {
    Nothing,
    /// The entry is assigned a function on one path.
    Entry,
    /// The environment is assigned whole.
    Whole,
    /// Its address is passed to another function, before the drop.
    Passed,
    /// Its address is an argument of a call through another register.
    OtherCallee,
    /// It is an argument of a call through another environment's entry.
    OtherEntry,
    /// A field is written through its address.
    Through,
    /// Its address is stored.
    Stored,
    /// Its address is copied to a register.
    Copied,
    /// A call's result goes to the entry.
    Result,
    /// The bytes at its address are filled.
    Filled,
    /// The callee's register is assigned twice.
    TwoLoads,
    /// Another field of it is called as well.
    OtherField,
    /// Its address is stored in a field of another local, loaded and written through.
    AddressInField,
    /// The register of its address held another environment's before, written through then.
    AddressTwice,
    /// It is a parameter: its entry has the caller's value, and no assignment here.
    Param,
    /// The field called is not a pointer (and never assigned).
    NotPointer,
    /// A terminator reads through its address.
    ReadByTerminator,
}

/// `env.0 = null; env.1 = null; env.2 = 7; p = &env; d = env.0; if (d != null) d(p)`, in a loop.
fn env(with: With) -> (Vec<AggLayout>, Function) {
    let mut pb = ProgramBuilder::new();
    let fields = [(Ty::Ptr, 0), (Ty::Ptr, 8), (Ty::I64, 16)];
    let agg = pb.agg("env", 24, 8, &fields);
    let first = match with {
        With::Param => Ty::Agg(agg),
        _ => Ty::Ptr,
    };
    let mut fb = FuncBuilder::internal("f", &[first, Ty::Bool], Ty::Unit);
    let (mut env, p, d, c, q) = (
        fb.local(Ty::Agg(agg)),
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::Bool),
        fb.local(Ty::Ptr),
    );
    if with == With::Param {
        env = Local(0);
    }
    let (entry, body, drop, next) = (fb.block(), fb.block(), fb.block(), fb.block());
    let null = || Rvalue::Use(int(0, Ty::Ptr));
    let func = || Rvalue::Use(Operand::Const(Const::Func(FuncId(0)), Ty::Ptr));
    let set = |n: u32, rv| Stmt::Assign(field(env, n), rv);
    let through = |p: Local| Place {
        local: p,
        proj: vec![Proj::Deref(Ty::Agg(agg)), Proj::Field(0)],
    };
    // The field the drop loads and calls.
    let called = match with {
        With::NotPointer => 2,
        _ => 0,
    };
    fb.goto(entry, body);
    if with != With::Param {
        fb.push(body, set(0, null()));
    }
    fb.push(body, set(1, null()));
    if with != With::NotPointer {
        fb.push(body, set(2, Rvalue::Use(int(7, Ty::I64))));
    }
    let mut at = body;
    if with == With::AddressTwice {
        // Another environment, dropped the same way: `p` holds its address first.
        let (other, p2, d2) = (fb.local(Ty::Agg(agg)), fb.local(Ty::Ptr), fb.local(Ty::Ptr));
        fb.push(body, Stmt::Assign(field(other, 0), null()));
        fb.assign(body, p2, Rvalue::AddrOf(Place::local(other)));
        fb.assign(body, p, Rvalue::AddrOf(Place::local(other)));
        fb.push(body, Stmt::Assign(through(p), func()));
        fb.assign(body, d2, Rvalue::Use(copy_place(field(other, 0))));
        let callee = Callee::Ptr {
            target: copy_local(d2),
            params: vec![Ty::Ptr],
            ret: Ty::Unit,
        };
        at = fb.call(body, callee, vec![copy_local(p2)], None);
    }
    fb.assign(at, p, Rvalue::AddrOf(Place::local(env)));
    match with {
        With::Entry => fb.push(body, set(0, func())),
        With::Whole => {
            let parts = vec![copy_local(Local(0)), int(0, Ty::Ptr), int(0, Ty::I64)];
            fb.assign(body, env, Rvalue::Aggregate(agg, parts));
        }
        With::Passed => {
            at = fb.call(body, Callee::Extern(ExternId(0)), vec![copy_local(p)], None);
        }
        With::OtherCallee => {
            let callee = Callee::Ptr {
                target: copy_local(Local(0)),
                params: vec![Ty::Ptr],
                ret: Ty::Unit,
            };
            at = fb.call(body, callee, vec![copy_local(p)], None);
        }
        With::OtherEntry => {
            let (other, e) = (fb.local(Ty::Agg(agg)), fb.local(Ty::Ptr));
            fb.push(
                body,
                Stmt::Assign(field(other, 0), Rvalue::Use(copy_local(Local(0)))),
            );
            fb.assign(body, e, Rvalue::Use(copy_place(field(other, 0))));
            let callee = Callee::Ptr {
                target: copy_local(e),
                params: vec![Ty::Ptr],
                ret: Ty::Unit,
            };
            at = fb.call(body, callee, vec![copy_local(p)], None);
        }
        With::Through => fb.push(
            body,
            Stmt::Assign(through(p), Rvalue::Use(copy_local(Local(0)))),
        ),
        With::Stored => fb.push(
            body,
            Stmt::Assign(deref(Local(0), Ty::Ptr), Rvalue::Use(copy_local(p))),
        ),
        With::Copied => {
            fb.assign(body, q, Rvalue::Use(copy_local(p)));
            fb.push(
                body,
                Stmt::Assign(through(q), Rvalue::Use(copy_local(Local(0)))),
            );
        }
        With::Result => {
            at = fb.call(body, Callee::Extern(ExternId(0)), vec![], Some(q));
        }
        With::Filled => fb.push(
            body,
            Stmt::MemSet {
                dst: copy_local(p),
                byte: int(1, Ty::U8),
                len: int(24, Ty::U64),
            },
        ),
        With::TwoLoads => fb.assign(body, d, Rvalue::Use(copy_local(Local(0)))),
        With::OtherField => {
            fb.assign(body, q, Rvalue::Use(copy_place(field(env, 1))));
            let callee = Callee::Ptr {
                target: copy_local(q),
                params: vec![Ty::Ptr],
                ret: Ty::Unit,
            };
            at = fb.call(body, callee, vec![copy_local(p)], None);
        }
        With::AddressInField => {
            let other = fb.local(Ty::Agg(agg));
            let stored = Stmt::Assign(field(other, 1), Rvalue::AddrOf(Place::local(env)));
            fb.push(body, stored);
            fb.assign(body, q, Rvalue::Use(copy_place(field(other, 1))));
            fb.push(body, Stmt::Assign(through(q), func()));
        }
        With::ReadByTerminator => {
            let read = copy_place(through(p));
            at = fb.call(body, Callee::Extern(ExternId(0)), vec![read], None);
        }
        With::Nothing | With::AddressTwice | With::Param | With::NotPointer => {}
    }
    fb.assign(at, d, Rvalue::Use(copy_place(field(env, called))));
    fb.assign(at, c, bin(BinOp::Ne, copy_local(d), int(0, Ty::Ptr)));
    fb.branch(at, c, drop, next);
    let callee = Callee::Ptr {
        target: copy_local(d),
        params: vec![Ty::Ptr],
        ret: Ty::Unit,
    };
    let after = fb.call(drop, callee, vec![copy_local(p)], None);
    fb.goto(after, next);
    let exit = fb.block();
    fb.branch(next, Local(1), body, exit);
    fb.ret(exit, Operand::Const(Const::Unit, Ty::Unit));
    let mut f = fb.finish();
    if with == With::Result {
        let Terminator::Call { dest, .. } = &mut f.blocks[body.0 as usize].term else {
            unreachable!()
        };
        *dest = Some(field(env, 0));
    }
    (pb.p.aggs, f)
}

#[test]
fn the_entry_of_an_environment_only_dropped_is_null() {
    let (aggs, mut f) = env(With::Nothing);
    assert!(run(&aggs, &mut f));
    let null = Rvalue::Use(int(0, Ty::Ptr));
    let stmts = f.blocks.iter().flat_map(|b| &b.stmts);
    let loaded =
        stmts.filter(|s| matches!(s, Stmt::Assign(p, rv) if p.proj.is_empty() && *rv == null));
    assert_eq!(loaded.count(), 1);
    // Nothing is left to load.
    assert!(!run(&aggs, &mut f));
}

#[test]
fn an_environment_used_otherwise_is_left() {
    for (i, with) in [
        With::Entry,
        With::Whole,
        With::Passed,
        With::OtherCallee,
        With::OtherEntry,
        With::Through,
        With::Stored,
        With::Copied,
        With::Result,
        With::Filled,
        With::TwoLoads,
        With::OtherField,
        With::AddressInField,
        With::AddressTwice,
        With::Param,
        With::NotPointer,
        With::ReadByTerminator,
    ]
    .into_iter()
    .enumerate()
    {
        let (aggs, mut f) = env(with);
        let before = format!("{:?}", f.blocks);
        assert!(!run(&aggs, &mut f), "case {i}");
        assert_eq!(format!("{:?}", f.blocks), before, "case {i}");
    }
}
