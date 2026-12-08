//! The codec: a function round-trips into its own program, and into another program that
//! numbers its functions, externs, aggregates and statics otherwise.

use super::{decode_function, encode_function, Names, Resolve};
use crate::testkit::builder::*;
use velt_vir::vir::*;

/// A program whose `user` function holds every kind of statement, terminator, callee, operand,
/// constant and projection, referring to a callee, an extern, an aggregate and two statics.
/// `shuffle` adds unrelated items first, so every index differs from the program without it.
fn program(shuffle: bool) -> (Program, FuncId) {
    let mut pb = ProgramBuilder::new();
    if shuffle {
        pb.ext("other_extern", &[], Ty::Unit, false);
        pb.agg("Other", 8, 8, &[(Ty::I64, 0)]);
        pb.stat(b"other", 1);
        pb.add(FuncBuilder::internal("other", &[], Ty::Unit).finish());
    }
    let ext = pb.ext("velt_rt_thing", &[Ty::I64], Ty::I64, false);
    let pair = pb.agg("Pair", 16, 8, &[(Ty::I64, 0), (Ty::F64, 8)]);
    let text = pb.stat(b"hello", 1);
    let table = pb.stat_with(&[0; 8], 8, vec![(0, Const::Static(text))]);
    let callee = pb.add({
        let mut fb = FuncBuilder::internal("callee", &[Ty::I64], Ty::I64);
        let b = fb.block();
        let x = fb.param(0);
        fb.ret(b, copy_local(x));
        fb.finish()
    });
    let mut fb = FuncBuilder::export("user", &[Ty::I64, Ty::Ptr], Ty::I64);
    let (x, p) = (fb.param(0), fb.param(1));
    let agg = fb.local(Ty::Agg(pair));
    let y = fb.local(Ty::I64);
    let f = fb.local(Ty::F64);
    let c = fb.local(Ty::Bool);
    let fp = fb.local(Ty::Ptr);
    let b0 = fb.block();
    let b1 = fb.block();
    let b2 = fb.block();
    let b3 = fb.block();
    let b4 = fb.block();
    let b5 = fb.block();
    let b6 = fb.block();
    fb.assign(b0, y, bin(BinOp::Add, copy_local(x), int(-3, Ty::I64)));
    fb.assign(b0, y, Rvalue::Unary(UnOp::Neg, copy_local(y)));
    fb.assign(b0, f, Rvalue::Cast(copy_local(y), Ty::F64));
    fb.assign(
        b0,
        f,
        Rvalue::Intrinsic(
            Intrinsic::Math(velt_vir::math::MathOp::ALL[0]),
            vec![copy_local(f)],
        ),
    );
    fb.assign(
        b0,
        y,
        Rvalue::Intrinsic(Intrinsic::TruncI64 { f32: false }, vec![copy_local(f)]),
    );
    fb.assign(
        b0,
        agg,
        Rvalue::Aggregate(pair, vec![copy_local(y), float(1.5, Ty::F64)]),
    );
    fb.push(
        b0,
        Stmt::Assign(field(agg, 0), Rvalue::Use(copy_place(deref(p, Ty::I64)))),
    );
    fb.push(
        b0,
        Stmt::Assign(
            Place {
                local: p,
                proj: vec![Proj::Cast(pair), Proj::Field(1)],
            },
            Rvalue::Use(float(f64::NAN, Ty::F64)),
        ),
    );
    fb.assign(b0, fp, Rvalue::AddrOf(field(agg, 1)));
    fb.assign(
        b0,
        fp,
        Rvalue::Use(Operand::Const(Const::Static(table), Ty::Ptr)),
    );
    fb.assign(
        b0,
        fp,
        Rvalue::Use(Operand::Const(Const::Func(callee), Ty::Ptr)),
    );
    fb.assign(
        b0,
        fp,
        Rvalue::Use(Operand::Const(Const::Extern(ext), Ty::Ptr)),
    );
    fb.assign(
        b0,
        c,
        bin(BinOp::Lt, copy_local(y), int(i128::MAX, Ty::I64)),
    );
    fb.push(
        b0,
        Stmt::MemCopy {
            dst: copy_local(p),
            src: copy_local(fp),
            size: 16,
        },
    );
    fb.push(
        b0,
        Stmt::MemCopyDyn {
            dst: copy_local(p),
            src: copy_local(fp),
            len: copy_local(y),
            overlapping: true,
        },
    );
    fb.push(
        b0,
        Stmt::MemSet {
            dst: copy_local(p),
            byte: int(0, Ty::U8),
            len: int(16, Ty::U64),
        },
    );
    fb.push(b0, Stmt::Nop);
    fb.branch(b0, c, b1, b2);
    fb.term(
        b1,
        Terminator::Switch {
            value: copy_local(y),
            cases: vec![(i128::MIN, b2), (7, b3)],
            default: b4,
        },
    );
    fb.term(
        b2,
        Terminator::Call {
            callee: Callee::Func(callee),
            args: vec![copy_local(y)],
            dest: Some(Place::local(y)),
            next: b3,
            unwind: Some(b6),
        },
    );
    fb.term(
        b3,
        Terminator::Call {
            callee: Callee::Extern(ext),
            args: vec![copy_local(y)],
            dest: None,
            next: b4,
            unwind: None,
        },
    );
    fb.term(
        b4,
        Terminator::Call {
            callee: Callee::Ptr {
                target: copy_local(fp),
                params: vec![Ty::I64],
                ret: Ty::I64,
            },
            args: vec![copy_local(y)],
            dest: Some(Place::local(y)),
            next: b5,
            unwind: None,
        },
    );
    fb.ret(b5, copy_local(y));
    fb.term(b6, Terminator::Unreachable);
    let mut user = fb.finish();
    user.inline = Inline::Never;
    user.rare = true;
    user.inline_calls = vec![callee];
    user.param_attrs = vec![
        ParamAttrs::default(),
        ParamAttrs {
            noalias: true,
            readonly: true,
            frozen: true,
            nonnull: true,
            dereferenceable: 16,
        },
    ];
    let user = pb.add(user);
    (pb.finish(), user)
}

