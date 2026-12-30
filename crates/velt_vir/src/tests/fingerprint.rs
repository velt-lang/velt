//! Fingerprints (crate::fingerprint): the same under renumbered ids, different when the code
//! would be; link mode counts what hot reload leaves out.

use crate::fingerprint::{attrs_hold, Canon, Fingerprint, Mode};
use crate::vir::*;

/// What a test program varies.
#[derive(Clone)]
struct Variant {
    /// Lists functions, aggregates and statics in another order (other ids, same program).
    reordered: bool,
    /// A constant in `f`'s code, as a class id would be.
    constant: i128,
    /// The offset of `Point`'s second field.
    offset: u32,
    /// The function `f` calls.
    callee: &'static str,
    /// The size of `f`'s async state aggregate.
    state_size: u32,
    /// The location `f` records for an uncaught error.
    throw_loc: &'static [u8],
    /// `f`'s parameter attributes.
    noalias: bool,
    /// The bytes of a static at the far end of a cycle of statics `f` uses.
    far: &'static [u8],
    /// Whether `velt_test_panic`, which `f` calls and names in a static, is declared `noreturn`.
    noreturn: bool,
    /// `f`'s gated target.
    target: crate::simd::ExtSet,
    /// The import module when `velt_test_host`, which `f` calls, is a host function.
    host: Option<&'static str>,
}

const BASE: Variant = Variant {
    reordered: false,
    constant: 42,
    offset: 8,
    callee: "_V1g",
    state_size: 24,
    throw_loc: b" at std/a.velt:1:1",
    noalias: false,
    far: b"far",
    noreturn: true,
    target: crate::simd::ExtSet::NONE,
    host: None,
};

