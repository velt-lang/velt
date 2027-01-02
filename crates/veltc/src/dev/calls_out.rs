//! The hooks std's prebuilt objects call out to (velt_common `prebuilt::calls_out`: the writer of
//! stdout and stderr, whose buffers are the program's, and the end of a panic) in a `velt dev`
//! host. A program that links the objects defines and exports them; the hook library `velt dev`
//! loads them from (`std_cache/prebuilt_jit.rs`) can't reach the program's, which are in the JIT's
//! memory, and the loader resolves nothing there. So `velt` defines each under the hook's symbol
//! in C (src/dev/host.c), exported as mimalloc's functions are (veltc `build.rs`), as a forward
//! to the running program's function through its slot, which [`point_at`] fills after each load
//! and swap (a swappable function's entry is its trampoline, which a swap keeps).
//!
//! The objects call them as C functions under those symbols (`prebuilt_object.rs`
//! `declare_calls_out`): the hooks cross as a prebuilt hook's entry does, numbers and `&string`
//! pointers, so a forward takes and passes the same arguments.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use std::collections::HashSet;
use velt_codegen_cl::{DevSession, JitProgram, Reload};
use velt_vir::vir;

extern "C" {
    /// host.c's slots: the running program's entry of each hook of [`HOOKS`], by index; 0 before
    /// the first load.
    static velt_dev_calls_out: [AtomicUsize; 5];
}

