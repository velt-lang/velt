//! The hooks std's prebuilt objects call out to (velt_common `prebuilt::calls_out`: the writer of
//! stdout and stderr, whose buffers are the program's, and the end of a panic) in a `velt dev`
//! host. A program that links
//! the objects defines and exports them; the hook library `velt dev` loads them from
//! (`std_cache/prebuilt_jit.rs`) can't reach the program's, which are in the JIT's memory, and
//! the loader resolves nothing there. So `velt` defines each under the hook's symbol, exported as
//! mimalloc's functions are (veltc `build.rs`), as a forward to the running program's function,
//! whose entry [`point_at`] takes after each load and swap (a swappable function's entry is its
//! trampoline, which a swap keeps).
//!
//! The objects call them as C functions under those symbols (`prebuilt_object.rs`
//! `declare_calls_out`): the hooks cross as a prebuilt hook's entry does, numbers and `&string`
//! pointers, so a forward takes and passes the same arguments.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use velt_codegen_cl::{DevSession, JitProgram, Reload};
use velt_vir::vir;

/// `writeStr(stream, text)`'s entry in the running program; 0 before the first load.
static WRITE_STR: AtomicUsize = AtomicUsize::new(0);
/// `writeByte(stream, byte)`'s.
static WRITE_BYTE: AtomicUsize = AtomicUsize::new(0);
/// `flushForExit()`'s.
static FLUSH_FOR_EXIT: AtomicUsize = AtomicUsize::new(0);
/// `initOutput()`'s.
static INIT_OUTPUT: AtomicUsize = AtomicUsize::new(0);
/// `panicExit(message, flush)`'s.
static PANIC_EXIT: AtomicUsize = AtomicUsize::new(0);

/// Each hook's symbol (velt_vir `mangle` of its qualified name) and the word of its entry.
const HOOKS: [(&str, &AtomicUsize); 5] = [
    ("_V3stdP4langP5hooksP6stdoutN8writeStr", &WRITE_STR),
    ("_V3stdP4langP5hooksP6stdoutN9writeByte", &WRITE_BYTE),
    (
        "_V3stdP4langP5hooksP6stdoutN12flushForExit",
        &FLUSH_FOR_EXIT,
    ),
    ("_V3stdP4langP5hooksP5panicN9panicExit", &PANIC_EXIT),
    ("_V3stdP4langP5hooksP6stdoutN10initOutput", &INIT_OUTPUT),
];

