//! Process exit (`velt_rt_exit`) and the runtime's own failures: the hook that turns internal Rust
//! panics into `panic: <msg>` with exit code 101, as a Velt panic ends (std/lang/hooks/panic.velt
//! `panicExit`, which generated code calls). Internal Rust panics never unwind across the C ABI:
//! the hook installed by [`install_hook`] exits the process before unwinding starts.
//!
//! Where an error was thrown and the one report of an uncaught error are std's
//! (std/lang/hooks/uncaught.velt).

/// Exit code used for panics (same as Rust).
pub const PANIC_EXIT_CODE: i32 = 101;

/// Bytes printed to stderr for a panic with message `msg`.
pub fn panic_message(msg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(msg.len() + 8);
    out.extend_from_slice(b"panic: ");
    out.extend_from_slice(msg);
    out.push(b'\n');
    out
}

fn die(msg: &[u8]) -> ! {
    use std::io::Write;
    let _ = std::io::stderr().lock().write_all(&panic_message(msg));
    std::process::exit(PANIC_EXIT_CODE)
}

/// Internal fatal runtime error (bad ABI arguments etc.): reported like a Velt panic.
#[cold]
pub fn fatal(msg: &str) -> ! {
    die(msg.as_bytes())
}

/// Make Rust panics inside the runtime (bugs, or M3 tasks) report `panic: <msg>` and exit 101
/// instead of unwinding into generated code.
pub fn install_hook() {
    std::panic::set_hook(Box::new(|info| {
        let payload = info.payload();
        let msg = if let Some(s) = payload.downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = payload.downcast_ref::<String>() {
            s.clone()
        } else {
            "Box<dyn Any>".to_string()
        };
        let msg = match info.location() {
            Some(l) => format!("{msg} (runtime: {}:{})", l.file(), l.line()),
            None => msg,
        };
        die(msg.as_bytes())
    }));
}

/// Ends the process with `code`. Compiled code flushed stdout first (std's `flushForExit`, which
/// also reports `VELT_STDOUT_STATS`), as a panic's end does (std/lang/hooks/panic.velt), and in a
/// linked program ran std's checking allocator's report and check (its `heapExit`); the JIT's
/// counters are the runtime's.
#[no_mangle]
pub extern "C" fn velt_rt_exit(code: i32) -> ! {
    #[cfg(velt_rt_host)]
    crate::str::stats::report();
    std::process::exit(code)
}

#[cfg(test)]
mod tests {
    #[test]
    fn message_format() {
        assert_eq!(
            super::panic_message(b"division by zero"),
            b"panic: division by zero\n"
        );
    }
}
