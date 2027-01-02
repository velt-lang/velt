//! What a slot (`trampoline`) points at before its function's code is called for the first time:
//!
//! - [`first_call`], where the code is there: it notes the call, points the slot at the code and goes on there.
//!   So a start knows which functions it called ([`super::DevSession::called`]), and every call after the first
//!   costs what it always did.
//! - [`no_code_yet`], where it isn't (`late`): the caller's thread waits until it is.
//!
//! Both are jumped to in the middle of a call, with the slot's address in the register its trampoline leaves it
//! in (x86_64 `r11`, aarch64 `x17`). They keep every register an argument may be in, and the stack as they found it.
//!
//! **What orders a call's two reads.** [`Words::starts_with`] writes the code and then, with a release store, the
//! entry. A call reads the entry (its trampoline, a plain load) and then the code (`first_call`), and must find the
//! code the first store wrote. x86_64 keeps loads in order. aarch64 doesn't: the second address doesn't come from the
//! first load, and the branch between them orders no load. So `first_call` begins with `dmb ishld`, which puts every load
//! before it before every one after it: with the release store that makes the pair whole. The barrier is here
//! and not in the trampoline, so only a first call pays. `no_code_yet` needs none: `late::wait` reads the code
//! with an acquire load until it isn't 0, and a later load of the same word on the same thread finds that or newer.

use std::arch::naked_asm;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A slot: where the trampoline jumps, the function's newest code (0: none yet), and whether it was called.
#[repr(C)]
pub(crate) struct Words {
    pub entry: AtomicUsize,
    pub code: AtomicUsize,
    pub called: AtomicUsize,
}

impl Words {
    /// A slot whose function has no code yet.
    pub fn new() -> Words {
        Words {
            entry: AtomicUsize::new(no_code_yet as *const () as usize),
            code: AtomicUsize::new(0),
            called: AtomicUsize::new(0),
        }
    }

    /// Calls that start from now on run `code`.
    pub fn set(&self, code: usize) {
        // ([`first_call`] replaces only itself, so it can't put older code back over this.)
        self.code.store(code, Ordering::Release);
        self.entry.store(code, Ordering::Release);
    }

    /// [`Self::set`] of the code the process starts with, whose first call is noted.
    pub fn starts_with(&self, code: usize) {
        self.code.store(code, Ordering::Release);
        self.entry
            .store(first_call as *const () as usize, Ordering::Release);
    }
}

impl Words {
    /// The next call is noted, as that of a function which wasn't called yet. Is there code to go on to?
    pub fn watch(&self) -> bool {
        let code = self.code.load(Ordering::Acquire);
        if code != 0 {
            self.called.store(0, Ordering::Relaxed);
            self.starts_with(code);
        }
        code != 0
    }

    pub fn was_called(&self) -> bool {
        self.called.load(Ordering::Relaxed) != 0
    }
}

/// The code of a function without a body, which no piece will ever have: a call of one is a fault of the
/// compiler's, and ends the process instead of waiting for ever.
pub(super) extern "C" fn no_body() {
    panic!("ICE: a function without a body was called");
}