/// `f(p: Ptr)`: a local of its state aggregate (holding a `Point`), a read of `Point`'s second
/// field through `p`, std's `setThrownAt(loc)`, `velt_test_host()`, `g(constant)`, the address of
/// a static in a cycle (`a` → `b` → `a`, `b` also pointing at `velt_test_panic`) and a call to
/// `velt_test_panic`; plus `g`, `h` and `setThrownAt`. Returns `f`'s fingerprint.
fn f_fingerprint(v: &Variant, mode: Mode) -> Fingerprint {
    let mut aggs = vec![
        AggLayout {
            name: "string".into(),
            size: 24,
            align: 8,
            fields: vec![(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16)],
        },
        AggLayout {
            name: "Point".into(),
            size: v.offset + 8,
            align: 8,
            fields: vec![(Ty::I64, 0), (Ty::I64, v.offset)],
        },
        AggLayout {
            name: "f state".into(),
            size: v.state_size,
            align: 8,
            fields: vec![(Ty::Agg(AggId(1)), 0)],
        },
    ];
    let (point, state) = if v.reordered {
        aggs.swap(1, 2);
        aggs[1].fields = vec![(Ty::Agg(AggId(2)), 0)];
        (AggId(2), AggId(1))
    } else {
        (AggId(1), AggId(2))
    };
    // Statics: the throw location, `a` (→ `b`), `b` (→ `a`, the far bytes).
    let (loc, a, b) = if v.reordered {
        (StaticId(2), StaticId(1), StaticId(0))
    } else {
        (StaticId(0), StaticId(1), StaticId(2))
    };
    let stat = |bytes: &[u8], relocs| StaticData {
        bytes: bytes.to_vec(),
        align: 8,
        relocs,
        mutable: None,
        ..Default::default()
    };
    let mut statics = vec![
        stat(v.throw_loc, vec![]),
        stat(&[0; 8], vec![(0, Const::Static(b))]),
        {
            let mut far = vec![0; 8];
            far.extend_from_slice(v.far);
            stat(
                &far,
                vec![(0, Const::Static(a)), (8, Const::Extern(ExternId(1)))],
            )
        },
    ];
    if v.reordered {
        statics.reverse();
    }
    let externs = vec![
        ExternFn {
            symbol: "velt_test_host".into(),
            params: vec![],
            ret: Ty::Unit,
            noreturn: false,
            host: v.host.map(|module| crate::vir::HostImport {
                module: module.into(),
                name: "host".into(),
                params: vec![],
                ret: crate::vir::HostValue::Void,
                is_async: false,
            }),
            c_decl: None,
            variadic: false,
            c_abi: None,
        },
        ExternFn {
            symbol: "velt_test_panic".into(),
            params: vec![],
            ret: Ty::Unit,
            noreturn: v.noreturn,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        },
    ];
    let leaf = |symbol: &str| {
        let mut g = Function::new(symbol.into(), vec![Ty::I64], Ty::I64, Linkage::Internal);
        g.blocks.push(BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Copy(Place::local(Local(0)))),
        });
        g
    };
    // std's `setThrownAt` (std/lang/hooks/uncaught.velt), whose argument hot reload leaves out.
    let set_thrown_at = crate::mangle::mangle(velt_common::std_hook!(set_thrown_at));
    let mut set = Function::new(
        set_thrown_at.clone(),
        vec![Ty::Ptr],
        Ty::Unit,
        Linkage::Internal,
    );
    set.blocks.push(BasicBlock {
        stmts: vec![],
        term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
    });
    let (g, h) = (leaf("_V1g"), leaf("_V1h"));
    let mut order = [
        "_V1g".to_string(),
        "_V1h".into(),
        set_thrown_at.clone(),
        "_V1f".into(),
    ];
    if v.reordered {
        order.reverse();
    }
    let id = |name: &str| FuncId(order.iter().position(|n| n == name).unwrap() as u32);
    let callee = id(v.callee);
    let mut f = Function::new("_V1f".into(), vec![Ty::Ptr], Ty::I64, Linkage::Internal);
    f.locals.push(LocalDecl::new(Ty::Agg(state), None));
    f.locals.push(LocalDecl::new(Ty::I64, None));
    f.locals.push(LocalDecl::new(Ty::Ptr, None));
    f.target = v.target;
    if v.noalias {
        f.param_attrs = vec![ParamAttrs {
            noalias: true,
            ..ParamAttrs::default()
        }];
    }
    let field = Place {
        local: Local(0),
        proj: [Proj::Deref(Ty::Agg(point)), Proj::Field(1)].into(),
    };
    f.blocks = vec![
        BasicBlock {
            stmts: vec![
                Stmt::Assign(Place::local(Local(2)), Rvalue::Use(Operand::Copy(field))),
                Stmt::Assign(
                    Place::local(Local(3)),
                    Rvalue::Use(Operand::Const(Const::Static(a), Ty::Ptr)),
                ),
            ],
            term: Terminator::Call {
                callee: Callee::Func(id(&set_thrown_at)),
                args: vec![Operand::Const(Const::Static(loc), Ty::Ptr)],
                dest: None,
                next: BlockId(4),
                unwind: None,
            },
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Call {
                callee: Callee::Func(callee),
                args: vec![Operand::Const(Const::int(v.constant), Ty::I64)],
                dest: Some(Place::local(Local(2))),
                next: BlockId(2),
                unwind: None,
            },
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Call {
                callee: Callee::Extern(ExternId(1)),
                args: vec![],
                dest: None,
                next: BlockId(3),
                unwind: None,
            },
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Copy(Place::local(Local(2)))),
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Call {
                callee: Callee::Extern(ExternId(0)),
                args: vec![],
                dest: None,
                next: BlockId(1),
                unwind: None,
            },
        },
    ];
    let mut funcs = vec![g, h, set, f];
    if v.reordered {
        funcs.reverse();
    }
    let program = Program {
        aggs,
        funcs,
        externs,
        statics,
        ..Program::default()
    };
    let f = program.funcs.iter().find(|f| f.symbol == "_V1f").unwrap();
    Canon::new(&program, mode).function(f)
}

