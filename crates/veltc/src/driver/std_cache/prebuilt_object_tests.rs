//! The object's refusals on hand-built programs: state a program shares ([`shares_nothing`]),
//! and entry points lowered otherwise than values cross ([`crosses`]). And an object built from
//! std allocates as its kind says.

use super::*;
use velt_common::hook_sig::{FnSig, Param};
use velt_vir::vir::{BasicBlock, BlockId, ExternFn, ExternId, StaticData, StaticId};

/// A function with a body ending in `term`, then a return.
fn body(symbol: &str, term: Terminator) -> vir::Function {
    let mut f = vir::Function::new(symbol.into(), vec![], Ty::Unit, Linkage::Internal);
    f.blocks = vec![
        BasicBlock {
            stmts: vec![],
            term,
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        },
    ];
    f
}

fn call(e: u32) -> Terminator {
    Terminator::Call {
        callee: Callee::Extern(ExternId(e)),
        args: vec![],
        dest: None,
        next: BlockId(1),
        unwind: None,
    }
}

/// A function that takes the address of static `s` (and returns it).
fn names_static(s: u32) -> vir::Function {
    let mut f = body("_V3stdN1g", Terminator::Goto(BlockId(1)));
    f.ret = Ty::Ptr;
    f.blocks[1].term = Terminator::Return(Operand::Const(Const::Static(StaticId(s)), Ty::Ptr));
    f
}

fn extern_fn(symbol: &str) -> ExternFn {
    ExternFn {
        symbol: symbol.into(),
        params: vec![],
        ret: Ty::Unit,
        noreturn: false,
        host: None,
        c_decl: None,
        variadic: false,
        c_abi: None,
    }
}

/// A read-only internal static (a string literal's bytes).
fn literal() -> StaticData {
    StaticData {
        bytes: b"text".to_vec(),
        align: 1,
        ..StaticData::default()
    }
}

fn program(funcs: Vec<vir::Function>, externs: &[&str], statics: Vec<StaticData>) -> vir::Program {
    vir::Program {
        funcs,
        externs: externs.iter().map(|s| extern_fn(s)).collect(),
        statics,
        ..vir::Program::default()
    }
}

/// Each extern a program shares state through is refused where the object's code calls it or
/// takes its address; one only listed is not.
#[test]
fn an_extern_of_shared_state_is_refused() {
    for symbol in ["velt_module_state", "velt_tls_get_i64"] {
        let externs = ["velt_heap_alloc", symbol];
        let calls = program(vec![body("_V3stdN1f", call(1))], &externs, vec![]);
        let err =
            shares_nothing(&calls, &HashSet::new(), &HashSet::new(), &HashMap::new()).unwrap_err();
        assert!(err.contains(symbol), "{err}");
        let address = Terminator::Return(Operand::Const(Const::Extern(ExternId(1)), Ty::Ptr));
        let takes = program(vec![body("_V3stdN1f", address)], &externs, vec![]);
        assert!(
            shares_nothing(&takes, &HashSet::new(), &HashSet::new(), &HashMap::new()).is_err(),
            "{symbol}"
        );
        let listed = program(vec![body("_V3stdN1f", call(0))], &externs, vec![]);
        assert_eq!(
            shares_nothing(&listed, &HashSet::new(), &HashSet::new(), &HashMap::new()),
            Ok(()),
            "{symbol}"
        );
    }
}

/// The executor's module hooks hold module state: a body of one is refused, a declaration not.
#[test]
fn a_module_hook_of_the_executor_is_refused() {
    let symbol = velt_vir::mangle::mangle("velt/async/sched_hooks::schedModuleInit");
    let with_body = body(&symbol, Terminator::Goto(BlockId(1)));
    let blocks = &[BLOCKS_MODULE][..];
    for private in [&[][..], blocks] {
        let p = program(vec![with_body.clone()], &[], vec![]);
        let err = holds_no_module_state(&p, private, false).unwrap_err();
        assert!(err.contains("schedModule"), "{err}");
    }
    let declared = vir::Function::new(symbol, vec![], Ty::Unit, Linkage::Import);
    assert_eq!(
        holds_no_module_state(&program(vec![declared], &[], vec![]), &[], false),
        Ok(())
    );
}

