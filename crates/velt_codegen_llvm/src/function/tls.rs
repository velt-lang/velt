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
use crate::CodegenResult;

/// The definitions (`define`) or declarations of the program's thread-local globals, in the
/// order of their names: the order of the program's externs moves when an edit adds code
/// anywhere (a new subclass of `Error`), and a unit's text must not move with it (#2943).
pub(crate) fn tls_globals(program: &vir::Program, define: bool) -> String {
    let mut out = String::new();
    let mut by_symbol = std::collections::BTreeMap::new();
    for e in &program.externs {
        if let Some(call) = TlsCall::of_symbol(&e.symbol) {
            by_symbol.entry(call.data_symbol()).or_insert(call);
        }
    }
    for (sym, call) in by_symbol {
        let (bits, align) = (call.bits(), call.bits() / 8);
        let _ = if define {
            writeln!(
                out,
                "@{sym} = hidden thread_local(initialexec) global i{bits} {}, align {align}",
                signed(call.init(), bits)
            )
        } else {
            writeln!(
                out,
                "@{sym} = external hidden thread_local(initialexec) global i{bits}, align {align}"
            )
        };
    }
    if !out.is_empty() {
        out.push('\n');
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
        self.intrinsics
            .need("declare ptr @llvm.threadlocal.address.p0(ptr)".into());
        let at = self.inst(format_args!(
            "call ptr @llvm.threadlocal.address.p0(ptr @{})",
            call.data_symbol()
        ));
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
            let one = super::tls_globals(&program(&[a, b, c]), define);
            let other = super::tls_globals(&program(&[c, a, b]), define);
            assert_eq!(one, other);
            let names: Vec<&str> = one.lines().filter_map(|l| l.split(' ').next()).collect();
            assert_eq!(names, ["@velt_tls_data_3", "@velt_tls_data_7", ""], "{one}");
        }
    }
}
