use super::*;

/// The program printed with every field of it.
fn whole(p: &Program) -> String {
    format!("{p:#?}")
}

fn at(line: u32) -> SrcLoc {
    SrcLoc {
        file: 3,
        line,
        col: line * 70_000,
    }
}

fn copy(local: u32, proj: Vec<Proj>) -> Operand {
    let local = Local(local);
    Operand::Copy(Place {
        local,
        proj: proj.into(),
    })
}

fn int(n: i128) -> Operand {
    Operand::Const(Const::int(n), Ty::I64)
}

fn constants() -> Vec<Const> {
    let ints = [
        0,
        -1,
        63,
        -64,
        64,
        i128::from(i64::MIN),
        i128::from(u64::MAX),
        i128::from(u64::MAX) / 2,
        -i128::from(u64::MAX) / 2 - 1,
        -(1 << 95),
        (1 << 95) - 1,
    ];
    let floats = [0.0, -0.0, 1.5, f64::INFINITY, f64::MIN_POSITIVE];
    let mut all: Vec<_> = ints.into_iter().map(Const::int).collect();
    all.extend(floats.map(Const::Float));
    all.extend([
        Const::Bool(true),
        Const::Bool(false),
        Const::Unit,
        Const::Static(StaticId(127)),
        Const::Func(FuncId(128)),
        Const::Extern(ExternId(u32::MAX)),
    ]);
    all
}

pub(super) fn types() -> Vec<Ty> {
    use Ty::*;
    vec![
        I8,
        I16,
        I32,
        I64,
        U8,
        U16,
        U32,
        U64,
        F32,
        F64,
        Bool,
        Ptr,
        V128,
        Unit,
        Agg(AggId(300)),
    ]
}

pub(super) fn statements() -> Vec<Stmt> {
    use BinOp::*;
    let place = || Place {
        local: Local(2),
        proj: [
            Proj::Field(1),
            Proj::Deref(Ty::Agg(AggId(4))),
            Proj::Cast(AggId(5)),
        ]
        .into(),
    };
    let binary = [
        Add, Sub, Mul, Div, Rem, BitAnd, BitOr, BitXor, Shl, Shr, UShr, Eq, Ne, Lt, Le, Gt, Ge,
        PtrAdd,
    ];
    let mut values: Vec<_> = (binary.into_iter())
        .map(|op| Rvalue::Binary(op, copy(1, vec![]), int(2)))
        .collect();
    values.extend([UnOp::Neg, UnOp::Not, UnOp::BitNot].map(|op| Rvalue::Unary(op, int(1))));
    values.extend(
        constants()
            .into_iter()
            .map(|c| Rvalue::Use(Operand::Const(c, Ty::I32))),
    );
    values.extend(types().into_iter().map(|ty| Rvalue::Cast(int(1), ty)));
    let math = MathOp::ALL.map(|op| Rvalue::Intrinsic(Intrinsic::Math(op), vec![int(1)]));
    values.extend(math);
    values.extend([true, false].map(|f32| Rvalue::Intrinsic(Intrinsic::TruncI64 { f32 }, vec![])));
    values.push(Rvalue::AddrOf(place()));
    values.push(Rvalue::Aggregate(AggId(9), vec![int(1), copy(3, vec![])]));
    let mut all: Vec<_> = (values.into_iter())
        .map(|v| Stmt::Assign(place(), v))
        .collect();
    all.push(Stmt::MemCopy {
        dst: int(1),
        src: int(2),
        size: u64::MAX,
    });
    all.extend([true, false].map(|overlapping| Stmt::MemCopyDyn {
        dst: int(1),
        src: int(2),
        len: int(3),
        overlapping,
    }));
    all.push(Stmt::MemSet {
        dst: int(1),
        byte: int(2),
        len: int(3),
    });
    all.push(Stmt::Nop);
    all
}

pub(super) fn terminators() -> Vec<Terminator> {
    let callees = [
        Callee::Func(FuncId(1)),
        Callee::Extern(ExternId(2)),
        Callee::ptr(copy(1, vec![]), types(), Ty::F32),
    ];
    let calls = callees.map(|callee| Terminator::Call {
        dest: matches!(callee, Callee::Func(_)).then(|| Place::local(Local(4))),
        unwind: matches!(callee, Callee::Extern(_)).then_some(BlockId(7)),
        callee,
        args: vec![int(4)],
        next: BlockId(1),
    });
    let mut all = calls.to_vec();
    all.extend([
        Terminator::Goto(BlockId(5)),
        Terminator::Branch {
            cond: int(1),
            then: BlockId(1),
            els: BlockId(2),
        },
        Terminator::Switch {
            value: int(1),
            cases: vec![(-5, BlockId(1)), (1 << 100, BlockId(2))],
            default: BlockId(3),
        },
        Terminator::Return(int(0)),
        Terminator::Unreachable,
    ]);
    all
}

