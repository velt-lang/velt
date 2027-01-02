//! The checking thread's stack: its size, how much of it the passes may use, and how deep it is.

/// Stack for the checking thread: the passes recurse over the AST/HIR (bounded by the parser's
/// nesting limit, but for a chain of operators or method calls, which nests as deep as it is long),
/// which can exceed the 1 MB main-thread stack on Windows. Reserved, not committed, until used.
/// Sized for chains of 10,000 (#7771), also in a compiler built guided by a profile, whose
/// frames are larger; more so on Windows, whose calls keep room for their arguments and where more
/// registers are the caller's to have back.
pub const SEMA_STACK_BYTES: usize = match cfg!(windows) {
    true => 512 << 20,
    false => 256 << 20,
};

/// How much of the checking thread's stack inferring return types may use: the rest is left for
/// checking the deepest body (`body::returns::ret_of`).
pub(crate) const SEMA_STACK_BUDGET: usize = SEMA_STACK_BYTES - (32 << 20);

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
