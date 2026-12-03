//! The hooks std's prebuilt objects call out to (velt_common `prebuilt::calls_out`: the writer of
//! stdout and stderr, whose buffers are the program's) in a `velt dev` host. A program that links
//! the objects defines and exports them; the hook library `velt dev` loads them from
//! (`std_cache/prebuilt_jit.rs`) can't reach the program's, which are in the JIT's memory, and
//! the loader resolves nothing there. So `velt` defines each under the hook's symbol, exported as
//! the runtime's symbols are (veltc `build.rs`), as a forward to the running program's function,
//! whose entry [`point_at`] takes after each load and swap (a swappable function's entry is its
//! trampoline, which a swap keeps).
//!
//! The objects call them as C functions under those symbols (`prebuilt_object.rs`
//! `declare_calls_out`): the hooks cross as a prebuilt hook's entry does, numbers and `&string`
//! pointers, so a forward takes and passes the same arguments.

use std::sync::atomic::{AtomicUsize, Ordering};

use velt_codegen_cl::DevSession;

/// `writeStr(stream, text)`'s entry in the running program; 0 before the first load.
static WRITE_STR: AtomicUsize = AtomicUsize::new(0);
/// `writeByte(stream, byte)`'s.
static WRITE_BYTE: AtomicUsize = AtomicUsize::new(0);
/// `flushForExit()`'s.
static FLUSH_FOR_EXIT: AtomicUsize = AtomicUsize::new(0);

/// Each hook's symbol (velt_vir `mangle` of its qualified name) and the word of its entry.
const HOOKS: [(&str, &AtomicUsize); 3] = [
    ("_V3stdP4langP5hooksP6stdoutN8writeStr", &WRITE_STR),
    ("_V3stdP4langP5hooksP6stdoutN9writeByte", &WRITE_BYTE),
    (
        "_V3stdP4langP5hooksP6stdoutN12flushForExit",
        &FLUSH_FOR_EXIT,
    ),
];

/// Take the running version's entries of the hooks (after a load or a swap of `session`). A hook
/// the version doesn't compile keeps its last entry.
pub(crate) fn point_at(session: &DevSession) {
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
}
