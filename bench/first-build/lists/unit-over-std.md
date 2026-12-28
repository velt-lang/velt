# A package's unit made over std's finished unit: what is noted, who reads it, what a missing note does

The check of the packages runs as a program's check does (`Stage::App`: std frozen) and answers as the making of a
unit does (`Ctx::makes_unit()`, 67 places). Three kinds.

## 1. Notes for the program's check (`Summaries`, in the unit)

| Note | Noted in | Read by | Missing note |
|---|---|---|---|
| `typed_throws` | body/expr/errors.rs | throws/std_callers.rs: which bodies are checked again when the program makes a callee throw more | **wrong answer**: a `catch` or `Promise<T, E>` lacks an error type |
| `asked` | units/asked.rs | units/glue.rs: bodies whose question the program answers otherwise | **wrong answer**: code for a program without the feature |
| `glue_bodies`, `dispatches` | throws/any_calls.rs, units/glue.rs | units/glue.rs: bodies that dispatch over the program's classes | **wrong answer**: a class of the program isn't dispatched to |
| `declared_modes` | units/modes.rs | the program's bodies, before inference | another rejection or another mode |
| `ctor_calls` | ctor_reads/std_bases.rs | reads of fields before they are set, in a subclass | **wrong answer**: an unset field read unnoticed |
| `left_out_calls`, `left_out_general` | body/expr/default_args.rs | units/std_calls.rs, when a program overrides a method with other defaults | **wrong answer**: the wrong default |
| `trap_sites` | units.rs | throws/traps.rs: a program's proxy traps | **wrong answer**: a trap's error isn't counted |
| `converted`, `json_needs` | json/mod.rs | the program's JSON check | a missed rejection |
| `state_facts` | module_state_facts.rs, module_state_any.rs | locks around module state | a missed rejection |
| `senders`, `installers` | ownership/boundary.rs | what goes to other threads | a missed rejection |
| `copies` | object_copies/mod.rs | the program's object conversions | **wrong answer**: a copy where one object is needed |
| `called`, `called_computed` | iface_method_values.rs | functions stored where a method reads `this` | a missed rejection |
| `any_types`, `any_seen` | object_ifaces/any_sources.rs, dynamic.rs | which types get an implementation for `any` | **wrong answer**: a member isn't found |
| `member_readers` | any.rs | member slots of `any` tables | **wrong answer**: as above |
| `shared_readers` | body/expr/frozen.rs | does the program read a `shared` | another code |
| `reads_direct_writes` | defined_props.rs | keys written directly | another code |
| `module_edges` | linked.rs | which modules a program links | an initializer that doesn't run, or runs in vain |
| `overload` names | overloads.rs | the rewrite of overloads | a missed rejection |
| `BodyFacts` (uses `this`, awaits) | units/body_facts.rs | body/stored_all.rs, iface_method_values.rs | **wrong answer**, see below |
| `known` | std_known/unit.rs | checks that lower nothing | slower |

## 2. What a program may still change is left open

Each takes the answer that holds for every program. Taking the program's answer instead gives **other code for the
package than any program allows**; that shows in the lowered code or the definitions.

- Overrides and implementations to come: ownership/by_program.rs (4), exclusive/stores.rs, fitting.rs, keeps.rs (2),
  overlap.rs, runs_code.rs (2), let_borrow.rs (method names), called_params.rs, never_made.rs, fits_made.rs,
  throws/groups.rs (the module of `velt/ops`).
- What the program loads: body/expr/proxy.rs, object_own.rs, undefined_tests.rs, live_units.rs (3; all of std counts as had).
- Kept for the program with what it matches: ctx/access.rs `keep_of_packages`, fresh_returns/checks.rs.

## 3. What only a program has, not done in a unit

generated/{mod,bind}.rs, rounds.rs (instances), analysis.rs (2), generating.rs, any_defaults/{arrows,method_calls}.rs,
view_refusal/{early,early_fills}.rs, glue.rs `after_generated`, any_nested_unions.rs, module names (access.rs),
std_known `plan_unit`. Refusals of a package: fn_hiding.rs, dynamic_fn_views.rs (the packages then go with the program).
Doing one all the same: a rejection of the package too much, or a list with the program's part in it.

## How a missing note is found, not by reading

`VELT_UNITS_LISTS` counts every list a unit holds. Both units of http-server, 148 lists, compared:

Found that way, or in the dump of all definitions, and mended (each would have been silent):
- std's bodies are left out of a finished unit, so what `finish_std` finds in sources was found in nothing:
  `BodyFacts` (async functions of std "without `await`"), `ctor_calls` (4 of 4 lost).
- noted only for std's own modules: `left_out_calls` (21 of 130 lost), `left_out_general` (1 of 1).
- replaced instead of added to: `trap_sites` (1 of 9), `closure_free`, `parents`, names of aliases (129 of 155).
- the declared modes of std's slots the package raises (`RequestSource`): not kept before.

What still differs:

| List | whole | over | Why it does no harm, or what is open |
|---|---|---|---|
| `changes_held` | 68 | 67 | a closure of `arrayViewSort`. The package's functions count for std's closures only in the whole unit; a program's own never do, over either. **Open**: is the whole unit's answer needed? |
| `lock_free_callbacks`, `viewless_callbacks` | 106, 0 | 113, 3 | found again by each program that is lowered. **Open**: read in the code only, no test |
| `kept_literals` | 102, 22 | 1, 2 | dropped at the start of every program's check |
| `object_copies.dyn_*`, `key_orders`, `literal_orders`, `asked` | | more | std's bodies checked again are noted twice |
| `fn_defs`, `closure_free` | | +16 | std's adapters of `toString` made twice, as in each program |
| `fn_sites.solved`, `mentions`, `unions`, `fn_values`, `proxy_sites`, `state_facts.uses` | | by 1 to 13 | **open**, not looked at one by one |

Definitions: all of std's and http-server's functions equal by text (types' numbers and the order of maps left out).
Lowered code: http_hello, regex_server, todo_api, log_server: no line different.

## The rule for packages this can't serve (not built)

One package can change std's answers. What a check over std raised of std says so itself (`Raised`): modes, slots, throws,
demoted values, vtables, fills, fixed modes, shares. http-server: 2 slots, 79 throws, none of the others. Proposed: any
other field not empty, or a list that holds less than std's own unit had, and the unit is made whole.
A test makes both units of each package in `packages/` and compares lists, definitions and lowered code.