/// The blocks of module state are the state of module_blocks.velt's object alone: its functions
/// are taken in that module's own object (its private list names it), and refused in any other
/// module's, where they would be a second copy of the blocks' table. A call of the module's entry
/// points is refused in every object: only a program that reaches module state links theirs.
#[test]
fn the_blocks_of_module_state_are_one_module_s_own() {
    let symbol = velt_vir::mangle::mangle("std/lang/hooks/module_blocks::newBlock");
    assert!(symbol.contains(BLOCKS_CODE), "{symbol}");
    let code = || {
        program(
            vec![body(&symbol, Terminator::Goto(BlockId(1)))],
            &[],
            vec![],
        )
    };
    assert_eq!(
        holds_no_module_state(&code(), &[BLOCKS_MODULE], false),
        Ok(())
    );
    let weak = velt_common::std_hooks::prebuilt::private("lang_hooks_weak");
    for other in [&[][..], weak] {
        let err = holds_no_module_state(&code(), other, false).unwrap_err();
        assert!(err.contains(BLOCKS_CODE), "{err}");
    }
    // The table's own list is what `build` passes for the module.
    let own = velt_common::std_hooks::prebuilt::private("lang_hooks_module_blocks");
    assert_eq!(holds_no_module_state(&code(), own, false), Ok(()));
    for entry in ["velt_hook_module_state", "velt_hook_module_drop"] {
        let externs = ["velt_heap_alloc", entry];
        let calls = || program(vec![body("_V3stdN1f", call(1))], &externs, vec![]);
        for private in [&[][..], own] {
            let err = holds_no_module_state(&calls(), private, false).unwrap_err();
            assert!(err.contains(entry), "{err}");
        }
        let listed = program(vec![body("_V3stdN1f", call(0))], &externs, vec![]);
        assert_eq!(holds_no_module_state(&listed, &[], false), Ok(()));
    }
}

/// A static the code names that a program could see or write too is refused: a static atomic,
/// a named one (exported or imported), each also when reached only through another static's
/// relocation. A read-only internal static is taken, and so is a shared one nothing names.
#[test]
fn a_mutable_or_named_static_is_refused() {
    let atomic = StaticData {
        bytes: vec![0; 8],
        align: 8,
        mutable: Some(7),
        ..StaticData::default()
    };
    let named = StaticData {
        symbol: Some("_Vs0123".into()),
        linkage: Linkage::Export,
        ..literal()
    };
    let imported = StaticData {
        symbol: Some("velt_test_epoch".into()),
        linkage: Linkage::Import,
        ..literal()
    };
    // A vtable-like static whose relocation names static 2.
    let table = StaticData {
        bytes: vec![0; 8],
        align: 8,
        relocs: vec![(0, Const::Static(StaticId(2)))],
        ..StaticData::default()
    };
    for shared in [atomic, named, imported] {
        let direct = program(vec![names_static(1)], &[], vec![literal(), shared.clone()]);
        assert!(
            shares_nothing(&direct, &HashSet::new(), &HashSet::new(), &HashMap::new()).is_err(),
            "{shared:?}"
        );
        let statics = vec![literal(), table.clone(), shared.clone()];
        let through = program(vec![names_static(1)], &[], statics);
        assert!(
            shares_nothing(&through, &HashSet::new(), &HashSet::new(), &HashMap::new()).is_err(),
            "{shared:?} through a relocation"
        );
        let unnamed = program(vec![names_static(0)], &[], vec![literal(), shared.clone()]);
        assert_eq!(
            shares_nothing(&unnamed, &HashSet::new(), &HashSet::new(), &HashMap::new()),
            Ok(()),
            "{shared:?} named by nothing"
        );
    }
    let statics = vec![literal(), table, literal()];
    assert_eq!(
        shares_nothing(
            &program(vec![names_static(1)], &[], statics),
            &HashSet::new(),
            &HashSet::new(),
            &HashMap::new()
        ),
        Ok(())
    );
}