fn text(f: &Function) -> String {
    format!("{f:?}")
}

#[test]
fn a_function_round_trips_into_its_own_program() {
    let (p, user) = program(false);
    for f in &p.funcs {
        let bytes = encode_function(&Names::of(&p), f).expect("encodes");
        let back = decode_function(&Resolve::of(&p), &bytes).expect("decodes");
        assert_eq!(text(&back), text(f));
    }
    assert!(text(&p.funcs[user.0 as usize]).contains("Switch"));
}

#[test]
fn a_function_round_trips_into_a_program_numbered_otherwise() {
    let (a, user_a) = program(false);
    let (b, user_b) = program(true);
    let bytes = encode_function(&Names::of(&a), &a.funcs[user_a.0 as usize]).unwrap();
    let back = decode_function(&Resolve::of(&b), &bytes).expect("decodes in b");
    assert_eq!(text(&back), text(&b.funcs[user_b.0 as usize]));
    // b's indices, not a's: the callee is function 1 in a and 2 in b.
    assert_ne!(text(&back), text(&a.funcs[user_a.0 as usize]));
}

#[test]
fn a_name_the_program_lacks_is_a_miss() {
    let (a, user) = program(false);
    let bytes = encode_function(&Names::of(&a), &a.funcs[user.0 as usize]).unwrap();
    let mut b = a.clone();
    b.externs[0].symbol = "renamed".into();
    assert!(decode_function(&Resolve::of(&b), &bytes).is_none());
    // Two statics with the same contents can't be told apart.
    let mut c = a.clone();
    let dup = c.statics[1].clone();
    c.statics.push(dup);
    assert!(decode_function(&Resolve::of(&c), &bytes).is_none());
}

#[test]
fn another_version_or_cut_bytes_are_a_miss() {
    let (a, user) = program(false);
    let bytes = encode_function(&Names::of(&a), &a.funcs[user.0 as usize]).unwrap();
    let resolve = Resolve::of(&a);
    let mut other = bytes.clone();
    other[0] ^= 1;
    assert!(decode_function(&resolve, &other).is_none());
    for cut in [bytes.len() - 1, bytes.len() / 2, 17] {
        assert!(decode_function(&resolve, &bytes[..cut]).is_none());
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(decode_function(&resolve, &longer).is_none());
}

#[test]
fn a_function_describing_variables_is_not_cached() {
    let (mut a, user) = program(false);
    a.funcs[user.0 as usize].locals[0].debug = Some(LocalDebug {
        decl: SrcLoc {
            file: 0,
            line: 1,
            col: 1,
        },
        end: None,
        ty: DebugTyId(0),
        by_ref: false,
        param: true,
    });
    assert!(encode_function(&Names::of(&a), &a.funcs[user.0 as usize]).is_none());
}

#[test]
fn the_operator_tables_match_the_codec() {
    let (unops, binops) = super::decode::operator_tables();
    for (i, op) in unops.iter().enumerate() {
        assert_eq!(super::codec::unop(*op) as usize, i);
    }
    for (i, op) in binops.iter().enumerate() {
        assert_eq!(super::codec::binop(*op) as usize, i);
    }
}

/// A program of `leaf` returning `k`, `caller` calling it, and an unrelated `other`.
fn three(k: i128) -> Program {
    let mut pb = ProgramBuilder::new();
    let leaf = pb.add({
        let mut fb = FuncBuilder::internal("_V3stdP1aN4leaf", &[], Ty::I64);
        let b = fb.block();
        fb.ret(b, int(k, Ty::I64));
        fb.finish()
    });
    pb.add({
        let mut fb = FuncBuilder::internal("_V3stdP1aN6caller", &[], Ty::I64);
        let y = fb.local(Ty::I64);
        let b = fb.block();
        let next = fb.call(b, Callee::Func(leaf), vec![], Some(y));
        fb.ret(next, copy_local(y));
        fb.finish()
    });
    pb.add({
        let mut fb = FuncBuilder::internal("_V3stdP1aN5other", &[], Ty::I64);
        let b = fb.block();
        fb.ret(b, int(7, Ty::I64));
        fb.finish()
    });
    pb.finish()
}

fn keys_of(p: &Program) -> Vec<Option<u128>> {
    let params = crate::numrep::params::of(&p.funcs, &p.statics);
    super::keys::keys(p, &params)
}

#[test]
fn an_edit_changes_the_keys_of_its_group_and_its_callers_only() {
    let (a, b) = (keys_of(&three(1)), keys_of(&three(2)));
    assert!(a.iter().all(Option::is_some), "{a:?}");
    assert_ne!(a[0], b[0], "the edited leaf");
    assert_ne!(a[1], b[1], "its caller");
    assert_eq!(a[2], b[2], "an unrelated function");
    // The same program, the same keys.
    assert_eq!(keys_of(&three(1)), a);
}

#[test]
fn a_group_with_a_function_of_the_root_module_has_no_key() {
    let mut p = three(1);
    // `_V4main`: the root module's (`velt_vir::mangle::is_root_module`).
    p.funcs[0].symbol = "_V4main".into();
    let k = keys_of(&p);
    assert_eq!(k[0], None, "the root module's function");
    assert_eq!(k[1], None, "a caller of a group without a key");
    assert!(k[2].is_some());
}
