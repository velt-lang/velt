//! The runtime's own fatal errors (an allocation it cannot make, an array too long): reported as a
//! Velt panic ends, `panic: <msg>` with exit code 101 (std/lang/hooks/panic.velt `panicExit`, which
//! generated code calls). A Rust panic inside the runtime is a bug: with no hook of the runtime's
//! (a program's start is std's, #2196 M3), Rust reports it and the process aborts, since a panic
//! never unwinds across the C ABI.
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