fn same(v: &Variant, mode: Mode) -> bool {
    f_fingerprint(&BASE, mode) == f_fingerprint(v, mode)
}

#[test]
fn renumbered_ids_change_nothing() {
    let v = Variant {
        reordered: true,
        ..BASE
    };
    assert!(same(&v, Mode::HotReload) && same(&v, Mode::Link));
}

#[test]
fn constants_layouts_and_callees_count_in_both_modes() {
    let changes = [
        Variant {
            constant: 43,
            ..BASE
        },
        Variant { offset: 16, ..BASE },
        Variant {
            callee: "_V1h",
            ..BASE
        },
        Variant {
            far: b"FAR",
            ..BASE
        },
    ];
    for (i, v) in changes.iter().enumerate() {
        assert!(!same(v, Mode::HotReload), "change {i}, hot reload");
        assert!(!same(v, Mode::Link), "change {i}, link");
    }
}

/// Hot reload leaves these out on purpose (module docs); code compiled into another object
/// would be wrong for a program where they differ.
#[test]
fn link_mode_counts_what_hot_reload_leaves_out() {
    let changes = [
        Variant {
            state_size: 32,
            ..BASE
        },
        Variant {
            throw_loc: b" at std/a.velt:2:1",
            ..BASE
        },
        Variant {
            noreturn: false,
            ..BASE
        },
        Variant {
            target: crate::simd::ExtSet::of(crate::simd::Ext::ShaX86),
            ..BASE
        },
        // A host function's import: a cached object would carry its manifest line.
        Variant {
            host: Some("env"),
            ..BASE
        },
    ];
    for (i, v) in changes.iter().enumerate() {
        assert!(same(v, Mode::HotReload), "change {i}, hot reload");
        assert!(!same(v, Mode::Link), "change {i}, link");
    }
    let host = |m| Variant {
        host: Some(m),
        ..BASE
    };
    assert_ne!(
        f_fingerprint(&host("env"), Mode::Link),
        f_fingerprint(&host("other"), Mode::Link)
    );
}

/// Parameter attributes are not part of the fingerprint (they depend on the whole program) but
/// must cover what the compiled code assumed.
#[test]
fn param_attributes_must_cover_what_the_code_assumed() {
    let v = Variant {
        noalias: true,
        ..BASE
    };
    assert!(same(&v, Mode::Link));
    let f = |attrs: ParamAttrs| {
        let mut f = Function::new("f".into(), vec![Ty::Ptr], Ty::Unit, Linkage::Internal);
        f.param_attrs = vec![attrs];
        f
    };
    let weak = f(ParamAttrs {
        nonnull: true,
        dereferenceable: 24,
        ..ParamAttrs::default()
    });
    let strong = f(ParamAttrs {
        readonly: true,
        frozen: true,
        nonnull: true,
        dereferenceable: 24,
        ..ParamAttrs::default()
    });
    assert!(
        attrs_hold(&weak, &strong),
        "assumed less than callers uphold"
    );
    assert!(attrs_hold(&strong, &strong));
    assert!(
        !attrs_hold(&strong, &weak),
        "assumed `frozen`, which callers here don't uphold"
    );
    let none = Function::new("f".into(), vec![Ty::Ptr], Ty::Unit, Linkage::Internal);
    assert!(attrs_hold(&none, &weak) && !attrs_hold(&weak, &none));
}