/// A relocation of a static the code names can reach a shared extern too.
#[test]
fn an_extern_reached_through_a_relocation_is_refused() {
    let table = StaticData {
        bytes: vec![0; 8],
        align: 8,
        relocs: vec![(0, Const::Extern(ExternId(0)))],
        ..StaticData::default()
    };
    let p = program(vec![names_static(0)], &["velt_tls_slot"], vec![table]);
    assert!(shares_nothing(&p, &HashSet::new(), &HashSet::new(), &HashMap::new()).is_err());
}

const F64: Param = Param {
    mode: Mode::Value,
    ty: T::F64,
};
const USIZE: Param = Param {
    mode: Mode::Value,
    ty: T::USize,
};
const TEXT: Param = Param {
    mode: Mode::Borrow,
    ty: T::Str,
};
const BOOL: Param = Param {
    mode: Mode::Value,
    ty: T::Bool,
};
const TEXT_MUT: Param = Param {
    mode: Mode::BorrowMut,
    ty: T::Str,
};

fn sig(params: &'static [Param], ret: T) -> FnSig {
    FnSig {
        generics: 0,
        params,
        ret,
        throws: None,
        is_async: false,
    }
}

/// An entry point lowered as values cross (`prebuilt.rs`) is taken; any other lowering is
/// refused.
#[test]
fn an_entry_point_lowered_otherwise_is_refused() {
    let text = sig(&[F64, USIZE], T::Str);
    let value = sig(&[TEXT, USIZE], T::F64);
    let nothing = sig(&[F64], T::Void);
    assert!(crosses(&text, &[Ty::F64, Ty::U64, Ty::Ptr], Ty::Unit));
    assert!(crosses(&value, &[Ty::Ptr, Ty::U64], Ty::F64));
    assert!(crosses(&nothing, &[Ty::F64], Ty::Unit));
    // A `bool` crosses as `Ty::Bool`, and only as that.
    let flag = sig(&[BOOL, USIZE], T::Bool);
    assert!(crosses(&flag, &[Ty::Bool, Ty::U64], Ty::Bool));
    assert!(!crosses(&flag, &[Ty::U8, Ty::U64], Ty::Bool));
    assert!(!crosses(&flag, &[Ty::Bool, Ty::U64], Ty::U8));
    // A `&mut string` crosses as the caller's address (`str_append`), and only as that.
    let append = sig(&[TEXT_MUT, TEXT], T::Void);
    assert!(crosses(&append, &[Ty::Ptr, Ty::Ptr], Ty::Unit));
    assert!(!crosses(&append, &[Ty::I64, Ty::Ptr], Ty::Unit));
    // A `&string` as a scalar.
    assert!(!crosses(&value, &[Ty::I64, Ty::U64], Ty::F64));
    // A number as a pointer, a `bool` or an aggregate; a `bool` result.
    assert!(!crosses(&value, &[Ty::Ptr, Ty::Ptr], Ty::F64));
    assert!(!crosses(&value, &[Ty::Ptr, Ty::Bool], Ty::F64));
    assert!(!crosses(
        &value,
        &[Ty::Ptr, Ty::Agg(vir::AggId(0))],
        Ty::F64
    ));
    assert!(!crosses(&value, &[Ty::Ptr, Ty::U64], Ty::Bool));
    // A `string` result without its trailing out-pointer, or returned besides.
    assert!(!crosses(&text, &[Ty::F64, Ty::U64, Ty::I64], Ty::Unit));
    assert!(!crosses(&text, &[Ty::F64, Ty::U64, Ty::Ptr], Ty::Ptr));
    assert!(!crosses(&text, &[Ty::F64, Ty::U64], Ty::Agg(vir::AggId(0))));
    // A `void` result that returns something.
    assert!(!crosses(&nothing, &[Ty::F64], Ty::I64));
    // Another number of parameters.
    assert!(!crosses(&value, &[Ty::Ptr], Ty::F64));
    assert!(!crosses(&value, &[Ty::Ptr, Ty::U64, Ty::U64], Ty::F64));
    assert!(!crosses(
        &text,
        &[Ty::F64, Ty::U64, Ty::Ptr, Ty::Ptr],
        Ty::Unit
    ));
}

