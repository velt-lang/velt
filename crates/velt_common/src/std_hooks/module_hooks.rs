//! The rows of the hook table for the blocks of module state (std/lang/hooks/module_blocks.velt,
//! #2196 9c; rt_abi.md "Module state"): lowered for every access of module state in a native
//! program without the executor, reached by role from the executor's module lock
//! (sched_module.velt), and prebuilt, the module's state its own (`prebuilt::private`). Kept apart
//! from the rest of the table ([`super`]), which [`with_module_hooks`] gives on, with these rows
//! after it, to `with_string_hooks!`. The executor's module lock rows beyond module state (a
//! function's properties, `with` callbacks: sched_module.velt) follow them.

/// The std module table's entry of the module that keeps the blocks of module state: its lowered
/// hooks are live once a program has module state (`velt_sema` `lazy_std` `module_hooks`), not in
/// every program.
pub const BLOCKS_MODULE_ENTRY: &str = "lang_hooks_module_blocks";

/// `with_string_hooks!` over the rows given, then these.
macro_rules! with_module_hooks {
    ($($rows:tt)*) => {
        with_string_hooks! {
            $($rows)*
            // module_blocks.velt: the blocks of module state, prebuilt: a native program with
            // module state calls its module's object.
            /// Module state's lookup in a program without the executor (one thread, no lock), and
            /// under the executor's lock (sched_module.velt, by role): `(desc, slot)`, the block.
            module_state => lang_hooks_module_blocks, "moduleState", sig((usize, u64) -> usize), lowered, prebuilt;
            module_block => lang_hooks_module_blocks, "moduleBlock", sig((usize) -> usize), lowered, prebuilt;
            module_ready => lang_hooks_module_blocks, "moduleReady", sig((usize, u64) -> void), lowered, prebuilt;
            /// The end of such a program's `velt_main` with exit code `(code)`: the blocks go at a
            /// normal end with the debug counters on, as the runtime's did.
            module_exit => lang_hooks_module_blocks, "moduleExit", sig((i32) -> void), lowered, prebuilt;
            /// The blocks go (the executor's counted normal end, sched_module.velt `dropAtExit`, by
            /// role).
            module_drop => lang_hooks_module_blocks, "moduleDrop", sig(() -> void), prebuilt;
            /// How many slots of the block of `(desc)` are initialized (0: no block yet), for the
            /// snapshot of the workers' isolates (sched_isolate.velt, by role, #5224).
            module_ready_of => lang_hooks_module_blocks, "moduleReadyOf", sig((usize) -> u64), prebuilt;
            // mutex_slow.velt: how a thread waits for a held `Mutex` and its unlock wakes it, which
            // mutex.velt calls by role, and the lock from code that may run in a `read` callback,
            // which lowering calls (velt_vir `async_fn/sync.rs`).
            /// The lock of the taken word at the address: spins, then sleeps.
            mutex_lock_slow => lang_hooks_mutex_slow, "mutexLockSlow", sig((usize) -> void), prebuilt;
            /// The unlock of the word at the address, with threads asleep on it.
            mutex_unlock_slow => lang_hooks_mutex_slow, "mutexUnlockSlow", sig((usize) -> void), prebuilt;
            /// `m.with(f)`'s lock where the code may run in a `read` callback.
            mutex_lock_checked => lang_hooks_mutex_slow, "mutexLockChecked", sig((usize) -> void), lowered, prebuilt,
                constructs(Mutex);
            // rw_read.velt, rw_write.velt: an `RwLock`'s reads and writes on every target
            // (velt_vir `async_fn/sync.rs`), `(lock words, this thread's record or 0)`; a read
            // returns how it went in, for its unlock, a write the record. No runtime has one (#4079).
            /// `rw.read(f)`'s lock.
            rw_read => lang_hooks_mutex_slow, "rwRead", sig((usize, usize) -> usize), lowered, prebuilt,
                constructs(RwLock);
            /// The end of the read that returned the second argument.
            rw_read_unlock => lang_hooks_mutex_slow, "rwReadUnlock", sig((usize, usize) -> void), lowered, prebuilt,
                constructs(RwLock);
            /// `rw.write(f)`'s lock.
            rw_write => lang_hooks_mutex_slow, "rwWrite", sig((usize, usize) -> usize), lowered, prebuilt,
                constructs(RwLock);
            /// The end of the write that returned the second argument.
            rw_write_unlock => lang_hooks_mutex_slow, "rwWriteUnlock", sig((usize, usize) -> void), lowered, prebuilt,
                constructs(RwLock);
            /// `rw.read(f)`'s lock where readers can't share the value: they take turns.
            rw_read_alone => lang_hooks_mutex_slow, "rwReadAlone", sig((usize, usize) -> usize), lowered, prebuilt,
                constructs(RwLock);
            /// The end of the read that returned the second argument.
            rw_read_alone_unlock => lang_hooks_mutex_slow, "rwReadAloneUnlock", sig((usize, usize) -> void), lowered,
                prebuilt, constructs(RwLock);
            /// `rw.read(f)`'s lock in a program whose readers take turns, and its end.
            rw_read_in_turn => lang_hooks_mutex_slow, "rwReadInTurn", sig((usize, usize) -> usize), lowered, prebuilt,
                constructs(RwLock);
            rw_read_in_turn_unlock => lang_hooks_mutex_slow, "rwReadInTurnUnlock", sig((usize, usize) -> void), lowered,
                prebuilt, constructs(RwLock);
            // read_mode.velt: what code that counts or writes the objects an `RwLock`'s value
            // reaches asks and tells read mode (velt_vir `rc.rs`, `leave_levels.rs`,
            // `glue/transfer.rs`, `callers_own.rs`) on every target.
            /// 1 when this thread runs a `read` callback.
            lk_mode => lang_hooks_mutex_slow, "lkMode", sig(() -> u8), lowered, prebuilt, constructs(RwLock);
            /// The same in a program with `lkAsCaller`'s calls: 2 in code that runs for the caller.
            lk_caller_mode => lang_hooks_mutex_slow, "lkCallerMode", sig(() -> u8), lowered, prebuilt, constructs(RwLock);
            /// About to write the object whose count word is at the address.
            lk_write => lang_hooks_mutex_slow, "lkWrite", sig((usize) -> void), lowered, prebuilt, constructs(RwLock);
            /// `(count word, object, drop glue, keeps)`: the reader's own object leaves a callback.
            lk_leave => lang_hooks_mutex_slow, "lkLeave", sig((usize, usize, usize, u8) -> void), lowered, prebuilt,
                constructs(RwLock);
            /// The frame the next transfers go to, in callbacks out; returns the one it replaces.
            lk_leave_to => lang_hooks_mutex_slow, "lkLeaveTo", sig((u64) -> u64), lowered, prebuilt, constructs(RwLock);
            /// Code at this read depth runs for the caller, or at the depth given; returns the one it replaces.
            lk_as_caller => lang_hooks_mutex_slow, "lkAsCaller", sig((u64) -> u64), lowered, prebuilt, constructs(RwLock);
            /// A transfer keeping what the caller holds moves the reader's own object.
            lk_keep_made => lang_hooks_mutex_slow, "lkKeepMade", sig((usize) -> void), lowered, prebuilt,
                constructs(RwLock);
            /// `(count word, object, drop glue)`: a value leaving a callback holds the reader's own object.
            lk_share_made => lang_hooks_mutex_slow, "lkShareMade", sig((usize, usize, usize) -> void), lowered, prebuilt,
                constructs(RwLock);
            /// 1 when a store in these reads kept the object already; else 0, recorded.
            lk_kept_again => lang_hooks_mutex_slow, "lkKeptAgain", sig((usize) -> u8), lowered, prebuilt,
                constructs(RwLock);
            /// 1 when a store in these reads kept the object.
            lk_kept_before => lang_hooks_mutex_slow, "lkKeptBefore", sig((usize) -> u8), lowered, prebuilt,
                constructs(RwLock);
            /// `(object, drop glue)`: its last reference goes; freed now or when the reads end.
            free_after_reads => lang_hooks_mutex_slow, "freeAfterReads", sig((usize, usize) -> void), lowered, prebuilt,
                constructs(RwLock);
            /// A transfer goes into (1) or out of (0) the parts of an object the readers reference.
            xfer_keep_shared => lang_hooks_mutex_slow, "xferKeepShared", sig((u8) -> void), lowered, prebuilt,
                constructs(RwLock);
            // mutex_held.velt: under `velt dev` (velt_vir `LowerOptions::jit`) a `with` counts the
            // `Mutex` it holds, after its lock and before its unlock, for the executor's module
            // lock (sched_module.velt `take`, #3467); other builds lower and demand neither.
            mutex_held_locked => lang_hooks_mutex_held, "locked", sig(() -> void), lowered,
                constructs(MutexHeld);
            mutex_held_unlocked => lang_hooks_mutex_held, "unlocked", sig(() -> void), lowered,
                constructs(MutexHeld);
            // sched.velt: the executor's module lock (sched_module.velt) beyond module state.
            /// The module lock before a function's properties held as `any` are reached (workers).
            sched_module_touch => lang_hooks_sched, "schedModuleTouch", sig(() -> void), lowered, prebuilt;
            /// Module state's block for a slot nothing changes once it is initialized
            /// (`(desc, slot)`): without the lock then (workers).
            sched_module_fixed => lang_hooks_sched, "schedModuleFixed", sig((usize, u64) -> usize), lowered, prebuilt;
            /// Whether functions in module state are made to last (velt_vir `module_state/lasting.rs`):
            /// 0 with the leak counters on (workers).
            sched_module_lasting => lang_hooks_sched, "schedModuleLasting", sig(() -> u8), lowered, prebuilt;
            /// The module lock around a `with`, `read` or `write` callback that may reach them:
            /// taken before the lock (whether it was) and given back after the unlock (workers).
            sched_module_with => lang_hooks_sched, "schedModuleWith", sig(() -> u8), lowered, prebuilt;
            sched_module_with_end => lang_hooks_sched, "schedModuleWithEnd", sig((u8) -> void), lowered, prebuilt;
            // sched.velt: the same in a program that installs values on the workers (velt/task
            // `installOnWorkers`, sched_isolate.velt, #5224): a task in a worker's isolate reaches
            // that worker's copy of module state, without the module lock.
            /// `(desc, copy glue, slot)`: the block, a worker's copy in its isolate.
            sched_module_state_iso => lang_hooks_sched, "schedModuleStateIso", sig((usize, usize, u64) -> usize), lowered, prebuilt;
            sched_module_block_iso => lang_hooks_sched, "schedModuleBlockIso", sig((usize, usize) -> usize), lowered, prebuilt;
            /// The install's ask for a snapshot of module state: lowering takes a program whose
            /// code calls it as one with isolates (velt_vir `module_state.rs` `note_isolates`).
            sched_isolate_ask => lang_hooks_sched, "schedIsolateAsk", sig(() -> void), lowered, prebuilt;
        }
    };
}