/// Epoch's shape: a static atomic (`mutable`) whose address one function takes, a table another
/// reaches through two relocations, and a function that reaches only read-only statics.
#[test]
fn reaches_mutable_static_through_operands_and_relocations() {
    let stat = |relocs, mutable| StaticData {
        bytes: vec![0; 8],
        align: 8,
        relocs,
        mutable,
        ..Default::default()
    };
    let statics = vec![
        stat(vec![], Some(0xe90c)),
        stat(vec![(0, Const::Static(StaticId(0)))], None),
        stat(vec![(0, Const::Static(StaticId(1)))], None),
        stat(vec![(0, Const::Static(StaticId(3)))], None),
    ];
    let uses = |symbol: &str, s: u32| {
        let mut f = Function::new(symbol.into(), vec![], Ty::Ptr, Linkage::Internal);
        f.blocks.push(BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Const(Const::Static(StaticId(s)), Ty::Ptr)),
        });
        f
    };
    let program = Program {
        funcs: vec![uses("direct", 0), uses("chain", 2), uses("other", 3)],
        statics,
        ..Program::default()
    };
    let canon = Canon::new(&program, Mode::Link);
    let reaches: Vec<bool> = program
        .funcs
        .iter()
        .map(|f| canon.reaches_mutable_static(f))
        .collect();
    assert_eq!(reaches, [true, true, false]);
}

/// A chain of `n` nested aggregates, the innermost with its second field at `off`.
fn chain(n: u32, off: u32) -> Vec<AggLayout> {
    (0..n)
        .map(|i| AggLayout {
            name: format!("A{i}"),
            size: 16,
            align: 8,
            fields: if i + 1 == n {
                vec![(Ty::I64, 0), (Ty::I64, off)]
            } else {
                vec![(Ty::Agg(AggId(i + 1)), 0)]
            },
        })
        .collect()
}

/// A chain of `n` statics, the last holding `last`.
fn static_chain(n: u32, last: &[u8]) -> Vec<StaticData> {
    (0..n)
        .map(|i| StaticData {
            bytes: if i + 1 == n {
                last.to_vec()
            } else {
                vec![0; 8]
            },
            align: 8,
            mutable: None,
            relocs: if i + 1 == n {
                vec![]
            } else {
                vec![(0, Const::Static(StaticId(i + 1)))]
            },
            ..Default::default()
        })
        .collect()
}

/// `f`: a local of the outermost aggregate of `aggs` and the address of the first of `statics`.
fn deep_fingerprint(
    aggs: Vec<AggLayout>,
    statics: Vec<StaticData>,
    poll: bool,
    mode: Mode,
) -> Fingerprint {
    let mut f = Function::new("_V1f".into(), vec![], Ty::Unit, Linkage::Internal);
    f.is_poll = poll;
    f.locals.push(LocalDecl::new(Ty::Agg(AggId(0)), None));
    f.locals.push(LocalDecl::new(Ty::Ptr, None));
    f.blocks.push(BasicBlock {
        stmts: vec![Stmt::Assign(
            Place::local(Local(1)),
            Rvalue::Use(Operand::Const(Const::Static(StaticId(0)), Ty::Ptr)),
        )],
        term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
    });
    let program = Program {
        aggs,
        statics,
        funcs: vec![f],
        ..Program::default()
    };
    Canon::new(&program, mode).function(&program.funcs[0])
}

/// What hot reload cuts off deep down (statics past 8 levels) and leaves out (`is_poll`) still
/// counts in link mode: code compiled into another object would be wrong. Aggregates count at
/// every depth in both.
#[test]
fn link_mode_sees_deep_statics_and_poll_functions() {
    let base = |mode| deep_fingerprint(chain(20, 8), static_chain(12, b"a"), false, mode);
    let layout = |mode| deep_fingerprint(chain(20, 12), static_chain(12, b"a"), false, mode);
    let statics = |mode| deep_fingerprint(chain(20, 8), static_chain(12, b"b"), false, mode);
    assert_ne!(base(Mode::HotReload), layout(Mode::HotReload));
    assert_eq!(base(Mode::HotReload), statics(Mode::HotReload));
    assert_ne!(base(Mode::Link), layout(Mode::Link));
    assert_ne!(base(Mode::Link), statics(Mode::Link));
    let poll = deep_fingerprint(chain(20, 8), static_chain(12, b"a"), true, Mode::Link);
    assert_ne!(base(Mode::Link), poll);
}

