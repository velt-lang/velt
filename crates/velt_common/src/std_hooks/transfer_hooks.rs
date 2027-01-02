//! The rows of the hook table for the copies made during one transfer of a value to another
//! thread (std/lang/hooks/transfer.velt, #3584; rt_abi_async.md "Transfers"): lowered for the
//! transfer and clone glue (velt_vir `lower/transfer_map.rs`) of a program with a construct
//! that can start a transfer (`Construct::Transfer`), which loads the module. The runtime calls
//! none of them. Kept apart from the rest of the table ([`super`]), which [`with_transfer_hooks`]
//! gives to `with_yield_hooks!` with these rows after it.

/// `with_yield_hooks!` over the rows given, then the transfer map's.
macro_rules! with_transfer_hooks {
    ($($rows:tt)*) => {
        with_yield_hooks! {
            $($rows)*
            // many_walk.velt: the walk at a lock's `with` and at `shared(x)` past its budget,
            // scoped, with a work list instead of a call per level (#2438).
            /// Hands the scoped walk's check of an object (`(entry, tagged object)`) to the root.
            many_push => lang_hooks_many_walk, "manyPush", sig((usize, usize) -> void), lowered, constructs(Transfer);
            /// The root of the scoped walk runs what was handed on.
            many_drain => lang_hooks_many_walk, "manyDrain", sig(() -> void), lowered, constructs(Transfer);
            /// The scoped walk panics: its work list goes.
            many_abort => lang_hooks_many_walk, "manyAbort", sig(() -> void), lowered, constructs(Transfer);
            // transfer.velt: the transfer map (#3584).
            /// The start of a transfer (nested ones nest).
            xfer_begin => lang_hooks_transfer, "xferBegin", sig(() -> void), lowered, constructs(Transfer),
                bench("transfer_graph");
            /// The start of a transfer keeping what a `read` callback's caller holds.
            xfer_keep_begin => lang_hooks_transfer, "xferKeepBegin", sig(() -> void), lowered, constructs(Transfer);
            /// The start of a transfer keeping what a `read` callback made.
            xfer_share_begin => lang_hooks_transfer, "xferShareBegin", sig(() -> void), lowered, constructs(Transfer);
            /// The start of a copy that uses the map and stays on this thread.
            xfer_here_begin => lang_hooks_transfer, "xferHereBegin", sig(() -> void), lowered, constructs(Transfer);
            /// The start of a deep copy the program makes of a value, which stays on this thread.
            xfer_copy_begin => lang_hooks_transfer, "xferCopyBegin", sig(() -> void), lowered, constructs(Transfer);
            /// The end of the copy `xfer_copy_begin` started.
            xfer_copy_end => lang_hooks_transfer, "xferCopyEnd", sig(() -> void), lowered, constructs(Transfer);
            /// `(env)`: the start of a transfer of one function value, whose environment that is.
            xfer_begin_fn => lang_hooks_transfer, "xferBeginFn", sig((usize) -> void), lowered, constructs(Transfer);
            /// 1 in a transfer `xfer_keep_begin` started, 2 in one `xfer_share_begin` started,
            /// else 0; generated code passes it to read mode's `lkLeave`.
            xfer_keeps => lang_hooks_transfer, "xferKeeps", sig(() -> u8), lowered, constructs(Transfer);
            /// The end of a transfer: the outermost forgets the copies and releases what it
            /// deferred.
            xfer_end => lang_hooks_transfer, "xferEnd", sig(() -> void), lowered, constructs(Transfer);
            /// `xfer_end` of a value that `xfer_spawned(3)` was said of.
            xfer_end_handed => lang_hooks_transfer, "xferEndHanded", sig(() -> void), lowered, constructs(Transfer);
            /// `(object)`: its copy in this transfer, 0 if none yet, 1 outside a transfer.
            xfer_find => lang_hooks_transfer, "xferFind", sig((usize) -> usize), lowered, constructs(Transfer),
                bench("transfer_graph");
            /// `(object, copy)`: the copy made of the object in this transfer.
            xfer_record => lang_hooks_transfer, "xferRecord", sig((usize, usize) -> void), lowered, constructs(Transfer),
                bench("transfer_graph");
            /// `(object, drop glue)`: its reference released at the end of the transfer (1), or 0
            /// outside one (the caller releases it now).
            xfer_defer => lang_hooks_transfer, "xferDefer", sig((usize, usize) -> u8), lowered, constructs(Transfer);
            /// The transfer set aside while user code runs: its depth.
            xfer_suspend => lang_hooks_transfer, "xferSuspend", sig(() -> u32), lowered, constructs(Transfer);
            /// `(on)`: what the program puts in `shared(...)` (2), what a spawned call captured (4) or
            /// what is handed to a task otherwise (3, unless something was said of it) is transferred
            /// next, or no more (0).
            xfer_spawned => lang_hooks_transfer, "xferSpawned", sig((u8) -> void), lowered, constructs(Transfer);
            /// `(env)`: the call of the function with this environment is over, whose parked transfer
            /// was set aside: that ends.
            xfer_unpark => lang_hooks_transfer, "xferUnpark", sig((usize) -> void), lowered, constructs(Transfer);
            /// `(env, descriptor)`: a closure that changes what it captured is transferred (`env`: its
            /// environment, with the low bit set where that is copied), to be reported at the end if the
            /// task that made it still holds it.
            xfer_watch => lang_hooks_transfer_watch, "xferWatch", sig((usize, usize) -> void), lowered, constructs(Transfer);
            /// `(cell, holds, trace)`: the function that spawns doesn't use the variable in this cell again,
            /// so in the transfer under way its reference isn't one that is reported; `holds`: counted
            /// objects (1) or functions (2) may be in it; or it does use it (4). `trace`: the cell's trace
            /// glue, or 0.
            xfer_done => lang_hooks_transfer_watch, "xferDone", sig((usize, usize, usize) -> void), lowered, constructs(Transfer);
            /// `(depth)`: the transfer `xfer_suspend` set aside, continued.
            xfer_resume => lang_hooks_transfer, "xferResume", sig((u32) -> void), lowered, constructs(Transfer);
        }
    };
}
