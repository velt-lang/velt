BRIEF 10, SECOND HALF. By reading 47649d2b32, nothing tried unless said.

COLUMN 7: a function f changed. Whose ANSWERS can change by it (not: who is walked today)?
15 demote_local_closures: f and its closures. Nobody else.
16 infer_local_async: whoever a value flows to or from: callees that get f's arguments, callers that get its result, closures that capture; and BY TYPE every closure of the program whose function type has the shape of one that f stores or sends. The one pass where a change can reach a function that has no call in common.
17 infer_modes: f; its callers, upwards while a mode changes (worklist.rs has exactly this: `readers`); the other members of its override group; its closures and the function that makes it. When f is the first to use g as a value: g, and all g's direct callers (demote_fn_values).
18 throws: callers upwards while the type grows, the override group; a function type's error set, and then a new round for all.
19 crossing_changes: the callbacks from which f is reached: messages at the callback, not in f.
20 record_keys, json, undefined_args, struct_tuples: f's own sites; if f is generic, its callers upwards while a need grows; for a method called through an interface or base class, whoever mentions the class with concrete arguments.
21 leases, 22 soften, 23 validate, 24 moves, 25 clone_reused, 26 atomic_copies, 27 box_cells: f with its closures. Nobody else.
28 check_exclusive: the check: f with its closures. Its tables: param_stores, value_params, runs_code: callers upwards. `values` and borrowed_code_written: BY TYPE: if f is used as a value or changes a borrowed parameter of type T, every body that calls code not known.
29 boundaries: senders and installers: callers upwards.
30 spawned_changes, handover: the places that spawn or install something from which f is reached.
31 check_locked: the callbacks from which f is reached (summaries: callers upwards); with an opaque callback every function with fitting parameters: BY TYPE.
32 record_changed_captures: closures from which f is reached.
33 many_threads: as 30. weak_threads: BY TYPE: a new conversion to an interface changes what every value of that interface may hold.
SO: "callers upwards while it changes" carries 17, 18, 20, 28's tables, 29, 31, 32. What belongs to no function is always the same thing: a table by type. There are five: function types that cross (16), values and borrowed writes (28), opaque callbacks (31), conversions to an interface (33), override groups (17, 18). Five tables made as a sum of the bodies' notes, compared by entry, would be the "arrows by type" of the draft's section 8.

THE SOURCE REWRITES ONE BY ONE (71 ms together, 4 threads). CORRECTION to my floor: they ARE shared out by file already (kept_scans.rs, through par::map, and kept between a reload's rounds). In the list and the sum I had them as one core.
Each file by itself: module_chunks, asserted_targets, call_sigs::check, module_destructure, recursive_aliases, defined_accessors, init_this, param_copies, nested_closures.
Each file, told something of the others first: call_sigs (std's function names), generic_arrows (which names may be generic function types), overloads (whose overloads a file imports), namespaces (the global ones), interface_merge (merges across modules), defined_props (brands of other modules' types), global_this (types asserted elsewhere).
They must run in this order, each reads the source as the one before left it. None takes back.
Dearest: init_this 11, generic_arrows 8, asserted_targets 8, nested_closures 8, defined_props 7, global_this 7, defined_accessors 6, call_sigs::check 6, param_copies 6: nine whole walks over the source that each do little. One walk that asks all nine whether there is anything to do would save most in a program that has none of it.

34 object_copies' parts, by reading: gathers copies, looks and writes (bodies' notes, already lists), asks by type and by flow (dynamic::Flow: every body, only if a copy is seen as `any`), then marks conversions in bodies. P and T throughout. It feeds rounds (record views, left out fields).

A SAVING SEEN ON THE WAY, no new form needed: record_changed_captures (74-82 ms of 3 s at 99,053 lines, 2.5 %) reports nothing. What it records for closures, `changes_held`, is read by lowering alone; in the check only many.rs:148 reads it, for `clone` methods, which is its last, small part. A plain check lowers nothing since 60e690e753, so it could leave the closures' part out (lazy_std::lowers says which check it is; not std's unit, which is kept). closure_changes in infer_local_async is the same kind; evidence.rs has a function of that name but not that table. Not tried.

BRIEF 9 isn't mine any more, but one run was already going: callgrind with cache simulation of the installed check, on the service and on gen.py's classes (103,160 lines), split at check_bodies and ownership_passes. When it ends I hand its table to whoever has the brief: tell me who.
