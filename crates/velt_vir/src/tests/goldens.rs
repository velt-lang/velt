//! The M1 golden programs (`tests/golden/m1/*.velt`), hand-lowered to HIR the way sema will
//! produce them, run through lower → verify → interpreter and compared with the `.out` files.
//! `strings`, which converts numbers to text through std's hooks, is loaded from its source with
//! the real std instead (std_src.rs).

use velt_sema::hir::{BinOp as B, LogicOp, PassMode, Program, UnOp};

use super::builder::*;
use super::run;

fn golden(name: &str) -> String {
    let path = format!(
        "{}/../../tests/golden/m1/{name}.out",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .replace("\r\n", "\n")
}

pub(super) fn hello() -> Program {
    let mut pb = PB::new();
    let t = pb.t;
    let f = FB::new("main", t.unit);
    pb.add_main(f.build(vec![se(print(vec![s("Hello, Velt!", t)], t))]));
    pb.finish()
}

pub(super) fn arith() -> Program {
    let mut pb = PB::new();
    let t = pb.t;
    let mut f = FB::new("main", t.unit);
    let a = f.local("a", t.i64);
    let b = f.local("b", t.i64);
    let x = f.local("x", t.f64);
    let y = f.local("y", t.f64);
    let small = f.local("small", t.i32);
    let u = f.local("u", t.u8);
    let i = |v| int(v, t.i64);
    let body = vec![
        let_(a, i(7)),
        let_(b, i(3)),
        se(print(
            vec![
                bin(B::Add, f.cp(a), f.cp(b)),
                bin(B::Sub, f.cp(a), f.cp(b)),
                bin(B::Mul, f.cp(a), f.cp(b)),
                // `/` on numbers is float division (sema casts integer operands).
                bin(B::Div, cast(f.cp(a), t.f64), cast(f.cp(b), t.f64)),
                bin(B::Rem, f.cp(a), f.cp(b)),
            ],
            t,
        )),
        se(print(
            vec![
                bin(B::Div, cast(neg(f.cp(a)), t.f64), cast(f.cp(b), t.f64)),
                bin(B::Rem, neg(f.cp(a)), f.cp(b)),
            ],
            t,
        )),
        se(print(
            vec![bin(
                B::Sub,
                bin(B::Add, i(2), bin(B::Mul, i(3), i(4))),
                bin(B::Div, bin(B::Sub, i(10), i(4)), i(2)),
            )],
            t,
        )),
        let_(x, flt(1.5, t.f64)),
        let_(y, flt(2.25, t.f64)),
        se(print(
            vec![
                bin(B::Add, f.cp(x), f.cp(y)),
                bin(B::Mul, f.cp(x), f.cp(y)),
                bin(B::Div, f.cp(y), f.cp(x)),
            ],
            t,
        )),
        se(print(
            vec![
                flt(10.0, t.f64),
                bin(B::Add, flt(0.1, t.f64), flt(0.2, t.f64)),
                flt(1e21, t.f64),
                bin(B::Div, cast(i(5), t.f64), flt(2.0, t.f64)),
            ],
            t,
        )),
        se(print(
            vec![
                cmp(B::Gt, f.cp(a), f.cp(b), t),
                cmp(B::Eq, f.cp(a), f.cp(b), t),
                cmp(B::NotEq, f.cp(a), f.cp(b), t),
                logic(
                    LogicOp::Or,
                    logic(
                        LogicOp::And,
                        not(cmp(B::LtEq, f.cp(a), f.cp(b), t)),
                        boolean(true, t),
                        t,
                    ),
                    boolean(false, t),
                    t,
                ),
            ],
            t,
        )),
        let_(small, int(100000, t.i32)),
        se(print(
            vec![
                bin(B::Mul, f.cp(small), int(3, t.i32)),
                bin(B::Mul, cast(f.cp(small), t.i64), i(100000)),
            ],
            t,
        )),
        let_(u, int(250, t.u8)),
        se(print(
            vec![bin(B::Add, f.cp(u), int(5, t.u8)), cast(i(300), t.u8)],
            t,
        )),
        se(print(
            vec![
                bin(B::BitAnd, i(7), i(3)),
                bin(B::BitOr, i(7), i(8)),
                bin(B::BitXor, i(7), i(2)),
                bin(B::Shl, i(1), i(10)),
                bin(B::Shr, neg(i(16)), i(2)),
                un(UnOp::BitNot, i(0)),
            ],
            t,
        )),
    ];
    pb.add_main(f.build(body));
    pb.finish()
}

pub(super) fn control() -> Program {
    let mut pb = PB::new();
    let t = pb.t;
    let mut f = FB::new("main", t.unit);
    let i = f.local("i", t.i64);
    let sum = f.local("sum", t.i64);
    let j = f.local("j", t.i64);
    let n = f.local("n", t.i64);
    let kind = f.local("kind", t.str);
    let k = f.local("k", t.i64);
    let a = f.local("a", t.i64);
    let b = f.local("b", t.i64);
    let c = |v| int(v, t.i64);
    let body = vec![
        let_(i, c(0)),
        let_(sum, c(0)),
        while_(
            None,
            cmp(B::Lt, f.cp(i), c(10), t),
            vec![
                se(assign(f.cp(i), bin(B::Add, f.cp(i), c(1)), t)),
                if_(
                    cmp(B::Eq, bin(B::Rem, f.cp(i), c(2)), c(0), t),
                    vec![cont(None)],
                    None,
                ),
                se(cassign(B::Add, f.cp(sum), f.cp(i), t)),
            ],
            None,
        ),
        se(print(vec![s("sum odd", t), f.cp(sum)], t)),
        sblock(vec![
            let_(j, c(0)),
            while_(
                None,
                cmp(B::Lt, f.cp(j), c(5), t),
                vec![
                    if_(cmp(B::Eq, f.cp(j), c(3), t), vec![brk(None)], None),
                    se(print(vec![s("j", t), f.cp(j)], t)),
                ],
                Some(cassign(B::Add, f.cp(j), c(1), t)),
            ),
        ]),
        let_(n, c(15)),
        if_(
            cmp(B::Eq, bin(B::Rem, f.cp(n), c(15)), c(0), t),
            vec![se(print(vec![s("FizzBuzz", t)], t))],
            Some(vec![if_(
                cmp(B::Eq, bin(B::Rem, f.cp(n), c(3)), c(0), t),
                vec![se(print(vec![s("Fizz", t)], t))],
                Some(vec![se(print(vec![f.cp(n)], t))]),
            )]),
        ),
        let_(
            kind,
            ifx(cmp(B::Gt, f.cp(n), c(10), t), s("big", t), s("small", t)),
        ),
        se(print(vec![f.bw(kind)], t)),
        let_(k, c(3)),
        while_(
            None,
            boolean(true, t),
            vec![
                se(cassign(B::Sub, f.cp(k), c(1), t)),
                if_(not(cmp(B::Gt, f.cp(k), c(0), t)), vec![brk(None)], None),
            ],
            None,
        ),
        se(print(vec![f.cp(k)], t)),
        sblock(vec![
            let_(a, c(0)),
            while_(
                Some("outer"),
                cmp(B::Lt, f.cp(a), c(3), t),
                vec![sblock(vec![
                    let_(b, c(0)),
                    while_(
                        None,
                        cmp(B::Lt, f.cp(b), c(3), t),
                        vec![
                            if_(
                                cmp(B::Eq, f.cp(b), c(2), t),
                                vec![cont(Some("outer"))],
                                None,
                            ),
                            if_(cmp(B::Eq, f.cp(a), c(2), t), vec![brk(Some("outer"))], None),
                            se(print(vec![f.cp(a), f.cp(b)], t)),
                        ],
                        Some(cassign(B::Add, f.cp(b), c(1), t)),
                    ),
                ])],
                Some(cassign(B::Add, f.cp(a), c(1), t)),
            ),
        ]),
    ];
    pb.add_main(f.build(body));
    pb.finish()
}

pub(super) fn functions() -> Program {
    let mut pb = PB::new();
    let t = pb.t;
    let c = |v| int(v, t.i64);
    let fib = pb.declare();
    let gcd = pb.declare();
    let is_even = pb.declare();
    let is_odd = pb.declare();
    let square = pb.declare();

    let mut f = FB::new("fib", t.i64);
    let n = f.param("n", t.i64, PassMode::Copy);
    let body = vec![
        if_(cmp(B::Lt, f.cp(n), c(2), t), vec![ret(Some(f.cp(n)))], None),
        ret(Some(bin(
            B::Add,
            call(fib, vec![bin(B::Sub, f.cp(n), c(1))], t.i64),
            call(fib, vec![bin(B::Sub, f.cp(n), c(2))], t.i64),
        ))),
    ];
    pb.define(fib, f.build(body));

    let mut f = FB::new("gcd", t.i64);
    let a = f.param("a", t.i64, PassMode::Copy);
    let b = f.param("b", t.i64, PassMode::Copy);
    let tt = f.local("t", t.i64);
    let body = vec![
        while_(
            None,
            cmp(B::NotEq, f.cp(b), c(0), t),
            vec![
                let_(tt, f.cp(b)),
                se(assign(f.cp(b), bin(B::Rem, f.cp(a), f.cp(b)), t)),
                se(assign(f.cp(a), f.cp(tt), t)),
            ],
            None,
        ),
        ret(Some(f.cp(a))),
    ];
    pb.define(gcd, f.build(body));

    for (id, name, other, base) in [
        (is_even, "isEven", is_odd, true),
        (is_odd, "isOdd", is_even, false),
    ] {
        let mut f = FB::new(name, t.bool);
        let n = f.param("n", t.i64, PassMode::Copy);
        let body = vec![ret(Some(ifx(
            cmp(B::Eq, f.cp(n), c(0), t),
            boolean(base, t),
            call(other, vec![bin(B::Sub, f.cp(n), c(1))], t.bool),
        )))];
        pb.define(id, f.build(body));
    }

    let mut f = FB::new("square", t.f64);
    let x = f.param("x", t.f64, PassMode::Copy);
    let body = vec![ret(Some(bin(B::Mul, f.cp(x), f.cp(x))))];
    pb.define(square, f.build(body));

    let f = FB::new("main", t.i32);
    let body = vec![
        se(print(vec![call(fib, vec![c(30)], t.i64)], t)),
        se(print(vec![call(gcd, vec![c(1071), c(462)], t.i64)], t)),
        se(print(
            vec![
                call(is_even, vec![c(10)], t.bool),
                call(is_odd, vec![c(7)], t.bool),
            ],
            t,
        )),
        se(print(vec![call(square, vec![flt(1.5, t.f64)], t.f64)], t)),
        ret(Some(int(3, t.i32))),
    ];
    pb.add_main(f.build(body));
    pb.finish()
}

/// `tests/golden/m1/strings.velt`, which converts numbers to text: std's hooks (#2197), so it is
/// loaded with the real std (std_src.rs), not hand-built.
pub(super) fn strings_src() -> String {
    super::golden_src("m1", "strings")
}

fn check(p: Program, name: &str, code: i32) {
    let out = run(&p);
    assert_eq!(out.stdout, golden(name), "stdout of {name}");
    assert_eq!(out.stderr, "", "stderr of {name}");
    assert_eq!(out.code, code, "exit code of {name}");
}

#[test]
fn golden_hello() {
    check(hello(), "hello", 0);
}

#[test]
fn golden_arith() {
    check(arith(), "arith", 0);
}

#[test]
fn golden_control() {
    check(control(), "control", 0);
}

#[test]
fn golden_functions() {
    check(functions(), "functions", 3);
}

#[test]
fn golden_strings() {
    let out = super::run_src(&strings_src());
    assert_eq!(out.stdout, golden("strings"), "stdout of strings");
    assert_eq!((out.stderr.as_str(), out.code), ("", 0), "strings");
}

/// Snapshot of the full VIR dump for `hello` (documents the Display format and the ABI shape).
#[test]
fn snapshot_hello() {
    let v = super::lower_ok(&hello());
    let expected = r#"agg#0 string size=24 align=8 { u64@0, u64@8, u64@16 }
static#0 align=1 "Hello, Velt!"
extern#0 velt_test_write_str(u32, ptr) -> unit
extern#1 velt_test_write_byte(u32, u8) -> unit
extern#2 velt_test_panic(ptr) -> unit noreturn

fn#0 internal _V4main() -> unit {
  let _0: u64
  let _1: agg#0
  let _2: ptr
  bb0:
    _0 = cast static#0 as u64
    _1 = agg#0 { _0, 51539607564_u64, 0_u64 }
    call fn#1 _V3stdP4langP5hooksP7processN13stdoutWritten() -> bb1
  bb1:
    _2 = &_1
    call fn#2 _V3stdP4langP5hooksP6stdoutN8writeStr(1_u32, _2) -> bb2
  bb2:
    call fn#3 _V3stdP4langP5hooksP6stdoutN9writeByte(1_u32, 10_u8) -> bb3
  bb3:
    return ()
}

fn#1 internal _V3stdP4langP5hooksP7processN13stdoutWritten() -> unit {
  bb0:
    return ()
}