fn externs() -> Vec<ExternFn> {
    use HostValue::*;
    let values = [
        I8,
        I16,
        I32,
        I64,
        U8,
        U16,
        U32,
        U64,
        F64,
        Bool,
        Str,
        Bytes,
        ReadonlyBytes,
        Ref,
        NullableRef,
        Void,
    ];
    let c = CAbi {
        params: vec![
            CParam::Value,
            CParam::ByVal { size: 24, align: 8 },
            CParam::Sret {
                size: 40,
                align: 16,
            },
        ],
        ret: CRet::Words,
        fixed: Some(2),
    };
    let with = |n: usize, host, c_abi| ExternFn {
        symbol: format!("ext{n}"),
        params: types(),
        ret: Ty::Unit,
        noreturn: n == 1,
        host,
        c_decl: (n == 1).then(|| "int ext1(void)".into()),
        variadic: n == 0,
        c_abi,
    };
    let host = HostImport {
        module: "env".into(),
        name: "grüße".into(),
        params: values.to_vec(),
        ret: Str,
        is_async: true,
    };
    let plain = CAbi {
        params: vec![],
        ret: CRet::Value,
        fixed: None,
    };
    vec![with(0, Some(host), Some(plain)), with(1, None, Some(c))]
}

fn debug_types() -> Vec<DebugTy> {
    let (id, agg) = (DebugTyId(1), AggId(2));
    let fields = || {
        vec![DebugField {
            name: "x".into(),
            index: 1,
            ty: id,
        }]
    };
    let kinds = [
        DebugKind::Scalar(Ty::F64),
        DebugKind::Str,
        DebugKind::Array { elem: id },
        DebugKind::Struct {
            agg,
            fields: fields(),
        },
        DebugKind::Class {
            obj: agg,
            fields: fields(),
        },
        DebugKind::Enum {
            members: vec![
                ("A".into(), i64::MIN),
                ("B".into(), i64::MAX),
                ("C".into(), -1),
            ],
        },
        DebugKind::Tagged {
            agg,
            variants: vec![DebugVariant {
                name: "v".into(),
                view: agg,
                fields: fields(),
            }],
        },
        DebugKind::Option {
            inner: id,
            repr: Ty::I8,
        },
        DebugKind::Shared {
            boxed: agg,
            inner: id,
        },
        DebugKind::Opaque(Ty::Ptr),
    ];
    let ty = |(n, kind)| DebugTy {
        key: u128::MAX - n as u128,
        name: format!("T{n}"),
        kind,
    };
    kinds.into_iter().enumerate().map(ty).collect()
}

pub(super) fn functions() -> Vec<Function> {
    let mut f = Function::new("f".into(), types(), Ty::Bool, Linkage::Export);
    let statements = statements();
    // Locations: none, the same again, and others.
    f.locs = vec![(0..=statements.len() as u32)
        .map(|n| (n % 5 != 0).then(|| at(n / 3)))
        .collect()];
    f.blocks = terminators()
        .into_iter()
        .map(|term| BasicBlock {
            stmts: vec![],
            term,
        })
        .collect();
    f.blocks[0].stmts = statements;
    f.param_attrs = vec![
        ParamAttrs::default(),
        ParamAttrs {
            noalias: true,
            readonly: false,
            frozen: true,
            nonnull: true,
            dereferenceable: 1 << 40,
        },
    ];
    f.locals[0].set_name(Some("a".into()));
    f.locals[1].lent = true;
    f.locals[2].counts_live = true;
    f.locals[3].set_debug(Some(LocalDebug {
        decl: at(9),
        end: Some(at(9)),
        ty: DebugTyId(4),
        by_ref: true,
        param: false,
    }));
    let mut all = vec![f];
    // Each flag on its own: two that changed places would show.
    let flags: [fn(&mut Function); 7] = [
        |f| f.is_poll = true,
        |f| f.baseline = true,
        |f| f.cold = true,
        |f| f.rare = true,
        |f| f.keeps_registers = true,
        |f| f.stops_unwind = true,
        |f| f.called_by_name = true,
    ];
    for (n, set) in flags.into_iter().enumerate() {
        let mut f = Function::new(format!("g{n}"), vec![], Ty::Unit, Linkage::Internal);
        set(&mut f);
        f.inline = [Inline::Default, Inline::Always, Inline::Never][n % 3];
        f.inline_calls = vec![FuncId(n as u32)];
        f.c_abi = externs()[n % 2].c_abi.clone();
        all.push(f);
    }
    for e in Ext::ALL {
        let mut f = Function::new(format!("{e:?}"), vec![], Ty::Unit, Linkage::Import);
        f.target = ExtSet::of(*e).with(Ext::ALL[0]);
        all.push(f);
    }
    all
}

