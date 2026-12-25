//! What a program that links prebuilt objects defines for them (module docs of `prebuilt`): the
//! process statics they import and their thread-local values' externs.

use super::*;

/// Define in `program` the process statics `statics` (the ones the objects it links import) that
/// its own code doesn't reach, as a program with a `Mutex` that reads no clock: each an
/// `Atomic<u64>` that starts at 0, as std declares them (std/lang/hooks/process_statics.velt).
pub(super) fn define_statics(program: &mut vir::Program, statics: &[String]) {
    for symbol in statics {
        if let Some((symbol, id, bytes)) = entries::word_of(symbol) {
            define_word(program, symbol, id, bytes);
            continue;
        }
        if (program.statics.iter()).any(|s| s.symbol.as_ref() == Some(symbol)) {
            continue;
        }
        let Some(i) = prebuilt::of_static_symbol(symbol) else {
            continue;
        };
        // Named as lowering names it (`velt_vir` `static_atomic.rs`).
        let name = format!("{}:{:?}", HOOKS[i].qualified(), vir::Ty::U64);
        program.statics.push(vir::StaticData {
            bytes: vec![0; 8],
            align: 8,
            mutable: Some(velt_vir::tls::stable_id(&name)),
            symbol: Some(symbol.clone()),
            linkage: vir::Linkage::Export,
            ..Default::default()
        });
    }
}

/// Make static atomic `id` of `program` the word the objects it links import as `symbol`: its own
/// where its code reaches it, else a new one that starts as `bytes`.
fn define_word(program: &mut vir::Program, symbol: &str, id: u64, bytes: Vec<u8>) {
    let own = program.statics.iter_mut().find(|s| s.mutable == Some(id));
    if let Some(s) = own {
        s.symbol = Some(symbol.to_string());
        s.linkage = vir::Linkage::Export;
        return;
    }
    program.statics.push(vir::StaticData {
        align: bytes.len() as u32,
        bytes,
        mutable: Some(id),
        symbol: Some(symbol.to_string()),
        linkage: vir::Linkage::Export,
        ..Default::default()
    });
}

/// Add the externs `tls` (the thread-local values of the objects `program` links) to `program`
/// where it lacks them: the unit defining `velt_main` defines the storage of each (velt_codegen_llvm
/// `function/tls.rs`, velt_codegen_cl `tls.rs`).
pub(super) fn define_tls(program: &mut vir::Program, tls: &[String]) {
    for symbol in tls {
        let Some(call) = velt_vir::tls::TlsCall::of_symbol(symbol) else {
            continue;
        };
        if program.externs.iter().any(|e| &e.symbol == symbol) {
            continue;
        }
        let (params, ret) = call.signature();
        program.externs.push(vir::ExternFn {
            symbol: symbol.clone(),
            params,
            ret,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        });
    }
}

/// Can a build for `target` link an object with thread-local values (`tls` manifest lines), the
/// program defining their storage: where its debug backend has thread-local data
/// (`velt_codegen_cl::has_thread_local_data`), and on WebAssembly, whose thread-local values are
/// the program's globals. The cache's and a toolchain's objects answer alike.
pub(super) fn shares_thread_locals(target: &str) -> bool {
    velt_codegen_cl::has_thread_local_data(target) || velt_codegen_llvm::is_wasm(target)
}