fn#2 internal _V3stdP4langP5hooksP6stdoutN8writeStr(u32, ptr) -> unit {
  param _0: u32 // stream
  param _1: ptr [nonnull dereferenceable(24)] // v
  bb0:
    call extern#0 velt_test_write_str(_0, _1) -> bb1
  bb1:
    return ()
}

fn#3 internal _V3stdP4langP5hooksP6stdoutN9writeByte(u32, u8) -> unit {
  param _0: u32 // stream
  param _1: u8 // v
  bb0:
    call extern#1 velt_test_write_byte(_0, _1) -> bb1
  bb1:
    return ()
}

fn#4 internal _V3stdP4langP5hooksP5panicN9panicExit(ptr, bool) -> unit cold {
  param _0: ptr [nonnull dereferenceable(24)] // msg
  param _1: bool // flush
  bb0:
    call extern#2 velt_test_panic(_0) -> bb1
  bb1:
    unreachable
}

fn#5 internal _V3stdP4langP5hooksP6stdoutN12flushForExit() -> unit {
  bb0:
    return ()
}

fn#6 internal _V3stdP4langP5hooksP6stdoutN10initOutput() -> unit {
  bb0:
    return ()
}

fn#7 export velt_main() -> i32 {
  bb0:
    call fn#8 _V3stdP4langP5hooksP4exitN12processStart() -> bb1
  bb1:
    call fn#6 _V3stdP4langP5hooksP6stdoutN10initOutput() -> bb2
  bb2:
    call fn#9 _V3stdP4langP5hooksP6stdoutN17registerExitFlush() -> bb3
  bb3:
    call fn#0 _V4main() -> bb4
  bb4:
    call fn#5 _V3stdP4langP5hooksP6stdoutN12flushForExit() -> bb5
  bb5:
    return 0_i32
}