/// `session.load_timed(program, timings)` (the host's load), then the forwards point at the
/// loaded version's hooks, before its `velt_main` runs.
pub(crate) fn load(
    session: &mut DevSession,
    program: &vir::Program,
    timings: &mut Vec<(&'static str, Duration)>,
) -> Result<JitProgram, String> {
    let loaded = session.load_timed(program, timings)?;
    point_at(session);
    Ok(loaded)
}

/// After a reload of `session` that ended in `outcome`: a swapped-in version's hooks. A hook is
/// swappable, so its entry is its trampoline, which a swap keeps, and this changes no word today;
/// it keeps the forwards right should a hook's entry ever move.
pub(crate) fn reloaded(session: &DevSession, outcome: &Result<Reload, String>) {
    if let Ok(Reload::Swapped { .. }) = outcome {
        point_at(session);
    }
}

/// Take the running version's entries of the hooks (after a load or a swap of `session`). A hook
/// the version doesn't compile keeps its last entry.
fn point_at(session: &DevSession) {
    for (symbol, word) in HOOKS {
        if let Some(entry) = session.entry(symbol) {
            word.store(entry, Ordering::Release);
        }
    }
}

/// The entry in `word`; a call before any program is loaded is an internal error.
fn entry(word: &AtomicUsize, symbol: &str) -> usize {
    match word.load(Ordering::Acquire) {
        0 => {
            eprintln!("velt: ICE: std's hook library called `{symbol}` before a program loaded");
            std::process::abort()
        }
        entry => entry,
    }
}

#[export_name = "_V3stdP4langP5hooksP6stdoutN8writeStr"]
extern "C" fn write_str(stream: u32, text: *const u8) {
    let entry = entry(&WRITE_STR, HOOKS[0].0);
    // SAFETY: the program's `writeStr`, compiled with the C convention as `(u32, &string)`
    // (the hook's signature, which `declare_calls_out` checked).
    let f: extern "C" fn(u32, *const u8) = unsafe { std::mem::transmute(entry) };
    f(stream, text)
}

#[export_name = "_V3stdP4langP5hooksP6stdoutN9writeByte"]
extern "C" fn write_byte(stream: u32, byte: u8) {
    let entry = entry(&WRITE_BYTE, HOOKS[1].0);
    // SAFETY: the program's `writeByte`, `(u32, u8)`, as above.
    let f: extern "C" fn(u32, u8) = unsafe { std::mem::transmute(entry) };
    f(stream, byte)
}

#[export_name = "_V3stdP4langP5hooksP6stdoutN12flushForExit"]
extern "C" fn flush_for_exit() {
    let entry = entry(&FLUSH_FOR_EXIT, HOOKS[2].0);
    // SAFETY: the program's `flushForExit`, `()`, as above.
    let f: extern "C" fn() = unsafe { std::mem::transmute(entry) };
    f()
}

#[export_name = "_V3stdP4langP5hooksP6stdoutN10initOutput"]
extern "C" fn init_output() {
    let entry = entry(&INIT_OUTPUT, HOOKS[4].0);
    // SAFETY: the program's `initOutput`, `()`, as above.
    let f: extern "C" fn() = unsafe { std::mem::transmute(entry) };
    f()
}

#[export_name = "_V3stdP4langP5hooksP5panicN9panicExit"]
extern "C" fn panic_exit(message: *const u8, flush: bool) -> ! {
    let entry = entry(&PANIC_EXIT, HOOKS[3].0);
    // SAFETY: the program's `panicExit`, `(&string, bool) -> never`, as above; it ends the
    // process.
    let f: extern "C" fn(*const u8, bool) -> ! = unsafe { std::mem::transmute(entry) };
    f(message, flush)
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::std_hooks::prebuilt;

    /// The host forwards every hook an object calls out to, under the hook's own symbol.
    #[test]
    fn the_host_forwards_every_hook_objects_call_out_to() {
        let mut std: Vec<String> = (prebuilt::calls_out())
            .map(|h| velt_vir::mangle::mangle(&h.qualified()))
            .collect();
        let mut host: Vec<String> = HOOKS.iter().map(|(s, _)| s.to_string()).collect();
        std.sort_unstable();
        host.sort_unstable();
        assert_eq!(host, std);
    }

    /// Windows exports the forwards by name (`host_exports.rs`): those of [`HOOKS`] after
    /// mimalloc's functions (`process_statics.rs` checks those), and nothing else.
    #[test]
    fn windows_exports_every_forward_by_name() {
        let mut exported: Vec<&str> = (super::super::host_exports::HOST_FUNCTIONS.iter())
            .copied()
            .filter(|f| !f.starts_with("mi_"))
            .collect();
        let mut host: Vec<&str> = HOOKS.iter().map(|(s, _)| *s).collect();
        exported.sort_unstable();
        host.sort_unstable();
        assert_eq!(exported, host);
    }

    /// The byte the first version's `writeByte` was called with (`velt_test_seen_1`).
    static SEEN_1: AtomicUsize = AtomicUsize::new(0);
    /// The byte the swapped-in version's was called with (`velt_test_seen_2`).
    static SEEN_2: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn seen_1(byte: u8) {
        SEEN_1.store(byte as usize, Ordering::SeqCst);
    }

    extern "C" fn seen_2(byte: u8) {
        SEEN_2.store(byte as usize, Ordering::SeqCst);
    }

    /// A program whose `writeByte` hands its byte to `velt_test_seen_<version>`, and a
    /// `velt_main` that returns 0.
    fn program(version: u32) -> vir::Program {
        use vir::{BasicBlock, BlockId, Callee, Const, ExternId, Linkage, Operand, Place, Ty};
        let block = |term| BasicBlock {
            stmts: vec![],
            term,
        };
        let mut write = vir::Function::new(
            HOOKS[1].0.into(),
            vec![Ty::U32, Ty::U8],
            Ty::Unit,
            Linkage::Internal,
        );
        let byte = Operand::Copy(Place::local(vir::Local(1)));
        write.blocks = vec![
            block(vir::Terminator::Call {
                callee: Callee::Extern(ExternId(version - 1)),
                args: vec![byte],
                dest: None,
                next: BlockId(1),
                unwind: None,
            }),
            block(vir::Terminator::Return(Operand::Const(
                Const::Unit,
                Ty::Unit,
            ))),
        ];
        let mut main = vir::Function::new("velt_main".into(), vec![], Ty::I32, Linkage::Export);
        main.blocks = vec![block(vir::Terminator::Return(Operand::Const(
            Const::Int(0),
            Ty::I32,
        )))];
        let seen = |symbol: &str| vir::ExternFn {
            symbol: symbol.into(),
            params: vec![Ty::U8],
            ret: Ty::Unit,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        };
        vir::Program {
            aggs: vec![vir::AggLayout {
                name: "string".into(),
                size: 24,
                align: 8,
                fields: vec![(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16)],
            }],
            externs: vec![seen("velt_test_seen_1"), seen("velt_test_seen_2")],
            funcs: vec![write, main],
            ..Default::default()
        }
    }

    /// The forward of `writeByte` calls the loaded program's `writeByte` (the host's load points
    /// it there), and after a swap the swapped-in one.
    #[test]
    fn a_forward_calls_the_loaded_version_and_then_the_swapped_one() {
        let symbols = [
            ("velt_test_seen_1", seen_1 as *const u8),
            ("velt_test_seen_2", seen_2 as *const u8),
        ];
        let mut session = DevSession::new(&symbols);
        load(&mut session, &program(1), &mut vec![]).expect("load");
        write_byte(1, b'a');
        assert_eq!(SEEN_1.load(Ordering::SeqCst), b'a' as usize);
        let outcome = session.reload(&program(2));
        assert!(matches!(outcome, Ok(Reload::Swapped { .. })), "{outcome:?}");
        reloaded(&session, &outcome);
        write_byte(1, b'b');
        assert_eq!(SEEN_2.load(Ordering::SeqCst), b'b' as usize);
        assert_eq!(SEEN_1.load(Ordering::SeqCst), b'a' as usize);
    }
}
