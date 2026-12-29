//! How a borrow-ABI entry point adapts its first argument, and when a function runs in read
//! mode.

use velt_sema::hir::TyId;

/// How a borrow-ABI entry point adapts its first `Ptr` argument (see glue/thunk.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ThunkKind {
    /// First param is a closure env pointer that the target (a named function) ignores. With
    /// an error type: the function value's type allows more errors than the target throws,
    /// so the thunk returns `Result<ret, E>` and converts the target's result (or errors).
    Env(Option<TyId>),
    /// First param is the env of a closure whose code takes it and throws nothing, where the
    /// closure's type throws this: an async closure's errors are its promise's, also in a type
    /// whose other functions throw. The result is returned as that type's.
    Closure(TyId),
    /// First param is the receiver's data pointer (Dyn data / class object) → target's `this`.
    SelfData,
    /// [`SelfData`](Self::SelfData) of a generator or async method, whose call throws nothing (its
    /// errors come out of `next()` or the promise), in a slot whose other methods throw this.
    SelfThrows(TyId),
    /// First param is the data pointer of an interface value holding a closure (a generic
    /// closure as a generic function value, glue/generic_slots.rs): the closure's code runs
    /// with the closure's env. `Some`: as [`SelfThrows`](Self::SelfThrows) for a method.
    BoxedClosure(Option<TyId>),
    /// The code of a method read as a value through `any` (a typed proxy's `get` trap answers
    /// a method call with it, proxy_method.rs): the method's parameters after a closure env;
    /// called on its own (without the proxy as `this`) it throws a `TypeError`.
    Unbound,
}

/// When a function runs in std's read mode (read_mode.velt) (boxing/locks.rs), which decides how it counts
/// and writes lock-set objects (rc.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub(crate) enum LkMode {
    /// Never: inline counts.
    #[default]
    Plain,
    /// Always (code only a `read` callback calls directly): read mode's inline rules.
    Read,
    /// Either: asks the thread once (`lkMode`).
    Checked,
    /// Plain's counts, in code that changes the caller's containers inside a `read` callback
    /// (`Work::Deferred`): an object of the lock set whose last reference goes is freed once the
    /// thread's reads end (`freeAfterReads`), since a reader may still point
    /// at it without counting it (read mode cannot tell it from the store's).
    Deferred,
}