/// Tables that name each other many times over, as the tables of types whose fields hold one another
/// do: each names the 16 after it, so spelled anew on each way of 8 levels the first alone is 16^8
/// texts, and this test wouldn't end. The start and the first saves of a large program took seconds
/// for it (#2621). One 8 levels down on the longest way counts all the same.
#[test]
fn a_hot_reload_prints_each_static_once_at_each_depth() {
    let tables = |changed: Option<u32>| {
        let named = |i: u32| (i + 1..=i + 16).filter(|&t| t < 200);
        let relocs = |i| named(i).map(move |t| (8 * (t - i), Const::Static(StaticId(t))));
        (0..200u32)
            .map(|i| StaticData {
                bytes: vec![(Some(i) == changed) as u8; 8 * 17],
                align: 8,
                relocs: relocs(i).collect(),
                ..Default::default()
            })
            .collect::<Vec<_>>()
    };
    let print = |changed| deep_fingerprint(chain(1, 8), tables(changed), false, Mode::HotReload);
    assert_eq!(print(None), print(None));
    assert_ne!(print(None), print(Some(1)));
    assert_ne!(print(None), print(Some(8 * 16)), "8 levels down");
    assert_eq!(print(None), print(Some(8 * 16 + 1)), "out of reach");
}

/// A hot reload's texts name an aggregate in as many bytes whatever it holds: each function that
/// reads a module-level value names the module state's tuple, which holds them all, so spelled
/// out the texts grew with the square of the program (#2621).
#[test]
fn a_hot_reload_text_does_not_grow_with_the_aggregates_it_names() {
    let text = |fields: u32, last: Ty| {
        let mut held = vec![(Ty::I64, 0); fields as usize];
        held.push((last, 8 * fields));
        let state = AggLayout {
            name: "tuple".into(),
            size: 8 * (fields + 1),
            align: 8,
            fields: held,
        };
        let mut f = Function::new("_V1f".into(), vec![], Ty::Unit, Linkage::Internal);
        f.locals.push(LocalDecl::new(Ty::Agg(AggId(0)), None));
        let program = Program {
            aggs: vec![state],
            funcs: vec![f],
            ..Program::default()
        };
        Canon::new(&program, Mode::HotReload).text(&program.funcs[0])
    };
    let (few, many) = (text(1, Ty::I64), text(5000, Ty::I64));
    assert!(many.len() < few.len() + 8, "{} bytes", many.len());
    assert_ne!(many, text(5000, Ty::F64), "its last field counts");
}

/// Types that hold the next one twice, 40 deep: written out in link mode, the outermost would take
/// terabytes, and a program that only names such types stopped the compiler once std's functions
/// were in the build cache. What the innermost holds still counts.
#[test]
fn link_mode_spells_types_that_double_at_each_level() {
    let doubling = |innermost: Ty| {
        let aggs = (0..40u32).map(|i| AggLayout {
            name: "object".into(),
            size: 16,
            align: 8,
            fields: match i {
                39 => vec![(innermost, 0), (Ty::I64, 8)],
                _ => vec![(Ty::Agg(AggId(i + 1)), 0), (Ty::Agg(AggId(i + 1)), 8)],
            },
        });
        deep_fingerprint(aggs.collect(), static_chain(1, b"a"), false, Mode::Link)
    };
    assert_eq!(doubling(Ty::I64), doubling(Ty::I64));
    assert_ne!(doubling(Ty::I64), doubling(Ty::F64));
}

