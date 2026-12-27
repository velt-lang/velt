//! The checking thread's stack: its size, how much of it the passes may use, and how deep it is.

/// Stack for the checking thread: the passes recurse over the AST/HIR (bounded by the parser's
/// nesting limit, but for a chain of operators or method calls, which nests as deep as it is long),
/// which can exceed the 1 MB main-thread stack on Windows. Reserved, not committed, until used.
/// Sized for chains of 10,000 (#7771), also in a compiler built guided by a profile, whose
/// frames are twice as large: 22 KB for a call of a chain on Linux, more than 26 on Windows.
pub(crate) const SEMA_STACK_BYTES: usize = 512 << 20;

/// What the checking thread gets where the system refuses it [`SEMA_STACK_BYTES`] (a limit on the
/// address space).
const SMALLER_STACK_BYTES: usize = 256 << 20;

/// What inferring return types leaves of the stack, for checking the deepest body
/// (`body::returns::ret_of`).
const LEFT_FOR_A_BODY: usize = 32 << 20;

/// How much of the checking thread's stack inferring return types may use.
pub(crate) const SEMA_STACK_BUDGET: usize = SEMA_STACK_BYTES - LEFT_FOR_A_BODY;

/// The budget when the checking thread could not be spawned and the caller's stack (of unknown
/// size, at least the 1 MB of a Windows main thread) is used instead.
pub(crate) const FALLBACK_STACK_BUDGET: usize = 512 << 10;

/// The address of a local of the caller's frame: how deep the stack is here (it grows down on
/// every supported target).
#[inline(never)]
pub(crate) fn stack_address() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// `check(budget)` on a thread called `name` with sema's stack, or the smaller one, and the budget
/// that fits it ([`SEMA_STACK_BUDGET`]); on this thread with [`FALLBACK_STACK_BUDGET`] when no
/// thread can be made.
pub(crate) fn on_big_stack<T: Send>(name: &str, check: impl Fn(usize) -> T + Sync) -> T {
    on_stack_of(&[SEMA_STACK_BYTES, SMALLER_STACK_BYTES], name, check)
}

/// [`on_big_stack`], with the first of the stacks `sizes` that the system gives.
fn on_stack_of<T: Send>(sizes: &[usize], name: &str, check: impl Fn(usize) -> T + Sync) -> T {
    let check = &check;
    std::thread::scope(|s| {
        for &bytes in sizes {
            let spawned = std::thread::Builder::new()
                .name(name.into())
                .stack_size(bytes)
                .spawn_scoped(s, move || check(bytes - LEFT_FOR_A_BODY));
            if let Ok(handle) = spawned {
                return handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            }
        }
        check(FALLBACK_STACK_BUDGET)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// More than any system's address space.
    const REFUSED: usize = 1 << 60;

    /// The budget is that of the stack the thread got, not of the one it was refused.
    #[test]
    fn the_budget_fits_the_stack_the_thread_got() {
        let on = |sizes: &[usize]| {
            on_stack_of(sizes, "test", |budget| {
                (budget, std::thread::current().name() == Some("test"))
            })
        };
        assert_eq!(on(&[64 << 20, 48 << 20]), (32 << 20, true));
        assert_eq!(on(&[REFUSED, 48 << 20]), (16 << 20, true));
        assert_eq!(on(&[REFUSED, REFUSED]), (FALLBACK_STACK_BUDGET, false));
        assert_eq!(SEMA_STACK_BUDGET, SEMA_STACK_BYTES - LEFT_FOR_A_BODY);
    }
}
