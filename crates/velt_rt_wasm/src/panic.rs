//! The runtime's own failures: the hook that reports internal Rust panics as `panic: <msg>` with
//! exit code 101, as a Velt panic ends (std/lang/hooks/panic.velt `panicExit`), and `fatal`, which
//! the allocator a JS host's module keeps calls (mem.rs). Same messages and codes as velt_rt,
//! routed through [`crate::platform`]. The process's end is std's (std/lang/hooks/exit.velt).

use crate::platform;

/// Exit code used for panics (same as Rust and velt_rt).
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
    platform::write(2, &panic_message(msg));
    platform::exit(PANIC_EXIT_CODE)
}

/// Internal fatal runtime error (bad ABI arguments, unsupported operation): reported like a
/// Velt panic.
#[cold]
pub fn fatal(msg: &str) -> ! {
    die(msg.as_bytes())
}

/// Report Rust panics inside the runtime as `panic: <msg>` and exit 101.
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
        die(msg.as_bytes())
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_format() {
        assert_eq!(panic_message(b"boom"), b"panic: boom\n");
    }
}
