BRIEF 10, FIRST HALF: THE LIST OF THE WALKS. By reading 47649d2b32 (module texts, the writes in the code, the order in analysis.rs); nothing tried. ms: 99,053-line service, installed state, trial compiler, mean of two runs. '-' = under 10 ms. "?" = unsure.
FROM: S self, E callees, R callers, T by type through the heap, P the whole program. GROW: can its answers only grow. TB = takes something back.

BEFORE THE BODIES
1 source rewrites (~20, whole_check.rs) 71 | reads source | changes the source tree | S per file, but global_this and nested_closures: P? | no TB seen
2 script_tdz - | source | messages | S
3 collect_app 119 | source | tables of the program (types, signatures, impls) | per file, then names into one table: P
4 field_inference - | source, tables | field types | P; starts a new round
5 object_view_demand, build_fill_bodies, decorators - | tables | tables

THE BODIES
6 check_added 1,300 | source, tables, callees' inferred results and throws | the checked body, types, 90-odd lists | E | results: placeholder, then known; a body rolled back and checked again is a TB inside the body
7 glue::check 239 | walks from the program's bodies to the std code they reach (units_live_set); then checks again the std bodies that dispatch over the program's classes (glue_bodies, answered_otherwise) | std bodies, the live set | P: live set from all bodies, repeated until nothing is new | set grows; TB: when more std modules load, bodies already checked again are forgotten (forget_for_modules)
   Where its ms go I have not measured. By reading: the first walk goes through every body of the program; the bodies checked again are few. So I expect the walk, not #7815's glue. One timed run settles it.

BETWEEN BODIES AND OWNERSHIP
8 views early, before_generated, whole_copies::find, key orders - | bodies' notes | tables | P | feeds a new round
9 generated::phase 26 (1,200-1,400 more in a build) | demands of all bodies | new bodies | P, repeats
10 strip_unmade (fits_made) - | all bodies | BODY: takes arms of an assertion out | P: is a member ever made? | TB of what the check put in for safety; not known before all bodies are
11 make_dynamic_impls - (much more in sigx) | conversions | new functions, impls | P
12 ctor_reads - | calls in constructors | unset_fields | E, P
13 strip_unless_needed 16 | all bodies | BODY: takes tests out | P (needs 12) | TB, same kind as 10
14 fresh_returns -, mark_shared_values 16, any_iface_sites -, type_level::instances - | bodies, call sites | tables | E or via instantiation
   10 and 13 are "written in case, taken out later": as notes they'd be one bit per body and a decision beside it.