fn statics() -> Vec<StaticData> {
    let full = StaticData {
        bytes: (0..=255).collect(),
        align: 16,
        relocs: constants().into_iter().map(|c| (8, c)).collect(),
        mutable: Some(u64::MAX),
        symbol: Some("s".into()),
        linkage: Linkage::Import,
        c_global: true,
        address_free: false,
        position: false,
        place: Some(at(1)),
    };
    let flag = |address_free| StaticData {
        address_free,
        position: !address_free,
        ..Default::default()
    };
    vec![full, flag(true), flag(false)]
}

/// A program with every variant and field of VIR in it.
fn program() -> Program {
    Program {
        aggs: vec![AggLayout {
            name: "string".into(),
            size: 24,
            align: 8,
            fields: types().into_iter().map(|ty| (ty, 1 << 20)).collect(),
        }],
        funcs: functions(),
        externs: externs(),
        statics: statics(),
        files: vec!["a.velt".into(), String::new()],
        debug_types: debug_types(),
    }
}

#[test]
fn every_part_of_a_program_comes_back() {
    let p = program();
    let bytes = encode(&p);
    let back = decode(&bytes).expect("whole");
    assert!(whole(&back) == whole(&p), "{:?}\n{:?}", back, p);
    assert_eq!(encode(&back), bytes);
}

/// A body put away comes back whole, is written as the function's own, and counts as none meanwhile.
#[test]
fn a_body_put_away_comes_back() {
    let p = program();
    let mut away = p.clone();
    away.funcs.iter_mut().for_each(Function::pack);
    let bodies = p.funcs.iter().filter(|f| !f.blocks.is_empty()).count();
    let packed = away.funcs.iter().filter(|f| f.is_packed());
    assert_eq!(packed.clone().count(), bodies);
    for f in packed {
        assert!(f.blocks.is_empty() && f.locals.len() == f.params.len() && f.locs.is_empty());
    }
    assert!(bodies > 0 && whole(&away) != whole(&p));
    assert!(whole(&away.whole()) == whole(&p));
    assert_eq!(encode(&away), encode(&p));
    assert_eq!(away.to_string(), p.to_string());
    // Twice is once.
    away.funcs.iter_mut().for_each(Function::pack);
    away.unpack();
    away.unpack();
    assert!(whole(&away) == whole(&p));
    assert!(matches!(away.whole(), std::borrow::Cow::Borrowed(_)));
}

/// A program written with its bodies apart comes back with them put away, whether they were or not.
#[test]
fn a_program_comes_back_with_its_bodies_put_away() {
    let p = program();
    let mut away = p.clone();
    away.funcs.iter_mut().for_each(Function::pack);
    let bytes = encode_packed(&p);
    assert!(bytes == encode_packed(&away));
    let back = decode_packed(&bytes).expect("whole");
    let bodies = |p: &Program| p.funcs.iter().filter(|f| !f.blocks.is_empty()).count();
    assert!(bodies(&p) > 0 && bodies(&back) == 0);
    assert_eq!(whole(&back.whole()), whole(&p));
    assert!(encode_packed(&back) == bytes && encode(&back) == encode(&p));
    for n in 0..bytes.len() {
        assert!(decode_packed(&bytes[..n]).is_none(), "{n}");
    }
}

/// What was noted of a body, and how many blocks it has, come back with it.
#[test]
fn a_body_put_away_is_written_with_its_notes() {
    let p = program();
    let mut noted = p.clone();
    noted.funcs.iter_mut().for_each(Function::pack_noting);
    let back = decode_packed(&encode_packed(&noted)).expect("whole");
    for (i, f) in p.funcs.iter().enumerate() {
        let notes = (!f.blocks.is_empty()).then(|| CallNotes::of(f));
        assert_eq!(back.funcs[i].packed.calls(), notes.as_ref(), "{}", f.symbol);
        assert_eq!(back.funcs[i].block_count(), f.blocks.len(), "{}", f.symbol);
    }
}