/// Waits until the function of `slot` has code.
extern "C" fn wait(slot: *const Words) {
    // SAFETY: a trampoline's slot, which is never freed.
    super::late::wait(unsafe { &*slot });
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn first_call() {
    naked_asm!(
        "push rax",
        "lea rax, [rip + {this}]",
        "mov qword ptr [r11 + 16], 1",
        "mov r10, qword ptr [r11 + 8]",
        "lock cmpxchg qword ptr [r11], r10",
        "pop rax",
        "jmp r10",
        this = sym first_call,
    )
}

#[cfg(all(target_arch = "x86_64", not(windows)))]
#[unsafe(naked)]
unsafe extern "C" fn no_code_yet() {
    naked_asm!(
        "push rbp",
        "mov rbp, rsp",
        "push rdi",
        "push rsi",
        "push rdx",
        "push rcx",
        "push r8",
        "push r9",
        "push rax",
        "push r11",
        "sub rsp, 128",
        "movups [rsp], xmm0",
        "movups [rsp + 16], xmm1",
        "movups [rsp + 32], xmm2",
        "movups [rsp + 48], xmm3",
        "movups [rsp + 64], xmm4",
        "movups [rsp + 80], xmm5",
        "movups [rsp + 96], xmm6",
        "movups [rsp + 112], xmm7",
        "mov rdi, r11",
        "call {wait}",
        "movups xmm0, [rsp]",
        "movups xmm1, [rsp + 16]",
        "movups xmm2, [rsp + 32]",
        "movups xmm3, [rsp + 48]",
        "movups xmm4, [rsp + 64]",
        "movups xmm5, [rsp + 80]",
        "movups xmm6, [rsp + 96]",
        "movups xmm7, [rsp + 112]",
        "add rsp, 128",
        "pop r11",
        "pop rax",
        "pop r9",
        "pop r8",
        "pop rcx",
        "pop rdx",
        "pop rsi",
        "pop rdi",
        "pop rbp",
        "jmp qword ptr [r11 + 8]",
        wait = sym wait,
    )
}

#[cfg(all(target_arch = "x86_64", windows))]
#[unsafe(naked)]
unsafe extern "C" fn no_code_yet() {
    naked_asm!(
        "push rbp",
        "mov rbp, rsp",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "push rax",
        "push r11",
        // The registers, and the 32 bytes a callee may write.
        "sub rsp, 96",
        "movups [rsp + 32], xmm0",
        "movups [rsp + 48], xmm1",
        "movups [rsp + 64], xmm2",
        "movups [rsp + 80], xmm3",
        "mov rcx, r11",
        "call {wait}",
        "movups xmm0, [rsp + 32]",
        "movups xmm1, [rsp + 48]",
        "movups xmm2, [rsp + 64]",
        "movups xmm3, [rsp + 80]",
        "add rsp, 96",
        "pop r11",
        "pop rax",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "pop rbp",
        "jmp qword ptr [r11 + 8]",
        wait = sym wait,
    )
}

#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C" fn first_call() {
    naked_asm!(
        "2:",
        "adr x9, 2b",
        "dmb ishld",
        "mov x10, #1",
        "str x10, [x17, #16]",
        "ldr x16, [x17, #8]",
        "3:",
        "ldaxr x10, [x17]",
        "cmp x10, x9",
        "b.ne 4f",
        "stlxr w10, x16, [x17]",
        "cbnz w10, 3b",
        "br x16",
        "4:",
        "clrex",
        "br x16",
    )
}

#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C" fn no_code_yet() {
    naked_asm!(
        "stp x29, x30, [sp, #-16]!",
        "mov x29, sp",
        "stp x0, x1, [sp, #-16]!",
        "stp x2, x3, [sp, #-16]!",
        "stp x4, x5, [sp, #-16]!",
        "stp x6, x7, [sp, #-16]!",
        "stp x8, x17, [sp, #-16]!",
        "stp q0, q1, [sp, #-32]!",
        "stp q2, q3, [sp, #-32]!",
        "stp q4, q5, [sp, #-32]!",
        "stp q6, q7, [sp, #-32]!",
        "mov x0, x17",
        "bl {wait}",
        "ldp q6, q7, [sp], #32",
        "ldp q4, q5, [sp], #32",
        "ldp q2, q3, [sp], #32",
        "ldp q0, q1, [sp], #32",
        "ldp x8, x17, [sp], #16",
        "ldp x6, x7, [sp], #16",
        "ldp x4, x5, [sp], #16",
        "ldp x2, x3, [sp], #16",
        "ldp x0, x1, [sp], #16",
        "ldp x29, x30, [sp], #16",
        "ldr x16, [x17, #8]",
        "br x16",
        wait = sym wait,
    )
}
