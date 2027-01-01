//! The exceptions' personality in a std function's object (#4905): a release build's declares it,
//! as the program's unit of `velt_main` defines it; a debug build's keeps a copy of its own.

use super::*;
use velt_vir::vir::{AggLayout, BasicBlock, BlockId, ExternFn, ExternId, Ty};

/// `_V3stdN1f`: calls the imported `_V3stdN1g` with an unwind edge to a cleanup pad that ends in
/// `velt_eh_resume`, as std code that owns a value across a call does.
fn padded() -> vir::Program {
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    let g = vir::Function::new("_V3stdN1g".into(), vec![], Ty::Unit, Linkage::Import);
    let mut f = vir::Function::new("_V3stdN1f".into(), vec![], Ty::Unit, Linkage::Export);
    let call = |callee, next, unwind| Terminator::Call {
        callee,
        args: vec![],
        dest: None,
        next: BlockId(next),
        unwind,
    };
    f.blocks = vec![
        BasicBlock {
            stmts: vec![],
            term: call(Callee::Func(FuncId(0)), 1, Some(BlockId(2))),
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Return(unit()),
        },
        BasicBlock {
            stmts: vec![],
            term: call(Callee::Extern(ExternId(0)), 3, None),
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Unreachable,
        },
    ];
    let resume = ExternFn {
        symbol: velt_vir::eh::RESUME.into(),
        params: vec![],
        ret: Ty::Unit,
        noreturn: true,
        host: None,
        c_decl: None,
        variadic: false,
        c_abi: None,
    };
    vir::Program {
        aggs: vec![AggLayout {
            name: "string".into(),
            size: 24,
            align: 8,
            fields: vec![(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16)],
        }],
        funcs: vec![g, f],
        externs: vec![resume],
        ..vir::Program::default()
    }
}

/// Is the personality defined in `object` (`Some(true)`), only named (`Some(false)`), or absent?
fn personality(object: &[u8]) -> Option<bool> {
    use object::{Object, ObjectSymbol};
    let file = object::File::parse(object).expect("an object file");
    let symbol = (file.symbols()).find(|s| {
        (s.name().ok()).is_some_and(|n| n.trim_start_matches('_') == "velt_eh_personality")
    });
    symbol.map(|s| !s.is_undefined())
}

#[test]
fn a_release_builds_std_object_declares_the_personality_a_debug_builds_has_a_copy() {
    if velt_codegen_llvm::find_clang().is_none() {
        eprintln!("skipped: no clang");
        return;
    }
    for target in ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] {
        let cg = velt_codegen_cl::CodegenOptions {
            target: target.into(),
            optimize: true,
            cpu: None,
            library: false,
        };
        let release = alone(padded(), &cg, true).expect("compiles");
        assert_eq!(personality(&release), Some(false), "{target}: release");
        let debug = alone(padded(), &cg, false).expect("compiles");
        assert_eq!(personality(&debug), Some(true), "{target}: debug");
    }
}