OWNERSHIP PASSES, IN ORDER
15 demote_local_closures 21 | body | CLOSURE: escaping=false, captures by reference; held_borrows_used | S (function with its closures) | TB: the bodies made every kept closure escaping
16 infer_local_async 250 | all bodies as one graph | FnDef.shares_captures, tables (crossing_callbacks, in_shared, value_installs), messages | P and T | needs 15 (who escapes)?; must be before 17 | flags grow; leftovers.rs puts its reports back between std and program (TB of reports only)
17 infer_modes 176 | bodies, callees' modes, overrides | BODY: pass modes at every call, binding modes; params' modes; soft_moves | E, and override groups P | needs 15, 16 | main fixpoint only grows. finish.rs then TAKES BACK: BorrowMut -> Borrow for functions used as values (known only from all uses). kept_fns: second run under stricter rules, only grows
18 throws::infer_all 39 | calls, throw notes | info.throws, seeds of fn types | E, dispatch groups P | types grow; grown seeds start a new round | order against 17: I see no need either way?
19 check_crossing_changes 23 | body, callees' MODES | messages | E, 16's callbacks | needs 16, 17
20 record_keys 50, json 48, struct_tuples -, undefined_args 33 | types in bodies, call sites with type arguments | messages (json: object_copies' looks, json_needs) | E by instantiation, dispatch | grows | needs no ownership change that I see: candidates to read notes
21 check_leases 22 | body | messages | S | only with PinnedBuffer
22 soften_moves 26 | body | soft_moves (table, not body) | S | needs 17's Move marks | adds only
23 validate_moves 36 | body, 22 | BODY: a move that can't be becomes a share | S | needs 17, 22 | TB: 17's move
24 moves::check_all 53 (threads) | body, closures' captures, `escaping` | lists: reused, boxed, going; messages | S with its closures | needs 15, 17, 23
25 clone_reused - | 24's list | BODY: move -> share | S | TB: 17's move
26 atomic_copies 12-20 | shares in bodies | messages | S | needs 23, 25; does NOT see 28's shares (by the order; intended?)
27 box_cells - | 24's list | locals boxed, moves out of them -> shares, let_go | S with closures | needs 24 | TB: 17's move
28 check_exclusive 184 | body with settled modes; tables made from all bodies first (param_stores, reentrant captures, value_params, borrowed code written) | BODY: const by reference -> share, closure capture Borrow -> Owned+share, cursor lets lose their count | S for the check, E/P for the tables | needs 17, 23, 25, 27 | TB: the check's by-reference const, 15's and 17's borrows, a count
29 check_boundaries 59 | shares in bodies, senders and installers (E chain) | messages, summaries | S + E | needs 25, 27, 28's shares
30 spawned_changes 12-15, handover 10-21 | body, modes | messages | S + E | needs 17
31 check_locked 37 | callbacks of `with`, summaries of callees, captures | captures: Owned, share=false (a share becomes a move) | E, callers for opaque ones | needs 28 | TB: 28's or 25's share
32 record_changed_captures 78 | closures, modes | changes_held, for run time | E, one walk per closure | needs 17 | grows | writes nothing in a body
33 many_threads 20, weak_threads 23 | `shared` arguments; conversions | messages | S+E; T and via instantiation | need 16; weak needs 31's list

AFTER OWNERSHIP
34 object_copies - here (large in sigx) | copies and looks noted, 20's json | conversion kinds in bodies, record_views | T, P | needs 20 | feeds new rounds
35 fn_hiding -, replaced_holders 15 | bodies, shares, boxed | messages; counted_objects | E, T | need 27, 28
36 check_locked_access - | module state's records | messages | E over records: the model
37 THE SHARING RETRY (rounds.rs) | errors of 15-33 | the whole check again with held_borrows off | P | the big TB: 15 and const_borrow borrowed, an error came, so all share

THE THREE LINES
A. Longest chain through the BODY: 15 demote -> 17 modes -> (22) -> 23 validate -> 24 moves -> 25 clone_reused / 27 box_cells -> 28 exclusive -> 31 locked -> lowering. Seven that each need the one before. BUT all of it but 17 (callees' modes), 28's tables and 31 stays inside one function with its closures. So per function it can run as ONE chain on one core after 17 is known: it needs no list beside the body for that, only that 28's tables come from notes. That is a cheaper form than the draft's section 3.
B. Could read notes today with nothing else moved: record_keys, undefined_args, struct_tuples' part, json's needs (all 20); throws::infer_all (nearly does); record_changed_captures and crossing_changes only once modes are a summary, since they read modes from the calls.
C. First: record_keys, 50 ms. It writes nothing in a body, only grows, needs no earlier change, and json and undefined_args walk the call sites the same way, so one record of "call sites with type arguments" serves three (131 ms). NOT record_changed_captures first: it reads modes.
TAKES BACK, all: 10, 13, 15, 17's end, 23, 25, 27, 28, 31, and 37. Most are of one kind, "move or borrow becomes a share", decided late in the same function: they don't break a sum over callees, since callers read only modes. The ones that do: 17's end (a caller may have used BorrowMut) and 37.
UNSURE, and what settles it: (a) 18 against 17's order: swap them, compare VIR on all goldens; (b) 16's need of 15: run 16 first, compare; (c) 26 not seeing 28's shares: a small program with an Atomic in a const that 28 makes a share; (d) whether 31's change of a share to a move can reach what a caller sees.
Column 7 (whose answers change) is given only by FROM so far. Second half: that column, the rewrites one by one, 34's parts.