/// The module's own state (`own_state`: its private modules' thread-local values and static
/// atomics) is taken; another constant's, a thread-local extern of another form, and a named
/// static are still refused.
#[test]
fn the_module_s_own_state_is_taken() {
    use velt_vir::tls::TlsCall;
    let own: HashSet<u64> = [7, 9].into();
    let get = |id| {
        TlsCall::Get {
            id,
            bits: 64,
            init: 0,
        }
        .symbol()
    };
    let (mine, other) = (get(7), get(8));
    let calls = program(vec![body("_V3stdN1f", call(0))], &[mine.as_str()], vec![]);
    assert_eq!(shares_nothing(&calls, &own, &own, &HashMap::new()), Ok(()));
    assert!(shares_nothing(&calls, &HashSet::new(), &HashSet::new(), &HashMap::new()).is_err());
    let calls = program(vec![body("_V3stdN1f", call(0))], &[other.as_str()], vec![]);
    assert!(shares_nothing(&calls, &own, &own, &HashMap::new()).is_err());
    let calls = program(
        vec![body("_V3stdN1f", call(0))],
        &["velt_tls_get_i64"],
        vec![],
    );
    assert!(shares_nothing(&calls, &own, &own, &HashMap::new()).is_err());
    let atomic = |id| StaticData {
        bytes: vec![0; 8],
        align: 8,
        mutable: Some(id),
        ..StaticData::default()
    };
    let p = program(vec![names_static(0)], &[], vec![atomic(9)]);
    assert_eq!(shares_nothing(&p, &own, &own, &HashMap::new()), Ok(()));
    let p = program(vec![names_static(0)], &[], vec![atomic(10)]);
    assert!(shares_nothing(&p, &own, &own, &HashMap::new()).is_err());
    let named = StaticData {
        symbol: Some("_Vs0123".into()),
        linkage: Linkage::Export,
        ..atomic(9)
    };
    let p = program(vec![names_static(0)], &[], vec![named]);
    assert!(shares_nothing(&p, &own, &own, &HashMap::new()).is_err());
    // The refusal names every piece of shared state by its constant (`state_names`).
    let names: HashMap<u64, String> = [(8, "std/a::A".into()), (10, "std/b::B".into())].into();
    let both = program(
        vec![body("_V3stdN1f", call(0)), names_static(0)],
        &[other.as_str()],
        vec![atomic(10)],
    );
    let err = shares_nothing(&both, &own, &own, &names).unwrap_err();
    assert!(err.contains("the thread-local value `std/a::A`"), "{err}");
    assert!(err.contains("the static atomic `std/b::B`"), "{err}");
}

