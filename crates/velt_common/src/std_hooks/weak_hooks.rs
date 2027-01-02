//! The weak core's rows of the hook table (std/lang/hooks/weak*.velt, #3145; docs/internals/
//! design/weak-refs.md, rt_abi.md "Weak references"): the core under `WeakMap`, `WeakSet` and
//! `WeakRef` and the cold path of a weakly held object's release, all lowered for `Construct::Weak`
//! and prebuilt; and the table of function properties (fn_props.velt, #2196), another process-wide
//! table in std, lowered for `Construct::FnProps`; and the table of live views (views.velt), lowered
//! for `Construct::View`. Kept apart from the rest of the table
//! ([`super`]), which [`with_weak_hooks`] gives to `with_cell_hooks!` with these rows after it.

/// `with_cell_hooks!` over the rows given, then the weak core's.
macro_rules! with_weak_hooks {
    ($($rows:tt)*) => {
        with_cell_hooks! {
            $($rows)*
            // weak.velt: the weak core (#3145; design/weak-refs.md, rt_abi.md "Weak references").
            /// A weakly held object's cold release: `(obj)`, true when that was the last reference
            /// (the caller drops and frees it).
            weak_release => lang_hooks_weak, "weakRelease", sig((usize) -> bool), lowered, constructs(Weak),
                prebuilt;
            /// An object of a class the cycle collector tracks is about to be freed: the weak
            /// references to `(obj)` are cleared, and its mark.
            weak_gone => lang_hooks_weak, "weakGone", sig((usize) -> void), lowered, constructs(Weak),
                prebuilt;
            /// A new weak map: `(key trace, value retain, value release, value trace)`, its handle.
            weak_map_new => lang_hooks_weak, "weakMapNew", sig((usize, usize, usize, usize) -> u32),
                lowered, constructs(Weak), prebuilt;
            /// `map.set(key, value)`: `(map, key, value word)`, the value's reference taken over.
            weak_map_set => lang_hooks_weak, "weakMapSet", sig((u32, usize, u64) -> void), lowered, constructs(Weak),
                prebuilt;
            /// `weak_map_set` with the key's own trace glue (a `WeakMap<object, V>`).
            weak_map_set_traced => lang_hooks_weak, "weakMapSetTraced", sig((u32, usize, u64, usize) -> void),
                lowered, constructs(Weak), prebuilt;
            /// `map.get(key)`: the value word, retained, or 0.
            weak_map_get => lang_hooks_weak, "weakMapGet", sig((u32, usize) -> u64), lowered, constructs(Weak),
                prebuilt;
            /// `map.has(key)`.
            weak_map_has => lang_hooks_weak, "weakMapHas", sig((u32, usize) -> bool), lowered, constructs(Weak),
                prebuilt;
            /// `map.delete(key)`: whether there was an entry.
            weak_map_delete => lang_hooks_weak, "weakMapDelete", sig((u32, usize) -> bool), lowered, constructs(Weak),
                prebuilt;
            /// A weak map's drop (std's `WeakMap` and `WeakSet`, through `weakMapDrop`'s intrinsic).
            weak_map_drop => lang_hooks_weak, "weakMapDrop", sig((u32) -> void), lowered,
                constructs(Weak), prebuilt;
            /// `new WeakRef(obj)`: its handle.
            weak_ref_new => lang_hooks_weak, "weakRefNew", sig((usize) -> u32), lowered, constructs(Weak),
                prebuilt;
            /// `new WeakRef(obj)` keeping a word for the compiler (an `object` target's descriptor).
            weak_ref_new_with => lang_hooks_weak, "weakRefNewWith", sig((usize, u64) -> u32), lowered, constructs(Weak),
                prebuilt;
            /// The word `weak_ref_new_with` kept.
            weak_ref_word => lang_hooks_weak, "weakRefWord", sig((u32) -> u64), lowered, constructs(Weak),
                prebuilt;
            /// `ref.deref()`: the target's word, retained, or 0.
            weak_ref_deref => lang_hooks_weak, "weakRefDeref", sig((u32) -> usize), lowered, constructs(Weak),
                prebuilt;
            /// A `WeakRef`'s drop (std's `WeakRef`, through `weakRefDrop`'s intrinsic).
            weak_ref_drop => lang_hooks_weak, "weakRefDrop", sig((u32) -> void), lowered,
                constructs(Weak), prebuilt;
            /// The slot of a `weak T` reference to `(obj)`, with one more reference
            /// (weak_slots.velt; cycles.md "`weak T`").
            weak_slot => lang_hooks_weak, "weakSlot", sig((usize) -> usize), lowered, constructs(Weak),
                prebuilt;
            /// A `weak T` field's or variable's reference to `(slot)` given up.
            weak_slot_drop => lang_hooks_weak, "weakSlotDrop", sig((usize) -> void), lowered,
                constructs(Weak), prebuilt;
            // cycles.velt: the cycle collector (#3119; design/cycles.md "The collector", rt_abi.md
            // "Cycle collector"), a prebuilt object.
            /// A tracked object in no set released and still shared: `(obj, descriptor)` joins the
            /// running owner's set. It never collects.
            cycle_adopt => lang_hooks_cycles, "cycleAdopt", sig((usize, usize) -> void), lowered,
                constructs(Cycles), prebuilt;
            /// A tracked object `(obj)` is sent to another task: out of its set, if it is in one.
            cycle_untrack => lang_hooks_cycles, "cycleUntrack", sig((usize) -> void), lowered,
                constructs(Cycles), prebuilt;
            /// The trace glue of the environment `(env)` of a function value (0: none), for that of
            /// what holds the value; 0 where the program's table doesn't know the closure.
            cycle_env_trace => lang_hooks_cycles, "cycleEnvTrace", sig((usize) -> usize), lowered,
                constructs(Cycles), prebuilt;
            /// The collection a safe point found due (cycles_due.velt).
            cycle_collect_due => lang_hooks_cycles, "cycleCollectDue", sig(() -> void), prebuilt;
            /// The same, leaving garbage whose end runs code of the program.
            cycle_collect_keeping => lang_hooks_cycles, "cycleCollectKeeping", sig(() -> void), prebuilt;
            // velt/mem `cycles` calls the next ones; the collector itself has no clock.
            /// One step of a collection of the running owner's set, a new one only if the set grew
            /// enough: is there more to do?
            cycle_step => lang_hooks_cycles, "cycleStep", sig(() -> bool), prebuilt;
            /// The callback of a lock ends, or a panic leaves it, and objects joined its own set
            /// (cycles_due.velt `cycleUnlocked`). Lowered where it throws an error.
            cycle_callback_ends => lang_hooks_cycles, "cycleCallbackEnds", sig(() -> void), lowered,
                constructs(Cycles), prebuilt;
            cycle_callback_left => lang_hooks_cycles, "cycleCallbackLeft", sig(() -> void), prebuilt;
            /// Everything the running owner's set has to collect.
            cycle_collect_all => lang_hooks_cycles, "cycleCollectAll", sig(() -> void), prebuilt;
            /// Collections of the running owner's set are held off until `cycle_hold_ends`
            /// of the hold this returns, but
            /// for one when `(growth)` objects joined.
            cycle_hold_begins => lang_hooks_cycles, "cycleHoldBegins", sig((u64) -> usize),
                prebuilt;
            cycle_hold_ends => lang_hooks_cycles, "cycleHoldEnds", sig((usize) -> void), prebuilt;
            /// The program's clock `(f)`, a function's address, that collections are timed with.
            cycle_clock => lang_hooks_cycles, "cycleClock", sig((usize) -> void), prebuilt;
            /// A pause of `(ns)` in `cycles.collect`; `(which)` count of `cycles.stats`.
            cycle_paused => lang_hooks_cycles, "cyclePaused", sig((u64) -> void), prebuilt;
            cycle_stat => lang_hooks_cycles, "cycleStat", sig((u32) -> u64), prebuilt;
            /// The normal end, module state dropped: the root set outside every task collected.
            cycles_exit => lang_hooks_cycles, "cyclesExit", sig(() -> void), lowered,
                constructs(Cycles), prebuilt;
            /// The program's descriptor table: `(at, n, slots)`, `n` pairs `(trace glue,
            /// descriptor)`, and the program's word for the address of the tracked objects' slots.
            cycle_table_set => lang_hooks_cycles, "cycleTableSet",
                sig((usize, usize, usize) -> void), lowered, constructs(Cycles), prebuilt;
            /// A lock is freed, its value next: the objects of its set join another.
            cycle_lock_gone => lang_hooks_cycles, "cycleLockGone", sig((usize) -> void), lowered,
                constructs(Cycles), prebuilt;
            // cycles_due.velt: compiled with the program, which inlines the test.
            /// Before a `new` of a tracked class in the program's code: a due collection runs.
            cycle_safepoint => lang_hooks_cycles_due, "cycleSafepoint", sig(() -> void), lowered,
                constructs(Cycles);
            /// Before an object literal of a tracked type there: a due collection runs, but for what
            /// runs code of the program.
            cycle_safepoint_keeping => lang_hooks_cycles_due, "cycleSafepointKeeping",
                sig(() -> void), lowered, constructs(Cycles);
            /// Around code of the program a drop runs: no collection starts in between.
            cycle_hold => lang_hooks_cycles_due, "cycleHold", sig(() -> u64), lowered,
                constructs(Cycles);
            cycle_unhold => lang_hooks_cycles_due, "cycleUnhold", sig((u64) -> void), lowered,
                constructs(Cycles);
            /// `(address of the word for the lock's set, may the callback reach tracked objects that
            /// are not behind the lock)`: around a `with` of a lock that may hold a tracked object,
            /// so that what is released meanwhile joins no task's set. The result goes to
            /// `cycle_unlocked`.
            cycle_locked => lang_hooks_cycles_due, "cycleLocked", sig((usize, usize) -> u64), lowered,
                constructs(Cycles);
            cycle_unlocked => lang_hooks_cycles_due, "cycleUnlocked", sig((u64) -> void), lowered,
                constructs(Cycles);
            /// `cycle_unlocked` where a panic leaves the callback.
            cycle_unlocked_unwinding => lang_hooks_cycles_due, "cycleUnlockedUnwinding",
                sig((u64) -> void), lowered, constructs(Cycles);
            // fn_props.velt: the properties of function values (#924, #2196; rt_abi.md
            // "Function properties"), keyed by the function's environment (`env`), in a
            // program that writes through `any` (velt_vir `any_fn_props.rs`).
            /// The identity environment of a declared function's code, made on first use.
            fn_prop_identity => lang_hooks_fn_props, "fnPropIdentity", sig((u64) -> u64), lowered,
                constructs(FnProps);
            /// That identity if it was made, else 0.
            fn_prop_identity_of => lang_hooks_fn_props, "fnPropIdentityOf", sig((u64) -> u64),
                lowered, constructs(FnProps);
            /// `(code)`: in a worker's copy of module state, the function with that code is one
            /// whose properties only the program changes (#5423).
            fn_prop_owned => lang_hooks_fn_props, "fnPropOwned", sig((u64) -> void), lowered,
                constructs(FnProps);
            /// `(env, key)`: the property's index, or -1; `fn_prop_at` gives a share of its value.
            fn_prop_index => lang_hooks_fn_props, "fnPropIndex", sig((u64, &string) -> i64),
                lowered, constructs(FnProps);
            /// `(env, index)`: a share of the value of the property at `index` (`fn_prop_index`),
            /// or what its getter answers.
            fn_prop_at => lang_hooks_fn_props, "fnPropAt", sig((u64, i64) -> any), lowered,
                constructs(FnProps);
            /// `(env, key, value)`: the property set, the value taken over, or defined when the
            /// value is std's descriptor (`addedDefine`'s); a status: 0 done, 1 not writable, 2
            /// an accessor, 3 a definition the property refuses, 4 one of the app's in a worker.
            fn_prop_set => lang_hooks_fn_props, "fnPropSet", sig((u64, &string, move any) -> i64),
                lowered, constructs(FnProps);
            /// `(env, key)`: the property removed; false when it is not configurable (the delete
            /// answers false, and the program's delete site throws).
            fn_prop_delete => lang_hooks_fn_props, "fnPropDelete", sig((u64, &string) -> bool),
                lowered, constructs(FnProps);
            /// `(env)`: how many enumerable properties; `(env, i)`: the name of the `i`th.
            fn_prop_len => lang_hooks_fn_props, "fnPropLen", sig((u64) -> u64), lowered,
                constructs(FnProps);
            fn_prop_key => lang_hooks_fn_props, "fnPropKey", sig((u64, u64) -> string), lowered,
                constructs(FnProps);
            /// The program's normal end: the identities released for the leak counters.
            fn_props_exit => lang_hooks_fn_props, "fnPropsExit", sig(() -> void), lowered,
                constructs(FnProps);
            // added_props.velt: properties `Object.defineProperty` adds to an object whose type
            // doesn't declare them (#2554; rt_abi.md "Added properties"), keyed weakly by the
            // object, in a program that makes such a call (velt_vir `any_added_props.rs`).
            /// `(x, key, value, getter, enumerable, writable, configurable, given)`: sema's call
            /// for the `defineProperty` (velt_sema `body/expr/added_props.rs`); `given` has a bit
            /// for each attribute the descriptor names (1 `enumerable`, 2 `writable`, 4
            /// `configurable`, 8 `value`, 16 `get`). A function's goes to its table
            /// (`fn_prop_set`).
            added_define => lang_hooks_added_props, "addedDefine",
                sig((move any, move string, move any, move any, bool, bool, bool, i64) -> i64);
            /// `(obj, key)`: the index of the property added to the object at `obj`, or -1.
            added_index => lang_hooks_added_props, "addedIndex", sig((usize, &string) -> i64),
                lowered, constructs(AddedProps);
            /// `(obj, index)`: a share of that property's value.
            added_at => lang_hooks_added_props, "addedAt", sig((usize, i64) -> any), lowered,
                constructs(AddedProps);
            /// `(obj, index, value)`: that property written through `any`; false when it is
            /// not writable.
            added_put => lang_hooks_added_props, "addedPut", sig((usize, i64, move any) -> bool),
                lowered, constructs(AddedProps);
            /// `(obj, index)`: that property deleted through `any`; false when it is not
            /// configurable.
            added_delete => lang_hooks_added_props, "addedDelete", sig((usize, i64) -> bool),
                lowered, constructs(AddedProps);
            /// `(obj)`: whether properties were added to the object at `obj` (a transfer that
            /// would copy it refuses it).
            added_any => lang_hooks_added_props, "addedAny", sig((usize) -> bool), lowered,
                constructs(AddedProps);
            // views.velt: the live view of each object and array (#1485, #2196; rt_abi.md
            // "Views"), in a program that may make one (`Construct::View`).
            /// `(obj)`: the object's live view, not counted, or 0 (velt_vir `any_view.rs`,
            /// `record_view.rs`).
            view_get => lang_hooks_views, "viewGet", sig((usize) -> usize), lowered,
                constructs(View);
            /// `(obj, view)`: the object's live view, unless it has one.
            view_put => lang_hooks_views, "viewPut", sig((usize, usize) -> void), lowered,
                constructs(View);
            /// `(obj, view)`: the view's entry gone, if it is still the object's.
            view_remove => lang_hooks_views, "viewRemove", sig((usize, usize) -> void), lowered,
                constructs(View);
            /// `(arr, type)`: the array's live view of that type (its box), not counted, or 0
            /// (velt_vir `array_view.rs`).
            array_view_get => lang_hooks_views, "arrayViewGet", sig((usize, u64) -> usize),
                lowered, constructs(View, TupleView);
            /// `(arr, type, box)`: the array's live view of that type, unless it has one.
            array_view_put => lang_hooks_views, "arrayViewPut", sig((usize, u64, usize) -> void),
                lowered, constructs(View, TupleView);
            /// `(arr, type, object)`: the entry gone, if its box holds the view object `object`.
            array_view_remove => lang_hooks_views, "arrayViewRemove",
                sig((usize, u64, usize) -> void), lowered, constructs(View, TupleView);
            /// `(obj, type, view)`: the record view's entry gone, if it is still that type's
            /// entry of the object (velt_vir `record_view.rs`).
            record_view_remove => lang_hooks_views, "recordViewRemove",
                sig((usize, u64, usize) -> void), lowered, constructs(View);
            /// Called on the way into a loop's original when a view is found
            /// (`view_unswitch/mod.rs`): cold, so the plain array's copy is the hot loop.
            view_cold => lang_hooks_views, "viewCold", sig(() -> void), lowered,
                constructs(View, TupleView);
        }
    };
}