/// Whoever only reads a body leaves it as it was put away; a change of it is put away with it.
#[test]
fn a_body_put_away_is_read_and_changed() {
    let mut p = program();
    let f = (p.funcs.iter_mut())
        .find(|f| !f.blocks.is_empty())
        .expect("a body");
    let whole = f.clone();
    f.pack();
    let packed = f.packed.clone();
    assert!(!f.with_body_read(|f| {
        assert_eq!(format!("{:?}", f.blocks), format!("{:?}", whole.blocks));
        false
    }));
    assert!(f.packed == packed && f.blocks.is_empty() && f.locals.len() == f.params.len());
    assert!(f.with_body_read(|f| {
        f.blocks.push(f.blocks[0].clone());
        true
    }));
    assert!(f.is_packed() && f.packed != packed);
    assert_eq!(f.whole().blocks.len(), whole.blocks.len() + 1);
}

/// Functions put away in one block each get their own back, in any order, one taken out already or
/// none of them too; the ones the packer wasn't given stay as they are.
#[test]
fn functions_put_away_together_come_back() {
    let mut p = Program::default();
    for i in 0..3 {
        p.funcs.extend(program().funcs);
        p.funcs.last_mut().expect("one").locals.truncate(i + 1);
    }
    let whole = p.clone();
    let mut packer = Packer::default();
    let given: Vec<usize> = (0..p.funcs.len()).rev().filter(|i| i % 3 != 1).collect();
    for &i in &given {
        packer.add(i, &p.funcs[i]);
        assert_eq!(format!("{:?}", p.funcs[i]), format!("{:?}", whole.funcs[i]));
    }
    assert!(packer.size() > 0);
    packer.finish(&mut p.funcs);
    assert_eq!(packer.size(), 0);
    for (i, f) in p.funcs.iter_mut().enumerate() {
        let had = !whole.funcs[i].blocks.is_empty();
        assert_eq!(f.is_packed(), had && given.contains(&i), "{i}");
        assert_eq!(format!("{:?}", f.whole()), format!("{:?}", whole.funcs[i]));
        f.unpack();
        assert_eq!(format!("{f:?}"), format!("{:?}", whole.funcs[i]));
    }
    packer.finish(&mut p.funcs);
    assert!(!p.funcs.iter().any(Function::is_packed));
}

/// What was written is what comes back: a change after it would be lost.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "was changed before it was put away")]
fn a_function_changed_after_it_was_written_is_an_error() {
    let mut p = program();
    let i = (p.funcs.iter().position(|f| !f.blocks.is_empty())).expect("one with a body");
    let mut packer = Packer::default();
    packer.add(i, &p.funcs[i]);
    p.funcs[i].blocks.pop();
    packer.finish(&mut p.funcs);
}

/// A `NaN` keeps its bits, which printing doesn't show.
#[test]
fn a_nan_keeps_its_bits() {
    let mut p = Program::default();
    let bits = 0x7ff4_0000_dead_beef;
    p.statics.push(StaticData {
        relocs: vec![(0, Const::Float(f64::from_bits(bits)))],
        ..Default::default()
    });
    let back = decode(&encode(&p)).expect("whole");
    assert!(matches!(back.statics[0].relocs[0].1, Const::Float(x) if x.to_bits() == bits));
}

#[test]
fn cut_bytes_are_no_program() {
    let bytes = encode(&program());
    for n in 0..bytes.len() {
        assert!(decode(&bytes[..n]).is_none(), "{n}");
    }
    let more = [&bytes[..], &[0]].concat();
    assert!(decode(&more).is_none());
}

#[test]
fn a_number_no_constant_can_have_is_not_read() {
    for (n, read) in [(i128::from(u64::MAX), true), (1 << 95, false)] {
        let mut w = Writer {
            out: vec![],
            last: None,
            packs: false,
        };
        n.enc(&mut w);
        let mut r = Reader::new(&w.out);
        let int = Int::dec(&mut r);
        assert_eq!(!r.failed, read);
        assert_eq!(int.get() == n, read);
    }
}

