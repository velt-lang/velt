//! A WebAssembly program of several threads (`Target::threads`) while its memory grows. An engine
//! keeps each thread's own note of the memory's size, and a thread may hear late, or never, that
//! another one grew it: V8 then stops it at an atomic operation, a copy, a wait or a wake in the new
//! part, with "memory access out of bounds" (docs/internals/design/wasm-threads.md "Growth").
//!
//! So every growth writes the size to one word before the thread can hand out an address in the new
//! part, and after an atomic operation that can bring an address from another thread, this one
//! compares the word with what it knows of the size itself, and asks the engine if that is less.

use velt_vir::atomic::{AtomicCall, Order, Rmw};

use super::Emitter;

/// The memory's size in pages as the last growth left it.
pub(super) const PAGES: &str = "velt_memory_pages";

/// `memory.grow` that tells the other threads ([`PAGES`]).
const GROW: &str = "define internal i32 @\"velt.memory.grow\"(i32 %pages) noinline nounwind {
  %at = call i32 @llvm.wasm.memory.grow.i32(i32 0, i32 %pages)
  %has = icmp sge i32 %at, 0
  %end = add i32 %at, %pages
  %size = select i1 %has, i32 %end, i32 0
  %before = atomicrmw umax ptr @velt_memory_pages, i32 %size seq_cst, align 4
  ret i32 %at
}
";

/// Has this thread heard of every growth another one can have told it an address of?
const LOOK: &str = "define internal void @\"velt.memory.look\"() alwaysinline nounwind {
  %all = load atomic i32, ptr @velt_memory_pages monotonic, align 4
  %own = call i32 @llvm.wasm.memory.size.i32(i32 0)
  %behind = icmp ult i32 %own, %all
  br i1 %behind, label %ask, label %done, !prof !{!\"branch_weights\", i32 1, i32 2000}
ask:
  call void @\"velt.memory.ask\"()
  br label %done
done:
  ret void
}
";

/// A growth by nothing, which makes the engine tell this thread the size. It is there at once in
/// every engine tried; one that takes longer is asked again each millisecond, for ten seconds and
/// more, and then the program ends with a sentence (`velt_threads.mjs` `behind`): it never goes on
/// without the size.
const ASK: &str = "define internal void @\"velt.memory.ask\"() noinline cold nounwind {
start:
  %word = alloca i32, align 4
  store i32 0, ptr %word, align 4
  br label %again
again:
  %tries = phi i32 [ 0, %start ], [ %tried, %sleep ]
  %at = call i32 @llvm.wasm.memory.grow.i32(i32 0, i32 0)
  %own = call i32 @llvm.wasm.memory.size.i32(i32 0)
  %all = load atomic i32, ptr @velt_memory_pages monotonic, align 4
  %behind = icmp ult i32 %own, %all
  br i1 %behind, label %late, label %done
late:
  %tried = add i32 %tries, 1
  %lost = icmp ugt i32 %tried, 10000
  br i1 %lost, label %end, label %sleep
sleep:
  %woken = call i32 @llvm.wasm.memory.atomic.wait32(ptr %word, i32 0, i64 1000000)
  br label %again
end:
  call void @\"velt.memory.behind\"()
  unreachable
done:
  ret void
}
";

const DECLARED: &[&str] = &[
    "declare i32 @llvm.wasm.memory.size.i32(i32)",
    "declare i32 @llvm.wasm.memory.grow.i32(i32, i32)",
    "declare i32 @llvm.wasm.memory.atomic.wait32(ptr, i32, i64)",
    "declare void @\"velt.memory.behind\"() \"wasm-import-module\"=\"env\" \"wasm-import-name\"=\"behind\"",
];

/// Can `call` bring an address from another thread, or order what follows after another thread's
/// writes? Not a store, an addition to a counter whose order is of no matter, or what only gives
/// a lock or a count away: the fence before a value's last owner takes it apart is one of the others.
fn receives(call: AtomicCall) -> bool {
    let acquires = |order| matches!(order, Order::Acquire | Order::AcqRel | Order::SeqCst);
    match call {
        AtomicCall::Load { .. } | AtomicCall::Cas { .. } => true,
        AtomicCall::Rmw { op: Rmw::Xchg, .. } => true,
        AtomicCall::Rmw { order, .. } | AtomicCall::Fence(order) => acquires(order),
        AtomicCall::Store { .. } | AtomicCall::SpinHint => false,
    }
}

impl Emitter<'_> {
    /// After the atomic operation `call`: this thread's look at the memory's size, in a program of
    /// several threads.
    pub(super) fn look_after(&mut self, call: AtomicCall) {
        if !self.threads || !receives(call) {
            return;
        }
        for text in DECLARED.iter().chain(&[LOOK, ASK]) {
            self.intrinsics.need(text.to_string());
        }
        self.line("call void @\"velt.memory.look\"()");
    }

    /// `memory.grow` by `pages` in a program of several threads.
    pub(super) fn grown_for_all(&mut self, pages: &str) -> String {
        self.intrinsics.need(DECLARED[1].into());
        self.intrinsics.need(GROW.into());
        self.inst(format_args!("call i32 @\"velt.memory.grow\"(i32 {pages})"))
    }
}
