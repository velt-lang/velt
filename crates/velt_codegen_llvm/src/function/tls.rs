//! The `velt_tls_*` externs (`velt_vir::tls`) as loads and stores of a `thread_local` global per
//! `ThreadLocal` constant, `@velt_tls_data_<id>`, which starts as the constant's starting value.
//! The unit that defines `velt_main` defines the globals (`hidden`, so other units reach them
//! directly) and the others declare them. `initialexec`: the program is the executable (or is
//! loaded with it), so a value is an offset from the thread pointer. LLVM strips thread-local
//! globals to plain ones for single-threaded WebAssembly.

use std::fmt::Write as _;

use velt_vir::tls::TlsCall;
use velt_vir::vir::{self, Callee, Ty};

use super::Emitter;
use crate::llc::stack_guard::LOW;
use crate::CodegenResult;

/// The definitions (`define`) or declarations of the program's thread-local globals, in the
/// order of their names: the order of the program's externs moves when an edit adds code
/// anywhere (a new subclass of `Error`), and a unit's text must not move with it (#2943).
pub(crate) fn tls_globals(externs: &[&vir::ExternFn], define: bool, library: bool) -> String {
    let mut out = String::new();
    let model = if library { "" } else { "(initialexec)" };
    for (sym, call) in by_symbol(externs) {
        let (bits, align) = (call.bits(), call.bits() / 8);
        let _ = if define {
            writeln!(
                out,
                "@{sym} = hidden thread_local{model} global i{bits} {}, align {align}",
                signed(call.init(), bits)
            )
        } else {
            writeln!(
                out,
                "@{sym} = external hidden thread_local{model} global i{bits}, align {align}"
            )
        };
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// The thread-local values of a WebAssembly program of several threads (`Target::threads`), which
/// LLVM's own `thread_local` is not for: it needs the bulk-memory instructions, which such a
/// program does without (`llc.rs`). Each value has 8 bytes in its thread's block, in the order of
/// their names, and a WebAssembly global of each thread's instance holds the block's address:
/// - `velt_tls_base`, that global, which the glue sets before the thread runs any code;
/// - `velt_tls_start`, a block's bytes at a thread's start behind their count, 8 bytes;
/// - `velt_tls_first`, the block of the program's first thread.
///
/// `velt_stack_low` beside them is the guard's of the threads' stacks (`llc/stack_guard.rs`).
/// Beside them, for all threads, the size of the memory (`growth.rs`).
///
/// The unit that defines `velt_main` defines them (`define`) and the others declare what they use:
/// the linker exports each by its name, and a program has one of each.
pub(crate) fn thread_blocks(program: &vir::Program, define: bool) -> String {
    if !define {
        return format!(
            "@{BASE} = external addrspace(1) global i32\n\
             @{LOW} = external addrspace(1) global i32\n\
             @{} = external global i32, align 4\n\n",
            super::growth::PAGES
        );
    }
    let values: Vec<String> = (by_symbol(&every(program)).values())
        .map(|c| format!("i64 {}", signed(c.init(), 64)))
        .collect();
    let n = values.len();
    format!(
        "@{BASE} = addrspace(1) global i32 0\n\
         @{LOW} = addrspace(1) global i32 0\n\
         @velt_tls_start = constant <{{ i64, [{n} x i64] }}> <{{ i64 {}, [{n} x i64] [{}] }}>, align 16\n\
         @velt_tls_first = global [{n} x i64] zeroinitializer, align 16\n\
         @{} = global i32 0, align 4\n\n",
        n * 8,
        values.join(", "),
        super::growth::PAGES
    )
}

/// Where each thread-local value is in its thread's block ([`thread_blocks`]), in bytes.
fn thread_places(program: &vir::Program) -> std::collections::BTreeMap<String, usize> {
    let names = by_symbol(&every(program)).into_keys();
    names.enumerate().map(|(i, name)| (name, i * 8)).collect()
}

const BASE: &str = "velt_tls_base";

/// All externs of `program`.
pub(crate) fn every(program: &vir::Program) -> Vec<&vir::ExternFn> {
    program.externs.iter().collect()
}

/// The thread-local values `externs` name, by the names of their storage.
fn by_symbol(externs: &[&vir::ExternFn]) -> std::collections::BTreeMap<String, TlsCall> {
    let mut out = std::collections::BTreeMap::new();
    for e in externs {
        if let Some(call) = TlsCall::of_symbol(&e.symbol) {
            out.entry(call.data_symbol()).or_insert(call);
        }
    }
    out
}

/// `w`, a `bits`-wide word, as LLVM prints an `i<bits>` constant.
fn signed(w: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((w << shift) as i64) >> shift
}

impl Emitter<'_> {
    /// The thread-local operation `callee` is, if it is a `velt_tls_*` extern.
    pub(super) fn tls_call(&self, callee: &Callee) -> Option<TlsCall> {
        let Callee::Extern(id) = callee else {
            return None;
        };
        TlsCall::of_symbol(&self.program.externs.get(id.0 as usize)?.symbol)
    }

    /// Emit `call` on `args`, returning its result, or `None` when it gives nothing.
    pub(super) fn tls(
        &mut self,
        call: TlsCall,
        params: &[Ty],
        ret: Ty,
        args: &[String],
    ) -> CodegenResult<Option<String>> {
        let (want_params, want_ret) = call.signature();
        if params != want_params || ret != want_ret {
            bail!(
                "ICE: `{}` declared as {params:?} -> {ret:?}, not {want_params:?} -> {want_ret:?}",
                call.symbol()
            );
        }
        let at = match self.threads {
            true => self.in_thread_block(call),
            false => {
                self.intrinsics
                    .need("declare ptr @llvm.threadlocal.address.p0(ptr)".into());
                self.inst(format_args!(
                    "call ptr @llvm.threadlocal.address.p0(ptr @{})",
                    call.data_symbol()
                ))
            }
        };
        let (bits, align) = (call.bits(), call.bits() / 8);
        Ok(match call {
            TlsCall::Get { .. } => {
                Some(self.inst(format_args!("load i{bits}, ptr {at}, align {align}")))
            }
            TlsCall::Set { .. } => {
                self.line(format_args!(
                    "store i{bits} {}, ptr {at}, align {align}",
                    args[0]
                ));
                None
            }
        })
    }
}

impl Emitter<'_> {
    /// The address of `call`'s value in this thread's block ([`thread_blocks`]).
    fn in_thread_block(&mut self, call: TlsCall) -> String {
        let symbol = call.data_symbol();
        let program = self.program;
        let places = (self.intrinsics.thread_places).get_or_insert_with(|| thread_places(program));
        let at = places[&symbol];
        let base = self.inst(format_args!("load i32, ptr addrspace(1) @{BASE}"));
        let block = self.inst(format_args!("inttoptr i32 {base} to ptr"));
        self.inst(format_args!(
            "getelementptr inbounds nuw i8, ptr {block}, i32 {at}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use velt_vir::tls::TlsCall;
    use velt_vir::vir::{self, Ty};

    fn program(calls: &[TlsCall]) -> vir::Program {
        let mut p = vir::Program::default();
        for c in calls {
            p.externs.push(vir::ExternFn {
                symbol: c.symbol(),
                params: vec![],
                ret: Ty::Unit,
                noreturn: false,
                host: None,
                c_decl: None,
                variadic: false,
                c_abi: None,
            });
        }
        p
    }

    /// A unit's thread-local globals come in the order of their names, whatever the order of the
    /// program's externs, which an edit elsewhere in the program moves (#2943: a new subclass of
    /// `Error` reordered them and recompiled every codegen unit).
    #[test]
    fn globals_come_in_the_order_of_their_names() {
        let a = TlsCall::Get {
            id: 7,
            bits: 64,
            init: 0,
        };
        let b = TlsCall::Set {
            id: 3,
            bits: 8,
            init: 1,
        };
        let c = TlsCall::Get {
            id: 3,
            bits: 8,
            init: 1,
        };
        for define in [false, true] {
            let one = super::tls_globals(&super::every(&program(&[a, b, c])), define, false);
            let other = super::tls_globals(&super::every(&program(&[c, a, b])), define, false);
            assert_eq!(one, other);
            let names: Vec<&str> = one.lines().filter_map(|l| l.split(' ').next()).collect();
            assert_eq!(names, ["@velt_tls_data_3", "@velt_tls_data_7", ""], "{one}");
        }
    }

    /// A program of several threads: 8 bytes a value in the order of their names, each with its
    /// starting value.
    #[test]
    fn a_threads_block_has_every_value() {
        let get = |id, init| TlsCall::Get { id, bits: 64, init };
        let program = program(&[get(7, 5), get(3, u64::MAX), get(7, 5)]);
        let ir = super::thread_blocks(&program, true);
        assert!(
            ir.contains("<{ i64 16, [2 x i64] [i64 -1, i64 5] }>"),
            "{ir}"
        );
        assert!(ir.contains("@velt_tls_first = global [2 x i64]"), "{ir}");
    }
}