/// Any bit another way: another program or none, and no panic nor the memory a count that isn't true says.
#[test]
fn damaged_bytes_never_panic() {
    let mut bytes = encode(&program());
    for n in 0..bytes.len() * 8 {
        bytes[n / 8] ^= 1 << (n % 8);
        if let Some(p) = decode(&bytes) {
            assert!(p.funcs.len() < bytes.len());
        }
        bytes[n / 8] ^= 1 << (n % 8);
    }
}

/// A program of no parts: six empty lists.
const EMPTY: [u8; 6] = [0; 6];

#[test]
fn a_number_past_64_bits_is_none() {
    assert!(decode(&EMPTY).is_some());
    let list = |first: &[u8]| decode(&[first, &EMPTY[1..]].concat()).is_some();
    // 0 in ten bytes; then bits 64 and 65, which would be lost, and an eleventh byte.
    let nine = [0x80; 9];
    assert!(list(&[&nine[..], &[0]].concat()));
    for last in [&[2][..], &[4], &[0x7e], &[0x80, 0]] {
        assert!(!list(&[&nine[..], last].concat()), "{last:?}");
    }
    let mut r = Reader::new(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1]);
    assert_eq!((r.int(), r.failed), (u64::MAX, false));
}

/// A count or a length of more than there are bytes is refused before anything is read or reserved for
/// it, whatever it counts.
#[test]
fn a_count_of_more_than_the_bytes_left_is_none() {
    fn refused<T: Codec>(count: u64) {
        let mut w = Writer {
            out: vec![],
            last: None,
            packs: false,
        };
        w.int(count);
        w.out.extend([0; 3]);
        let mut r = Reader::new(&w.out);
        T::dec(&mut r);
        assert_eq!(r.failed, count > 3, "{count}");
    }
    for count in [1, 3, 4, 200, 1 << 20, 1 << 32, u64::MAX] {
        refused::<Vec<bool>>(count);
        refused::<String>(count);
    }
    for count in [4, 1 << 32, u64::MAX] {
        refused::<Vec<Function>>(count);
        refused::<StaticData>(count);
    }
}

