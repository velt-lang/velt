//! The symbols of the functions C calls are marked so that `-dead_strip` keeps them
//! (keep_exports.rs), in Mach-O objects only, and no other function's is.

use object::{macho, BinaryFormat, Object, ObjectSymbol, SymbolFlags};

use super::objects::{obj_name, TARGETS};
use super::*;
use crate::{emit_object, CodegenOptions};

#[test]
fn a_macos_link_keeps_the_programs_exports_to_c() {
    let mut program = programs::fib().program;
    // A program's export (named as std's own are), a function C has the address of, and one that
    // is global for another object of the program.
    for (symbol, stops_unwind, called_by_name) in [
        ("std_mine", true, true),
        ("c_has_its_address", true, false),
        ("other_object_calls_this", false, false),
    ] {
        let mut b = FuncBuilder::new(symbol, &[], Ty::Unit, Linkage::Export);
        let entry = b.block();
        b.term(
            entry,
            Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        );
        let mut f = b.finish();
        f.stops_unwind = stops_unwind;
        f.called_by_name = called_by_name;
        program.funcs.push(f);
    }
    for (triple, format, _) in TARGETS {
        let opts = CodegenOptions {
            target: triple.into(),
            optimize: false,
            cpu: None,
            library: false,
        };
        let bytes = emit_object(&program, &opts).unwrap_or_else(|e| panic!("{triple}: {e}"));
        let file = object::File::parse(&*bytes).unwrap();
        for f in &program.funcs {
            let name = obj_name(format, &f.symbol);
            let symbol = (file.symbols())
                .find(|s| s.name() == Ok(&name))
                .unwrap_or_else(|| panic!("{triple}: no {name}"));
            let kept = matches!(symbol.flags(), SymbolFlags::MachO { n_desc }
                if n_desc & macho::N_NO_DEAD_STRIP != 0);
            let want = format == BinaryFormat::MachO && f.symbol == "std_mine";
            assert_eq!(kept, want, "{triple}: {name}");
        }
    }
}
