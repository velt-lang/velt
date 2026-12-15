//! The thread-local values of std's prebuilt objects in `velt dev`'s hook library (#2196 M4):
//! one unit that defines each value's storage, `velt_tls_data_<id>`, as a program's main unit
//! does (`function/tls.rs`), and the functions `velt_tls_get_*` and `velt_tls_set_*` on it, which
//! the library exports. The objects reach the storage as they do in a program; the JIT program
//! calls the functions (velt_codegen_cl `module.rs`), so both use one value per thread.

use std::fmt::Write as _;

use velt_vir::tls::TlsCall;
use velt_vir::vir;

use crate::CodegenResult;

/// The unit's LLVM IR for the thread-local values `symbols` (`velt_tls_*` externs; others are
/// left out): each value's storage, and both functions of each, in the order of their names.
pub(crate) fn thread_locals_ir(symbols: &[String]) -> String {
    let mut values = std::collections::BTreeMap::new();
    for call in symbols.iter().filter_map(|s| TlsCall::of_symbol(s)) {
        let (id, bits, init) = (call.id(), call.bits(), call.init());
        values.insert(call.data_symbol(), (id, bits, init));
    }
    let mut program = vir::Program::default();
    let mut functions = String::new();
    for &(id, bits, init) in values.values() {
        let get = TlsCall::Get { id, bits, init };
        let set = TlsCall::Set { id, bits, init };
        let (data, align) = (get.data_symbol(), bits / 8);
        let _ = writeln!(
            functions,
            "define i{bits} @{}() {{\n  %at = call ptr @llvm.threadlocal.address.p0(ptr @{data})\n  \
             %v = load i{bits}, ptr %at, align {align}\n  ret i{bits} %v\n}}\n",
            get.symbol()
        );
        let _ = writeln!(
            functions,
            "define void @{}(i{bits} %v) {{\n  %at = call ptr @llvm.threadlocal.address.p0(ptr \
             @{data})\n  store i{bits} %v, ptr %at, align {align}\n  ret void\n}}\n",
            set.symbol()
        );
        let (params, ret) = get.signature();
        program.externs.push(vir::ExternFn {
            symbol: get.symbol(),
            params,
            ret,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        });
    }
    if values.is_empty() {
        return String::new();
    }
    let mut ir = crate::function::tls_globals(&program, true);
    ir.push_str(&functions);
    ir.push_str("declare ptr @llvm.threadlocal.address.p0(ptr)\n");
    ir
}

/// The object of [`thread_locals_ir`] for `target` (the host's), compiled by clang.
pub fn thread_locals_object(symbols: &[String], target: &str) -> CodegenResult<Vec<u8>> {
    let triple = crate::target::normalize(target)?.with_cpu(None)?;
    let ir = thread_locals_ir(symbols);
    crate::clang::compile_cached(ir, &triple, false, None).map(|(object, _)| object)
}

#[cfg(test)]
mod tests {
    use velt_vir::tls::TlsCall;

    /// Each value's storage once, with both functions, whichever of them the objects call, in
    /// the order of their names; other symbols are left out.
    #[test]
    fn each_value_gets_its_storage_and_both_functions() {
        let get = TlsCall::Get {
            id: 7,
            bits: 64,
            init: 0,
        };
        let set = TlsCall::Set {
            id: 3,
            bits: 8,
            init: 1,
        };
        let symbols = [
            get.symbol(),
            set.symbol(),
            get.symbol(),
            "velt_hook_x".into(),
        ];
        let ir = super::thread_locals_ir(&symbols);
        assert_eq!(ir.matches("thread_local").count(), 2, "{ir}");
        for f in [
            "define i8 @velt_tls_get_3_8_1()",
            "define void @velt_tls_set_3_8_1(i8 %v)",
            "define i64 @velt_tls_get_7_64_0()",
            "define void @velt_tls_set_7_64_0(i64 %v)",
        ] {
            assert_eq!(ir.matches(f).count(), 1, "{f}\n{ir}");
        }
        assert!(
            ir.find("velt_tls_data_3 =") < ir.find("velt_tls_data_7 ="),
            "{ir}"
        );
        assert!(ir.contains("global i8 1,"), "{ir}");
        assert_eq!(super::thread_locals_ir(&["velt_hook_x".into()]), "");
    }
}