/// Of a list whose count can't be true no element is read, so nothing is reserved for one.
#[test]
fn nothing_is_read_of_a_list_that_cannot_be() {
    thread_local!(static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
    struct Element;
    impl Codec for Element {
        fn enc(&self, _: &mut Writer) {}
        fn dec(r: &mut Reader) -> Self {
            READ.set(READ.get() + 1);
            r.byte();
            Element
        }
    }
    for (bytes, read) in [([3, 0, 0, 0], 3), ([4, 0, 0, 0], 0)] {
        let mut r = Reader::new(&bytes);
        READ.set(0);
        Vec::<Element>::dec(&mut r);
        assert_eq!((READ.get(), r.failed), (read, read == 0));
    }
}

/// A path is written as the list of its steps, and one that is cut short is not read.
#[test]
fn a_path_is_written_as_the_list_of_its_steps() {
    fn bytes(v: &impl Codec) -> Vec<u8> {
        let mut w = Writer {
            out: vec![],
            last: None,
            packs: false,
        };
        v.enc(&mut w);
        w.out
    }
    for n in [0, 1, 2, 3, 200] {
        let steps: Vec<Proj> = (0..n)
            .map(|i| match i % 3 {
                0 => Proj::Field(i),
                1 => Proj::Deref(Ty::Agg(AggId(i))),
                _ => Proj::Cast(AggId(i)),
            })
            .collect();
        let path = ProjPath::from(&steps[..]);
        let written = bytes(&path);
        assert_eq!(written, bytes(&steps));
        for cut in 0..=written.len() {
            let mut r = Reader::new(&written[..cut]);
            let read = ProjPath::dec(&mut r);
            assert_eq!(!r.failed, cut == written.len());
            assert!(r.failed || read == path);
        }
    }
}

/// What is noted beside a body put away is what the body has, and goes with it.
#[test]
fn a_body_put_away_has_its_calls_noted() {
    let mut f = Function::new("f".into(), vec![], Ty::Unit, Linkage::Internal);
    let unit = Operand::Const(Const::Unit, Ty::Unit);
    let call = |to, args, next| BasicBlock {
        stmts: vec![],
        term: Terminator::Call {
            callee: Callee::Func(FuncId(to)),
            args,
            dest: None,
            next: BlockId(next),
            unwind: None,
        },
    };
    let (five, address) = (Const::int(5), Const::Func(FuncId(7)));
    let args = vec![
        Operand::Const(address, Ty::Ptr),
        Operand::Const(five.clone(), Ty::I64),
    ];
    f.blocks = vec![
        call(3, args, 1),
        call(4, vec![unit.clone()], 2),
        BasicBlock {
            stmts: vec![],
            term: Terminator::Return(unit),
        },
    ];
    let of_body = CallNotes::of(&f);
    assert_eq!(&*of_body.taken, [FuncId(7)]);
    let passed: ConstArgs = [None, Some((five, Ty::I64))].into();
    let calls = [(FuncId(3), passed), (FuncId(4), ConstArgs::default())];
    assert_eq!(&*of_body.calls, calls);
    let mut plain = f.clone();
    plain.pack();
    assert!(plain.packed.calls().is_none());
    f.pack_noting();
    assert_eq!(f.packed.calls(), Some(&of_body));
    assert_eq!(f.packed, plain.packed, "the same body");
    f.with_body(|_| ());
    assert!(f.packed.calls().is_none(), "put away again");
}

/// What is written into a function whose body is put away would be lost with the next look at the body.
#[test]
#[should_panic(expected = "ICE: `f` was written to while its body is put away")]
fn nothing_is_written_beside_a_body_put_away() {
    let mut f = Function::new("f".into(), vec![], Ty::Unit, Linkage::Internal);
    let end = || BasicBlock {
        stmts: vec![],
        term: Terminator::Unreachable,
    };
    f.blocks = vec![end()];
    f.pack();
    f.blocks.push(end());
    f.unpack();
}

/// Places are written as runs over the ends of blocks, however the blocks lie.
#[test]
fn places_come_back_as_the_blocks_have_them() {
    let (a, b) = (Some(at(1)), Some(at(2)));
    let all: [Vec<Vec<Option<SrcLoc>>>; 7] = [
        vec![],
        vec![vec![]],
        vec![vec![None]],
        vec![vec![a, a], vec![a], vec![], vec![a, b], vec![b]],
        vec![vec![a, b, a, b], vec![a, None, None], vec![None, a]],
        vec![vec![], vec![a; 300], vec![], vec![a; 300], vec![]],
        vec![vec![b], vec![a]],
    ];
    let written = |locs: &[Vec<Option<SrcLoc>>]| {
        let mut w = Writer {
            out: vec![],
            last: None,
            packs: false,
        };
        enc_locs(locs, &mut w);
        w.out
    };
    // As if the statements they are of had been read before them.
    let read = |bytes: &[u8]| {
        let mut r = Reader::new(bytes);
        r.uncounted = 700;
        let locs = dec_locs(&mut r);
        (!r.failed && r.bytes.is_empty()).then_some(locs)
    };
    for locs in &all {
        let bytes = written(locs);
        assert_eq!(read(&bytes).as_ref(), Some(locs));
        for n in 0..bytes.len() {
            assert!(read(&bytes[..n]).is_none(), "{locs:?} cut at {n}");
        }
    }
    assert!(written(&all[5]).len() < 20, "one run");
    // A run of none, one longer than the blocks are, and more than there are statements.
    for bytes in [&[1, 1, 0, 0][..], &[1, 1, 2, 0], &[1, 0xbd, 5, 0xbd, 5, 0]] {
        assert!(read(bytes).is_none(), "{bytes:?}");
    }
    assert!(read(&[1, 0xbc, 5, 0xbc, 5, 0]).is_some(), "700");
}

/// Any local with any path; one without is a byte while its number is small.
#[test]
fn a_place_without_a_path_is_one_number() {
    for (local, steps, bytes) in [
        (0, 0, 1),
        (63, 0, 1),
        (64, 0, 2),
        (u32::MAX, 0, 5),
        (5, 1, 4),
    ] {
        let place = Place {
            local: Local(local),
            proj: vec![Proj::Field(9); steps].into(),
        };
        let mut w = Writer {
            out: vec![],
            last: None,
            packs: false,
        };
        place.enc(&mut w);
        assert_eq!(w.out.len(), bytes, "{place:?}");
        let mut r = Reader::new(&w.out);
        assert_eq!((Place::dec(&mut r), r.failed), (place, false));
    }
    // A local past 32 bits.
    let mut r = Reader::new(&[0x80, 0x80, 0x80, 0x80, 0x20]);
    Place::dec(&mut r);
    assert!(r.failed);
}