/// Each hook's symbol (velt_vir `mangle` of its qualified name), in the order of its slot in
/// host.c's `velt_dev_calls_out`.
const HOOKS: [&str; 5] = [
    "_V3stdP4langP5hooksP6stdoutN8writeStr",
    "_V3stdP4langP5hooksP6stdoutN9writeByte",
    "_V3stdP4langP5hooksP6stdoutN12flushForExit",
    "_V3stdP4langP5hooksP5panicN9panicExit",
    "_V3stdP4langP5hooksP6stdoutN10initOutput",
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

/// [`load`] of the functions that `called` has alone (`velt_codegen_cl::called_as`), the ones the last start
/// called: `session` has the others to make while the program runs.
pub(crate) fn load_called(
    session: &mut DevSession,
    program: &vir::Program,
    called: &HashSet<u64>,
) -> Result<JitProgram, String> {
    let is_called = |s: &str| called.contains(&velt_codegen_cl::called_as(s));
    let loaded = session.load_called(program, is_called, &mut vec![])?;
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
    // SAFETY: host.c's slots, which only this host writes, before the program's code runs.
    let slots = unsafe { &velt_dev_calls_out };
    for (symbol, slot) in HOOKS.iter().zip(slots) {
        if let Some(entry) = session.entry(symbol) {
            slot.store(entry, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::std_hooks::prebuilt;

    /// The host forwards every hook an object calls out to, under the hook's own symbol.
    #[test]
    fn the_host_forwards_every_hook_objects_call_out_to() {
        let mut std: Vec<String> = (prebuilt::calls_out())
            .map(|h| velt_vir::mangle::mangle(h.qualified()))
            .collect();
        let mut host: Vec<String> = HOOKS.iter().map(|s| s.to_string()).collect();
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
        let mut host: Vec<&str> = HOOKS.to_vec();
        exported.sort_unstable();
        host.sort_unstable();
        assert_eq!(exported, host);
    }

    // host.c's forwards, as the hook library calls them.
    extern "C" {
        #[link_name = "_V3stdP4langP5hooksP6stdoutN8writeStr"]
        fn write_str(stream: u32, text: *const u8);
        #[link_name = "_V3stdP4langP5hooksP6stdoutN9writeByte"]
        fn write_byte(stream: u32, byte: u8);
        #[link_name = "_V3stdP4langP5hooksP6stdoutN12flushForExit"]
        fn flush_for_exit();
        #[link_name = "_V3stdP4langP5hooksP5panicN9panicExit"]
        fn panic_exit(message: *const u8, flush: bool);
        #[link_name = "_V3stdP4langP5hooksP6stdoutN10initOutput"]
        fn init_output();
    }

    // What the program's hooks were called with: `writeStr`'s stream and text, the byte of the
    // first and of the swapped-in version's `writeByte`, the calls of `flushForExit`,
    // `panicExit`'s message and flag (plus one), the calls of `initOutput`.
    static STR_STREAM: AtomicUsize = AtomicUsize::new(0);
    static STR_TEXT: AtomicUsize = AtomicUsize::new(0);
    static BYTE_1: AtomicUsize = AtomicUsize::new(0);
    static BYTE_2: AtomicUsize = AtomicUsize::new(0);
    static FLUSHES: AtomicUsize = AtomicUsize::new(0);
    static PANIC_MESSAGE: AtomicUsize = AtomicUsize::new(0);
    static PANIC_FLUSH: AtomicUsize = AtomicUsize::new(0);
    static INITS: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn seen_str(stream: u32, text: *const u8) {
        STR_STREAM.store(stream as usize, Ordering::SeqCst);
        STR_TEXT.store(text as usize, Ordering::SeqCst);
    }
    extern "C" fn seen_byte_1(byte: u8) {
        BYTE_1.store(byte as usize, Ordering::SeqCst);
    }
    extern "C" fn seen_byte_2(byte: u8) {
        BYTE_2.store(byte as usize, Ordering::SeqCst);
    }
    extern "C" fn seen_flush() {
        FLUSHES.fetch_add(1, Ordering::SeqCst);
    }
    extern "C" fn seen_panic(message: *const u8, flush: bool) {
        PANIC_MESSAGE.store(message as usize, Ordering::SeqCst);
        PANIC_FLUSH.store(flush as usize + 1, Ordering::SeqCst);
    }
    extern "C" fn seen_init() {
        INITS.fetch_add(1, Ordering::SeqCst);
    }

    /// The recorders, the program's externs in [`program`]'s order.
    fn symbols() -> [(&'static str, *const u8); 6] {
        [
            ("velt_test_seen_str", seen_str as *const u8),
            ("velt_test_seen_byte_1", seen_byte_1 as *const u8),
            ("velt_test_seen_byte_2", seen_byte_2 as *const u8),
            ("velt_test_seen_flush", seen_flush as *const u8),
            ("velt_test_seen_panic", seen_panic as *const u8),
            ("velt_test_seen_init", seen_init as *const u8),
        ]
    }

    /// The hook `symbol`, of parameters `params`, handing those from the `skip`-th on (the
    /// parameters are the first locals) to the program's extern `to`.
    fn forward(symbol: &str, params: Vec<vir::Ty>, skip: u32, to: u32) -> vir::Function {
        use vir::{BasicBlock, BlockId, Callee, Const, ExternId, Linkage, Operand, Place, Ty};
        let args = (skip..params.len() as u32)
            .map(|i| Operand::Copy(Place::local(vir::Local(i))))
            .collect();
        let mut f = vir::Function::new(symbol.into(), params, Ty::Unit, Linkage::Internal);
        f.blocks = vec![
            BasicBlock {
                stmts: vec![],
                term: vir::Terminator::Call {
                    callee: Callee::Extern(ExternId(to)),
                    args,
                    dest: None,
                    next: BlockId(1),
                    unwind: None,
                },
            },
            BasicBlock {
                stmts: vec![],
                term: vir::Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            },
        ];
        f
    }

    /// A program defining every hook of [`HOOKS`], each handing its arguments to its recorder
    /// (`writeByte` to `velt_test_seen_byte_<version>`), and a `velt_main` that returns 0.
    fn program(version: u32) -> vir::Program {
        use vir::{BasicBlock, Const, Linkage, Operand, Ty};
        let mut main = vir::Function::new("velt_main".into(), vec![], Ty::I32, Linkage::Export);
        main.blocks = vec![BasicBlock {
            stmts: vec![],
            term: vir::Terminator::Return(Operand::Const(Const::int(0), Ty::I32)),
        }];
        let funcs = vec![
            forward(HOOKS[0], vec![Ty::U32, Ty::Ptr], 0, 0),
            forward(HOOKS[1], vec![Ty::U32, Ty::U8], 1, version),
            forward(HOOKS[2], vec![], 0, 3),
            forward(HOOKS[3], vec![Ty::Ptr, Ty::Bool], 0, 4),
            forward(HOOKS[4], vec![], 0, 5),
            main,
        ];
        let ext = |symbol: &str, params: Vec<Ty>| vir::ExternFn {
            symbol: symbol.into(),
            params,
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
            externs: vec![
                ext("velt_test_seen_str", vec![Ty::U32, Ty::Ptr]),
                ext("velt_test_seen_byte_1", vec![Ty::U8]),
                ext("velt_test_seen_byte_2", vec![Ty::U8]),
                ext("velt_test_seen_flush", vec![]),
                ext("velt_test_seen_panic", vec![Ty::Ptr, Ty::Bool]),
                ext("velt_test_seen_init", vec![]),
            ],
            funcs,
            ..Default::default()
        }
    }

    /// Each of host.c's forwards calls the loaded program's hook of its own symbol with the
    /// arguments it was given (the host's load points it there), and after a swap the
    /// swapped-in version's.
    #[test]
    fn each_forward_calls_the_loaded_version_and_then_the_swapped_one() {
        let mut session = DevSession::new(&symbols());
        load(&mut session, &program(1), &mut vec![]).expect("load");
        let text = 0x5170usize as *const u8;
        let message = 0x3a90usize as *const u8;
        // SAFETY: the forwards call the loaded program's hooks, which only record their
        // arguments (the pointers are not read).
        unsafe {
            write_str(2, text);
            write_byte(1, b'a');
            flush_for_exit();
            panic_exit(message, true);
            init_output();
        }
        assert_eq!(STR_STREAM.load(Ordering::SeqCst), 2);
        assert_eq!(STR_TEXT.load(Ordering::SeqCst), text as usize);
        assert_eq!(BYTE_1.load(Ordering::SeqCst), b'a' as usize);
        assert_eq!(FLUSHES.load(Ordering::SeqCst), 1);
        assert_eq!(PANIC_MESSAGE.load(Ordering::SeqCst), message as usize);
        assert_eq!(PANIC_FLUSH.load(Ordering::SeqCst), 2);
        assert_eq!(INITS.load(Ordering::SeqCst), 1);
        let outcome = session.reload(&program(2));
        assert!(matches!(outcome, Ok(Reload::Swapped { .. })), "{outcome:?}");
        reloaded(&session, &outcome);
        // SAFETY: as above.
        unsafe { write_byte(1, b'b') };
        assert_eq!(BYTE_2.load(Ordering::SeqCst), b'b' as usize);
        assert_eq!(BYTE_1.load(Ordering::SeqCst), b'a' as usize);
    }
}