/// A call of the program's writer (`prebuilt::calls_out`, #2196): its body, which reaches the
/// writer's thread-local buffer, is refused in the object; declared under its own symbol, the
/// object holds only the call. A call of any other function defined outside the object is
/// refused.
#[test]
fn the_writer_is_called_out_to() {
    let write = velt_vir::mangle::mangle(velt_common::std_hook!(write_str));
    let tls = velt_vir::tls::TlsCall::Get {
        id: 7,
        bits: 64,
        init: 0,
    }
    .symbol();
    let mut writer = vir::Function::new(
        write.clone(),
        vec![Ty::U32, Ty::Ptr],
        Ty::Unit,
        Linkage::Internal,
    );
    writer.blocks = body(&write, call(0)).blocks;
    writer.param_attrs = vec![Default::default(); 2];
    writer.param_attrs[1].readonly = true;
    let caller = |callee: u32| {
        body(
            "_V3stdN1f",
            Terminator::Call {
                callee: Callee::Func(vir::FuncId(callee)),
                args: vec![],
                dest: None,
                next: BlockId(1),
                unwind: None,
            },
        )
    };
    let mut p = program(vec![writer, caller(0)], &[tls.as_str()], vec![]);
    assert!(shares_nothing(&p, &HashSet::new(), &HashSet::new(), &HashMap::new()).is_err());
    let calls = declare_calls_out(&mut p).unwrap();
    assert_eq!(calls, std::slice::from_ref(&write));
    let declared = &p.funcs[0];
    assert!(declared.blocks.is_empty() && declared.linkage == Linkage::Import);
    assert!(!declared.param_attrs[1].readonly);
    // The call is a call of an extern of the writer's symbol and signature, which a backend
    // declares with default visibility, so a shared library of objects can leave it to the
    // loader (`velt dev`); the hidden declaration is left for the optimizer to drop.
    let Terminator::Call {
        callee: Callee::Extern(e),
        ..
    } = &p.funcs[1].blocks[0].term
    else {
        panic!(
            "the writer is called as a function: {:?}",
            p.funcs[1].blocks[0].term
        );
    };
    let e = &p.externs[e.0 as usize];
    assert_eq!(
        (e.symbol.as_str(), &e.params[..], e.ret),
        (write.as_str(), &[Ty::U32, Ty::Ptr][..], Ty::Unit)
    );
    assert!(!e.noreturn && e.host.is_none() && e.c_abi.is_none() && !e.variadic);
    let err = calls_out_are_externs(&p, &calls).unwrap_err();
    assert!(err.contains(&write), "{err}");
    p.funcs[0].symbol = "_V3stdN1dropped".into();
    assert_eq!(calls_out_are_externs(&p, &calls), Ok(()));
    p.funcs[0].symbol = write.clone();
    assert_eq!(
        shares_nothing(&p, &HashSet::new(), &HashSet::new(), &HashMap::new()),
        Ok(())
    );
    assert_eq!(calls_nothing_else(&p, &calls), Ok(()));
    // A call of the declaration itself, not called out to: refused.
    p.funcs.push(caller(0));
    let err = calls_nothing_else(&p, &[]).unwrap_err();
    assert!(err.contains(&write), "{err}");
    let other = vir::Function::new("_V3stdN1g".into(), vec![], Ty::Unit, Linkage::Import);
    p.funcs.push(other);
    p.funcs.push(caller(3));
    let err = calls_nothing_else(&p, &calls).unwrap_err();
    assert!(err.contains("_V3stdN1g"), "{err}");
}

/// A hook that modifies an argument is called directly in the world, the argument a variable of
/// its own; any other through a function value. As a value, `strbufAdopt`'s two `&mut string`
/// params would be demoted to borrows and checked as possibly one string, so its object's world
/// did not check and no program linked the string core's object.
#[test]
fn the_world_calls_a_hook_with_a_mut_param_directly() {
    let at = |item: &str| HOOKS.iter().position(|h| h.item == item).expect("a hook");
    let (adopt, new) = (at("strbufAdopt"), at("strbufNew"));
    let src = root_source(&[adopt, new], &[]).unwrap();
    let direct = format!(
        "  let a0 = \"\";\n  let a1 = \"\";\n  let a3 = \"\";\n  h{adopt}(a0, a1, 0, a3);\n"
    );
    assert!(src.contains(&direct), "{src}");
    assert!(!src.contains(&format!("const f = h{adopt};")), "{src}");
    assert!(
        src.contains(&format!("  const f = h{new};\n  f(0);\n")),
        "{src}"
    );
    // `strAppend(a0, "")` in std code is lowering's own append of nothing, which leaves
    // `strAppend` uncalled (#4694): its text is a variable.
    let append = at("strAppend");
    let src = root_source(&[append], &[]).unwrap();
    let direct = format!("  let a0 = \"\";\n  let a1 = \"\";\n  h{append}(a0, a1);\n");
    assert!(src.contains(&direct), "{src}");
}