/// The fingerprint of `f`, a lowered function that throws, on line `1 + lines` of its file.
fn thrower_fingerprint(lines: usize, mode: Mode) -> Fingerprint {
    let src = format!(
        "{}function f(n: number): number {{\n  try {{\n    if (n > 1) {{\n      throw new \
         Error(\"boom\");\n    }}\n    g(n);\n  }} finally {{\n    g(0);\n  }}\n  return \
         n;\n}}\nfunction g(n: number) {{\n  if (n > 2) {{\n    throw new Error(\"g\");\n  \
         }}\n}}\nconsole.log(f(1));\n",
        "\n".repeat(lines)
    );
    let (hir, sm) = super::std_src::check_src_map(&src, None);
    let opts = crate::LowerOptions {
        source_map: Some(&sm),
        ..crate::LowerOptions::default()
    };
    let v = crate::lower_with(&hir, &opts);
    let f = super::user_fn(&v, "f");
    let calls = super::frozen_uncaught::calls(&v, f);
    // Its own throw's place, and that of its calls of `g` where `g` recorded none: one call each.
    for (hook, times) in [
        (velt_common::std_hook!(set_thrown_at), 1..),
        (velt_common::std_hook!(fill_thrown_at), 2..),
    ] {
        let hook = crate::mangle::mangle(hook);
        let n = calls.iter().filter(|c| **c == hook).count();
        assert!(times.contains(&n), "{n} calls of {hook} in `f`:\n{v}");
    }
    Canon::new(&v, mode).function(f)
}

/// Lowered code hands `setThrownAt` and `fillThrownAt` the location itself: a temporary computed before the call
/// would hold it, and moving a line would change every function that throws.
#[test]
fn moving_a_throw_to_another_line_changes_no_hot_reload_fingerprint() {
    let at = thrower_fingerprint;
    assert_eq!(at(0, Mode::HotReload), at(3, Mode::HotReload));
    assert_ne!(at(0, Mode::Link), at(3, Mode::Link));
}

/// A call of a prebuilt std hook through its function and one through its entry point in the
/// hook's object (`velt_hook_<name>`) spell the same for [`Canon::function_hooks_as_entries`],
/// and differ for [`Canon::function`]; a call of another extern differs for both.
#[test]
fn a_hook_call_through_its_function_or_its_entry_is_the_same_for_the_state_key() {
    use velt_common::std_hooks::{prebuilt, HOOKS};
    let hook = HOOKS.iter().find(|h| h.prebuilt).expect("a prebuilt hook");
    let callee = |c: Callee| {
        let mut f = Function::new("_V1f".into(), vec![], Ty::Unit, Linkage::Internal);
        f.blocks = vec![
            BasicBlock {
                stmts: vec![],
                term: Terminator::Call {
                    callee: c,
                    args: vec![],
                    dest: None,
                    next: BlockId(1),
                    unwind: None,
                },
            },
            BasicBlock {
                stmts: vec![],
                term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            },
        ];
        f
    };
    let hook_fn = Function::new(
        crate::mangle::mangle(hook.qualified()),
        vec![],
        Ty::Unit,
        Linkage::Internal,
    );
    let ext = |symbol: String| ExternFn {
        symbol,
        params: vec![],
        ret: Ty::Unit,
        noreturn: false,
        host: None,
        c_decl: None,
        variadic: false,
        c_abi: None,
    };
    let compiled_in = Program {
        funcs: vec![callee(Callee::Func(FuncId(1))), hook_fn],
        ..Program::default()
    };
    let in_library = Program {
        funcs: vec![callee(Callee::Extern(ExternId(0)))],
        externs: vec![ext(prebuilt::symbol(hook))],
        ..Program::default()
    };
    let other = Program {
        funcs: vec![callee(Callee::Extern(ExternId(0)))],
        externs: vec![ext("velt_test_other".into())],
        ..Program::default()
    };
    let (a, b, c) = (
        Canon::new(&compiled_in, Mode::HotReload),
        Canon::new(&in_library, Mode::HotReload),
        Canon::new(&other, Mode::HotReload),
    );
    let (fa, fb, fc) = (&compiled_in.funcs[0], &in_library.funcs[0], &other.funcs[0]);
    assert_eq!(
        a.function_hooks_as_entries(fa),
        b.function_hooks_as_entries(fb),
        "{}\n{}",
        a.text(fa),
        b.text(fb)
    );
    assert_ne!(a.function(fa), b.function(fb));
    assert_ne!(
        b.function_hooks_as_entries(fb),
        c.function_hooks_as_entries(fc)
    );
}

