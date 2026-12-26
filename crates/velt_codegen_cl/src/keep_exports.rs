//! The functions a program exports to C (`@export("c_name")`, velt_vir `lower/c_export.rs`) stay
//! in a macOS executable that nothing in it calls them from.
//!
//! The links drop what nothing calls (`-dead_strip`, debug builds too: velt_link `system.rs`). A
//! package's C library is a shared library in a debug build, whose undefined symbols the loader
//! finds in the executable (`-undefined dynamic_lookup`, vpm `native/c_build.rs`). ELF linkers
//! keep what a shared library of the link refers to; Apple's `ld` and `ld64.lld` don't look, so
//! the program would end at its start with "symbol not found in flat namespace". The symbol says
//! it itself (`N_NO_DEAD_STRIP`, what `__attribute__((used))` is in C).

use cranelift_module::FuncId;
use cranelift_object::object::{macho, BinaryFormat, SymbolFlags};
use cranelift_object::ObjectProduct;
use velt_vir::vir;

/// The prefix of std's own exports. Std hands them to C by their address, which keeps those a
/// program uses, and its prebuilt objects define the whole executor's: marked, each would keep
/// all it reaches in every program.
const STD_EXPORTS: &str = "std_";

/// Marks the program's exports among `funcs` (the defined functions' ids, by index in `program`).
pub(crate) fn keep(product: &mut ObjectProduct, program: &vir::Program, funcs: &[Option<FuncId>]) {
    if product.object.format() != BinaryFormat::MachO {
        return;
    }
    for (f, id) in program.funcs.iter().zip(funcs) {
        let (true, Some(id)) = (f.stops_unwind && !f.symbol.starts_with(STD_EXPORTS), id) else {
            continue;
        };
        let symbol = product.function_symbol(*id);
        if let SymbolFlags::MachO { n_desc } = product.object.symbol_flags_mut(symbol) {
            *n_desc |= macho::N_NO_DEAD_STRIP;
        }
    }
}