/// The undefined symbols of an object, as C names them (no leading `_` of Mach-O's).
fn undefined(object: &[u8]) -> Vec<String> {
    use object::{BinaryFormat, Object, ObjectSymbol};
    let file = object::File::parse(object).expect("an object file");
    let macho = file.format() == BinaryFormat::MachO;
    (file.symbols())
        .filter(|s| s.is_undefined())
        .filter_map(|s| s.name().ok())
        .map(|n| match macho {
            true => n.strip_prefix('_').unwrap_or(n).to_string(),
            false => n.to_string(),
        })
        .collect()
}

/// An object allocates as its kind says, end to end: the object of `toPrecision`'s module,
/// compiled for the host, makes strings. A release build's (`Hooks`) and a debug build's
/// (`Checks`) call mimalloc directly, through std's hooks, and neither calls the runtime's
/// allocator. Tests link a debug runtime, so no build of theirs makes a `Hooks` object; this one
/// checks that kind's lowering.
#[test]
fn an_object_allocates_as_its_kind_says() {
    let std_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let target = velt_codegen_llvm::host_triple();
    for heap in [ObjectHeap::Hooks, ObjectHeap::Checks] {
        let built = build("lang_hooks_number_digits", &std_root, &target, None, heap)
            .unwrap_or_else(|e| panic!("{heap:?}: {e}"));
        let u = undefined(&built.object);
        let calls = |names: &[&str]| u.iter().any(|s| names.contains(&s.as_str()));
        let runtime = calls(&["velt_heap_alloc", "velt_heap_realloc", "velt_heap_free"]);
        let mimalloc = calls(&["mi_malloc", "mi_realloc", "mi_free"]);
        assert!(!runtime, "{heap:?}: {u:?}");
        assert!(mimalloc, "{heap:?}: {u:?}");
    }
}

/// The start-up check's work (std/lang/hooks/cpu_found.velt) runs before anything knows what the
/// CPU has, so its object is compiled for the baseline CPU like the check in a program
/// (`velt_vir::start_up`): every function of its world, the entry points and what they reach.
/// Another module's object is compiled for the build's CPU.
#[test]
fn the_start_up_checks_object_is_compiled_for_the_baseline() {
    let std_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let target = velt_codegen_llvm::host_triple();
    let defined = |p: &vir::Program| -> Vec<(String, bool)> {
        (p.funcs.iter())
            .filter(|f| !f.blocks.is_empty())
            .map(|f| (f.symbol.clone(), f.baseline))
            .collect()
    };
    let world_of = |module: &str| {
        let (program, _, _) = world(module, &std_root, &target, None, ObjectHeap::Checks)
            .unwrap_or_else(|e| panic!("{module}: {e}"));
        defined(&program)
    };
    let funcs = world_of("lang_hooks_cpu_found");
    for entry in ["cpu_found", "cpu_word_of", "cpu_refuse"] {
        let symbol = format!("{}{entry}", prebuilt::PREFIX);
        assert!(funcs.contains(&(symbol, true)), "{funcs:?}");
    }
    assert!(funcs.iter().all(|(_, baseline)| *baseline), "{funcs:?}");
    let funcs = world_of("lang_hooks_number_digits");
    assert!(funcs.iter().all(|(_, baseline)| !*baseline), "{funcs:?}");
}