fn#8 internal _V3stdP4langP5hooksP4exitN12processStart() -> unit {
  bb0:
    return ()
}

fn#9 internal _V3stdP4langP5hooksP6stdoutN17registerExitFlush() -> unit {
  bb0:
    return ()
}
"#;
    assert_eq!(v.to_string(), expected);
}

/// Snapshot of a Str-returning function: trailing out-pointer, borrowed param via deref (read
/// only, as sema infers it), and a three-part concatenation built in one string builder (no
/// intermediate strings).
#[test]
fn snapshot_greet() {
    let v = super::lower_src(&strings_src());
    let dump = v.to_string();
    // Found by its symbol: function ids follow the lowering queue (`velt_main` is built last).
    let at = dump.find("internal _V5greet(").unwrap();
    let start = at;
    let end = start + dump[start..].find("\n}\n").unwrap() + 3;
    let expected = r#"internal _V5greet(ptr, ptr) -> unit {
  param _0: ptr [readonly frozen nonnull dereferenceable(24)] // name
  param _1: ptr [noalias nonnull dereferenceable(24)] // ret.out
  let _2: u64
  let _3: u64
  let _4: u64
  let _5: u64
  let _6: u64
  let _7: i64
  let _8: i64
  let _9: u64
  let _10: u64
  let _11: u64
  let _12: u64
  let _13: u64
  let _14: u64
  let _15: agg#0
  let _16: ptr
  let _17: u64
  bb0:
    _2 = (*_0 as agg#0).1
    _3 = (*_0 as agg#0).2
    _4 = ushr _3, 56_u64
    _5 = bitand _4, 31_u64
    _6 = bitand _2, 4294967295_u64
    _7 = cast _3 as i64
    _8 = shr _7, 63_i64
    _9 = cast _8 as u64
    _10 = bitnot _9
    _11 = bitand _5, _9
    _12 = bitand _6, _10
    _13 = bitor _11, _12
    _14 = add _13, 8_u64
    _16 = &_15
    call fn#6 _V3stdP4langP5hooksP9str__coreN9strbufNew(_14, _16) -> bb1
  bb1:
    _17 = cast static#17 as u64
    call fn#7 _V3stdP4langP5hooksP9str__coreN11strPushText(_16, _17, 30064771079_u64) -> bb2
  bb2:
    call fn#9 _V3stdP4langP5hooksP9str__coreN9strAppend(_16, _0) -> bb3
  bb3:
    call fn#15 _V3stdP4langP5hooksP9str__coreN11strPushByte(_16, 33_u8) -> bb4
  bb4:
    (*_1 as agg#0) = _15
    return ()
}
"#;
    assert_eq!(&dump[start..end], expected);
}
