//! std's functions compiled ahead (`units/ready.rs`), for every target.

use std::collections::BTreeMap;
use std::sync::Mutex;

use object::{Object, ObjectSymbol};
use velt_codegen_llvm::{CodegenOptions, ReadyFunctions};
use velt_vir::vir::{BinOp, Callee, Const, Linkage, Operand, Program, Rvalue, Ty};

use crate::common::builder::{bin, copy_local, int, FuncBuilder, ProgramBuilder};
use crate::{harness, object_format_ok, TRIPLES};

#[derive(Default)]
struct Store {
    made: Mutex<BTreeMap<[u8; 32], Vec<u8>>>,
    closed: bool,
}

impl ReadyFunctions for Store {
    fn get(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        self.made.lock().unwrap().get(key).cloned()
    }

    fn makes(&self) -> bool {
        !self.closed
    }

    fn put(&self, key: &[u8; 32], value: &[u8]) -> Result<(), String> {
        self.made.lock().unwrap().insert(*key, value.to_vec());
        Ok(())
    }
}

/// `velt_main` calls std's `outer` with `argument`; `outer` calls `inner`, which adds `step` and returns
/// through a table. The program's own `own` calls `inner` too.
fn program(argument: i128, step: i128) -> Program {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::internal("_V3stdP1aN5inner", &[Ty::I64], Ty::I64);
    let b = fb.block();
    let r = fb.local(Ty::I64);
    for _ in 0..450 {
        fb.assign(
            b,
            r,
            bin(BinOp::Add, copy_local(fb.param(0)), int(step, Ty::I64)),
        );
    }
    fb.ret(b, copy_local(r));
    let inner = pb.add(fb.finish());
    let table = pb.stat_with(&[0; 8], 8, vec![(0, Const::Func(inner))]);
    let mut fb = FuncBuilder::internal("_V3stdP1aN5outer", &[Ty::I64], Ty::Ptr);
    let b = fb.block();
    let r = fb.local(Ty::I64);
    for i in 0..450 {
        fb.assign(b, r, Rvalue::Use(int(i, Ty::I64)));
    }
    let b = fb.call(
        b,
        Callee::Func(inner),
        vec![copy_local(fb.param(0))],
        Some(r),
    );
    fb.ret(b, Operand::Const(Const::Static(table), Ty::Ptr));
    let outer = pb.add(fb.finish());
    let mut fb = FuncBuilder::internal("_V4mainN3own", &[], Ty::I64);
    let b = fb.block();
    let r = fb.local(Ty::I64);
    let b = fb.call(
        b,
        Callee::Func(inner),
        vec![int(argument, Ty::I64)],
        Some(r),
    );
    fb.ret(b, copy_local(r));
    let own = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("velt_main", &[], Ty::I32);
    let b = fb.block();
    let (p, r) = (fb.local(Ty::Ptr), fb.local(Ty::I64));
    let b = fb.call(
        b,
        Callee::Func(outer),
        vec![int(argument, Ty::I64)],
        Some(p),
    );
    let b = fb.call(b, Callee::Func(own), vec![], Some(r));
    let k = fb.local(Ty::I32);
    fb.assign(b, k, Rvalue::Cast(copy_local(r), Ty::I32));
    fb.ret(b, copy_local(k));
    pb.add(fb.finish());
    // What a prebuilt object of the link reads, and nothing here.
    let word = pb.stat(&[7; 4], 4);
    let mut program = pb.finish();
    let word = &mut program.statics[word.0 as usize];
    (word.symbol, word.linkage) = (Some("velt_process_word".into()), Linkage::Export);
    program
}

fn objects(program: &Program, triple: &str, store: &Store) -> Vec<Vec<u8>> {
    let opts = CodegenOptions {
        target: triple.into(),
        optimize: true,
        cpu: None,
        library: false,
    };
    let (mut program, mut timings) = (program.clone(), vec![]);
    velt_codegen_llvm::emit_objects_packing(
        &mut program,
        &opts,
        None,
        &mut timings,
        None,
        Some(store),
        &|| {},
    )
    .unwrap_or_else(|e| panic!("{triple}: {e}"))
    .0
}

/// What one program had made is found by another, whatever its own code is, and gives the same bytes; a
/// function of std whose code is another isn't taken for it.
#[test]
fn a_function_is_found_by_its_code() {
    if harness::tools().is_none() {
        return;
    }
    for triple in TRIPLES {
        let mut store = Store::default();
        let first = objects(&program(1, 5), triple, &store);
        let made = store.made.lock().unwrap().len();
        assert_eq!(
            (first.len(), made),
            (2, 2),
            "{triple}: the program's, and an archive"
        );
        assert!(object_format_ok(triple, &first[0]), "{triple}");
        assert!(first[1].starts_with(b"!<arch>\n"), "{triple}");
        let of_program = object::File::parse(&first[0][..]).unwrap();
        let word = (of_program.symbols()).find(|s| {
            s.name()
                .is_ok_and(|n| n.trim_start_matches('_') == "velt_process_word")
        });
        assert!(
            word.is_some_and(|w| w.is_definition() && w.is_global() && !w.is_weak()),
            "{triple}: the program has its exported static"
        );
        store.closed = true;
        let again = objects(&program(1, 5), triple, &store);
        // (clang writes the time into an object for Windows.)
        let from = usize::from(triple.contains("windows"));
        assert_eq!(again[from..], first[from..], "{triple}");
        assert_eq!(
            objects(&program(2, 5), triple, &store)[1],
            first[1],
            "{triple}"
        );
        // `inner` is another function there. `outer` is the same, as it only calls `inner`.
        let other = objects(&program(1, 6), triple, &store);
        assert!(other[1].len() < first[1].len(), "{triple}: `outer` alone");
        let of_program = object::File::parse(&other[0][..]).unwrap();
        let here = (of_program.symbols())
            .any(|s| s.is_definition() && s.name().is_ok_and(|n| n.ends_with("N5inner")));
        assert!(here, "{triple}: `inner` is compiled with the program");
    }
}