/// A hook that gives a text writes it to the caller's fresh space, which nothing else points at: its
/// code may write it whole, where three words written apart make the caller's read of two wait.
/// Nothing is said of the strings a caller lends.
#[test]
fn the_space_for_a_text_is_nobody_else_s() {
    let std_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let target = velt_codegen_llvm::host_triple();
    let (program, _, _) = world(
        "lang_hooks_str_core",
        &std_root,
        &target,
        None,
        ObjectHeap::Checks,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let noalias = |entry: &str| -> Vec<bool> {
        let symbol = format!("{}{entry}", prebuilt::PREFIX);
        let f = (program.funcs.iter()).find(|f| f.symbol == symbol);
        (f.expect("an entry").param_attrs.iter())
            .map(|a| a.noalias)
            .collect()
    };
    assert_eq!(noalias("str_clone"), [false, true]);
    assert_eq!(noalias("str_concat"), [false, false, true]);
    assert_eq!(noalias("str_append"), [false, false]);
}

/// [`every_object_is_made`] for WebAssembly, whose variants of std's modules are its own.
#[test]
fn every_object_of_webassembly_is_made() {
    let std_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let mut failed = vec![];
    for (target, js_host) in [("wasm32-wasip1", false), ("wasm32-unknown-unknown", true)] {
        let mut objects: Vec<&str> = (HOOKS.iter())
            .filter(|h| h.prebuilt)
            .map(|h| prebuilt::object_of(h.module_entry, true))
            .filter(|o| prebuilt::for_target(o, true, js_host))
            .collect();
        objects.sort_unstable();
        objects.dedup();
        assert!(objects.contains(&"lang_hooks_number_shortest"));
        for o in objects {
            if let Err(why) = build(o, &std_root, target, None, ObjectHeap::Hooks) {
                failed.push(format!("{target}: {o}: {why}"));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Every object a debug build of this machine links has a world that checks and lowers, each hook as
/// its table says. One that doesn't is made by no fill, and nothing but a build's time says so.
#[test]
fn every_object_is_made() {
    let std_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let target = velt_codegen_llvm::host_triple();
    let mut objects: Vec<&str> = (HOOKS.iter())
        .filter(|h| h.prebuilt)
        .map(|h| prebuilt::object_of(h.module_entry, false))
        .filter(|o| prebuilt::for_target(o, false, false))
        .collect();
    objects.sort_unstable();
    objects.dedup();
    assert!(objects.contains(&prebuilt::TLS) && objects.contains(&prebuilt::EXECUTOR));
    let failed: Vec<String> = (objects.iter())
        .filter_map(|o| {
            let made = world(o, &std_root, &target, None, ObjectHeap::Checks);
            made.err().map(|why| format!("{o}: {why}"))
        })
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// What an entry of an object reaches outside the program is no more on one OS than on another, as its
/// manifest says (`outside::entry_lines`): a call only one of them has, such as Windows' raise of an
/// error, would make `velt test` run every file there again each time (#8688).
#[test]
fn no_entry_reaches_outside_on_one_os_alone() {
    let std_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let mut objects: Vec<&str> = (HOOKS.iter())
        .filter(|h| h.prebuilt)
        .map(|h| prebuilt::object_of(h.module_entry, false))
        .filter(|o| prebuilt::for_target(o, false, false))
        .collect();
    objects.sort_unstable();
    objects.dedup();
    let reaches = |target: &str| -> std::collections::BTreeMap<String, String> {
        let lines = |o: &&str| {
            let made = world(o, &std_root, target, None, ObjectHeap::Checks);
            made.unwrap_or_else(|e| panic!("{target}: {o}: {e}"))
                .2
                .entries
        };
        (objects.iter().flat_map(lines))
            .filter_map(|l| {
                let (symbol, what) = l.strip_prefix("reaches:")?.split_once(' ')?;
                Some((symbol.to_string(), what.to_string()))
            })
            .collect()
    };
    let (linux, macos, windows) = std::thread::scope(|s| {
        let linux = s.spawn(|| reaches("x86_64-unknown-linux-gnu"));
        let macos = s.spawn(|| reaches("aarch64-apple-darwin"));
        let windows = reaches("x86_64-pc-windows-msvc");
        (linux.join().unwrap(), macos.join().unwrap(), windows)
    });
    assert!(linux.values().filter(|w| *w == "-").count() > 100);
    // A socket's readiness, which Windows is asked for again where the others say it once: who has a
    // socket reached outside already.
    let of_a_socket = |symbol: &str| symbol.contains("P3netP") || symbol.contains("sched__io");
    let mut more = vec![];
    for (os, found) in [("macOS", macos), ("Windows", windows)] {
        for (symbol, what) in found {
            if what != "-" && !of_a_socket(&symbol) && linux.get(&symbol).is_some_and(|w| w == "-")
            {
                more.push(format!("{os}: {symbol}: {what}"));
            }
        }
    }
    assert!(more.is_empty(), "{}", more.join("\n"));
}

/// The executor's object for a browser cuts no text by positions: its note of the top-level `await`
/// that waits copied the place with `slice(0)`, which brought that code into every module that
/// awaits, an eighth of the small ones.
#[test]
fn the_browser_s_executor_cuts_no_text_by_positions() {
    let std_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let target = "wasm32-unknown-unknown";
    let (program, _, _) = world(
        prebuilt::EXECUTOR,
        &std_root,
        target,
        None,
        ObjectHeap::Hooks,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let defined: Vec<&str> = (program.funcs.iter())
        .filter(|f| !f.blocks.is_empty())
        .map(|f| f.symbol.as_str())
        .collect();
    assert!(defined.contains(&"velt_hook_sched_tla_at"), "{defined:?}");
    let found: Vec<_> = (defined.iter())
        .filter(|f| f.contains("P6stringP9positions"))
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

/// The functions whose address the object's code takes, in a body or a static's relocations,
/// once each, sorted; a function only called is none of them.
#[test]
fn the_functions_whose_address_the_code_takes_are_listed() {
    use velt_vir::vir::FuncId;
    let call = Terminator::Call {
        callee: Callee::Func(FuncId(1)),
        args: vec![Operand::Const(Const::Func(FuncId(3)), Ty::Ptr)],
        dest: None,
        next: BlockId(1),
        unwind: None,
    };
    let funcs = vec![
        body("_V3stdN1f", call),
        body("_V3stdN6called", Terminator::Goto(BlockId(1))),
        body("std_at_exit", Terminator::Goto(BlockId(1))),
        body("_V3stdN5thunk", Terminator::Goto(BlockId(1))),
    ];
    let table = StaticData {
        bytes: vec![0; 16],
        align: 8,
        relocs: vec![(0, Const::Func(FuncId(2))), (8, Const::Func(FuncId(3)))],
        ..StaticData::default()
    };
    let p = program(funcs, &[], vec![table]);
    assert_eq!(address_taken(&p), ["_V3stdN5thunk", "std_at_exit"]);
    assert!(address_taken(&program(vec![], &[], vec![literal()])).is_empty());
}

/// What a running program holds of an object: the functions whose address its code takes, and
/// the writable words of its own its code reaches (by symbol, or by stable id), not a process
/// static it imports, nor a word nothing reaches.
#[test]
fn the_held_lines_name_taken_functions_and_own_words() {
    use velt_vir::vir::FuncId;
    let word = |id: u64, symbol: Option<&str>, linkage: Linkage| StaticData {
        bytes: vec![0; 8],
        align: 8,
        mutable: Some(id),
        symbol: symbol.map(str::to_string),
        linkage,
        ..StaticData::default()
    };
    let statics = vec![
        word(0xab, None, Linkage::Internal),
        word(0xcd, Some("velt_process_str_epoch"), Linkage::Import),
        word(0xef, None, Linkage::Internal),
        word(0x12, Some("std_word"), Linkage::Export),
    ];
    let mut reads = body("_V3stdN1f", Terminator::Goto(BlockId(1)));
    reads.ret = Ty::Ptr;
    let at = |s: u32| Operand::Const(Const::Static(StaticId(s)), Ty::Ptr);
    reads.blocks[0].term = Terminator::Call {
        callee: Callee::Func(FuncId(1)),
        args: vec![
            at(0),
            at(1),
            at(3),
            Operand::Const(Const::Func(FuncId(1)), Ty::Ptr),
        ],
        dest: None,
        next: BlockId(1),
        unwind: None,
    };
    let funcs = vec![reads, body("std_at_exit", Terminator::Goto(BlockId(1)))];
    let p = program(funcs, &[], statics);
    assert_eq!(
        held(&p),
        [
            "address std_at_exit",
            "state 00000000000000ab",
            "state std_word"
        ]
    );
}
