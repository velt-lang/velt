//! The end of a `velt dev` program at an exit call. std ends the process through the C library
//! (std/lang/hooks/exit_c.velt `exit`, exit_win32.velt `ExitProcess`), which a linked program's
//! checking allocator reports before (`heapExit`). The JIT keeps the runtime's allocator, whose
//! counters the host reports (`velt_rt_host::entry::run_main` at `velt_main`'s return): so the
//! JIT's symbol table resolves that C function to [`exit_after_report`], which prints the
//! counters (`VELT_RC_STATS=1`) and then ends the process as the C function would.

/// The C function std's `#exit` calls on this OS.
#[cfg(not(windows))]
const EXIT: &str = "exit";
#[cfg(windows)]
const EXIT: &str = "ExitProcess";

/// The counters' report, then the end of the process with `code` (`ExitProcess`'s `u32` on
/// Windows has the same bits).
extern "C" fn exit_after_report(code: i32) {
    velt_rt_host::str::stats::report();
    std::process::exit(code)
}

/// The JIT session's entry for the exit function.
pub(crate) fn symbols() -> [(&'static str, *const u8); 1] {
    [(EXIT, exit_after_report as *const u8)]
}