/// Each word that names a hook's function is its entry point, wherever it stands; no other word is, nor
/// one the name is a part of.
#[test]
fn a_hook_is_spelled_as_its_entry_in_any_place() {
    use crate::fingerprint::{fingerprint, hooks_as_entries};
    use velt_common::std_hooks::{prebuilt, HOOKS};
    let mut hooks = HOOKS.iter().filter(|h| h.prebuilt);
    let mut next = || {
        let h = hooks.next().expect("two prebuilt hooks");
        (crate::mangle::mangle(h.qualified()), prebuilt::symbol(h))
    };
    let ((a, to_a), (b, to_b)) = (next(), next());
    let same = |text: String, spelled: String| {
        assert_eq!(hooks_as_entries(&text), fingerprint(&spelled), "{text}");
    };
    same(format!("F{a}"), format!("E{to_a}"));
    same(
        format!("fn F{a} F{b}\nF{b}\n F{a} Fé\n"),
        format!("fn E{to_a} E{to_b}\nE{to_b}\n E{to_a} Fé\n"),
    );
    for text in [
        "".into(),
        "F".into(),
        format!("F{a}x xF{a} {a} F_{b}\nFF{a}"),
    ] {
        same(text.clone(), text);
    }
}

/// A static counts by its bytes, however alike two look written out, by their number and by its
/// alignment; the same one twice is one.
#[test]
fn statics_count_by_their_bytes() {
    let of = |bytes: &[u8], align: u32| {
        let data = StaticData {
            bytes: bytes.to_vec(),
            align,
            ..Default::default()
        };
        let program = Program {
            statics: vec![data.clone(), data],
            ..Program::default()
        };
        let canon = Canon::new(&program, Mode::Link);
        let [one, same] = [0, 1].map(|i| canon.static_fingerprint(StaticId(i)));
        assert_eq!(one, same, "{bytes:?}");
        one
    };
    let all = [
        of(&[1, 23], 1),
        of(&[12, 3], 1),
        of(&[1, 2, 3], 1),
        of(b"1, 23", 1),
        of(&[], 1),
        of(&[0], 1),
        of(&[0, 0], 1),
        of(&[0, 0], 2),
    ];
    for (i, a) in all.iter().enumerate() {
        assert!(!all[i + 1..].contains(a), "static {i}");
    }
}

/// The text of a function names types and numbers as the formatter writes them: a type of two
/// functions that got one name would give them one fingerprint.
#[test]
fn a_function_s_text_names_each_type_and_place() {
    let scalars = [
        Ty::I8,
        Ty::I16,
        Ty::I32,
        Ty::I64,
        Ty::U8,
        Ty::U16,
        Ty::U32,
        Ty::U64,
        Ty::F32,
        Ty::F64,
        Ty::Bool,
        Ty::Ptr,
        Ty::V128,
        Ty::Unit,
    ];
    let program = Program::default();
    let canon = Canon::new(&program, Mode::Link);
    for ty in scalars {
        let f = Function::new("f".into(), vec![], ty, Linkage::Internal);
        assert!(canon.text(&f).starts_with(&format!("fn() {ty:?} ")));
    }
    let mut f = Function::new("f".into(), vec![], Ty::Unit, Linkage::Internal);
    for n in [0, 9, 10, 1_203, u32::MAX] {
        let place = Place {
            local: Local(n),
            proj: [Proj::Field(n)].into(),
        };
        f.blocks = vec![BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Copy(place)),
        }];
        let text = canon.text(&f);
        assert!(text.ends_with(&format!("return _{n}.{n}")), "{text}");
    }
}
