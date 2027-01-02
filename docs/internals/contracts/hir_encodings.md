# HIR encodings (contract detail for `crates/velt_sema/src/hir/`)

How sema encodes language features in HIR; lowering relies on every point here.
Maintainer-owned, like `hir/mod.rs`, `hir/intrinsic.rs` and `hir/module_state.rs`.

An intrinsic marked "std only" below is one std declares in `std/lang/intrinsics/`
(`@intrinsic export declare function arraySwap<T>(xs: Mut<T[]>, i: usize, j: usize): void;`) and
calls by that name (`arraySwap(xs, i, j)`, imported from `velt/lang/intrinsics`): sema checks
the call against the declaration and makes it `Call { Intrinsic(..), args }`, so the
declaration's `ExternFnDef` is never called. Its name maps to the `Intrinsic` in one table
(`velt_sema::intrinsic_decls`).

The desugarings of the core language (template literals, loops, `++`, ternaries, compound
assignment) are listed in the module comment of `crates/velt_sema/src/hir/mod.rs`.

## Classes
(see https://veltlang.com/docs/reference/classes/ and https://veltlang.com/docs/reference/memory/):
- Class instances are heap-allocated and referenced by a pointer; `Option<Class>` uses null.
  `new C(args)` is `ExprKind::New`: lowering allocates and calls the constructor (a `Def::Fn`
  whose first param is `this` with `PassMode::BorrowMut`). `super(args)` in a constructor is a
  root-level statement of its body: a `Call` of the base constructor with `Upcast(this)`, or
  `Lit(Unit)` when no ancestor has a constructor. `super.m(args)` in a method is a
  `Callee::Def` call of the base implementation with `this` (upcast) as `args[0]`; the call
  expression's span is in `Program::super_calls` (JavaScript does not read `m` from `this`
  there, so a typed proxy's `get` trap does not run; #823). Field defaults (`FieldDef::default`) run
  in JavaScript's order: a constructor evaluates those of its class's fields that its base
  constructor's class does not have, right after the `super(args)` call (when no ancestor has
  a constructor: after the `Lit(Unit)` statement in a derived class, on entry in a base
  class); `new` evaluates the rest (those of the classes below the one declaring the
  constructor, or all of them without one) after the constructor returns. Sema's throw sets
  follow the same split. `FieldDef::default` is always the declaring class's initializer;
  `AdtDef::inherited_inits` (additive) lists the initializers classes give fields they
  inherit (an error class's `name = "AppError"` sets the prelude `Error`'s `#name`), the base
  classes' first, each with its field, the declaring class's depth (0: no base class) and the
  own field `at` it runs before (that class's field count: after its last). They belong to
  the split of the declaring class: whoever runs that class's initializers runs each of them
  as `this.<field> = init` (dropping the old value) right before field `at`'s, in list order.
  Sema checks every initializer (`FieldDef::default`, `FieldInit::init`) and every parameter
  default a call fills in in a frame of its own, outside any function body: the locals it
  uses (its own temporaries, such as the one a `Record` literal fills) are numbered from 0
  there and belong to no body. Wherever lowering places one, it renumbers them after the
  locals of the body it runs in (`velt_sema::rebase_detached_locals(e, base)`, which also
  returns how many there are) and declares each at its `let` or binding pattern, which gives
  its type; sema puts no `let` without an initializer and no `catch` local in one, which
  would have none. A closure in one captures none of those locals, as there is one definition
  of it for all the bodies the expression is placed in: a function of its own makes it from
  what it captures (`body/detached_closures.rs`). A default sema inserts at a call (`FnInfo` parameter defaults, struct
  field defaults in object literals) already has locals of the calling body. A parameter
  default the function applies itself (a dynamic or `T | undefined` parameter's, which
  includes one using an earlier parameter, `this` or a closure, typed `T | undefined` by the
  parser) is checked in the function's body instead (`default_prologue`), as the initializer
  of the `let` that hides the parameter at the start of the body, with locals of that body.
- Virtual dispatch only for methods overridden somewhere: `Callee::Virtual { slot }` indexes
  `AdtDef::vtable` of the receiver's dynamic class; all other method calls are `Callee::Def`.
- Interface values (`Shape[]`) are `TyKind::Dyn`: fat pointer (data, vtable). `ExprKind::ToDyn`
  builds one from a concrete value using `Program::impls[impl_index]`; `Callee::Dyn { slot }`
  calls through it (slot = index into `InterfaceDef::methods`). A Dyn owns a heap box of its value.
  An impl's `ty` may be any type: builtins (`extend` blocks implementing `Comparable<T>` or
  `Iterable<T, E>`: `i64`, `T[]`, `string`, `Map<K, V>`) and interface value types
  (`IterableIterator<T, E>` implements `Iterable<T, E>`; its `ToDyn` boxes the fat pointer).
- Generic bounds (`T extends Shape`): method calls on a `TyKind::Param` receiver are
  `Callee::ParamMethod`; lowering picks the concrete method via `Program::impls` after
  monomorphization (static dispatch).
- Function values (`TyKind::FnPtr`) are closures: `{ code: Ptr, env: Ptr }`; `env` is null for
  named functions. `ExprKind::Closure(def)` captures per `FnDef::captures`: Borrow/BorrowMut
  captures store pointers (non-escaping closures), Copy/Owned captures store values (escaping).
  A non-escaping closure is a direct call argument, called immediately, or the initializer of a
  `StmtKind::Let` whose local is used only as the callee of `Callee::Indirect` calls in the same
  (non-async, non-generator) function (`const f = () => this.n; f()`): its env may live in the
  frame, and a call through the local borrows the captured variables.
  An Owned capture with `Capture::share` stores a share (`Intrinsic::Share` semantics) and
  leaves the enclosing local initialized (a shared value still used after the closure is created;
  see "Sharing"). A capture whose local is `LocalDef::boxed` stores the cell pointer instead.
  `Capture::counted`: a class instance the closure changes and may be called again under
  (`ownership/exclusive/reentrant.rs`); its class is counted, as if the capture were a share.
  Closure bodies take the env pointer as a hidden first param; `code` has that signature.
  Members of a recursive closure group (nested functions calling each other, sema
  `nested_closures`) capture the same variables in the same order, so their envs have one
  layout; inside a member, `Intrinsic::ClosureSibling(def)` is the function value of member
  `def` with the running closure's env (a new reference to it), or, in an async member, a new
  heap env filled from its own captures (shared). Members are escaping (counted heap envs).
  In a sync member, a local holding a `ClosureSibling` that is only ever called is never made:
  lowering calls member `def`'s code with the running env directly.
- `f.length` and `f.name` of a function value are `Intrinsic::FnLength` / `FnName`, also what the
  `AnyGet` slot of a function type answers. A value says neither, so both go by its code: glues
  built last compare it with the code of each function that became a value, whose answers are in
  `Program::fn_shapes` (by `FnDef::span`; a wrapper sema made to fit a function type reads as the
  function in its `wraps`, or as itself when that is only known at run time). A declared function's
  `name` comes from its qualified name, a literal's from `ast::Module::fn_names`. `console.log` of
  one through `any` writes that name.
- `Program::arrow_defaults` (additive): `(arrow's span, parameter, function)` for each default an
  arrow's typed callers place (`(x: number, k = 2) => …`), the function giving it. A call through
  `any` that lacks the argument, or passes `undefined`, finds it by the code of the function value
  (velt_vir `fn_shapes.rs`, `Glue::ArrowDefault`).
- Errors: see "Errors" below.
- `x ?? d`, `a?.b`, `if (x != null)` narrowing are desugared by sema into `Match` with
  `PatKind::Some/None`; narrowed uses read the payload via `ExprKind::UnwrapSome`.
- Closures share the enclosing function's type-parameter numbering.
- Interface fields are read through synthesized getter methods: sema adds one `Def::Fn` per
  (impl, field) returning the field (Copy → copy, else borrow-as-clone) and appends it to the
  interface's method slots, so `x.field` on a `T extends I` / `Dyn` receiver is a
  `ParamMethod`/`Dyn` call. An interface the program writes a field through also has one
  setter slot per writable (non-`readonly`) field after the getters (slot `methods + fields +
  k`, `k` counting the writable fields before it; `InterfaceDef::methods` lists them as
  `<set f>`): a `Def::Fn` per (impl, field) taking `this` mutably borrowed and the value
  owned (Copy → copied), which moves it into the field; the caller shares a value it uses
  again, as for a class setter. `x.f = v` is a `ParamMethod`/`Dyn` call of that slot with
  arguments `[x, v]`; lowering holds the receiver of a `Dyn` setter call against `v` (a
  reference of its own when `v` may replace or free what `x` holds). Interfaces nobody writes
  through have no setter slots.
- An interface the program writes a **method** member through (`x.m = f`, `iface_method_writes`)
  also has one method setter slot per method after the field setters: slot
  `methods + 2 × fields + j` for method `j`, listed as `<set m()>`. When no field of the
  interface is written, the field-setter part holds placeholders instead (`<unset f>`, one per
  field, never called), so the method setters keep their slots; a field written later replaces
  the placeholders with the real field setters. An implementation that holds `m` as a field of
  the method's function type (an object literal `{ m: () => … }`) fills `<set m()>` with a
  setter of that field (`this` mutably borrowed, the function owned), and its method slot `j`
  calls the field, so later calls see the new function; the slots of methods nobody writes are
  empty setters, never called. `x.m = f` is a `ParamMethod`/`Dyn` call of `<set m()>` with
  arguments `[x, f]`, held as a field setter call is (the receiver `BorrowMut`, the function
  owned). Reading a written method as a value (`const t = x.m`, not called) is a compile error
  (`iface_method_checks`): a method value calls through slot `j` when it is called, which a later
  write would change. Interfaces whose methods nobody writes have no method setter slots.

## Closures, receivers and patterns
- Closure `FnDef::params`: one param per capture first (local = `Capture::inner`, mode = capture
  mode), then the declared params; body locals are numbered the same way. The closure value's
  `FnPtr` type lists only the declared params. `FnPtr` values are not Copy. Declared closure
  params are `Copy` (Copy types) or `Borrow` — never `BorrowMut`, even when the body modifies
  them (then `LocalDef::mutable` is set): a function value may be called with aliasing
  arguments.
- Method-call receivers (`args[0]`) use the `this` mode: `Borrow`/`BorrowMut` even for Copy types,
  `Move`/`Copy` for an inferred `Owned` `this`.
- `AdtDef::ctor` may be inherited from a base class (that ctor's `this` is the base type).
- Class vtable entries are always class methods (sema synthesizes a forwarder `C.m` when a
  subclass overrides an interface default that `C` inherits). An `ImplDef` entry whose method has
  a vtable slot in the implementing class is a synthesized trampoline `C.<dyn m>` doing a
  `Callee::Virtual` call; its promise is a `PromiseWiden` of the call's when the interface's other
  implementations reject with more than the class's methods.
- `Match` in statement position has type `Unit` and arms of any type.
- Borrow-mode pattern bindings refer into the scrutinee place; when any binding moves, the
  scrutinee place is `Move`. Partial moves: `Field { mode: Move }` / `UnwrapSome(_, Move)` out of a
  struct/option local (the other fields still need dropping).
- Negative integer literal patterns: `Lit::Int` holds the two's-complement bit pattern in the
  scrutinee's width (`-1` on `i8` → `0xff`). There are no range patterns.
- `Index::index` is always `usize`. Anonymous object ADTs are generic over the type params their
  fields mention. `x == null` as a value is `Match { None => true, _ => false }`; `??`/`?.` yield
  owned values. `Map<K, V>` is the prelude class (`TyKind::Map` is unused). `ToString`/`Print`
  accept every printable type (not function or interface values).

## Async functions and promises
- `FnDef::is_async` functions (and async closures) lower to state machines per
  docs/internals/contracts/rt_abi_async.md; `ExprKind::Await` suspends. Params of async fns are
  always `PassMode::Owned` or `Copy` (sema guarantees). A compiled async call is embedded when it is
  the direct operand of `Await` and given its own task when it is the direct operand of
  `Intrinsic::Spawn`; any other call of an async function (or of a function value returning a
  `TyKind::Promise(T)`) yields a started promise: boxed, then started (hybrid promises,
  https://veltlang.com/docs/reference/async/). On native targets lowering calls the executor
  in Velt's hooks for these jobs (`schedBox`, `schedStart`; velt_vir `lower/sched.rs`); on wasm
  the runtime's `schedBox` and `schedStart`.
- `Intrinsic::SpawnHandled` (`spawnHandled(p)`, standard library only) is
  `Intrinsic::Spawn` whose rejection the caller handles itself (`TaskScope.spawn`: the scope
  fails with it). A dropped `Spawn` handle reports its task's rejection as uncaught; a dropped
  `SpawnHandled` handle drops it quietly.
- `Intrinsic::PromiseLazy` (`lazyPromise(p)`, standard library only) is its operand as an
  `Await` takes it: a call of an async function or of a function value yields its boxed promise
  not started, and the intrinsic's result is not started when it is kept as a value either. Any
  other operand is passed through. Additive (#4535).
- `Intrinsic::PromisesHandled` (`promisesHandled(ps)`, standard library only, `ps` borrowed) marks
  the promises of an array as a combinator's inputs, as `PromiseRace` does with its own: a
  rejection nobody takes is dropped quietly. Additive (#6410).
- Error and value text (standard library only; `velt/test` and `assertEq` use them):
  `Intrinsic::ErrorText` (`errorText(e)`, `e` borrowed, any type) is what an
  uncaught report writes for `e` between `Uncaught ` and the location; `Intrinsic::ThrowLoc`
  (`throwLoc()`) is that location, ` at <path>:<line>:<col>` of the last `throw`
  on the thread (std's `thrownAt`), or `""` (also when lowering emits no locations);
  `Intrinsic::Uncaught` (`uncaught(e)`, `e` moved, `never`) makes the whole report and ends the
  process with 1, as a `throw` nothing catches does;
  `Intrinsic::Inspect` (`inspect(x)`, borrowed) is `x` as Node's `util.inspect`
  writes it. Each yields an owned string.
- Catching a Velt panic that unwinds (std only, unsafe; std/lang/intrinsics/unwind.velt,
  docs/internals/design/unwinding.md): `Intrinsic::CatchUnwind` (`catchUnwind(f: () => void)
  -> usize`, `f` borrowed) is the call `velt_eh_try(code, env)` of `f`'s function value
  (`velt_vir::eh`; the backend defines `velt_eh_try`): 0 when `f` returned, else the address of
  the Velt exception object that unwound out of it. `Intrinsic::CatchUnwindAt` (`catchUnwindAt(code:
  usize, arg: usize) -> usize`, #2667) is `velt_eh_try(code, arg)` itself: `code` is an
  `fnAddress` of a function taking one pointer-sized number, called with `arg`, with no function
  value, closure environment or thunk in between (the executor in Velt's catching poll). Both
  count as `Construct::CatchUnwind` (they demand the `panic_raise` hook and make the program's
  calls get cleanup pads); neither adds a runtime extern.
- Hybrid promises: sema rejects an expression statement of type `Promise<T>` or `Promise<T>[]`
  other than a `spawn(...)` call ("floating promise"), except a `p.then` / `catch` / `finally`
  call and a statement among the root file's top-level statements. `Intrinsic::PromiseRace`
  (`Promise.race(ps: Promise<T, E>[]): Promise<T, E>`, `ps` owned) and the std-only
  `Intrinsic::PromiseAny` (`firstFulfilled`, same signature: the first to fulfill, or
  the last rejection). `Promise.allSettled(ps)` and
  `Promise.any(ps)` are `Call { Def(promiseAllSettled / promiseAny, [T]) }` of the prelude's
  async functions (std/prelude/promise.velt), so a directly awaited `Promise.any` throws its
  `AggregateError` like any async call. `new Promise<T, E>(arrow)` is a `Call` of the prelude's
  `promiseNew` (an executor without a `reject` parameter too) with two more arguments: the compiler-internal
  `Intrinsic::SourceLocation` (no arguments; lowered to the `"path:line:col"` string of its
  span) and a `bool` literal, true when the `new Promise` is the direct operand of `Await`.
  `Promise.withResolvers<T, E>()` is `Call { Def(promiseWithResolvers, [T, E]) }`.
- A promise used where a promise type with a wider error type is expected (`Promise<T>` or
  `Promise<T, E1>` where `Promise<T, E2>` is expected, every error of `E1` allowed by `E2`) is
  `Call { Intrinsic(PromiseWiden), [p] }`, `p` owned, typed as the expected promise type. The
  wrapper is lazy; used as a value (not awaited or spawned right away), it starts `p`.
- A `Promise<T>` used where a `Promise<unknown>` / `Promise<any>` (or a `Promise<undefined>`
  where a `Promise<void>`) is expected is `Call { Intrinsic(PromiseSame), [q, p] }`, both
  owned, typed as `q`: `q` is `p.then` converting the value (on a temporary holding `p`), and
  `p` the temporary itself. `q` is `p` for identity and rejection reports (rt_abi_async.md
  §1.3, #1682); used as a value, it starts `q`.
- `async main` → `velt_main` runs it as the root task: std's hook `schedBlockOn`
  (std/lang/hooks/sched.velt) natively, `schedHostMain` on a JS host, `schedBlockOn` on
  other wasm targets (velt_vir `lower/entry.rs`).
- std wraps rt I/O with `declare async function` externs (`ExternFnDef::is_async`); rt results
  use `IoResult` layout = Velt `struct { code: i32; message: string; value: T }`.

## The prelude and per-instantiation constants
- The prelude (`std/prelude/*.velt`) is ordinary Velt code; methods in `extend` blocks are
  `Def::Fn`s whose `self_ty` is the extended (possibly builtin) type.
- `Intrinsic::HoldsNull` (`holdsNull(probe)`, std only) is a constant per
  instantiation: whether the probe's type is an option once substituted, so that a generic
  `T | null` is `T` itself, or a type whose values may be a view of a nothing ("A nothing in a
  slot"; velt_vir `FnLower::holds_nothing`), as a `T | null` holds that nothing as its own. `Intrinsic::NullAs` (`nullAs<T>()`, no arguments, type `T`) is that `T`'s `null` (a view of
  it for the second); std calls it only where `HoldsNull` is true (lowering of any other `T`
  is a run-time internal error). Lowering evaluates a condition built from `HoldsNull` with `!`,
  `&&` and `||` itself (`const_cond`): an `if` lowers only the branch taken and `&&` / `||` only
  the operand that decides, so the code of an instantiation for which the test is false is the
  code without it (std/prelude/map.velt: a `Map` whose `V` excludes null keeps its VIR).
- `x!` of a `T | undefined` (or `| null`) of a type parameter `T` asks
  `HoldsNull(T) || HoldsDynamic(T) && MayHoldPrimitive(T)`, a constant per instantiation: where it
  is true (`U | undefined`, `unknown`, `any`) a missing value is `T`'s own nothing, else a stop. The
  match is that of any other `x!`, with the constant in its last arm and in the guards of the arms
  it adds (`param_present.rs`, #5862).
- `Intrinsic::IsObject` (`isObject(value)`, std only): is `value` an object or a function and not `null`,
  as `typeof` tells, in generic code that makes no `any` of it? A constant where the type tells.
- `Intrinsic::IsExactClass` (`isExactClass(value)`, std only, `value` of a class type `T`): is
  the object of `T` itself, not of a class that extends it? When no class of the program extends
  `T` it is a constant `true`, taken like `HoldsNull` (`const_cond`; the value is not evaluated),
  so the branch for a subclass's objects is not lowered and such a program keeps its VIR.
  Otherwise it is one compare of the object's class id with `T`'s own (class_test.rs). std's
  built-ins use it where JavaScript's specification calls a method a subclass may override
  (`RegExp`'s `exec`, std/text/regex/regexp.velt): their own objects keep their own code.
- Array methods on a proxy (issue #2424): `Call { Intrinsic(AnyMethodCalled), [Lit(Str(name))] }`,
  std only, is a constant of the program, taken like the tests above: can the array method `name`
  be called through `any`? True when a call through `any` names it or a computed key, or when the
  program can hold a method under another name, which a `call`, `apply` or `bind` of one needs
  (`Program::array_methods_open`, velt_sema's `proxy_method_values.rs`). An `AnyCall`
  slot likewise compares only the names the program calls; lowering starts from
  `Program::any_call_names`, those in its own code. Those in `Program::read_first` are read before
  the call's arguments, where these run code (velt_sema `read_first.rs`, velt_vir
  `any_call_field/first.rs`). `Call { Intrinsic(AnyIsList), [x] }`, std only,
  is not a constant: a comparison of the descriptor of the `any` `x` with the table of `any[]`.
  `Call { Intrinsic(AnyProxyTarget), [x] }`, std only, likewise compares it with the table of
  `Proxy`: the proxy's target (`Proxy[PROXY_TARGET]()`, an owned `any`) when it is one, else `x`
  shared (always `x` in a program without `Proxy`).
  `Call { Intrinsic(AnyZeroSign), [x] }`, std only, is not a constant either: `1` when the `any`
  `x` holds a number that is `0`, `-1` for a `-0`, `0` otherwise. A comparison of its descriptor
  with `number`'s table and of the value's bits, inline; another number type goes through its
  descriptor's number slot.
  `Call { Intrinsic(StdUsed), [Lit(Str(name))] }`, std only, is the same kind of constant: is a
  `Call { Intrinsic(NoteStdUse), [Lit(Str(name))] }` in code the program reaches?
- Type predicates on a type parameter (issue #1251): `if (g(x)) A else B`, where `g` is a type
  predicate `v is P` whose `P` has only primitive members and `x` has the type of a type
  parameter `T`, has the condition `Logical { And, g(x), Call { Intrinsic(MayHoldPrimitive),
  [x] } }`. So has a condition that holds only for a primitive as it is written: `x === null`,
  `typeof x === "string"`, `typeof x !== "object" && typeof x !== "function"`, and those joined
  with `!`, `&&` and `||`, but only where `A` calls its own function with a type made of `T`
  (sema `primitive_tests.rs`). `MayHoldPrimitive` is a constant per instantiation: `false` when `T` is a struct,
  class, object type, array, tuple, map or function type. Where it is `false`, the `if` evaluates
  `g(x)`, stops with a `TypeError` if that returned `true` (the predicate was wrong), and runs
  only `B`; `A` is not lowered for that instantiation (a generic function that calls itself as
  `signal({ value: x })` in `A` has finitely many instantiations).
- Text of a type parameter (issue #1462): `String(x)`, a template part `${x}` and a string
  `+` operand `x` of the type of a type parameter `T` are `If { cond: Call {
  Intrinsic(HoldsDynamic), [Call { Intrinsic(NullAs), [] }: T] }, then: <x converted to any,
  written as `String(x)` (the hook `anyString`) or a template part / `+` operand of an
  `any` writes it>, els: Call { Intrinsic(ToString | TemplateToString), [x] } }`, each branch
  with its own copy of `x`. `HoldsDynamic` is a constant per instantiation: `true` when `T` is
  `any`, `unknown` or `object`, or an array, tuple, union or nullable type holding one; a `+`
  operand tests `HoldsDynamicOrClass` instead, also `true` for a class (its `valueOf()` comes
  first). The probe is never evaluated. Lowering evaluates it like `HoldsNull` (`const_cond`),
  so each instantiation lowers one branch, and the others the code they had without the test.
- A value of a type parameter passed for a union parameter with that type parameter as a member
  (issue #1456; sema `param_member.rs`): the argument `Variant { [x] }` (or `WrapSome(x)`,
  `WrapSome(Variant { [x] })` for an option), `x` a variable or field path, is `If { cond:
  HoldsDynamic(NullAs: T), then: <x converted to any and routed to the member whose test it
  passes, as an `any` converted to the union is>, els: <the wrap> }`. The routing reads `x`
  once per test and converts it once in each arm (no temporary); where the wrap moves `x`,
  every arm moves it. Lowering's drop-flag scan (`FlagScan`) looks only at the branch the
  instantiation takes, and `velt_sema::effects::routed_wrap` gives the effects of such an
  argument as the wrap's.

## Async closures, locks and JSON
- An async fn's `FnDef::ret` is the body's return type `T` (the call's type is `Promise<T>`).
- `spawn` accepts a promise value or an async closure. Promise errors: see "Errors" below.
- `Mutex<T>` is the prelude struct `{ lock: u64; value: T; suspects: u64 }` (std/prelude/sync.velt);
  `m.with(f)` is `Intrinsic::MutexWith`, which calls `f` with the value by reference.
- `JsonError` and `JsonValue` are the prelude's classes, found by qualified name. Optional fields
  are `T | undefined` fields (`T | null | undefined` for `a?: T | null`) with an `undefined`
  default (#930).
- **`FnDef::let_go`** (#7455): pairs of the span of a call given to `spawn` (its first argument) and a
  local that no path uses after it, a pattern's hidden one too.
  Lowering releases these locals once the call's operands are evaluated, before it hands the call over,
  in a program with a closure to report; one in a cell (`LocalDef::boxed`) stays, and the transfer is
  told of it (`xferDone`). The move pass finds them (`moves/going.rs`).
- An async closure clones its owned captures into each promise it creates (it may be called many
  times, e.g. as an HTTP handler); borrowed captures are read from its env. A local async
  closure (`FnDef::shares_captures`, #208: sema proved it never reaches a thread boundary)
  instead gives each promise another reference to its owned captures (a share, as a generator
  closure does), and the cell itself for a `LocalDef::boxed` capture.
- `JSON.stringify` and `JSON.parse` are std code generated per type at compile time
  (std/encoding/json/generate, docs/internals/design/source-generators.md), not HIR forms. The
  generators report the types that have no JSON form (`check.velt`, `parse_check.velt`): std
  types that keep private state, and for `JSON.parse` maps without `string` keys, unions whose
  members a document cannot tell apart and types with private fields. `JSON.stringify` writes a
  `Map`, `Set`, `WeakMap` and `WeakSet` as `{}`, as Node does.

## Loops
- `StmtKind::ForOf { consume: true, .. }`: `for...of` over an owned temporary array (a call
  result, `await …`, an array literal — never a place) of non-Copy elements. `iter` is lowered
  as an owned value; `binding` is an owned pattern (`UseMode::Move` bindings, as in `let`), and
  every element is moved into it in order. When the loop is left early (`break`, `return`, a
  throw) the elements not reached yet are dropped; then the buffer is freed without dropping the
  elements that were moved out. `consume: false` is the borrowing loop (elements borrowed, or
  copied when Copy). `share_elems: true` (only with `consume: false`; set by the exclusive-access
  check when the body may replace, remove or move what a borrowing binding refers to, such as
  `xs[i] = …`): each `UseMode::Borrow` binding takes a share of the part it binds, owned by the
  iteration, so the old element stays alive while the binding does, as in JS.
  `elems_stay: true` (only with `consume: false`; set by the exclusive-access check): the
  elements are class instances and the body removes or overwrites no element of any array that
  may hold them (`xs[i] = …`, `pop`, `truncate`, `length = …`; `push` is fine) and runs no code
  of the program (no call but intrinsics that run none, no constructor, no `await` or `yield`,
  and no drop that may run a `[Symbol.dispose]()`: no local of a type that may have one is
  assigned, bound or moved). A loop that holds its own reference to the array may then bind each element without a share:
  that reference keeps the elements alive.
- Cursor locals (`LocalDef::cursor`, set by the exclusive-access check): a `let` of a class type
  (or `C | null`) in a function without captures whose every initializer and assigned value is
  `null`, a param (one the body never assigns nor moves elsewhere), or a borrowed place reached
  from such a param or from the local itself (`p = p.next`), in a body that writes no field or
  element of a non-scalar type and runs no code of the program (as for `elems_stay`). Everything
  it can point to is then kept alive by the params. Its `Let` initializer and assigned values are
  borrowed places (`UseMode::Borrow`; an owned param moved into it is borrowed instead and
  dropped by the frame, so only one whose type can run no `[Symbol.dispose]()`, which would run
  later than at its last reference), its other uses that would move it are `Intrinsic::Share` of it,
  and lowering never drops it: assignments are plain pointer copies. A by-reference `const` of a
  class instance (`LetPat` binding by `UseMode::Borrow`, `const cur = queue[head]`) is marked
  too when the rest of its block writes no field or element of a non-scalar type and runs no
  code of the program, in a function without closures: lowering then takes no share of it even
  through a counted object or array. So are the names a pattern of a `const` or of a `for...of`
  binds by `UseMode::Borrow` (`const { name, list } = CFG`), of any type, when the rest of the block
  or the body also writes no string and grows no array of non-scalars; otherwise lowering gives each
  name a share of its own, unless it can prove that nothing writes a field on the way to its part:
  no code of the program does once others may see the object, or neither the function (the body of
  the loop) nor what it calls does; code it can't see through may write anything (`velt_vir`
  `lower/replaceable.rs`, `ctor_writes.rs`). A binding by `UseMode::BorrowMut` is one whose part of
  the value the rest of its block may change through the value itself (`const { name } = o; o.name =
  v`, `ownership/exclusive/pattern_borrow.rs`): it refers to a share of its own. The check reads the
  whole function (a `let`) or the rest of the block (a `const`): one call anywhere in it, a
  `console.log` included, leaves every variable counted.
- `for...of` over an iterable (a type with `[Symbol.iterator]()`, docs/internals/design/
  iteration.md) has no HIR form of its own: sema emits a `Block` with `let <iterator@N> =
  src[Symbol.iterator]()`, a `<open@N>` flag and a `Try { finally }` around a `While` that calls
  `next()`, binds `value` and runs the body; the `finally` calls `return()` when the body was
  left early (a direct generator call has its own form, "Generators"). `StmtKind::ForOf` stays
  the array loop. Locals named `<…>` are compiler-made.
- Exclusive access (https://veltlang.com/docs/reference/memory/) is checked by sema; lowering relies
  on it for VIR parameter attributes (vir.rs invariant 9, `noalias` etc.).

## Generators
(https://veltlang.com/docs/reference/functions/ "Generators", docs/internals/design/iteration.md §3)
- `FnDef::is_generator`: a `function*` / `*name()`. `FnDef::ret` is its declared result —
  `Generator<T, E>` (the prelude class `std/prelude/iter::Generator`), `Iterator<T, E>` or
  `Iterable<T, E>` — with `E` = `FnDef::throws` (or `never`); `T` is the yield type. A call of
  it (`Callee::Def`, also through `FnRef` values and vtables) has type `ret`, never throws, and
  only creates the generator; lowering builds a `Generator` object and, for an interface
  `ret`, the interface value of it. Params are `Owned` or `Copy` (methods: `this` too), as for
  async functions.
- `Generator<T, E, N>`: `N` (`never`: none) is the type `next(value)` passes in. In the body:
  `Call { Intrinsic(Yield), [v] }` (`v: T` owned, type `Unit`) is `yield v`; in a generator
  with an `N` whose value is used, the call has type `N` and may have a second argument (owned,
  evaluated only when resumed by a `next()` without a value: `undefined` as an `N`; without
  it such a resume panics). `Return(None)` ends the generator (no `Return(Some)` occurs);
  `yield* src` has no form of its own: a `Block` expression holding the desugared `for...of`
  that yields each value or, in a generator with an `N` or a program with
  `Program::generator_throw`, for a `src` of type `Generator<T, E2, N | never>`, `Block { Let
  <yield-gen@N> = src (or GeneratorEmbed(src)); If { cond: GeneratorResume(<yield-gen@N>),
  then: [While { cond: YieldDelegate(<yield-gen@N>), body: [] }] } }`. Over a generator
  (a direct call, or a `Generator` value, which the loop holds as `GeneratorEmbed` holds a
  call), the loop is wrapped in `Try { body, finally: [If { cond: GeneratorClosing(), then: [If {
  cond: GeneratorReturn(g) == 1, then: [Return(None)] }] }] }`: closing the outer generator there
  closes `g` first and returns where a `return` in `g`'s `finally` ended that close (`return(v)`
  through `any` then gives `undefined`, as JavaScript's `yield*` passes on the delegate's
  result). `g` may be held elsewhere: a drop of the outer generator closes it only with its last
  reference. The wrapper stays in a program that calls `return` through `any`
  (`Program::any_call_names`) or that has a `yield*` of a generator that is no direct call
  (`Program::closes_delegates`): elsewhere the loop is as above (sema `delegate_close.rs` undoes
  the wrapper once every body is checked). In a program with `closes_delegates`, leaving a loop
  over an embedded generator closes it as `return()` does, not as a drop. With
  `Program::generator_throw`, a `Yield` or `yield*` inside a `try` with a `catch` may throw an
  `any` (what `throw()` passes in), and the catch types include it. No
  `finally` block of a generator contains a `Yield` or a `Break` /
  `Continue` whose target loop is outside it (sema).
- The `Generator` class's methods (prelude) use `Intrinsic::GeneratorResume` (`bool`, throws
  `E`), `GeneratorResumeWith` (`next(value)`; the value `Borrow`), `GeneratorThrow` (`u32`
  code, the error an `any`, `Borrow`), `GeneratorValue` (`T`, moved out; only after a resume
  returned true) and `GeneratorReturn` (close; `u32`: 0 closed, 1 closed by a `return` in a
  `finally`, 2 not closed because the body is running), each taking the `Generator<T, E, N>`
  operand `BorrowMut`. `Program::generator_throw` says whether a user module calls a `throw()`
  method; without it lowering emits no code for errors thrown in.
- `for...of` over a direct generator call (`gen(a)`, or the generator `[Symbol.iterator]()`
  method it would call) is `Block { Let <generator@N> = Call { Intrinsic(GeneratorEmbed),
  [call] } : Generator<T, E>; While { cond: GeneratorResume(<generator@N>), body: [LetPat
  pattern = GeneratorValue(<generator@N>), Block(body)] } }`: lowering keeps the generator's
  state in that local (the local is only an operand of the generator intrinsics and is
  dropped at the block's end, which closes it). A `GeneratorEmbed` it cannot embed (a
  generator iterating a direct call of itself) is the call's `Generator` object.
- A generator function expression (`function* (...) { ... }`, also `async function*`) is a
  closure (`ExprKind::Closure`) whose `FnDef` has `is_generator` (and `is_async`) and
  `captures`, all by value (`Owned` / `Copy`): calling the closure value creates the generator,
  whose state holds another reference to each capture (a share, not a copy: generators stay on
  their thread), and the cell itself for a `LocalDef::boxed` capture (a variable assigned after
  the capture, by either side). Its function type's result is `ret` with the
  final `E` and it does not throw.

## Async generators
(https://veltlang.com/docs/reference/functions/ "Async generators",
docs/internals/design/iteration.md §4)
- An `async function*` / `async *name()` has `FnDef::is_generator` **and** `FnDef::is_async`.
  `ret` is `AsyncGenerator<T, E>` (prelude class `std/prelude/async_generator::AsyncGenerator`),
  `AsyncIterator<T, E>` or `AsyncIterable<T, E>`, with `E` = `FnDef::throws`; a call has type
  `ret`, never throws and creates the generator (an `AsyncGenerator` object, or the interface
  value of it). The body contains `Await`s and `Yield`s; its `finally` blocks follow the
  generator rules above but may contain `Await`.
- The `AsyncGenerator` class's methods use `Intrinsic::AsyncGeneratorResume` (type
  `Promise<bool, E>`; only as the operand of `Await`, which rejects with `E`),
  `AsyncGeneratorValue` (`T`), `AsyncGeneratorReturn` (`Promise<void>`, or `Promise<bool>`:
  true when a `return` in a `finally` ended the close; only under `Await`: the awaited close) and `AsyncGeneratorDispose` (the close without awaiting, for its
  drop: a body whose cleanup would `await` is cancelled, drops only), each taking the
  `AsyncGenerator<T, E>` operand `BorrowMut`.
- `for await` has no HIR form of its own: over an async iterable sema emits the `for...of`
  protocol block with `Await(next())` and, in the `finally`, `Await(return())`. Over a direct
  async generator call it is `Block { Let <generator@N> = Call { Intrinsic(GeneratorEmbed),
  [call] } : AsyncGenerator<T, E>; Try { body: [While { cond: Await(AsyncGeneratorResume(
  <generator@N>)), body: [LetPat pattern = AsyncGeneratorValue(<generator@N>), Block(body)]
  }], finally: [Await(AsyncGeneratorReturn(<generator@N>))] } }` (the close is a no-op once
  the generator is done). Over a sync source it is the `for...of` form whose bound value is
  `Await(value)` when the elements are promises; an array of promises is a consuming `ForOf`
  (its place operand `UseMode::Move`).
- `yield* src` in an async generator is the desugared `for await` that yields each value.
  Over an async generator (a call or an `AsyncGenerator` value) its close is `finally { If {
  cond: Await(AsyncGeneratorReturn(g)) (a Promise<bool>), then: [Return(None)] } }`, as the
  sync `yield*`'s above (and, as there, only in a program that calls `return` through `any`;
  elsewhere the close awaits a `Promise<void>` as for any embedded async loop).

## Mutation inference (no `mut` in the language)
- Pass modes are inferred (https://veltlang.com/docs/reference/memory/): `BorrowMut` = the callee
  may modify the value behind the pointer; it is never assigned as a whole (reassigned non-Copy
  params are `Owned`). `BorrowMut` has the same ABI as `Borrow` for every type (aggregates by
  pointer, scalars — class objects, `Class | null`, `shared<T>` — by value); only the attributes
  differ. `Copy` params are values: lowering gives a Copy aggregate param that the body modifies
  (`LocalDef::mutable`) its own copy at entry, since borrow-ABI calls pass a pointer to the caller's
  value.
- Args of calls follow the callee's final modes: `Callee::Def` and `ExprKind::New` the def's,
  `Virtual` the vtable entry's (sema joins the modes of all methods sharing a vtable slot),
  `Dyn`/`ParamMethod` the join over the interface's default and implementations
  (implementations keep their own modes; lowering's `dyn_modes` joins them the same way).
  `Callee::Indirect` args are `Borrow` uses (the callee may still modify objects through them:
  closure params carry no no-alias or read-only guarantee).
- Params of named functions used as values (`ExprKind::FnRef`) are `Copy`/`Borrow`/`Owned` only:
  sema demotes an inferred `BorrowMut` to `Borrow` + `LocalDef::mutable` (direct calls still pass
  `BorrowMut` uses). For every param, `LocalDef::mutable` means the body assigns or modifies it;
  lowering never marks such a param `readonly`.
- `TyKind::FnPtr` has no mutability information: `{ params, ret, throws, rest }`.
- `TyKind::FnPtr::rest`: the last of `params` is a rest parameter (an array type,
  `(a: A, ...xs: T[]) => R`). Sema packs a call's remaining arguments into that array (and
  passes `[]` when there are none), so every call through the value passes `params.len()`
  values and its ABI is that of the same type with `rest: false`; lowering may ignore the flag.
  A rest parameter typed by a tuple is never interned: `Types::intern` spreads the tuple into
  `params` and clears `rest` (`(...a: [A, B]) => R` is `(a: A, b: B) => R`).
- `declare function` params are never inferred modified: std passes out-parameters as fresh locals.
  A host or C function (`ExternFnDef::host`, `ExternFnDef::c`) writes every buffer parameter
  not written `readonly` (and a C function its `Out` parameters): callers pass those
  `BorrowMut`.
  An argument of such a call for a `u8[]` parameter (a buffer or a path) is a `u8[]`, a value
  of a class extending `std/lang/typed_array/buffer_view::BufferView` (a typed array or `DataView`:
  the argument keeps its class type, with no conversion), or `Intrinsic::Subarray(xs, begin, end)`
  of type `u8[]` (`xs` a `u8[]` place; `begin` and `end` each an `i64`, or a `usize` when never
  negative), which sema makes only there, from `xs.subarray(begin, end)`. Lowering passes the bytes
  the view sees: for a `BufferView`, its fields `buf` (an `ArrayBuffer`, field `bytes: u8[]`), `off`
  and the byte length std's `viewBytes(v)` gives; for `Subarray`, JS's `subarray` positions in `xs`
  (#1718). A `declare host` function (`ExternFnDef::host`) does the same for its `u8[]` parameters
  (`HostTy::Bytes { readonly: false }` ones are `BorrowMut`; `readonly u8[]` ones `Borrow`); its
  `string` and `HostRef` parameters are `Borrow`.

## Generic methods
- Generic interface methods: `InterfaceDef::methods[slot]` as for any method; the method's own
  type params follow the interface's params and the implementor (`Param(n + 1 + k)`).
  `Callee::ParamMethod::method_type_args` carries their arguments; lowering appends them to
  the implementing method's owner type args (`Program::impls` entry, a generic `Def::Fn`).
  On an interface value the call is `Callee::Dyn { slot, method_type_args }` (#943; empty for a
  method that is not generic). The vtable slot of a generic method holds the address of the
  slot's *instantiation table* (a read-only static): one entry (the borrow-ABI entry of the
  implementing method at its owner args followed by the method args) per list of method type
  arguments lowering reaches through `Dyn` calls of that slot of that interface instance,
  numbered in the order lowering meets them, so every implementation's table has a list at the
  same index. A call loads the table from the slot, then the entry at its list's index. Tables
  grow while functions are lowered (the statics are emitted at the end). Only the methods in
  `Program::generic_dyn_methods` (the generic interface methods called with type arguments of
  their own through tables) have instantiation tables in their slots. Sema rejects a generic
  method that calls itself through an interface value with growing type arguments
  (`instantiation_cycles`), and carries deferred types and record keys to the methods such a
  call may run (every implementation, at each concrete type made for a generic one).
- `x instanceof C` where `x` is a base class of `C`, an interface value, or a union member of
  such a type: a `Match` whose arm pattern is `PatKind::InstanceOf(C)` (inside `Some` /
  `Variant` patterns as for any member test). It matches when the dynamic class is `C` or a
  subclass of `C` (type arguments are not compared). Lowering numbers all classes in a
  pre-order walk of the hierarchy, so `C` and its subclasses have the ids `lo..=hi`, and every
  vtable's first word (slot -9) holds the class id of its concrete type: 0 for non-classes;
  in an interface table of a class whose objects carry a vtable pointer, `u64::MAX` (read
  the object's own table, which may be a subclass's).
- A local (or a path of `readonly` fields) narrowed by such a test reads as
  `ExprKind::Downcast(read)` typed as `C<args>`. It is a place like its operand (same use
  mode, no projection of its own); on a class it is the same pointer, on an interface value
  the data pointer. Nothing is checked at run time.
- Generic class methods never get a vtable slot (an `override` of one is recorded by sema only);
  calls are `Callee::Def` on the static class. Sema rejects calls through a class that has a
  subclass overriding the generic method.

## Generic function values (#943)
A generic function type (`<T>(x: T) => R`, also a generic method signature in an object type) is
an interface value type `Dyn(I, args)` of an interface sema makes once per shape (velt_sema
`generic_fns.rs`): no fields, one generic method `#call` whose own type params are the
function type's, `args` the type params in scope it mentions. A call of such a value is a
`Callee::Dyn { slot: 0, method_type_args }` call. A value is made by `ToDyn` of a generic
closure: `ExprKind::Closure(def)` typed `TyKind::Closure(def)`, whose `FnDef::generics` are
the enclosing function's followed by its own, with an `ImplDef` whose `ty` is that
`Closure(def)`, `generics` 0, `iface_args` in the enclosing function's terms and `methods:
[def]`. Lowering boxes the closure value (its `code` is null: the closure is only called through
the table), and its vtable is per closure and instance of the enclosing function, with the
closure value's glue in the hidden slots and the instantiation table in slot 0, whose entries
call the closure's code at the enclosing args followed by the call's with the closure's env
(`ThunkKind::BoxedClosure`). Its parameter modes for `Dyn` calls are `Borrow` for the receiver
followed by the closure's declared params' (its captures excluded). Two generic function values
are the same value when the closures they box have one env (`===`, keys): a program that
compares them gives every closure an env, as for function values. A module-level generic
function used as a value of a generic function type without type parameters is a `Global` of
the module state per function and type, whose initializer is the `ToDyn` of the generic closure
calling it (a class value's encoding, "Classes as values"), so every use is one value; so is
a generic function declared in a function body, which captures nothing.

Instances (additive, #2952). A generic closure runs only through `Callee::Dyn` calls of the
generic function type it was made as, at those calls' `method_type_args`: lowering adds a list of
type arguments to a slot's instantiation table only while it lowers a `Callee::Dyn` call (glue/
generic_slots.rs, asserted in debug compilers), and a closure's `any` table (`ClosureAny`) is a
copy for an instance its table already has. A generic function value that reaches `unknown` or
`object` (holding it as `any` or `Function` is refused) comes back only by `u as G` to the type
it was made as, and a call straight through `any` is a TypeError (#924). Converted to a function
type of fixed types, it runs through the closure sema writes in the converting body, or as the
named function instantiated there. Likewise a generic method of an object type or class
(`wrap<T>`): through `any` it can be neither read as a value nor called (`a.wrap(…)`,
`a.wrap.call(…)`, an override reached through `any`: TypeError, #924), so it runs only through
calls by name and `Dyn` calls (after `a as I`), at their type arguments; an object's own type
arguments are what it was made with. velt_sema's local-async check relies on this
(`local_async::generic_closures`): a call through `any` that instantiates a generic closure or
method (#924) must change that check too.

`Program::fresh_closures` (additive) maps closures to a `FreshClosure` (`hir/fresh.rs`), for
the comparison of function values:
- `New(ty)`: each evaluation is a new function where JavaScript has one, with the function type
  of its values: the wrappers sema makes for a generic value converted to another function type
  and for a function asserted to a generic type, and a generic function's value at a type over
  the caller's type parameters. Lowering reports one it makes when the program compares or
  hashes function values of the same type as instantiated, without what it throws (also as a
  member of a union, an option, a tuple, a result or a declared struct), or compares dynamic
  values while one is held as one.
- `Several(ty)`: a generic function's module constant at the generic function type `ty` when the
  function is also a value at another type (or also instantiated at a function type of fixed
  types). Its values are one value at `ty`, so comparing them is fine; lowering reports one only
  when the program compares dynamic values while one is held as one, where it would meet the
  function's other values.
- `Converts { from, to }`: a closure sema makes to convert a function value of type `from` to
  type `to`. A `New` value converted by one counts as compared where values of `to` are.

### Function wrappers (#2688)
`Program::fn_wrappers` (additive) maps the closures sema makes around a function value to fit
another function type (velt_sema `callback.rs` `wrap`, `iface_adapt.rs` `adapt_fn`,
`generic_conversions.rs` `forwarding`: fewer or more parameters, a wider parameter, a default or
rest parameter, a dropped result, a function that doesn't throw where one may, an `any`
converted to a function type) to a `FnWrapped` (`hir/fresh.rs`), the function it stands for:
- `Local(l)`: the value in local `l` of the function making the wrapper, which the wrapper
  captures (`{ const f = value; (p…) => f(p…) }`): a function value, or an `any` holding one;
- `Fn(def, type_args)`: the module-level function the wrapper calls by name.
- `Rest(l)` (#4412, additive): a `Local(l)` whose value is a rest function `(...args: unknown[])
  => R` the wrapper calls with no arguments as a `() => R` of the same result type and error set
  (an arrow cast to a callable object type whose call takes no parameters, sigx's
  `defineFactory`; velt_sema `rest_wrappers.rs`).
- `HiddenLocal(l, entry)`, `HiddenFn(def, type_args, entry)` (#4681, additive): a `Local(l)` or
  `Fn(def, type_args)` wrapper of a function taking optional parameters or ones with defaults
  past the wrapper's type (a declared function, a function value), with a **rest entry**.
- `Hidden(entry)` (#4681, additive; not a wrapper): an arrow taking such parameters past the
  function type it is a value of (`const f: () => string = (x?: number) => …`), or a method
  value's closure whose method does, with a rest entry.
- `Entry(closure)` (#4681, additive; not a wrapper): the rest entry of `closure` (one of the
  three above), a closure of type `(...args: unknown[]) => R` (`R` and the error set the
  closure's) that captures what `closure` captures, in the same order and modes (cells too), and
  is never made as a value: its code runs on `closure`'s environment. A hidden arrow's entry is
  the arrow checked again, its parameters locals read from the rest array (`args.at(k)`, cast; a
  defaulted one's default applied to a missing argument); a wrapper's calls the function with the
  arguments passed (`args.at(k) as any`), leaving out the trailing ones not passed (velt_sema
  `hidden_entry.rs`). A call through `closure`'s own type stays a call of `closure`.
  An `any` converted to a function type in a body (`o.f as () => void`) has an entry made with its
  wrapper; the wrapper is a `HiddenLocal` with it only where the program widens a value of its type
  (velt_sema `fn_hiding/entries.rs`), else a `Local`, and nothing reaches the entry.

A conversion of a function type to one taking more parameters (none of the parameters optional
or `void`) tests the value: `{ const g = value; if IsRestWrapper(g) { const o = RestOf(g); (p…)
=> o(p…) } else { (p…) => g(q…) } }` (`Intrinsic::IsRestWrapper`, `Intrinsic::RestOf`; `q…` the
parameters `g`'s type lists), so a rest wrapper's function, or the rest entry of a closure that
has one, gets every argument, packed into its rest array, as in Node. A conversion of a `() => R`
to another `() => R2` keeps a rest wrapper one, of `(...args) => o(...args)`. The `any` apply
slot of a function type calls a rest wrapper's function, or a rest entry, with every argument
too. A program that makes a rest wrapper (or a closure with a rest entry) and tests for one gives
rest wrappers the wrapper bit and header below with kind 2 (followed as kind 0 is), hidden
wrappers kind 4 (followed as kind 0 is; 5 for one of an `any`, followed as kind 1 is) with the entry's code after the wrapped value (`{ code, 0
}`), and hidden arrows (and method values) kind 3 with the entry's code where a wrapper holds the
wrapped value and their captures after it (a root for `===`), whether or not it compares function
values; `RestOf` of a closure with an entry is `{ entry code, its environment }`, the bit kept. In any other
program no value is one, and lowering keeps only the `else` branch.

In JavaScript the converted function is the same object, so a program comparing function values
gives such a wrapper (one capturing only `l`, by move, or a named one capturing nothing; not
async) the low bit of its environment pointer (environments are aligned to 8) and an environment
`{ drop, clone, transfer, kind, wrapped value, … }`, the wrapped value a function value or an
`any` (whose table says in its class id word when it holds a function value). The glue that reads
an environment through a function value (drop, clone, share, transfer, the many-threads check)
and the wrapper's own code take the bit off; copies get it back. `===`, `Object.is`, `includes`,
`Set` / `Map` keys and function properties, also through `any` values of two function types,
follow a value with the bit to the function it leads to; values without it compare and hash by
their words. `===` of two function types converts one to the other. Programs that neither
compare function values nor write properties of functions through `any` (which needs their
identity too) give no wrapper the bit.

A `const` holding a named generic function (`const g: G = id`, also through a chain of
constants) is not one of these where a function type of fixed types is expected: sema gives the
function itself there, instantiated (`FnRef`), so the values compare equal to each other and to
`id`.

A form over the type's own parameters in its signature is `TyOp::Inline`, reduced at each call. A
rest parameter so typed (`...args: N extends K ? [] : [D]`) is an `any[]` in the method: the call
is checked against the reduced form and passes its arguments as that array. An interface whose
method mentions none of its type parameters, and whose own type parameters are bounded only by
string types, is listed in `Program::arg_free_generic_fns`: lowering keeps one list of a slot's type
arguments for all its instances. Without a rest form, one converts to any other as the same value
(`Upcast`). With one, it does where, at each position, one side is `any` or `unknown` or the target
has no members, or the target's bound lies within the source's and the rest form is one type at each
name in it. A deferred type lowering meets unreduced under such a value is a diagnostic.

## Union types
- `A | B | C` (two or more distinct non-null members) is `TyKind::Adt(d, args)` where `d` is a
  compiler-generated `Def::Enum` with `EnumDef::is_union = true`: one variant per member, in
  canonical order, each with exactly one payload (the member type); discriminant = variant index.
  Canonical form: nested unions and `| null` flattened, members deduplicated, `never` dropped,
  sorted (types without type parameters first, then by `Ctx::canon_key`, a spelling by structure
  and qualified name that is the same in every program, built-in types first in a fixed order:
  #2943), so `A | B` and `B | A` are the same `TyId`, and a union has its variants in the same
  order whatever else the program interned. The enum is generic over the type parameters its members
  mention (renumbered by first occurrence, `args` = the outer params), like anonymous object types.
  `void` members are rejected. Exactly one non-null member is that type itself (`T | null` stays
  `Option<T>`); `null` plus several members is `Option<union>`.
- Widening a member value: `ExprKind::Variant { def, type_args, variant, args: [value] }`; the
  value keeps its use mode (a borrowed place is shared by lowering, as for `WrapSome`).
  Union → union with more members, and `T | null` → `U | null`: a `Match` re-tagging each variant
  (`Variant(b) => Wider.Variant(b)`); variants ruled out by flow narrowing get an arm
  `_ => panic("unreachable union member")`.
- Flow narrowing to one member: a read of the local is
  `ExprKind::UnwrapVariant { expr: Local (or UnwrapSome(Local)), variant, mode }` — a place
  projection like `UnwrapSome` (base `Borrow`/`BorrowMut`, outer `mode` as for `Field`).
  Moving out of an `UnwrapSome`/`UnwrapVariant` chain rooted at a local moves the whole local
  (the payload is all it owns); lowering treats it like `Local(_, Move)`.
- `typeof x === "tag"`, `x instanceof C` and `x == literal` on unions are `Match`es yielding
  `bool` with `PatKind::Variant { args: [Wildcard | Lit] }` (and `None` for `null`) arms (a
  literal-type member is matched by `Wildcard`: it has one value). `typeof x` as a value is a
  `Match` yielding string literals (a constant `Lit::Str` on non-union types).
- A union converts to a type every member it can hold converts to (a union of literals to their
  base type, members to a common base class / interface): a `Match` whose arms convert each
  member (`V(m) => <m as T>`); re-tagging into a wider union may convert members the same way.
- `Print`/`PrintErr`/`ToString` of a union format the active member (top-level
  style for `console.log` args: a string member prints raw). `JSON.parse` into a union
  picks the member by the JSON value (velt/encoding/json/generate/read_union.velt); its
  generator rejects unions whose members it cannot tell apart.
- Clone/drop/eq/hash glue is the ordinary enum glue.

## Literal types
- `TyKind::Literal(LitValue)` (`"circle"`, `42`, `true`): zero-sized — lowering maps it to
  `Ty::Unit` (no bits in fields, payloads or locals; struct/variant layouts skip it). A
  literal-typed value is `Lit(Lit::Unit)` with the literal type (never a `Lit::Str`/`Int`).
- Conversion to the base type (`string`, the number type, `bool`) is explicit in HIR: sema
  replaces the value by the base-typed constant (`Lit`, `Unary(Neg, Lit)` for negatives), keeping
  a non-place operand for its effects (`Block { [Expr(e)], value: Lit }`).
- `Print`/`PrintErr`/`ToString` of a literal type (also as a struct field or a
  union member) write its value: strings raw at the top level of `console.log`, quoted `'a'` when
  nested, JSON-escaped for JSON; floats in JS number format. Eq glue is `true`, hash glue `0`,
  no drop/clone work.

## Discriminated unions
- No encoding of their own: a union of object types sharing a literal-typed field is an ordinary
  union enum (see "Union types"); the discriminant field is a zero-sized literal field of each
  member, so the member's variant index *is* the tag. (A value that is a view of an object whose tag
  the program may write through another name asks that object at each `Match`: `ObjectViews::tested`,
  velt_vir `live_tags.rs`.) Object types `{ a: T }` written in types
  are the same `AdtKind::Anon` defs as object literals of that shape.
- `x.kind == "lit"` is a bool `Match` on `x` with `Variant { args: [Wildcard] }` arms for the
  members with that discriminant; `x.kind` as a value (and any field all members have) is a
  `Match` on `x` reading each member's field (`Variant(v, [Binding b]) => b.field`, a literal
  field as its constant, a non-Copy field as `Intrinsic::Share` of it), typed as the union of the
  field types.

## Union views
- A union whose members are all interfaces with methods sharing an interface (velt_sema
  `union_views.rs`, #1410) can hold a *view*: an interface value of the union's view interface
  (an interface sema makes: the members' nearest shared interface plus every field all members
  have, readonly, typed as the union of their types; one per family of unions, the members'
  interfaces at any arguments, so a generic union's instance and sema's union of the same
  members hold the same payload type). When the program makes a view of a family
  (`w as U`: `Variant { variant: <view>, args: [Upcast(w)] }`), each union def of the family
  has one more variant, named `<view>`, after the members' (its index is the member count).
- Every match sema makes on such a union has an arm for `<view>` that does the same through the
  view interface (a field read calls the getter, converted to the type the members flow
  narrowing left give it with a checked conversion: `match` on the value or `checked_present`,
  a `TypeError` panic on a mismatch; a discriminant test compares the live value); a `switch` on
  the discriminant matches the discriminant's value (read through the view for a view), its
  slots still narrowing the union local. A union local narrowed to one member that is the object
  of a member read or call, or read where a union of its family is expected, stays the union
  (narrowed) instead of an `UnwrapVariant`, unless it holds that member because it was assigned
  to it.
- Lowering: `canon_union` leaves the `<view>` variant out of a union's member list (the family's
  unions all have it), and a match on such a union that has no arm for the variant panics there
  (`TypeError`) instead of being unreachable. Sema reports a match without a `<view>` arm and a
  narrowed `UnwrapVariant` read of such a union as not supported. Only the families an earlier
  round of checking made views of get `<view>` arms: a round that makes a view of another family
  is checked again with it, so a program that makes no view has no `<view>` variants or arms.
- An `any` converted to such a union (`x as U`, #5840; also in an array, an option or an object
  type's field) makes a view too when an object literal the program holds as an `any` has the
  members the view interface requires, by name (`Ctx::union_view_from_any`): the discriminant may
  change after the conversion. Such a view needs no shared interface, only methods alike in every
  member (its interface then extends a `Pick` of them), and the object needs the fields of one
  member: another member's field it lacks is a `TypeError` when read. The members' interface
  fields that can be written are writable in it, so that it converts to that interface.
- Lowering tries `<view>` before the members. Of a union with two or more members told apart by
  literal fields, a member takes a class instance, or an object whose own fields of those names are
  of literal types (`Glue::AnyIfaceMember`), and no other object: one that may change is the view or
  a `TypeError`, never one member for good.
- A program that doesn't compile with views made from an `any` (a use with no `<view>` arm, a write
  to a field) is checked again without them (`Ctx::without_views_from_any`): such an object is
  refused where it converts.

## switch
- No HIR statement: sema desugars `switch` (`hir/mod.rs`, sema `body/switch`) into
  - a `Match` in statement position on the scrutinee (a place; a temporary is first stored in a
    `Let`): one arm per group of labels sharing a body (`Or` patterns), the `default` group last
    as `_`; arms are `Block` expressions of type `Unit` (or `Never` when the body always
    returns / throws and the match is exhaustive). Case values are `Lit` patterns (inside `Some`
    on `T | null`, `None` for `case null`), `Variant { args: [Wildcard] }` (or `[]` for enums)
    for discriminants / `typeof` tags / literal members / enum members, and `Binding` + guard
    `binding == value` for other expressions, and for every case of an `any` or `unknown`
    (`AnyStrictEq`);
  - or, when a non-empty body falls through into another, `let <case>: i64 = match (x) { case_i
    => i, _ => default index or n }` followed by `if (<case> <= i) { body_i }` per case (the last
    body unconditionally when the switch is exhaustive);
  - wrapped in `While { label: Some(l), cond: true, body: [dispatch..., Break(Some(l))] }` when
    a `break` targets the switch (`l` is the source label or a synthesized `<switch#n>`); a
    `continue` inside it targeting an enclosing loop is `Continue(Some(label))` (the loop gets a
    synthesized `<loop#n>` label when it has none).
- Case bodies read a narrowed scrutinee local through `UnwrapVariant` / `UnwrapSome` as in any
  flow narrowing; a local narrowed to no member (e.g. in the `default` of an exhaustive switch)
  reads as a `Never`-typed `panic` call.
- Lowering: a `Match` whose arms have no guards and select only by tag / integer
  (`Variant { args: [Wildcard | Binding] }`, `Lit::Int`, `Or` of those; a final `_` / binding
  arm is the default) dispatches through one VIR `Switch` terminator on the tag (`u32` field 0 of
  a tagged enum), the discriminant of a numeric enum, or the integer.

## Enums
- `Def::Enum` without payloads: numeric enums (`VariantDef::discriminant` as written or
  auto-incremented) and string enums (`VariantDef::str_value: Some(s)`, discriminant = member
  index). Both are represented by their `I64` discriminant. A string enum prints, formats and
  `JSON.stringify`s as its string; converting it to `string` is a `Match` yielding the strings.
  Payload variants exist only in compiler-generated enums (unions).

## Errors
In a program every error is of the class `Error` ([design](../design/errors.md)): `throws` is
`Some(Error)` or `None`, a catch local is an `Error`, and whether a function's code has a place for
an error is velt_vir's `can_throw`. The rules below for unions and other classes hold for std's own
functions with a written clause.

- `FnDef::throws` is the function's error type: one type, or a union (canonical, see "Union
  types") when several can be thrown. It may mention type params (`function run<E>(f: () => T
  throws E): T throws E`); after substitution, `Some(Never)` — or a union whose members are all
  `Never` — means the instance does not throw. A throwing function returns `Result<ret, E>` at
  the VIR level (`TyKind::Result` is lowering-internal: sema never produces it). Calls of
  throwing functions are ordinary `Call`s: lowering checks the result and branches to the
  innermost enclosing `Try` handler, or propagates (sema guarantees the enclosing fn then throws
  a superset). `throw e` is `ExprKind::Throw`.
- **Widening**: an error reaching a handler (a `Try`'s catch local, the function's own error
  type) has the thrower's type — `throw e`'s operand type, the callee's `throws` (substituted),
  the `FnPtr::throws` of an indirect call, a promise's `E` at `await` — which is the handler's
  type, a member of it, a union whose members are all members of it (re-tag), or a subclass of
  a (member) class (a no-op upcast). Unions built by substitution may nest (`E | A` with
  `E = B | C`); members are searched recursively.
- `StmtKind::Try` catch local: its type is the union of what the body throws (`Never` when
  nothing can be thrown: the handler is dead code). A binding-less `catch {}` gets a synthesized
  local (named `<caught>`) when something can be caught, so a `None` local means nothing is.
- Function values: `TyKind::FnPtr { throws }` is the error type of calling the value (`Never`:
  it does not throw); `Callee::Indirect` calls use the Result ABI accordingly. A closure's
  `FnDef::throws` equals its `FnPtr::throws` (sema fixes it when the closure is created). A named
  function's `FnRef` type may allow more than the def throws: its function-value entry converts
  (wraps `Ok`, widens errors). For an async function type the call does not throw: `throws` is
  `Never` and the error is the result promise's `E`.
- Dispatch groups share one error type: every method in an interface slot (its default and all
  implementations) and in a vtable slot (the base method and all overrides) has the same
  `FnDef::throws`, with no type params, so `Virtual` / `ParamMethod` calls use any member's —
  except in a promise slot (`InterfaceMethodDef::promise`: the interface method returns a
  promise that carries the group's errors): its members are async, or synchronous with no
  `throws`, and a call through the slot never throws. A `Callee::Dyn` call throws
  `InterfaceMethodDef::throws` (in the interface's type params) substituted with the `Dyn`'s
  type args. That type may mention the interface's params when the interface method's `throws`
  clause does (`next(): IteratorResult<T> throws E` in `Iterator<T, E>`); each member's
  `FnDef::throws` is then that clause with the interface args of its implementation
  (`implements Iterator<string, IoError>`: `IoError`), so the members of one slot agree per
  interface instantiation, which is all one vtable holds. A generator method (`is_generator`)
  is no member: its call never throws, and its `FnDef::throws` is its own `E` (the `E` of
  `ret`), so a slot's members may be generators with different `E`s (`[Symbol.asyncIterator]()`
  of `AsyncIterable<T, E>`, whose result type carries `E`).
- Promises: `TyKind::Promise(T, E)` resolves to `T` or rejects with `E` (`Never`: cannot reject).
  An async fn's call has type `Promise<ret, throws>`; `await` of a direct call checks the child
  state's `Result<T, E>` (result region at offset 0), and a promise *value* (heap future) holds
  its result at `+16` as `Result<T, E>` when it can reject, else `T` — also for spawned tasks'
  join handles and the value form of `Promise.all` (which settles to `Result<T[], E>`: the first
  rejection, as soon as it happens). A `spawn(...)` in statement position (its handle is dropped
  at once) reports a rejection as uncaught. In a program that may hold as `any` a promise that
  rejects, the promises of each value type in `Program::any_rejecting` (those inside the types an
  `any` is converted to, #5937) are one type, `Promise<T, any>`, whatever they reject with: the
  object an `any` holds is of the type it is cast to and stays that object. Sema replaces them in
  the finished program (`throws/one_promise.rs`, with the types that differ only in `readonly`), lowering
  in the instances of generic code (`promise_payloads.rs`), where the async functions that make
  them leave a `Result<T, any>` too; an `any` error that reaches a `catch` or a function of a
  narrower error type goes on as that type (`awaited_reason.rs`). A type parameter among them (a
  cast in a generic function) stands for every type. The futures the executor makes itself
  (`sleep`, `promiseAt`, the async externs) leave a plain `T`: awaited in place they are read as
  such, elsewhere wrapped (`foreign_promise.rs`). Another program has none of this.
- `Intrinsic::Attempt` (`attempt(f)`): see `hir/intrinsic.rs`; lowering calls `f` with the Result
  ABI and converts `Ok(v)` / `Err(e)` into the call's type by widening (`T | E`), or `null` / the
  error for `E | null`.
- `using x = e; rest` of a class value with a `[Symbol.dispose]()` hook is
  desugared by sema (`body/using.rs`, #3902): `rest` is a `Try` whose `catch` keeps the error
  leaving it (rethrown with its own type, or wrapped with the hook's as a `SuppressedError`, of
  std/lang/suppressed_error, which the parser imports as `__SuppressedError` into a module outside
  std with a `using` declaration) and whose `finally` disposes when nothing was caught. The
  cleanup is `if (isUnique(x)) { try { x[Symbol.dispose]() } finally { dropDisposed(x) } }`:
  the hook is an ordinary method call (`Direct` or `Virtual`), so its error is the enclosing
  code's, then `Intrinsic::DropDisposed` (additive), which drops the object without the hook and
  leaves `x` `null` (the `catch` and the `finally` each hold a cleanup, so it borrows `x`). Where
  something else may hold the object (`using x = o`, `kept.push(x)`, a closure over `x`), its class
  is in `Program::disposed_explicitly` (below, #7738), for whose objects `isUnique` lowers to
  `true`: the hook runs at the scope's end whoever else holds the object, and `dropDisposed` leaves
  one another reference holds with a drop that doesn't run the hook again. `await using` has
  the same shape around `await x[Symbol.asyncDispose]()`.
- An explicit `x[Symbol.dispose]()` of a class object (outside generators, #4920) is
  `{ const t = x; try { t[Symbol.dispose]() } finally { dropDisposed(t) } }`, `t` a soft move
  of `x` (a share where `x` is used again or cannot be moved from). Its class is in
  `Program::disposed_explicitly` (additive), which lowering treats as a class whose hook may keep
  `this`: the hook runs at the call, and an object another reference holds lives on with the
  drop that doesn't run it again. In a generator it is `{ const t = x; }` with `x` moved: the
  value is dropped there.
- Uncaught errors in `main` (or a detached task) print `Uncaught `, the error's text (what
  `Intrinsic::ErrorText` gives: `Bad [Error]: bad 3` for an error class, a string raw, another
  value as `console.log` shows it) and the throw's location to stderr, and exit 1.

## Sharing ([semantics.md](../design/semantics.md#which-types-are-counted))
- `Intrinsic::Share(place)` (place borrowed, result owned, same type): another reference to the
  same value — what JS does when a value is assigned, passed on or stored again. Sema emits it
  wherever a non-Copy place of a *shared value* (`Ctx::is_shared_value`: everything that is not
  Copy and holds no promise) would be moved but is used again or cannot be moved from (a
  borrowed param, an array element, a class field, a capture, a by-reference `const` whose place
  the block replaces); implicit copies (spread fields, interface field getters, discriminated
  field reads, async-call arguments used again) are shares too. `Intrinsic::Clone` is a deep copy
  (`x.clone()`, and in async closures for their captures, which several threads may read); a
  class's own `clone()` (no params, returns the class) is what a deep copy of it calls.
  `Intrinsic::Transfer(value)` (written in std only, value owned, result owned, same type): the
  value made safe for another thread like a `spawn` argument — moved where nothing else
  references it, deep-copied where it is still shared (std/prelude/promise.velt settles promises
  with it; sema wraps the values a `Mutex.with` callback stores across the lock in it,
  velt_sema ownership/locked).
  `Intrinsic::NeedsTransfer(value)` (std only, value borrowed and not read): a constant `bool`,
  whether `Transfer` of a value of that type has anything to do (it can reach a counted object).
- `Intrinsic::ArrayMove(dst, d, src, s, n)` and `Intrinsic::ArraySetLen(xs, len)` (std only,
  std/lang/sort/stable.velt): the bits of `src[s..s + n)` copied into `dst[d..d + n)` of a different
  array (both ranges bounds-checked; nothing dropped, nothing shared), and a length change that
  neither drops nor initializes (growing the capacity when it is smaller). They bypass
  ownership: the std code keeps every element owned by exactly one array, cuts stale copies off
  before an array is dropped, and keeps the elements out of any array a callback could reach
  through an alias while it runs.
  `Intrinsic::ArrayCopyBytes(dst, d, src, s, n)` (std only, std/half/bytes.velt): the bytes
  `src[s..s + n * size(T))` of a `u8[]` copied as the bits of `dst[d..d + n)`, a different array
  whose element type is a number type or `bool` (both ranges bounds-checked; one memcpy, in the
  target's byte order). Sema rejects any other concrete element type; a generic instance whose
  element owns something is an ICE in lowering.
  `Intrinsic::ArrayReserve(xs, extra)` (sema's array spreads): room for `extra` more elements,
  the buffer reallocated to exactly `len + extra` when the capacity is smaller (no doubling).
  `Intrinsic::NeedsDrop(value)` (std only, value borrowed and not evaluated): a constant `bool`,
  whether a value of that type owns anything dropping it releases (lowering's drop glue). A bit
  copy of a type that needs no drop is an independent value, so the stable sort copies such
  elements instead of moving them.
  `Intrinsic::ModuleStateUsed()` (std only, additive, #2744): a constant `bool`, whether the
  program has module state (`Program::module_state`) or writes through `any` (a function's
  properties are module state), so that its tasks may take the module lock.
  `Intrinsic::ArrayZeroed(n)` (std only, additive, #2196 track K): `arrayZeroed<T>(n: usize)`,
  `T` a number type: an owned array of `n` zero elements, length and capacity `n`, which
  generated code grows and frees as any array. Past the length limit it stops as
  `ArrayWithCapacity` does. In a build whose generated code allocates through std's heap hooks
  its buffer is std's zeroed allocation (the lowered hook `heapAllocZeroed`, mimalloc's
  `mi_zalloc`, whose fresh pages need no write); elsewhere the runtime's allocation and a
  `MemSet`. `Buffer.alloc` and every typed array's buffer are made with it.
  `Intrinsic::StrFromWords(w0, w1, w2)` (std only, unsafe, additive, #2196 track K):
  `strFromWords(w0: u64, w1: u64, w2: u64)`, the owned string whose value is the three words, in
  any form (rt_abi.md "Strings"): a heap or slice form takes over one reference to its buffer,
  which its drop gives back. Lowering assigns the words to a fresh owned temporary; no call.
  `Intrinsic::StrStoreWords(s, w0, w1, w2)` (std only, unsafe, additive, #2196 track K):
  `strStoreWords(s: Mut<string>, w0, w1, w2)`, the words stored as `s`'s value in place, the old
  value not dropped (the caller gave its reference back or moved it into the words). The words
  are evaluated first and `s`'s place taken last, as for `StrbufPushAsciiWords`; no call. std's
  string core makes and updates heap strings with these two (a builder's length after a copy,
  its buffer after growth).
  `Intrinsic::FieldLeftUnset(f)` (std only, additive, #4226): `fieldLeftUnset(x.f)`, `f` a field
  read (sema refuses anything else): a `bool`, whether the field is one a constructor may leave
  unset (`Program::unset_fields`, as lowering tests its reads) and its slot holds nothing (its
  first word is zero, as `Intrinsic::FieldUnset` tests it). The field is not read. For every other
  field it is a constant `false` and nothing is emitted. The code velt/lang/equal generates
  compares such fields with it, so `deepEqual` and `toEqual` read an unset field as `undefined`.
  `Intrinsic::SpreadLen(xs, text?)` (additive, #4320): emitted only by sema's array spread
  (`[...xs]`, `body/expr/spread_array.rs`) for a source array's length, which it sizes the
  result by, and by `Array.from` (`body/consume.rs`): lowered as `ArrayLen`, but where `xs` is
  the immortal `undefined` box of an unset array field (velt_vir `lower/undefined_array.rs`) it
  stops with Node's `xs is not iterable`, naming `xs` where it is a variable or a field of one.
  `text`, a string literal, is Node's text where sema knows it from the syntax: a spread of a
  call (`f is not a function or its return value is not iterable`), a spread into a rest
  parameter (`xs is not iterable (cannot read property undefined)`, `f(...) is not iterable
  (...)`), `Array.from`'s source. Of type `void` (`Array.from`) it is the stop alone, and nothing
  where `xs` can't be the box.
  `Intrinsic::MayBeUndefined(xs)` (additive, #4320): `xs` an array path (a variable or a field
  of one, read again without running code), a `bool`: whether `xs` is the immortal `undefined`
  box of an unset array field (velt_vir `lower/undefined_array.rs`). Sema emits it where the
  types fold a test of an array value (`typeof`, `=== undefined`, `== null`, truthiness, `??`,
  `||`, `Array.isArray`, `body/expr/maybe_undefined.rs`), as `mayBeUndefined(xs) ? <undefined's
  answer> : <the fold>`. Lowering compares the array's data pointer with the box's mark where its
  type may hold the box, and elsewhere makes it `false` and lowers only the fold of such an `If`:
  a program without an unset array field lowers as it did without it.
  `xs` may also be a union's path (#4191): whether it has the tag of `undefined` below.
  `Intrinsic::FrameAddress()` (std only, additive, #4040): a `usize`, an address in the calling
  function's stack frame (in its caller's when inlined). Lowering takes a fresh local, stores 0
  in it and casts its `AddrOf` to the result, so the local lives in memory in that frame; no
  runtime call, and VIR has no new operation. std compares it with the thread's stack bounds
  (std/lang/hooks/stack.velt) to stop deep walks before the stack runs out.
  `Intrinsic::MayAlias(value)` (std only, value borrowed and not evaluated): a constant `bool`,
  whether a value of that type borrowed by a call can be reached through another reference while
  the call runs (lowering counts the type or borrows values of it inside counted objects, so
  params of it are never `noalias`). The array callback methods re-check the length after a
  callback only then.
  `Intrinsic::IsUnique(value)` (std only, std/lang/intrinsics/ownership.velt, additive: units
  codec tag 220; value borrowed and evaluated): a `bool`, whether `value` is reached by no other
  reference, so a change in place shows nowhere else (copy-on-write: velt/encoding/json's tree).
  By kind: a counted object, array or box compares its whole count word with 1, so any flag in
  it (an immortal count, a lock-set object's `LOCAL`/`STORED`, a frozen object's `RC_FROZEN`,
  the cycle collector's `BUFFERED` on a value it may trace) makes it `false`; a reference type the program never counts
  is `true` (each value has one owner); a lock-set type (readers of an `RwLock` share its counts)
  is `false` without reading a count; any other kind (`shared<T>`, strings, functions,
  interface values, plain values) is `false`. A borrow (a parameter, a captured variable) is the
  reference it borrows: `true` there means a change in place shows in the lender's variable, as
  in JavaScript; a function that must leave its caller's value unchanged takes it owned, or
  copies it. A wrong `true` would be a lost write or a race, so every doubtful case answers
  `false`, which only costs a copy.
  `Intrinsic::Truthy(x)` (compiler-internal, `x` a place of a type parameter's type,
  borrowed): a `bool`, JS truthiness of `x` (`!x`, `if (x)` in generic code), lowered per
  instantiation to the test sema writes for that type (truthiness.rs): numbers falsy at `0`,
  `-0` and `NaN`, strings at `""`, nullables at `null` or a falsy payload, unions by their
  member, enums at a `0` / `""` member, other values always truthy.
  `Intrinsic::LooseEq(a, b)` (additive, compiler-internal, both operands of one type with a
  type parameter in it, borrowed: `T`, `T | string`, `T | undefined`): a `bool`, `a == b` in
  generic code, lowered per instantiation: `Intrinsic::Same` (`a === b`) where the instantiated
  type holds no nothing, else that or both operands nothings (`null == undefined`); at
  `T = any` / `unknown`, `AnyLooseEq` (JavaScript's coercions: `1 == "1"`). Sema emits it for
  `==` / `!=` (negated) on such operands.
  `Intrinsic::FnCapturesNothing(f)` (std only, `f` a function value, borrowed): a `bool`, lowered
  to `f.env == null`. Only closures without captures and named functions have a null env (a
  program that compares function values gives every closure one but those a module's initializers make
  once, velt_vir `module_state/fixed.rs`), so true means `f` reaches no
  variable of its caller. velt_opt folds it where the function value is known (const_fields
  propagates the env constant into specialized callees); elsewhere it is tested at run time.
  The stable sort sorts a short array of elements that need no drop in place when its
  comparator captures nothing, and through a copy otherwise.
  `Intrinsic::FnMayThrow(f)` (std only, `f` a function value, not evaluated): a `bool` constant of the
  instance, whether a call of a value of `f`'s type may throw in the program (velt_vir `can_throw`).
  The stable sort keeps the order the elements came in only for such a comparator.
- Lowering's representation (counted objects, boxed arrays/objects, stabilized borrows) is its
  own business ([semantics.md](../design/semantics.md#which-types-are-counted)); it may turn a move
  out of a part of a counted value into a share.
- `Program::counted_objects` (additive): concrete anonymous object types lowering counts from its
  first pass, whether or not the code that shares them is lowered. Sema accepted an assignment
  into such an object whose right-hand side may replace it (`o.inner.v = g()` where `g` assigns
  `o.inner`, #876) because the program shares the type, so the target must be a counted object
  that keeps the object it named before the right-hand side ran.
- `LocalDef::boxed`: a variable living in a counted cell shared by the enclosing function and the
  escaping closures capturing it (set on both the enclosing local and the closures' capture
  locals, transitively). It is never moved from (sema turns such moves into shares or copies);
  its captures (any by-value mode) hold the cell; borrowed captures point into it as usual.
- `Program::assigned_objects`: the object types a field of which is assigned somewhere; such a
  type is shared as one counted object, others may be shared by copying their fields. A fact of
  the whole program, so it is a table of the program, not a flag on the definition: a
  definition's checked form doesn't depend on what other code does (#2943).
- `Program::unset_fields` (additive, #4082): the class fields `(class, field index)` that may
  hold nothing when read, because a constructor lets `this` escape its straight-line code (a
  closure made there, a method called on it, `this` handed on) before assigning them, or is a
  base constructor that does so while a subclass's own fields are unassigned. Only fields of a
  class instance, `Map`, function, interface value whose data pointer is never 0 once set (an
  interface, `object` or `Function`; #4273), `any` or `unknown` (#4285), array, tuple,
  promise, `symbol` or shared cell (#4298), union (#4191) or type parameter; each subclass's
  entry is listed too. Lowering tests an array, tuple or object type's slot only where the value is a pointer
  there: a boxed array, tuple or object type by its box pointer; an inline tuple or object type
  by its first part (at any position or depth) of a type tested so; elsewhere its zero is a
  value and the field reads it. A closure a constructor makes lets `this` escape only when it
  captures it. A boxed array field starts as the program's immortal `undefined` box instead
  (#4320): its reads aren't tested, and every use of an array that may be that box (its length,
  an element, `push`, iteration, element destructuring, a std method, printing, `any`) tests
  the array.
  A union field (#4191) with a member of a type tested so, `Box` of `string | Box`, starts with a
  tag of its own after the members' (velt_vir undefined_union.rs), which no value has: its reads
  aren't tested, a test of a member is false for it, `MayBeUndefined` asks for it, and a use that
  needs a member stops. An array member counts only where it is boxed. A union without such a
  member (`string | number`) reads its zero.
  A constructor's `this.f ??= v` / `||=` on a field of any other type, which code before it may
  have left unassigned, tests a flag (velt_sema `set_flags`): a private `boolean` field named `#f is
  set` that sema gives the class beside `f`. No store of it is in the HIR: lowering sets it wherever
  it stores `f` (velt_vir `Cx::written_slot`). `Intrinsic::FieldUnset` of `f` is its negation; no
  other read of `f` looks at it.
  Lowering tests the slot (its first word is zero, as `Intrinsic::FieldUnset` does; for an
  `any` or `unknown` its descriptor word, as its first word may hold a primitive) at every
  read of such a field, each place formed through it and each destructuring of it, but not at
  a store to it, and stops with the `TypeError` JavaScript throws there; an `any` or `unknown`
  slot that holds nothing is given `undefined` instead, which the read goes on with; a type
  parameter's field only where it is instantiated with one of those types.
- `Program::freezable` (additive, #2623): the object types (without type parameters) whose values
  may be frozen at run time: a type `Object.freeze` is given a value of that the program writes,
  or whose values reach `Object.isFrozen`, closed over the types sharing its storage (the same
  canonical type or layout). Each is in `counted_objects`; it may be weak-capable, but is never
  in a lock set (lowering makes an `RwLock` reaching one exclusive). Its counted objects carry `RC_FROZEN` (rt_abi.md "Counted objects") once frozen;
  its release compares the count without the bit, and a uniqueness test sees a frozen object as
  shared. Sema tests the mark before each write of such a type's field (an assignment, compound
  or logical assignment, `++`/`--`, and the writes `Object.assign`, `Object.defineProperty` and
  destructuring make): `if (IsFrozen(o)) frozenWriteError("f")` (`frozenDefineError` for a
  definition), std/lang/hooks/frozen.velt, Node's `TypeError`. A call of one of that file's
  functions from a user module's body throws its `TypeError` like any other error: to a `catch` around
  it, or one further up the calls, and where there is none the process ends with Node's
  `Uncaught TypeError: …` report, as for a call through `any` that holds no function (#1422). A write through `any` (`AnySet`), or through
  a record view of an object an `any` holds (`RecordViewSet`), reaches a freezable type's object
  through its write glue, which tests the mark too: the field is left as it was and the write's
  call site throws the same `TypeError` (a type a program writes only that way is
  freezable too). An `AnySet` of type `bool` (std's `anyTrySet`, the write `Reflect.set` makes) is
  `false` there instead. A key with only a getter refuses a write the same way (#6177). Of type `string`
  it is the message. The test before a typed write is
  `IsFrozen(o, true)`: `false` for a proxy with a `set` trap, which the write then runs. A trap may not
  answer `true` for another value of a key a frozen target has: Node's `TypeError` too. So does a
  write through `any` of a value that is not one of the member's type, and a call through `any` with
  an argument that is not one of its parameter's (Velt's own check: Node has no such types). The slot
  gives back `ST_REFUSED` with the message in the place of the value (of a call: of its result),
  having dropped the arguments and changed nothing, and the site throws it as a runtime fault of
  its function (`any_set.rs`, `any_errors.rs` `refusing_args`). An array, a tuple or a record of other
  element types is still taken as a view, whose values are checked when they are read. The code
  that gives a wrong value or argument back is only in a program that writes or calls through `any`
  in a `try` with a `catch` (`Program::refusals_caught`); in another the slot stops the program with
  the `TypeError`. Such a program, one whose own code freezes objects and one that has a key with
  only a getter have std's code for refused writes (`Construct::Refusals`). A write through a proxy that such a target refuses, or a `set`
  trap, throws the message std's `proxySetRefused` gives.
  `Intrinsic::Freeze(value)` (additive, units codec tag 230; `(T) -> T`, the value moved):
  `Object.freeze(value)` of a freezable type's value, the value with its mark set.
  `Intrinsic::IsFrozen(value)` (additive, tag 231; `(borrow T) -> bool`, `T` an object type):
  the mark of a freezable type's value; `false` for another object type, none of whose values
  can be frozen. Sema answers `Object.isFrozen` of other values itself (a primitive is frozen, a
  value of a frozen literal's readonly type is frozen, other values are not).
  Arrays (#3513): `Freeze` and `IsFrozen` also take an array (`T[]`). Lowering counts an array
  type `Freeze` is given a value of (velt_vir `Boxing::frozen_arrays`, from the next lowering
  pass on); its box carries `RC_FROZEN` as a freezable object does, with the same release and
  uniqueness rules, and it is never in a lock set. `IsFrozen` of another array type is `false`.
  In the freezable round, sema tests the mark before each write of an array type the program
  freezes (an element store, `length =`, and `push`, `pop`, `shift`, `unshift`, `splice`,
  `fill`, `copyWithin`, `sort`, `reverse`) and calls `frozenArrayWrite` / `frozenArrayFail`
  (std/lang/hooks/frozen.velt), which throw the `TypeError` of the first write Node's algorithm
  makes. A write through `any` tests the mark in the array's slot, which gives back the message
  `frozenArrayRefusal` has for it as `ST_REFUSED` (`any_frozen_array.rs`). No `Program` field: which array
  types are frozen is a lowering fact.
- `FieldDef::private` (additive): the field is declared `private` (in the type or the base class
  that declares it; interface fields never are). `console.log` / `inspect` leave out private
  fields of zero size (std's `runtime` markers); other `private` fields show, as in Node; `#x`
  fields never do (ES private names).
- `FieldDef::optional` (additive): the field is declared optional (`a?: T`; its type is then
  `T | undefined`, and `T | null | undefined` for `a?: T | null`), in a class, an object type or
  an interface. `JSON.stringify` leaves it out while it is absent or holds `undefined`, as
  JavaScript leaves out a missing property; `console.log` leaves out an absent field (a clear
  presence flag, below) and shows a class's optional field holding `undefined`, as Node does. A
  `null` (a present one of `a?: T | null`, or a `T | null` field that is not optional) is
  written as `null`.
- `FieldDef::weak` (additive, #3119): a class's field declared `weak T | null` with `T` a class
  (docs/internals/design/cycles.md "`weak T`"). `ty` is the read type, `T | null`; the field holds
  its target's slot in the weak core (rt_abi.md "Weak references"), not a counted reference.
  Lowering reads it as the target, retained, or `null` once the target is freed, writes it by
  taking the value's slot (the value is borrowed: sema checks it as a borrow), and leaves it out of
  the ownership graph (trace glue, the cycle and weak-capable analyses, drop chains). Sema narrows
  nothing through it and rejects destructuring it and transferring or cloning a value with one.
- `LocalDef::weak` (additive, #3119): a function's `let`, `const` or `var` declared `weak T | null`
  with `T` a class. `ty` is the read type; the variable holds its target's slot, as a weak field
  does. Its `Let` initializer and the values assigned to it are borrowed. Every read of it is
  `Intrinsic::WeakRead` with the bare `Local` as its operand (its target retained, or `null`), so
  a bare `Local` of a weak local is only that operand, an `Assign`'s place or its `Let`. Lowering
  stores 0 then the initializer's slot at the `Let`, swaps slots on an assignment and gives the
  slot up at the end of the scope. Sema narrows nothing through it. A closure's capture local of
  one is `weak` too (its reads are `WeakRead`s): a capture by value or in a cell holds the slot
  with a reference of its own, and sema refuses one crossing to another task or a lock.
- `GlobalDef::weak` (additive, #3119): a module-level `let` or `var` declared `weak T | null`
  with `T` a class, a slot of the module state (`is_slot`). `ty` is the read type; the slot holds
  its target's slot, as a `weak` local's storage does. Its `init` and the values assigned to it
  are borrowed. Every read of it is `Intrinsic::WeakRead` with the bare `Global` as its operand, so
  a bare `Global` of one is only that operand or an `Assign`'s place. Lowering stores the
  initializer's slot into the zeroed block, swaps slots on an assignment, and gives the slot up
  in the state's drop at exit (`Work::ModuleDrop` in place of the state tuple's drop glue when a
  slot is weak). Module state is used by the tasks that reach it one at a time, under the module
  lock, so the slot stays on one task at a time. Sema narrows nothing through it, and refuses
  `weak` on a module `const` that functions use.
- `AdtDef::private_fields` (additive): some field, own or inherited, is `private` (or `#x`).
  `JSON.parse` cannot build such a type: decoding does not run the constructor (the decoder's
  generator reports it, std/encoding/json/generate/parse_check.velt).
- `AdtDef::opaque` (additive): some private field, own or inherited, is declared by a std type
  (a runtime handle or other internal state: `BigInt`, `RegExp`, sockets, database clients).
  Such a type has no JSON form at all (the writer's generator reports it,
  std/encoding/json/generate/check.velt), and a base class value whose dynamic class is opaque
  (or holds an opaque value) is written as its static class. Reflection lists no entries of an
  opaque value (velt_vir `lower/any_reflect.rs`). Other `private` fields are written, as in
  Node.
- `AdtDef::declared_struct` (additive): the type is declared with `struct` (kind `Struct`,
  but not a field-only interface or a struct sema made for an interface literal or a brand).
  `Map` and `Set` keys of such a type compare (`Intrinsic::KeyEq`) and hash
  (`Intrinsic::Hash`) by content, field by field; `===` still compares it by identity, except
  for a C struct (below).
- `AdtDef::c_struct` (additive): the type is declared with `declare c struct`
  (design/c-ffi.md "C structs"), so `declared_struct` is set too. Its value has C's layout and
  no identity: lowering never counts or boxes it, and it compares by content in every mode,
  field by field, with each mode's number rule: `Intrinsic::Same` (`===`, `==`) by IEEE,
  `Intrinsic::SameValue` (`Object.is`) by SameValue, and `Intrinsic::KeyEq`,
  `Intrinsic::IncludesEq` and `Intrinsic::Hash` by SameValueZero, also when an `any` holds it.
  It is Copy when its fields are (they always are).
- `AdtDef::c_type` (additive): the type is declared with `declare c type` (design/c-ffi.md,
  a type that exists only behind `Ptr<T>`). Its kind is `Class`, but it is never an object
  with a class header: it gets no class id (`velt_vir` `class_test.rs`), no arm in a dispatch
  over the program's classes (sema's `dynamic_class_match`) and no case in a subclass
  dispatch, so a C binding std loads (a `timespec` in a clock module) changes no program's
  class ids or dispatches, whether std is read up front or on demand (#4125).
- `AdtDef::to_string`, `to_json`, `inspect` (additive): a class's `toString()`, `toJSON()` and
  `[util.inspect.custom]()` methods, own or inherited (sema's `hooks.rs`), as functions glue can
  call: instance methods with no type parameters of their own, neither async nor generators, that
  cannot throw, taking only `this` (`to_json` may also take the key, a borrowed `string`:
  `(this, key)`); `to_string` returns `string`. A user method of another accepted shape is recorded
  as its **adapter** `C.<toString>` / `C.<toJSON>`, a synthesized method of that form that calls it
  as JS does: through `Callee::Virtual` when a subclass overrides it, with the defaults of its other
  parameters, and `to_string`'s result through `Intrinsic::ToString` when the method returns
  something else. Sema reports every other shape. Lowering calls them from glue with the object as
  `this` and drops the result (velt_vir `lower/hooks.rs`): `String(x)` / `${x}` in code sema could
  not resolve (generic code) calls `to_string`; reflection on an `any` (`AnyReflect`'s hook
  operation, which std's `JSON.stringify` of a dynamic value uses) calls `to_json` with the key;
  `console.log` prints what `inspect` returns instead of the fields (a string raw, another value
  after the class name). `JSON.stringify` of a typed value writes what the class's `toJSON(key)`
  returns instead of the fields (an opaque class with one has a JSON form), passing the property
  name, the array index as a string or `""`. `to_json` and `inspect` are called on the static class
  of the value (after `JSON.stringify`'s dynamic class switch); `to_string` dispatches on the
  object's class through the adapter.
- Modifying through a pattern / `for...of` / by-reference `const` binding is allowed (JS):
  mutation inference counts it against the place the binding points into.
- `==` / `!=` on non-primitive types are `Intrinsic::Same` (JS `===`: objects — class instances,
  arrays, object literals, interface and function values — by identity; `T | null`,
  unions and tuples part by part; a `struct` by content, see below; `!=` wraps it in `Not`).
  Two members of a union that may hold one object (a class and its base class, a class or object
  type and an interface, two interfaces) are equal when they hold the same one, and hash alike
  (velt_vir `lower/glue/eq_objects.rs`), as two number members do by their numbers.
  Structural equality (`deepEqual`, `assertEq`, `velt/test`'s `toEqual`) is no intrinsic: std's
  `equalByContent` and `equalByFields` (velt/lang/equal) are generated per type by a source
  generator (design/source-generators.md). `Map` and `Set` keys compare with `Intrinsic::KeyEq`
  (`keyEq`, JS SameValueZero: `Same` with `NaN` equal to itself and `0` to `-0`) and hash with
  `Intrinsic::Hash`, which agrees with it (objects hash their identity; a type declared with
  `struct`, `AdtDef::declared_struct`, compares and hashes by content, field by field: a struct has
  no identity, #641). The key a `Map` stores (a `Set` its element) is `Intrinsic::KeyOf` of it
  (`keyOf`, additive): an owned copy whose float `-0` is `+0`, as JS stores it: in a float, an
  option of one, a float member of a union, or a `number` held by `any` / `unknown`; any other
  value is itself. A declared `struct` compares its numbers by their bits under every one of
  these; a C struct (`AdtDef::c_struct`) compares them as the operation compares numbers (IEEE under
  `Same`, SameValueZero for keys and `includes`). A C struct held in a declared `struct` compares by
  the outer struct's rule, its bits. `Array.includes` compares with `Intrinsic::IncludesEq` (JS
  SameValueZero for everything but structs: `Same`, with a number `NaN` equal to `NaN`; a struct by
  content as above). A struct whose fields are all Copy is Copy (`AdtDef::is_copy`); object types
  never are.

## ES private names

A class member declared `#x` keeps the `#` in its name: `FieldDef::name` is `"#x"` (and
`FieldDef::private` is set), a method's name ends in `.#m`. No identifier starts with `#`, so
`#x` and `x` are different members, and a class and its subclass may each have a field `#x`
(two slots with the same name; sema picks the one the code's class declares). Readers act on
the prefix: `console.log` (velt_vir `lower/glue/format_object.rs`), `JSON.stringify`
(std/encoding/json/generate/facts.velt), `Object.keys` and spread leave `#` fields out. `#m` methods
never get a vtable slot. `#x in o` reaches HIR as the class test of `o instanceof C`
(`PatKind::InstanceOf`). `AdtDef::private_fields` covers `#` fields too: `JSON.parse` cannot build
such a type. std's exported handle classes (`BigInt`, `RegExp`, `JsonValue`, `Request`, `Response`,
`Server`, `Statement`, generators, `AbortSignal`, `AbortController`, `TaskScope`, `RedisPipeline`)
keep their state in `#` fields. Handle types that are structs (sockets, files, database clients,
`Mutex`) and classes internal to a std module keep `private` fields. `AdtDef::opaque` keeps every
std type with private state, `private` or `#`, out of JSON.

## Module constant tables

`GlobalDef.init` is evaluated at each use of the constant, with one exception that sema and
lowering agree on. A **table** is a `GlobalDef` whose `init` is an `ArrayLit` (or an
`ExprKind::ConstArray`, the packed form sema makes of a large literal of non-negative number
literals, `hir/const_array.rs`, which stands for exactly that `ArrayLit`)

- of an array type whose element is `Int`, `Float` or `Bool`,
- with every element a `Lit` (`Int`, `Float`, `Bool`), a `Unary { op: Neg }` of an `Int` or
  `Float` literal, a `Cast` of an element of this list, or a `Global` whose own `init` is one
  (followed for at most 16 constants).

Sema accepts an `ArrayLit` as a whole initializer only in this form (`body::pure_init`,
`table_elem`), and never nested in another initializer. Lowering may store the elements of a
table once as static data (`velt_vir`, `table_const` folds exactly the forms above, with `as`
semantics for the casts) and read them there for three uses whose base is the `Global` itself:
`Index`, the `ArrayLen` intrinsic, and a borrowing `ForOf`. Every other use of the constant
evaluates the initializer to a new array, like any module constant. The header lowering reads
through, `{ data, len, cap: 0 }`, is local to the code of those three reads: it is never passed,
stored, boxed or handed to the runtime, so nothing can write through it or count it. An empty
`ArrayLit` is not stored. Sema also rejects every use that could modify a table, including the
ones it cannot follow (an argument of a call through a function value, or of a call that also
passes one that may modify its arguments; a move out of it, however it is named), so the new
array is never written either. The two lists must stay equal: an element sema accepts and lowering
does not fold would make the table an array built at every read.

## Reading a `shared<T>` (issue #36)

`Call { Intrinsic(SharedRead), [s] }`, typed `T`, is the value inside the `shared<T>` `s` (its
one argument, a `Borrow` place or any expression of that type). Sema emits it only where the
value is read: the object of `Index`, of a `Field` and of the `ArrayLen` / `StrLen`
intrinsics, the source of a `ForOf`, the receiver of a method of `T` that `shared<T>` itself
doesn't have, an expression converted to `T` (`coerce`: an argument, a variable, a field), and
the argument of `console.log`, of an array spread and of `Object.keys` (`FnCx::read_shared`).
`JSON.stringify` writes a `shared<T>` as its `T` (std/encoding/json/generate/write.velt).
Never for a `T` that holds an `any` or `unknown`, a `Mutex` or `RwLock`, a weak map or ref, a
promise, a function or interface value, a type parameter not bounded by the prelude's `Frozen`,
or a class with subclasses or with a `clone()` of its own (`Ctx::frozen_readable_in`), nor for a
`shared<int>` (its atomics). The exclusivity checker treats
it as a borrow of the place of `s` (`Collector::place_of`), so code that may give that place
another handle while the read is live (a `ForOf` body, a closure argument of the same call) is
refused as it is for an array. Sema rejects every write through it (`require_mutable`,
`use_mutably`) and every call that may modify it: a `BorrowMut` argument after inference, an
`Owned` or `Borrow` argument the callee modifies all the same (`FnInfo::modified_params`: a
method returning the `this` it changes, such as `fill`, a parameter it keeps and changes, an
element a loop over it changes, `Ctx::loop_roots`, through aliases, elements of elements and
closures, or a write through what a method of it returns, `st.m.get(k)!.v = 1`; the argument
is a part of the read or an element a method of it returns, `s.m.get(k)!`), a change to a
`for…of` element of it or of what a method of it returns (`Ctx::frozen_elems`) or of a
variable bound to a part of it, also through loops over those and bindings of them
(`ownership/finish.rs`), `subarray()` and `buffer` of a typed array in it
(`FnCx::frozen_buffer_view`), an
argument of a call through a function value or next to one that may modify its arguments
(`ownership/patch.rs`). Other threads read the same value at the same time, so lowering must
not touch a reference count in it either (velt_vir `lower/frozen.rs`). The call is a borrow of
the value in its box, a *frozen* value; where `T` holds no counted part (`Cx::holds_counted`)
it is read through a bitwise copy of its inline part that is never dropped. A frozen value, or
a part of one, is never counted: wherever it would be (consumed by `FnLower::consume`, kept by a
parameter that keeps its argument, shared, captured by a closure that may outlive the call,
passed through a function value, a vtable or an interface) it is a deep copy (`clone_value`)
instead. A counted one passed to a borrowed parameter of a direct call goes to the callee's
*frozen instance* (`Work::Frozen`, symbol suffix `_Z<mask>`), which treats that parameter as
frozen too; a closure literal passed with it gives that instance the closure's code, so the
callback is called directly through its own frozen instance (`frozen::KnownFn`,
`xs.some((x) => …)`). Bindings by reference into a frozen value, `for…of` elements of one and a
map loop's entries that the loop body leaves unchanged (`frozen_map_entry`) are frozen as well.
The box itself is retained for the statement (one atomic count change,
`FnLower::shared_value`, `BoxHold`) where code may run while the value or a part of it is read
in place, and the place of `s` is one such code can give another handle (a variable in a shared
cell, a module `let` some function reassigns, a field or element): the value as a call's
argument or receiver or a loop's source, and a part of it (a field, an element) that is not a
number, since such a part is passed on, looped over or a receiver where it is read. A number
read out of it is copied at once (also where a frozen operand is otherwise not held) and
retains nothing. An index that may write (`may_write`) retains the box whatever the place: it
may give the variable `s` reads another handle itself.

## `RwLock<T>` (issue #708)

`new RwLock<T>(x)` is `Call { Intrinsic(RwLockNew), [x] }` (`x` owned), typed as the prelude's
`RwLock<T>` (std/prelude/rw_lock.velt: the runtime's lock words around the value,
rt_abi_async.md §9.2). `rw.write(f)` is `MutexWith` on an
`RwLock` or `shared<RwLock<T>>` receiver, with every rule `with` has. `rw.read(f)` is
`Call { Intrinsic(LockRead), [rw, f] }` with the same shape and rules, and sema reports a closure
literal or named function `f` that modifies its parameter once modes are inferred
(`ownership/locked/read_only.rs`). Lowering takes the lock shared and runs `f` in read
mode (rt_abi_async.md §9.1).

## `ThreadLocal<T>` (docs/internals/design/atomics.md; additive)

`new ThreadLocal<T>(x)` is the prelude struct's `AdtLit` (`{ init: x }`), `T` a number type or
`bool` and `x` a literal (a `Lit`, or `Unary(Neg, Lit)`). `tl.get()` and `tl.set(v)` are
`Call { Intrinsic(ThreadLocalGet), [tl] }` and `Call { Intrinsic(ThreadLocalSet), [tl, v] }`,
whose receiver is always `Global(d)` of a module `const` initialized by such an `AdtLit` (sema
`thread_locals` reports any other). Lowering never evaluates the receiver: `d` names the value
(`velt_tls_*` externs, rt_abi.md "Thread-local values") and the literal is its starting value.

## Async context (velt/async_context; additive)

`AsyncLocalStorage` (std/async_context) keeps the current frame of the async context, an
immutable std `Frame` object, behind three std-only intrinsics:
- `Call { Intrinsic(ContextFrame), [] }` of type `F | null` (`F` the frame class): another
  reference to the current frame, `null` for the empty context;
- `Call { Intrinsic(ContextEnter), [f] }` of type `u64`, `f: F | null` borrowed: `f` becomes the
  current frame, not counted (the caller keeps it alive), and the word it replaces is the result;
- `Call { Intrinsic(ContextLeave), [prev] }`: the word `prev` is current again.

The current frame is one word of thread-local storage (`velt_tls_*`, named as a
`ThreadLocal<u64>` constant `velt/async_context::frame` would be). In a program that lowers a
`ContextFrame`, every async function's state (not a generator's, nor one whose body has no `await`:
it never suspends, so its one poll runs where it is made) holds another reference to the frame
current where the state is made, the empty context for a spawned call, whose task may run on
another thread. Its poll makes that frame current at the start of each dispatch case and gives the
replaced word back before each return and at the end of an unwind, and the machine releases the
frame where it ends (done, threw, cancelled, unwound). The word therefore never crosses threads.
A program with no `ContextFrame` lowers as before.

## `Atomic<T>` (docs/internals/design/atomics.md; additive)

`new Atomic<T>(x)` is the prelude struct's `AdtLit` (`{ v: x }`), `T` an integer type, `f32`,
`f64`, `f16` or `bf16` (their bits: load, store, exchange and compare-and-swap, no arithmetic),
`bool`, `shared<U>`, `shared<U> | null`, `string`, or a type parameter bounded by the
prelude's `AtomicValue` (sema rejects any other `T`; on a type parameter only `AtomicLoad`,
`AtomicStore`, the `AtomicRmw` exchange and `AtomicCasWeak` occur; lowering lays an
`Atomic<string>`'s field out as `shared<string>`, atomics.md "Strings"). On a `shared` word,
`AtomicRmw` is only the exchange (0), and `AtomicCas` has type `bool` (whether it swapped;
atomics.md "References"); its value arguments are moved in, and its `expected` argument may be a
`Share` that lowering reads through. A call of one of its methods is not a `Callee::Def` but an
`Atomic*` intrinsic (hir/intrinsic.rs): `AtomicLoad`, `AtomicStore`, `AtomicRmw` (with the operation
as a `u8` literal), `AtomicCas`, `AtomicCasWeak`, and the static `AtomicFence` and `AtomicSpinHint`.
The receiver is the first argument, a `Borrow` place, which lowering reads and changes where it is,
also inside a `shared` box (`SharedRead` roots go to the box, not a copy; a `Global` of a module
state slot goes to the slot: a module `const` holding an `Atomic` has one, "Module state", except a
static atomic below); every ordering is a `u8` literal (0 relaxed … 4 seqcst) that sema checked the
operation may have, with defaults placed (a compare-and-swap's failure ordering derived from the
ordering when not written). No `Share` of an `Atomic<T>` value survives sema (`atomic_copies.rs`
reports it), nor a share of a part of a `shared` value that holds one; lowering reports the deep
copies of frozen values holding one that sema cannot see, and an `Atomic` type that ends up counted.
The method bodies in the prelude (`seqcst` intrinsics) are reached only through a function value of
a method, which sema rejects too.

**Static atomics.** A module `const` (not a class's static field) whose initializer is
`new Atomic<T>(literal)` (a number literal, negated or not, `true`/`false`, or `null` for an
`Atomic<shared<T> | null>`), in the program
or in std, has no slot: it is a `GlobalDef` with `is_slot: false` and that `AdtLit` as `init`.
Lowering gives it one writable 8-byte-or-smaller `StaticData` (`mutable: Some(id)`, `id` the
`tls::stable_id` of its qualified name and value type) starting as the literal, made once, and its
`Global` is the place of that word wherever it is used: no `velt_module_state`, so no module
lock. The references such words hold are released at exit by a function `velt_main` hands the
runtime (rt_abi.md "Process statics").

## Module state

A module-level `let`, and a module `const` sema keeps instead of evaluating at each use (an
initializer that is not a constant, a function from a call, a type holding an `Atomic` other
than a static atomic; #76, #802), is a `GlobalDef` with
`is_slot: true`. `Program::module_state` lists the slots' globals in initialization order
(Node's module evaluation order) and gives the state tuple `ty` (element `i` = slot `i`'s
type); it is `None` when no global has a slot, and then nothing below is emitted. A global's
slot number is its position in that list, a fact of the whole program that the definition
doesn't hold, so a std global is the same definition in every program (#2943).
In a version of `velt dev` after the first, a slot keeps its position and a new one comes after the end
(velt_sema `closure_names/slots.rs`): `ModuleState::keys` has the order of initialization then, and `gone` the
positions whose variable is no more; `in_order` and `key` answer for both. `deferred` and `InitSlots` count
slots in the order of initialization.

- `ExprKind::Global(d)` of a slot is a place, like a field: read (a copy for Copy types),
  borrowed (`m.set(k, v)`), assigned (`Assign { place: Global(d) }` drops the old value) and
  modified in place. A use that takes the value (`Want::Move`) is wrapped in
  `Intrinsic::Share` by sema; moving a part out of it (`Field { base: Global(d) }` with mode
  `Move`) is a share too (lowering).
- Lowering emits `velt_module_state(&DESC, i) -> ptr` (on a native target std's hook for
  it) for each access to slot `i` (rt_abi.md "Module state") and projects slot `i` of the tuple
  behind it; `DESC` is `{ size, align, init, drop, names, rest }`, `init` the function evaluating
  every slot's `init` in order into the zeroed block (calling `velt_module_ready` after each),
  `drop` the tuple's drop glue, `names` the slots' names, `rest` below (null when `init` writes
  every slot). Under `velt dev` `i` is the slot's key, which rises with the order of initialization. A slot is never read from its initializer's stored data (a module constant table's
  `table_read`). `velt_main` touches the state before calling `main` (sync or async), so every
  initializer runs first, as in Node.
- A slot of the program (not std's) that no lowered function reads, and whose initializer does
  nothing but make its value, is left out (velt_vir `lower/module_state/unread.rs`): it stays zero,
  and neither `drop` nor a worker's copy looks at it. An error that only lowering finds in what
  it would have made isn't reported, as in a function nothing calls. `velt dev` keeps every slot.
- The root file's slots when its top-level statements are the entry `main` (#1438): slots
  `ModuleState::deferred..` (the root module is evaluated last, so they are the last ones).
  `init` stops before them; `main` holds `Intrinsic::InitSlots(from, to)` statements (no args,
  `void`) before the first statement after each run of them in the source, and lowering calls
  the initializer of slots `from..to` there on the block (`velt_module_block`). The
  initializer that stores the last slot reports it with `u64::MAX`. The descriptor's `rest`
  initializes slots `deferred..` for a block made for swapped-in code (rt_abi.md).

`Program::lock_free_callbacks` (additive, #924) lists the `with` / `read` / `write` callbacks,
written as a closure or a named function (by `DefId`), that never reach a function's properties
held as `any` (velt_sema `locked_props.rs`). No body they may run, along the module-state walk's
edges, uses a member of a value that is or holds `any` / `unknown` (an intrinsic, a dynamic or
virtual call, or a call into a runtime extern with such an argument; a type parameter is not
one), handles a type a `Proxy` may be behind (in a program that loads `Proxy`: what an `any` is
converted to, the object types in the fields, elements and map values of what is converted to
`any`, since a write through it converts what it stores, and what those are upcast to), calls a
function value whose body is not known, or runs a `with` whose callback is not a closure or a
named function written there (lowering takes the module lock for it); and no `with` inside them
has a callback that does. In a program whose functions may have properties, lowering calls
std's `schedModuleWith` before the lock of every other call (rt_abi.md "Module state"). Empty in a
program without `any`.

## Unchecked definitions (#1658; additive)

Sema checks a standard-library definition once it is *live*, or a checked call asks for its
result (docs/internals/design/lazy-std.md), and may have loaded its module only then: a hook
whose module no live construct demanded has no definition at all, which lowering treats as it
treats an unchecked one. What lowering may rely on is what
`Program::hooks_demanded` lists. `Program::unchecked` lists the ones nothing
reached. Each still has a definition, so every `DefId` has one:

- A slot of the root file whose initializer awaits itself (#1450) is filled by `main` too, which is
  `async` then: `InitSlots(n, n + 1)` has one argument, the initializer with its temporaries as
  locals of `main`, which lowering stores in the slot (`fill_slot`) before the slot may be read. The
  slot's own initializer does nothing. Under `velt dev` an edit of one is an edit of `main`, which
  restarts the program.
- a function or method: a `Def::Fn` with its signature (`name`, `generics`, `params` as the
  first locals, `this` first for a method, `self_ty`, `ret`, `is_async`, `is_generator`) and an
  empty body (no statements, no value);
- a module constant: a `Def::Global` of type `void` whose `init` is `Lit(Unit)`.

Live code never refers to one: no `Callee::Def`, `FnRef` or `Global` of it names it, no live
expression has a type whose methods it is, and no value of such a type exists, so no `vtable`,
`impls` entry or `dyn_members` table of a type the program uses holds one. Checked code that isn't
live may refer to one: a std module checked whole, or a body a checked call asked for, which
lowering doesn't build. Lowering never builds or reads one: building a function in `unchecked` (any
`Work` of its `DefId`) or reading such a global is an ICE, as it would mean a reference sema did not
see. Lowering may look up by name only what is live with it: the prelude helpers (`velt_sema`
`body/lazy_std/mod.rs` `HELPER_NAMES`, which a test keeps in step with the `"__…"` names in
lowering's code), the free functions of the modules in `BY_NAME`, and the methods of a type where it
has a value of that type. Lowering's only other use of `unchecked` is to do without a hook that
waits for the program to need it: `any_to_record`'s, the `fallback` hooks, and the executor's
hooks (`sched_exit`, `program_thread`) in a program that runs nothing on the executor. It does
without such a hook also where the program doesn't load the hook's module; a module the program
loads without the hook is an ICE naming both (`crates/velt_vir/src/lower/std_defs.rs`), never a
feature quietly switched off, and so is a hook found only under a second name of its module (a
module the loader named as std's by a path that leaves std's root, `std/../…`, ending in `/` and
the hook's module, as in #3731).

A hook whose `velt_common` `std_hooks.rs` entry lists `constructs(…)` (the integer text hooks
`intText`, `uintText`, `intPush`, `uintPush`, `intWrite`, `uintWrite`, the `inspect…` and
`open…` formatting hooks, `powF64` and `panicRaise`) is the exception: lazy std checks it only
where *live* code has one of those constructs (velt_common `hook_demand.rs`). Live code is a
superset of the functions lowering builds: the program's definitions and, closed over, the std
definitions they name, the methods of the types in them, the implementations they call, the std
functions lowering looks up by name for a value live code has, the types lowering makes values
of (`Generator` and `AsyncGenerator` for a generator function; `HostSettled` for an async host
function; `ArrayView` and `Error`, with its subclasses, for an `any`), and what sema makes after
checking bodies. `Program::hooks_demanded` (a
`HookSet`, one bit per table entry) lists the hooks sema demanded: those with a construct in live
code, and every hook whose entry lists none. Lowering may call a hook with constructs only for a
construct its entry lists and where it is in `hooks_demanded`; its builder checks both, in release
compilers too (`ICE: hook <name> called for a construct its table entry doesn't list`, `ICE: hook
<name> reached by lowering but not demanded by sema (construct <c>)`), so a construct missing from
the table is reported as such. A program checked with laziness off demands every hook.

`Program::live` (additive) is the live set, in a debug compiler or with `VELT_LIVE_CHECK=1`;
otherwise `None`. Lowering treats it as a check only: with it, building a function or reading a
constant or module slot that isn't in it is an `ICE: … built by lowering but not live`, and the VIR
doesn't depend on it. The one thing a release compiler's walk doesn't see is the forwarders
`Ctx::upcast_tables` makes after ownership: each reads a field or getter of a live implementation
and calls what it holds, so it has no construct, and the check asserts that they demand nothing.

### Entries of std's prebuilt object (#5249; additive)

`Program::entries` lists the plain functions of std the build calls in std's prebuilt object
(docs/internals/design/std-object.md "Entries"), with whether each takes its caller's call site as
its last parameter. Each has the definition of an unchecked function above, but live code refers to
it as to any other: lowering declares it (`Linkage::Import`) under `velt_obj_<its symbol>` in place
of building it, and never reads its empty body. Its strings are borrowed (`PassMode::Borrow`), and
it throws nothing. `Program::entry_facts` lists the facts (`Intrinsic::NoteStdUse`) that object's
code notes: `Intrinsic::StdUsed` of one is true in the program. Both are empty in a build that
links no such object.

## Symbols

`TyKind::Symbol` is a pointer-sized Copy value (rt_abi.md "Symbols"). A member a symbol names is
an ordinary field, method or accessor whose name is the symbol's key name: `[Symbol.iterator]`
for a well-known symbol, and for the symbol a module constant holds `"\u{FFFF}Symbol(d)"`
(`"\u{FFFF}Symbol(d) #2"`, `#3`, … for further symbols with description `d`;
`velt_sema::property_order::symbol_key_name`). No identifier starts with `[` or U+FFFF, and
sema rejects quoted keys starting with `[Symbol.` or U+FFFF, so no string key reaches such a
member (`"[Symbol(k)]"` is an ordinary key). Readers act on the form
(`velt_sema::property_order::symbol_key`, `is_hidden_key`): `console.log` shows such a field
after the others as `[Symbol(d)]: v`; `JSON.stringify`, `Object.keys` and `JSON.parse` leave it
(and `#` fields) out, whatever keys the text has. Like every member name, a key name reaches
machine symbol names only through `velt_vir::mangle` (escaped to `[A-Za-z0-9_]`). The value of a
module constant initialized with `Symbol(...)` or `Symbol.for("k")` is
`Intrinsic::SymbolStatic(id, desc, described)` (all literals), one read-only record per `id`
(ids below 64: the well-known symbols; from 64: `Symbol(...)` constants; from 2^40:
`Symbol.for` constants, the registry's records, listed in `Intrinsic::SymbolRegistry`'s table).

`KEY in o` with such a key is a `match` on `o` (on a union, per member): `true` for a member
whose type declares the key (a field, method or accessor; a class's optional field too),
`false` for one that doesn't, and for an optional field of an object type or interface
(`[KEY]?: T`) a test of the field: its presence flag (`Intrinsic::FieldPresent`) when it has
one (`FieldDef::presence`), else that it does not hold its nothing. `Symbol.iterator in o` and
`Symbol.asyncIterator in o` are `true` or `false` from `o`'s type's methods.

`Intrinsic::TemplateToString` is a template literal part whose type mentions a type parameter:
`ToString`, except that a `symbol` (once substituted, also as the active member of a union or
`T | null`, tested at run time) panics with JS's `TypeError`.

`Intrinsic::ConcatToString` (codec tag 247) is `ToString` of a class value, or a class or
`null`, that is an operand of a string `+` or `+=`. It asks for the primitive with the hint
`"default"`, so the object's own `valueOf()` runs first, then its `toString()`, as in JS. Sema
emits it only where the operand's class has no `valueOf()` and some subclass declares one that
returns a primitive or a type parameter of its class (lowering decides per instantiation);
every other operand is a plain `ToString`. Lowering writes it as
`ToString` writes the value, except that an object goes through its class table's `String(x)`
entry with that hint (`velt_vir` `hooks.rs`). Each instantiation of a generic subclass has its
own entry.

## Types with no HIR form

Intersection types (`A & B`) and indexed access types (`T["k"]`) never reach HIR: sema resolves
an intersection of object types to one ordinary anonymous object type (`intersections.rs`), and
an indexed access to the type of the field it names (a union for several keys,
`utility_types.rs`). Branded types (`string & { __brand: "UserId" }`) are replaced by their
primitive before HIR leaves sema (`brands.rs`, `readonly::erase`).
In a program that uses a container of `any` as one of `unknown` or back (`Record<string, any>`
as a `Record<string, unknown>`, an `Upcast` between them; `Ctx::same_but_any_unknown`), `unknown`
is replaced by `any` everywhere in the same pass, so the two views are one type for lowering;
other programs keep their `unknown`s (lowering treats both alike).

## Deferred types (issue #934)
`TyKind::Op(TyOp, args)` appears only in generic definitions (signatures, fields, bodies): a type
alias applied to arguments that mention type parameters, whose body (a conditional, mapped,
indexed access or template literal type) can't be evaluated until they are known
(`TyOp::Alias`), or an intersection with a part that is a type parameter (`T & { $set: … }`,
`TyOp::Intersect`, its arguments the parts in written order, #350). Lowering never lays one out:
when its substitution makes the arguments concrete, it replaces the `Op` by `Program::type_ops[op]`
(looked up as substituted, else with canonical arguments), the reduced type sema computed for every
instantiation the program reaches. A missing entry is an `ICE:`.

`TyOp::TupleRest(k)` is a tuple type with a spread of a type parameter (`[X, ...A, Y]`, #943): its
arguments are the elements in written order, argument `k` the spread part. Sema reduces it per
instantiation to the tuple with the part's elements in its place (`A = [P, Q]` gives
`[X, P, Q, Y]`; a union part distributes, as in TypeScript: `A = [P] | [P, Q]` gives the union
`[X, P, Y] | [X, P, Q, Y]`), and lowering replaces it through `Program::type_ops` like every `Op`.
In a generic body a value of the type is read and written with `Field` at an index before the
spread, which is the same in every instantiation, and its `length` read through an `any`
(`Intrinsic::AnyTo`). At a union instantiation lowering reaches the field through the member the
value holds (a switch over the members copies the field out for a read, or sets a pointer to it
for a write, velt_vir lower/tuple_rest_union.rs), and the `any` holds that member. Nothing else
reads it there (sema refuses iteration, spreads, array methods, destructuring and an array type
expected, #943). A part that is itself a tuple or a
`TupleRest` is flattened when sema makes the type (`[X, ...[P, ...B]]` is `[X, P, ...B]`), so
lowering never sees one `TupleRest` inside another as its part.

At an array part (`A = T[]`) it reduces to the tuple with an array rest `readonly [X, ...T[]]`
(#4885), which for lowering is `U[]`, `U` the union of `X` and `T`: sema erases it with the other
read-only arrays, and reads an element by its position in concrete code as an `Index` with the
checked assertion to the position's type. Lowering reads the generic body's `Field` the same way: an
`Index` at the field's index, then, where the element type is wider than `X`, `UnwrapSome` and
`UnwrapVariant` to `X`, which test the value (velt_vir lower/tuple_rest_array.rs). Sema refuses an
instantiation whose `X` is no member of `U`. An assignment to the `Field` itself is an instance
error (`Cx::instance_errors`); one to a part of the element reaches the caller's value.
Two such tuples with one `U` are one type argument for lowering: a deferred type that reduces
differently at them (`R[0]`) would need two entries in `Program::type_ops`, and sema refuses the
program (velt_sema `array_rest/instances.rs`).

`TyOp::ErrSite(n)` (no arguments) exists only while sema checks bodies: an error-set variable
that sema solves once after every body is checked (issue #1154). It is the error type of the
function type written without `throws` at site #n, or the rejection type of a `Promise<T>`
written without an error type at site #n as the result of a function type, a function or a
closure (`Promise(T, ErrSite(n))`, #2590); a function type whose result is such a promise has
that promise's variable. Sema replaces each one, and every type holding one, by its solved type
before the program is built (with the readonly twins), so lowering never sees one; an error type
that was only variables solved empty is no error type (`FnDef::throws` is `None`).

## Spreads and conversions in generic bodies (#350)
- `{ ...t, tag: e }` with a spread source whose fields are known only per instantiation (a type
  parameter, or a deferred intersection or spread) is a `Call` of `Intrinsic::SpreadObject`
  whose type is `TyOp::Spread` over the parts' types. Every argument is a place of an object
  type, bound to a temporary in written order (a spread source that already is a place is
  borrowed as it is): a spread source, or a run of explicit properties as an object literal of
  their own. Sema reduces `TyOp::Spread` per instantiation to the object type of the merged
  fields (public, non-private fields of each part in order; a later part's field overrides an
  earlier one and keeps its position); a part that isn't an anonymous object type, struct or
  class is an error at that instantiation. An optional field over an earlier value of it keeps
  the earlier field's optionality and type: a required earlier field stays `F`, as TypeScript
  types it (an error there when the two types differ). Lowering
  (velt_vir `lower/spread_object.rs`) builds the reduced type, each field shared from the last
  part that has it and is present (a part's optional field with a presence flag gives it only
  while the flag is set, else an earlier part does; one of an object type without a flag
  holding `undefined` is absent; a class's optional field is always present, as an own
  property), its presence flag copied (set for a class field), a required field's value wrapped
  when the field is `F | undefined`; a present `undefined` over a field that can't hold one
  panics with a `TypeError`. The keys a part's type hides or lacks (a `private` field, what a
  class that extends its own adds, a key given through an `any`) are the new object's too, as a
  spread literal's are (`WholeSource`, `SpreadLit::kept`): sema notes each part and the type it is
  spread into at the reduction (`Ctx::note_generic_spread`), and lowering reads them where that
  type keeps such keys. A `SpreadObject`
  used directly as another type of the body (`return { ...x, ...patch }` as a `T`) has that
  type instead of an `Upcast` around it, with the requirement `TyOp::Convert` (reduced to the
  target when the spread's fields are the target's, each of its type or that type with
  `undefined`): lowering builds the target type from the parts.
- `Object.assign(x, ...sources)` with `x` of a type known only per instantiation (#379, owner
  decision q374) is the same `Intrinsic::SpreadObject` over `x` and the sources, whose type is
  `TyOp::Assign` over the parts' types (additive). Sema reduces it as `TyOp::Spread` but keeps
  the first part's function (`#call`) first when that part is a callable object, so the result is
  a callable object; lowering finds `#call` in that part by name like any other field.
  JavaScript writes the sources' fields into `x` itself: here the result is a new object, so the
  reduction records the copy of `x` with `crate::object_copies` (which also refuses a dynamic
  conversion of a value that may be `x`, since the copy has fields `x` lacks), and a source field
  `x` has is an error at that instantiation.
- A value of a generic body used as another type of that body, where TypeScript accepts it and
  the fields are known only per instantiation (`s: T & { tag }` as `T` or as `{ tag }`, `{ ...t }`
  as `T`, `{ ...t, tag }` as `T & { tag }`), is an `Upcast` of it: the same value. Sema records
  the requirement `TyOp::Convert(n)` over `[from, to]` (`n` numbers the conversion, so each is
  reported where it is written; never the type of an expression) as a type the body
  mentions, so `type_level::instances` reduces it at every instantiation: to `to` when both are
  one object type there (the same canonical type, or the same layout); to `to` as well when
  `to` is an object type whose fields `from` has, of the same types and optionality, plus
  others: lowering's `Upcast` of two object types of different layouts is then a new `to`
  holding those fields (shared, as `SpreadObject` builds one), and sema records the copy with
  `crate::object_copies`, which reports it where the program could tell it from the original
  (TypeScript passes the same object). Any other instantiation is reported. Otherwise lowering's
  `Upcast` is the value itself.
- `{} as D` with `D` an object type known only per instantiation (`Pick<T, K>`, `Partial<T>`) is a
  new `Record<string, any>` converted to `any`; its keys are set through `AnySet`, and converting
  it to `D` is an `AnyTo`, which lowering makes, for an `any` holding a `Record<string, any>` and
  an object type `D`, a new `D` of the record's entries (each converted as `AnyTo` converts it; a
  required field whose key the record lacks is a `TypeError` naming it, an optional one is
  absent). `AnyTo` of an `any` to a literal type, or a union with one, checks the string's content,
  the number or the boolean it holds (velt_vir `lower/any_literal.rs`); a value of a literal type
  is held as that string, number or boolean.
- `TyOp::Inline(n)` (additive): a conditional, mapped, indexed access, `keyof` or utility type
  (`Partial`, `Required`, `Readonly`, `Pick`, `Omit`) written in a generic definition, not in an
  alias, whose evaluation needs a type parameter (`{ [K in keyof M]: Topic<M[K]> }` in a
  signature, `T[K]`, `keyof T`, `Partial<T>`). Its arguments are the definition's type parameters
  (`Param(i)`), with `void` for the ones the form doesn't name, so it is known as soon as the
  ones it names are. Forms written alike in one definition are one `n` (a key read's or write's
  requirement, below, is its own). Like `TyOp::Alias` it is reduced per instantiation
  (`Program::type_ops`).
- `x.m` and `x.m = v` with `x: P & { m?: S }` are `ParamMethod` calls of the getter and setter slots
  of an interface made of the object part, whose field has the type `m` reads as (`S | undefined`).
  Sema records the requirement `TyOp::Convert(n)` from `x`'s type to that interface (with the
  member's name as a string literal type for a write): at each instantiation `x`'s type implements
  the interface, its getters converting the value where it holds the member as another type
  (`crate::part_access`), or the access is an error. An interface value type may have such an
  implementation too; lowering then calls it, not the value's own table.
- `x[k]` and `x[k] = v` with `x` of a type parameter `T` and `k` of a key type known only per
  instantiation (a type parameter `K extends keyof T`, or `keyof T`) are `Call`s of
  `Intrinsic::KeyRead(x, k)` (type `T[K]`, the `TyOp::Inline` form the signature writes) and
  `Intrinsic::KeyWrite(x, k, v)` (type `void`; `v: T[K]`, owned), `x` and `k` borrowed places
  (`x` mutably for a write; any expressions, bound to temporaries in order when they are no
  places). An object type written through `KeyWrite` at some instantiation is in
  `Program::assigned_objects`. Sema records the requirement that `K` is one key, or keys naming
  required fields (an `Inline` form that is never a value's type, reduced like
  `TyOp::Convert`'s); any other instantiation is an error. Lowering reads (shared) or assigns the
  field the key's string literal type names, as `x.name` does, switching on the key's tag for a
  union of keys. When those fields have different types, `T[K]` is their union: a read wraps
  the field in its member's variant, and a write evaluates the value once and stores the
  value's member into the field when it is the field's type, else stops the program with a
  `TypeError` (docs/internals/design/deferred-types.md). Of a `Record` they are its `[RECORD_GET]`
  and `[RECORD_SET]`, and a key of another type than the record's is its text first: `k as keyof T`
  is a `string | number` there. Of an `any`, a union of strings and numbers names a member the
  same way.
- `g(...args)` with `args` of a type known only per instantiation, a type parameter bounded by
  an array or tuple type (`A extends unknown[]`) or a deferred type (`[S] extends [void] ? [] :
  [S]`), spread into a call's rest parameter of `U[]` with `U` dynamic (`unknown`, `any`)
  (#943, additive): in the array of the call's rest arguments, the spread's source is a `Call`
  of `Intrinsic::SpreadParam(args)` of type `U[]`, `args` borrowed, spread like any array.
  Only there: a spread of such a value in an array literal, or into fixed parameters, is
  refused, as its length is known only per instantiation. Lowering (velt_vir
  `lower/array/spread_param.rs`) builds the array at each instantiation from the value's own
  type: a tuple gives its elements in order, an array its elements, each shared and converted
  to `U` (boxed); `[]` gives an empty array. The value is evaluated once, where it is written
  among the arguments. An instantiation whose value is neither, or whose element type holds a
  lock (a dynamic value is read without the lock), is a diagnostic at the spread.
- `f(x, ...args)` of a function value `f: (x: X, ...args: A) => R` in a generic body, with
  `args` of type `A` itself (#943, additive): a `Call` of `Callee::Indirect(f)` with one argument
  per parameter of `f`'s type as written, the last one `args`, of type `A`, borrowed. `f`'s type
  is a `FnPtr` with `rest: true` whose last parameter is the `Param`. Where `A` is an array it is
  the function's rest array. Where `A` is a tuple the instance's function type has its elements
  as fixed parameters (`TyKind::FnPtr::rest`), and lowering (velt_vir
  `lower/rest_tuple_args.rs`) passes them as those: in order, Copy values by value, others by
  pointer into `args`; `[]` passes nothing. `args` is evaluated once, where it is written. Sema
  takes only a spread of an `A` for such a rest, as TypeScript does (TS2345).

## Interface intersections and upcasts (#350)

- An intersection with an interface with methods (`I & { errors: unknown }`, `A & B`), and
  `Pick<I, K>` / `Omit<I, K>` of one, is `TyKind::Dyn` of an interface sema makes
  (`velt_sema` `synth_ifaces/`), one per form, generic over the type parameters its parts
  mention. Its `InterfaceDef` is an ordinary one: the members of every part (an intersection
  also lists the interface parts as parents), in slot order. Nothing new reaches lowering
  except the conversions below. An object literal implements it as any interface; a class
  implementing every interface part implements it through an `ImplDef` whose slots are the
  methods of those implementations (of a base class's too) and the getters of the class's
  fields, with setters when the interface is written through. For a generic class it is generic
  over the class's parameters when the parts' arguments are; else it is an `ImplDef` for the one
  instance (`generics` 0), whose class methods take the instance's class arguments.
- `Upcast(e)` with `e: Dyn(A, X)` and the result `Dyn(B, Y)`, `A != B` (additive): `B`'s members
  are members of `A` with the same types (a part of an intersection, a `Pick` of it, an
  interface `A` extends). The value is the same data pointer with `B`'s table for the concrete
  type. `Program::upcasts[A]` lists the targets of `A`, in order; `Program::upcast_impls[i]`, for
  each implementation `i` of `A`, the implementation of each target for the same type (sema
  makes one when none exists, its slots the slots of `A`'s implementation for the same members).
  Each table of `A` holds the table of target `k` at slot `n + k`, `n` being the number of
  slots of `A`'s implementations; lowering loads it. Both `A` to `B` and `B` to `A` may be
  recorded: each table holds the other (lowering fills a table's targets in once the table is
  registered). Values of `A` are compared by identity when values of a target are.

## `extend … implements` (issue #1546)
- An `extend<T…> X implements I` block is an ordinary `ImplDef` (`ty` the target pattern, generic
  when the block is; a blanket block's `ty` is `Param(0)`), listed in `Program::extension_impls`
  (additive) with the bounds on its type parameters (`ImplBound`: parameter, interface, args in
  the impl's params). Lowering's impl lookup for `iface<args>` and a concrete type: the first
  impl that is not an extension impl, in `impls` order, that fits the type or else its nearest
  base class (a type's own implementation comes first); else the most specific extension impl
  that fits the type (its pattern matches and its bounds hold, each bound looked up the same
  way), or else its nearest base class: A over B when A's `ty` is an instance of B's and not the
  reverse, or the same pattern where only A has bounds. Sema refuses two extension impls that
  can fit one type where neither is more specific (whatever their interface arguments), so the
  choice is unique; the bounds of extension impls are interfaces, never `any`, `unknown`,
  `object` or `Function`. A block's bound holds
  when the type meets it at all (its own impl, or through a finite chain of extension impls,
  the least answer): per level (the type, then each base class), through each extension impl
  for the bound's interface and arguments that fits, except that an impl without bounds that
  fits decides the level's answer (the most specific such impl: its arguments are the bound's
  or the bound fails) and no base class is looked at. Sema refuses an extension impl with
  bounds that takes precedence over another with other interface arguments (more specific
  than it for a type both fit, or fitting a type the other fits a base class of), so this
  answer is the arguments of the impl the lookup picks. An interface value `Dyn(D, args)`
  meets a bound `iface<bargs>` listed for `D` in `Program::dyn_bounds` (additive; `D` and the
  interfaces it extends without generic methods, args in `D`'s params) when the listed args
  with `args` substituted are `bargs`. Converting an `any` to
  `iface` uses the same lookup for the held value's type.
- A function type in an extension impl's `ty` (or an `extend` block's target) matches a
  `FnPtr` part by part: its parameters, result, `rest` flag and error type (#1878). Its error
  type (or, for one returning a `Promise`, the promise's rejection type) is always a type
  parameter of the impl: the block's own (`throws E`) or, where the target wrote no `throws`, one
  sema adds after the declared ones (`ImplDef::generics` counts it; the block's methods have
  it as a type parameter too), so the impl fits a function that throws anything and `this` is
  the receiver's type.
- A call through a type parameter's bound that only a blanket block gives it (`k.m()` with
  `K extends Comparable<K>` and `extend<T extends Comparable<T>> T implements I`) is a
  `Callee::ParamMethod` of `I`, resolved by that lookup per instantiation.
- An ordering operator on `Comparable` values (`a < b`, `<=`, `>`, `>=`) is
  `Binary { op, Call(Intrinsic::ParamOrdering, [Call(compareTo, [a, b])]), Lit::Int(0) }`. The
  marker is the call's value; lowering compares a float `T` directly instead (NaN unordered, as
  JS's `<`). A `compareTo` call the program writes is never marked, so `a.compareTo(b) < 0`
  orders NaN last on every type.

## Canonical instances and optional fields (docs/internals/design/deferred-types.md)
- An instance of a generic object type is the object type it spells out: sema substitutes
  through `Ctx::subst`, which re-interns anonymous object types and unions from their
  substituted parts, so `{ a: T0 }<string>` is never left in a type where `{ a: string }` exists.
  Lowering may still meet such instances (it substitutes on its own while monomorphizing); it maps
  them onto `Program::anon_shapes` (the concrete anonymous def of each shape: field names, field
  types, `optional` and `presence` flags, in order; never a def replaced by readonly erasure,
  and `{ d?: string }` and `{ d: string | undefined }`, whose field types are the same, are two
  shapes) and
  `Program::union_shapes` (the concrete union def of each member list as lowering sees it: the
  payloads after readonly erasure but a union view's `<view>`, deduplicated and sorted by type
  id), so one shape is one
  VIR type. Concrete unions that erasure makes one member list (`number | A` and `number | {
  readonly a: number }`, `A` a field-only interface) are the first def of that list in the
  program lowering gets: every type, `Variant`, `UnwrapVariant` and `PatKind::Variant` of the
  others is that def, with its variant numbers. Variants of one union whose payloads erase to
  one type (`(R | number)[] | (number | A)[] | string`) are the first of them: no `Variant`,
  `UnwrapVariant` or `PatKind::Variant` names the others. Concrete anonymous object types whose
  fields erase alike (`{ v: number | A }` and `{ v: number | R }`, once those unions are one) are
  the first def of those fields. A concrete union whose members erase to one type
  (`USD | number`, `USD` a brand of `number`) is that type, its variants still written as
  `Variant`s: a variant of a value whose type is no enum is the whole value. Sema treats
  members that erase to one type as one member when it re-interns an instance (`T | A` at
  `T = { a: number }` is `A`), as lowering deduplicates them.
  Where no concrete union exists, lowering can apply a plain generic union from
  `Program::union_templates` to the members in sema's order. This applies to unions without
  a view and with at most one member of each kind, in order: boolean, string, number, bigint.
  For instance, `number | U` at `U = string` gets the tags of `string | number` even if no
  file declared that union. Two numeric members can overlap and keep the existing choice.
  A generic union whose members are not all plain types (a union or nullable member) keeps its
  own variants. An optional field `v?: T` of a generic object type at a dynamic `T` (`unknown`,
  `any`) keeps its option (`{ v?: unknown | undefined }`), as the generic def lays it out,
  while a written `v?: unknown` holds the dynamic `undefined` itself.
- `TyTable::intern` never makes `Option(Option(T))`: an option of an option is the inner option
  (`T | null | null` is `T | null`), except that an `undefined` over a `T | null` is
  `Option(T, Both)` (see "Undefined"). `WrapSome` and `UnwrapSome` of a value whose type is
  already that option, and a `PatKind::Some` on it, are the identity in lowering.
- `FieldDef::hidden` (additive): a field that is not enumerable, a symbol brand
  `Object.defineProperty` adds without `enumerable: true` (`velt_sema::defined_props`, #922).
  It is an ordinary field otherwise; `console.log` (`format_object`) and spreads leave it out, as
  Node leaves out a non-enumerable property. Readers that ignore it show the brand.
- `FieldDef::cell` (additive): a field a cast to an interface extension added to an object type
  (velt_sema `object_widen`, #379), held out of line. Its `ty` is `C | null`, for a hidden class
  `C` with one field holding the value (`T | undefined`). `null` means absent, and the cell is
  made on the first write. Sema's implementations of the extension read and write it through
  the cell. Lowering reads the flag only for reflection: printing, keys, `in`, `delete`, reads
  and writes through `any`, and objects filled from an `any` or a `Record` see the field as an
  optional field of the cell's field type, present while the cell is there (velt_vir
  `cell_fields.rs`). Such a field has no presence flag. Readers that ignore the flag see the
  cell itself.
- `FieldDef::presence` (additive): every optional field whose type is an option (`a?: T`, read
  as `T | undefined`, and `a?: T | null`, read as `T | null | undefined`), in an object type,
  field-only interface or struct (not a class, whose optional field is an own property holding
  `undefined` until set, and not `a?: any`, which holds its own `undefined`; #930). It
  keeps an absent key apart from a present value, also a present `undefined` or `null`: lowering
  stores a `bool` flag after the aggregate's fields (in field order, one per presence field).
  An absent field holds the option's nothing (`undefined`). An `AdtLit` sets the flag, unless the
  field's value is `Intrinsic::FieldAbsent` (`() -> T | undefined`; outside a literal it is
  `undefined`); any write to the field sets it, but an `Assign` of `Intrinsic::FieldAbsent` to
  it, which clears it (`delete o.a`, sema `delete_optional`); `Intrinsic::FieldPresent` (`(field) -> bool`, the
  argument a `Field` place of a presence field) reads it. `console.log` leaves out an absent
  field and prints a present `undefined` or `null`; `JSON.stringify` leaves out an absent field
  and one holding `undefined`, and writes a present `null`; `JSON.parse` sets the flag when the
  key is there with a value the field's type holds (a JSON `null` for an `a?: T` field without
  `null` leaves it absent, unless the reader refuses that, as `JSON.parse(text) as T` does: then
  it fails).
  A spread copies a present field over an earlier value, also one holding `undefined`, unless
  the target field is required and cannot hold `undefined`: then an absent field keeps the
  earlier value and a present `undefined` panics with a `TypeError` message. Copy, clone and
  equality glue include the flag.

## Undefined (issue #930)
- `TyKind::Option(T, Nothing)`: `Nothing::Null` is `T | null`, `Nothing::Undefined` is
  `T | undefined`, and `Nothing::Both` is `T | null | undefined`. A union `A | B | undefined` is
  `Option(union, Undefined)`. `undefined` alone as a type is `Option(never, Undefined)` (its one
  value is the nothing), `null` alone `Option(never, Null)`, and `null | undefined` (also what
  `await` gives for a `Promise<void> | null`) `Option(never, Both)`.
- `T | null | undefined` is an option of a `T | null` whose own nothing is
  `undefined`: its payload (`TyTable::payload`, what `WrapSome`, `UnwrapSome` and
  `PatKind::Some` hold) is `Option(T, Null)`, which `TyTable::intern` interns with it. A present
  value is `WrapSome(WrapSome(v))`, `null` is `WrapSome(Lit::Null)` (the `Lit::Null` typed
  `T | null`), and `undefined` is `Lit::Null` typed `T | null | undefined`; `PatKind::None`
  matches `undefined` only, `Some(None)` matches `null`. Lowering sees the type as
  `Option(Option(T, Null), Undefined)` (`Cx::kind`), so layout and glue are those of two nested
  options. `TyTable::intern` makes `Option(Option(T, Null), Undefined)` (and `Both` over
  `Null`) `Option(T, Both)`, so a generic `U | undefined` at `U = T | null` is that type and
  its `WrapSome` / `Lit::Null` mean the outer option's. Sema converts a `T | undefined` to a
  `T | null | undefined` with a `Match` (the two keep `undefined` in different places).
- `T | undefined` has the layout of `T | null` (the nothing is the null marker: flag `0`, the
  null pointer, `false`); only what observes the nothing differs: `console.log`, template
  strings and `String(x)` write `undefined`, `typeof` gives `"undefined"`, and `JSON.stringify`
  leaves out an object field holding `undefined` (also a non-optional one; a presence flag is
  not consulted) and writes an array element as `null`. Lowering keys glue for
  `T | undefined` apart from `T | null` (`OptionU<T>`).
- `hir::Lit::Null` is the nothing of its option type: `undefined` when that type is
  `T | undefined`. `void e` is a `Block` of `StmtKind::Expr(e)` and that literal; as a
  statement, `void e;` is `StmtKind::Expr(e)`.
- An option of an option otherwise keeps the inner option's `Nothing`: generic code's `U | null`
  with `U = T | undefined` is `T | undefined`, so its nothing is JavaScript's `undefined` (`pop`,
  `?.`). Generic code that keeps a `U | null` of a parameter given a `T | undefined` could not tell
  its own `null` from the value's `undefined`; sema reports such instantiations (`undefined_args`,
  following calls, closures, methods and the generic types a definition uses to a fixpoint); the
  reverse (`U | undefined` at `U = T | null`) is `T | null | undefined` above. As a backstop,
  `velt_vir::lower_checked` reports an error (not an ICE) for an instance whose substitution makes a
  `U | null` of a `U` that allows `undefined`; `lower_with` and `lower` panic (`ICE:`) there
  instead.
- AST (additive): `ast::BinaryOp::StrictEq` / `StrictNotEq` are `===` / `!==`; `Eq` / `NotEq`
  are `==` / `!=`. `BinaryOp::loose()` maps the
  strict forms to the loose ones. They differ only against `null` / `undefined`: `==` matches
  either nothing, `===` only its own (`x === null` on a `T | undefined` is constant `false`,
  and sema warns about it). HIR keeps one `BinOp::Eq` / `NotEq`.
- Optional parameters and fields: the parser writes the type of `p?: T` (a function's,
  an arrow's or a function type's parameter) and of an object type's optional field
  `a?: T` as `T | undefined`, adding a zero-width `undefined` at the end of `T`'s span (a written
  type that already includes `undefined` stays as it is); `a?: T | null` becomes
  `T | null | undefined`. An interface's or class's optional field reads as the same type. An
  optional parameter's default is `undefined` (the nothing of its option type), so a call
  that leaves it out passes `undefined`. `?.` gives `undefined` when its object is either
  nothing: on a `T | null` object the result is `R | undefined`, and `R | null | undefined` for a
  `R | null` rest.

## any and unknown (issue #924)
- `any` and `unknown` are interfaces of the prelude (`std/prelude/dynamic.velt`), so their type is
  `TyKind::Dyn(any | unknown, [])`: an interface value `{ data, vtable }`. Sema adds one
  implementation for every type, `ImplDef { ty: Param(0), generics: 1, iface: any, methods: [] }`,
  whose index is `Program::any_impl` (`Program::unknown` names the `unknown` interface). Converting
  a value to either type is `ToDyn` with that index (for `unknown` too: both share one
  representation and one table per concrete type).
- Sema unpacks before boxing, so a dynamic value always holds one concrete type: a literal type
  becomes its base, a union each member (`union_to_common`), a `T | null` its payload, and its
  nothing, like the literals `null` and `undefined` written where `any` is expected, the nothing
  of `boolean | null` / `boolean | undefined` (the dynamic `null` / `undefined`).
- A promise is boxed as it is, in the table of its own `Promise<T, E>` (velt_vir
  `lower/any_await.rs`): its class id word is `PROMISE_ID`, and only such a table has the await
  slot. `await x` of an `any` or `unknown` is a call of std's `awaitAny(x)` (a hook,
  std/lang/hooks/any_ops.velt), awaited: the value is an `unknown` (an `any` again for an `any`
  `x`), a rejection thrown as an `unknown`. `awaitAny` is `Intrinsic::AnyPromise(x)` — a
  `Promise<unknown, unknown>` that polls the boxed promise and boxes its value or reason as it
  settles (a widening wrapper, `async_fn/widen.rs`), or `undefined` when `x` holds no promise —
  else `Promise.resolve(x)`, the one step JavaScript takes for a value that is no promise. A
  thenable is not adopted (#3412). `Intrinsic::AnyIsPromise(x)` (`x instanceof Promise`, and
  the promise member test of a union) borrows `x` of any type `T`: the table test for a dynamic
  `T`, else a constant (`true` for a promise type), with no conversion to a dynamic type.
  With a literal `true` after a boxed variable of a type parameter it is `false` in the instantiations
  where what the promise settles with is not of that type (sema `param_promise.rs`: the `return r` of
  an `R` in an async function, #6259). Additive.
- `Intrinsic::AnyClassText(x, which)`, std only, borrows the dynamic `x`: a constant text of the class
  of what it holds, as `string | undefined`, read from the class's display (velt_vir
  `lower/class_ids/texts.rs`): `which` 0 its constructor's name, 1 its `[object Tag]`. `undefined` where
  the display has none: the caller then asks the dispatch over the program's classes, whose constant
  arms these are. Additive.
- The table of `any_impl` for a concrete type is its type descriptor (velt_vir `lower/any.rs`).
  Besides the hidden slots of every interface table it holds, at slot 0, the `typeof` tag (an
  integer: 0 `undefined`, 1 `null`, 2 boolean, 3 number, 4 string, 5 symbol, 6 function, 7
  object; its bits from 3 up are flags, the `typeof` tag is the word `& 7`: bit 3 (8) marks the
  table of an array type `T[]`, so `x.length as number` reads the header without a box,
  `lower/any_length.rs`), and at slots 1 to 4 the glue `AnyTruthy (data) -> bool`,
  `AnySame (a, b) -> bool`, `AnyNumber (data) -> f64` (booleans, numbers and strings; every
  type's table when
  `Boxing::any_number` is set, that is when the program has an `AnyToNumber`: `null` 0,
  `undefined` and objects `NaN`, a symbol Node's `TypeError`) and `AnyHash (data, secret) -> u64` (agrees
  with SameValueZero: numbers of every width hash their value as a float). Tables are memoized
  per concrete type, so equal tables mean equal types. `===` / `Intrinsic::Same` and
  `Intrinsic::KeyEq` / `Intrinsic::Hash` on a dynamic type (generic code, `Set` / `Map` keys)
  compare the values held, as `AnyStrictEq` does (keys: numbers by SameValueZero).
- An enum without payloads is boxed as its value (`Match` over its members, each boxing its
  number or string), and an `AnyTo` an enum is a chain of `AnyStrictEq` tests against those
  values (a `TypeError` when none matches). An optional field `q?: any` has the type `any`
  itself (not `any | null`) and its default is the dynamic `undefined`; printing leaves it out
  while it holds `undefined`.
- `Intrinsic::AnyTo` converts out (assignment, argument, return, `as T`; an `unknown` only
  with `as T` or after narrowing), checked at run time: the table must be `T`'s (a class
  without type arguments: the class id is `T` or a subclass; a generic class: that
  instantiation's table; `U | null`: `null` and `undefined` give `null`; a union or literal
  `U` with `| null`: a loose `=== null` test first, then per member as below). A mismatch
  stops the program with `TypeError: the value is not a <T> (it is <found>)`. To a number type
  a number of another numeric type converts, to an integer type as JavaScript's ToIntN does
  (truncated, modulo 2^N, `NaN` and the infinities 0). One assignment is no type claim but
  JavaScript's own converting store: an `any` assigned to an element of an integer array
  (`buf[i] = v` on a `Buffer`, a `u8[]`, an `i32[]`). Sema writes its value as a test of the
  tag: a number held is `AnyTo` the element type as it is, and anything else is first
  converted with `ToNumber` (`ToPrimitive` before, for an object) and that number, as an
  `any`, is `AnyTo` the element type (`body/expr/element_store.rs`). A typed array's index
  setter is given `ToNumber` of the `any` the same way, and converts the number itself. Every
  form of the store converts (`=`, `+=` and the other compound forms, `||=` / `&&=` / `??=`,
  an assignment used as a value). A `number[]` element is not such a store (JavaScript keeps
  the value itself there). `AnyTo`'s operand is
  owned: a place is wrapped in `Intrinsic::Share` of the place read with `UseMode::Borrow`, so
  the place keeps (and later drops) its value. An optional second operand, a string literal
  (`ExprKind::Lit(Lit::Str(text))`), says where the value comes from: a mismatch stops with
  `TypeError: <text>: the value is not a <T> (it is <found>)` (additive; sema writes it for
  the arguments of an overload signature's adapted callback, `crate::overload_adapter`).
  Lowering reads the text while compiling; it is never evaluated. The second operand may
  instead be the literal `true` (`ExprKind::Lit(Lit::Bool(true))`, additive, #5420): a number
  converted to an integer type (one or-null, or a union with an integer member and no float
  member, #5563) is then kept when it is such an integer and
  otherwise stops with `TypeError: the number written through `any` doesn't fit the type <t>`,
  as an argument passed through `any` to an integer parameter converts, instead of ToIntN (`-0`
  is 0, where a write, `AnySet`, stops). Sema writes it for the integer arguments of `new` of a
  class held as `any` (`Frame::keep_ints`, `body/expr/ctor_any.rs`), and std for the
  values its array hooks store (`anyToKept`: `push`, `unshift`, `splice` through `any`).
  An argument of a std method called through `any` converts this way where the declared
  parameter is a type parameter (`set(key: K, value: V)` of `Map`, `add(value: T)` of `Set`,
  #5563), and is truncated where std declares an integer (`charAt(1.5)`). `has`, `get` and
  `delete` of `Map`, `Set`, `SortedMap` and `BTreeMap` through `any` have no
  `TypeError`: a key that doesn't convert to the key type is not there (velt_vir
  `lower/any_ready.rs`, `any_lookup`).
  To a `Record<string, V>`, an
  object of another type (an object literal, a class instance, an array, a record of other
  values) gives a new record of its own enumerable entries, each converted to `V` (#1219;
  velt_vir `lower/any_to_record.rs`, the hooks `anyToRecordAny` / `anyToRecord`): a copy, as
  the conversion to another object type is.
- `Intrinsic::AnyToExact` (`(x: borrow any) -> T | undefined`, `Expr::ty` an option of the
  function type `T`; made by sema only, additive): the function `x` holds, as a new reference,
  when its table is `T`'s (one comparison), else `undefined`. Sema converts an `any` or
  `unknown` to a function type `T` as
  `match AnyToExact(x) { Some(f) => f, None => <closure calling x through any> }`, so a
  function of exactly `T` stays the one value (identity, `Set` / `Map` keys, round trips) and
  costs no call through `any`.
  With a struct type `T` (additive) it is a copy of the struct `x` holds, of exactly that type:
  the test of a struct member of a union an `any` converts to, beside another member without one.
  Std's `anyBytes(x)` uses the same test for `u8[]`. It gives `Buffer.equals` the bytes only
  for that exact array type. A `Uint8Array` supplies its visible range through its view methods.
- A union with a dynamic member is that member (`any | null`, `any | string` are `any`; an
  `unknown` likewise unless `any` is also a member). An `any | null` / `unknown | null` that
  still arises (a generic `T | null` with `T = any`: `Map.get`, `find`, `Channel.receive`, a
  generic class's field) is collapsed where user code reads it: the payload, or the dynamic
  nothing (`undefined` for a standard library result, else the type's own nothing). `x ?? d`
  on a dynamic `x` is `d` (boxed) when `x` holds `null` or `undefined`.
- `typeof x` is `AnyTypeof`; `typeof x === "number"` (also `"string"`, `"boolean"`) narrows a
  dynamic local with `Fact::Class(l, T)`, read as `AnyTo(Share(x))`; `instanceof C` narrows as
  on any interface value (`Downcast`). Conditions use `AnyTruthy`. `===` / `!==` and `==` / `!=`
  with an operand whose checked type is dynamic (or `any | null`) box the other operand and use
  `AnyStrictEq` / `AnyLooseEq` (JavaScript's algorithms for primitives: numbers by value,
  `null == undefined`, `"1" == 1`, `true == 1`; objects by identity: tables of two static types
  of one object, such as a class and its base, compare the data pointers). `==` of an object
  and a boolean, number or string is the lowering's call of the hook `anyLooseEq` (the
  object's `ToPrimitive` with hint `"default"`, compared loosely), made only in that arm of
  `AnyLooseEq`'s tag switch; a function compares `false` with every primitive.
- Operators on `any` (#924): `Intrinsic::AnyTag (x: borrow any) -> i64` is the `typeof` tag of
  the value held (a load from its table), `Intrinsic::AnyToNumber (x: borrow any) -> f64`
  JavaScript's `ToNumber` of a primitive held (one call of slot 3). Sema writes `a op b` with an
  `any` operand (only `Dynamic::Any`: an `object` or `Function` operand is TS2362) as a block
  binding each operand once, left to right, then `ToNumber` of each: an operand whose tag is
  6 or more goes to the hook `anyObjectNumber`, which takes `ToPrimitive(v, "number")`
  (`anyPrimitive`: `[Symbol.toPrimitive](hint)`, else `valueOf` / `toString` in the hint's
  order, keeping a primitive result; the dispatch over the program's classes is sema's, written
  where the prelude calls `anyToPrimitive`). `+` adds numbers when both tags are
  at most 3, else it is `anyAdd` (an `any`); `<` / `>` / `<=` / `>=` go to `anyRelational`
  when a tag is 6 or more. `x op= v` and `++` / `--` on an `any` place or member read it once
  and write the boxed result; a typed number place with an `any` value (`n += a`) converts the
  result back with `AnyTo`.
- A dynamic value is never boxed again: `ToDyn` has no dynamic operand but a weak key (below; an
  `any | null` unpacks to the `any` it holds). An interface value converted to `any` is `ToDyn` of
  the interface value; lowering keeps its data pointer and takes the `any` table of the concrete
  type from the interface table. Into a union or literal type, `AnyTo` is applied per member behind
  a test (`AnyTypeof` for primitives, `PatKind::InstanceOf` for classes, `AnyStrictEq` for
  literals), with `Intrinsic::Panic` (`TypeError`) when none passes. A union of interfaces sema
  checks as a cast (`x as J | K`, `x as J | undefined`) is one `AnyTo` of the union: lowering
  converts to the first interface member the object implements, and panics when none fits. `console.log` and the format
  glue print the value the table formats; a string at the top level prints without quotes.
- Member reads and calls: `x.f` / `x["f"]` / `x[k]` with a `string` or
  `any` key is `AnyGet(x, key)`, `x[i]` with a number key `AnyIndex(x, i as f64)`, `x.m(a...)`
  `AnyCall(x, "m", text, a...)` and `x(a...)` `AnyApply(x, text, a...)`, where `x` is borrowed,
  each argument is boxed and moved in, `text` is a string literal naming the callee for a
  `TypeError` (`x.m is not a function`), and the result is an `any`. A call with a spread
  argument passes one argument instead, an `any[]` (the array literal `[a..., ...xs]`, never a
  boxed `any`), whose elements move into the call. In a program with function expressions
  taking `this` (std/lang/this_fn's `ThisFn`), a member call whose function is a value read
  some other way (`o[k](a...)`, `o.m?.(a...)`, `arr[0](a...)`, a typed `o` with an `any` or
  `Function` member `m`) is `AnyApplyThis(f, this, text, a...)` (#3931): `f` the member read
  and `this` the object, both borrowed `any`s held in temporaries, read before the arguments.
  A `ThisFn` gets `this`; any other value is called as by `AnyApply`, its result and `TypeError`
  as `AnyApply`'s. It is one call of a glue function per program (velt_vir `this_fn.rs`), not a
  table slot. An `unknown` receiver is
  an error until narrowed. When a program has any of these, `Program::dyn_members` lists the
  methods and accessors (`DynMember`: name, kind, def, declaring type, and whether a method's
  last parameter is a rest parameter, which a call by name packs its remaining arguments into)
  of every struct, class and
  object type by name, and every `any` table gets four more slots (velt_vir `lower/any_member.rs`):
  5 `AnyGet (data, key, out) -> u8`, 6 `AnyIndex (data, f64, out) -> u8`, 7 `AnyCall (data, key,
  argv, argc, out) -> u8`, 8 `AnyApply (data, argv, argc, out) -> u8`, returning 0 (the result
  is in `*out`), 1 (not supported yet: a `TypeError` naming #924) or 2 (not a function). Without
  them the tables have no member slots. A promise a slot boxes as its result is started (a no-op
  for one that was): an async function called through `any` runs at the call, as in JavaScript,
  whether or not its promise is awaited (#5444). A call whose result goes straight into an
  `await` sets bit 62 of `argc` instead, and its promise is left to that `await`
  (velt_vir `any_awaited.rs`); only in a program that awaits an `any`. A function called through `any` may throw: when the
  program converts to `any` a value holding a function, method or accessor whose error type isn't
  empty (in the value, its fields, elements, options or results, through generic instantiations
  too; a standard library class counts only through its type arguments, not by its own
  methods), `Program::any_calls_throw` is set and every `AnyCall` and `AnyApply` in a user module
  throws `any` (sema counts it as a throw source of the enclosing `try` or function), except
  outside a `try` with a `catch` in a closure whose function type can take no `any` error (one written with a `throws`, a typed `sort`) and in
  the methods glue calls (`toString`, `toJSON`, `get message()`), where it is reported as
  uncaught as in another program. A program that converts an `any` to a promise type is one too when a
  value converted to `any` holds a promise that rejects; the `Promise<T>` written without an
  error type an `any` is stored into then takes `any`'s errors (`Ctx::seed_any_promise`,
  #5489). Where the type that takes the promise is not known (a field of a returned object, the
  right side of `??`, a closure in a field or an array), every `Promise<T>` of that type written
  without an error type does (`Ctx::seed_loose_promises`); where that gives a compile error, the
  program is checked again without it. What a comparator throws leaves its `sort` or `toSorted`, with
  the array as it was (std/lang/sort/stable.velt). The call
  slots then return 4 (the function threw; `*out` holds its error boxed as an `any`), which a
  call in a user function throws as `throw` does and any other caller reports as uncaught. In
  another program the slots run a throwing function so that its error ends the process with
  Node's `Uncaught …` report. These errors are never a compile error: an `any` leaving for an error type
  without one goes on as the value of that type it holds, else as uncaught (`any_error_into`), and
  a program whose check with them has errors is checked without them, then with them off only in
  the functions and `try` bodies the errors come from (`throws/any_call_fns.rs`, #5681). The `AnyCall` slot of a string, an array, a number
  or a boolean dispatches by name to the hook `anyStr_<name>(s, args)`,
  `anyArr_<name><T>(a, args)`, `anyNum_<name>(n, args)` and `anyBool_<name>(b, args)`
  (std/lang/hooks/any_methods.velt; the arguments packed into an `any[]`, the result an `any`),
  comparing only the names the program calls through `any` (`Boxing::any_call_keys`); another
  JavaScript built-in of that kind gives 1, any other name 2. For `u8[]` the
  `anyBytes_<name>(a, args)` hooks in std/lang/hooks/any_array_methods.velt take precedence
  over `anyArr_<name>` for `toString`, `write` and `equals`. A typed proxy's field read or write
  in a user body counts as throwing what its trap throws (#4396) only in a program whose own code
  makes a proxy with a handler other than an empty object literal; `Program::proxy_field_errors`
  is set when a body counted one, and velt_vir then routes those reads' and writes' errors
  (`lower/proxy_routed.rs`; a read calls `Glue::ProxyGetTry`, which gives back what the trap
  threw). Without it they run through the glue, as before. An operation on a
  record that may be a view of a proxy counts the same way ("Record views", below). A function
  whose written `throws` clause doesn't allow such an error loses those of its own reads only
  (`throws/proxy_field_fns.rs`).
- **Members by name**: the slots of a type's `any` table that take a key (`AnyGet`, `AnySet`, `AnyCall`,
  `AnyHas`, `AnyDelete`, …) are functions of the type. Its members' names, in the order they are
  tried, are in a debug build a static table that one call searches (std's `strAmong`; velt_vir
  `lower/key_rows.rs`). A release build compares them one by one, as does a debug build up to three
  names. What follows the members is the same for every type and
  is one function a slot (`lower/slot_rest.rs`), as is the call of a member that holds a function
  (`Glue::AnyCallHeld`).
- Member writes: `x.f = v` / `x["f"] = v` / `x[k] = v` with a `string` or
  `any` key is `AnySet(x, key, v)`, with a number key `AnySetIndex(x, i as f64, v)`, of type
  `void`; `x` is borrowed and `v` boxed and moved in. Used as a value, the assignment is a block
  `{ let t = v; AnySet(x, key, Share(t)); t }`. Both run user code (setters): they are in
  `effects::runs_user_code` and `replaced_holders::glue_args`. `Program::dyn_members`
  also lists each type's `readonly` fields (`DynMemberKind::ReadonlyField`, `def` the type's own
  `Def::Adt`), which a write refuses. The `any` tables get slots 9 `AnySet (data, key, v) -> u8`
  and 10 `AnySetIndex (data, f64, v) -> u8` (velt_vir `lower/any_set.rs`; the slot owns `*v`),
  returning 0, 1 (not supported yet) or 3 (the fixed shape has no such member: Node would add
  it). A number stored in an integer type (a field, an element, a record value, a setter
  parameter) is kept exactly or stops with a `TypeError`; a float narrowed rounds
  (`lower/any_number.rs`). A program with a write makes `any` an identity interface in lowering, so
  an object type converted to `any` is one counted object, never a copy. A write through `any`
  counts as a write of the field it names (or, for a computed key, of every field) for
  `object_copies`.
- `Intrinsic::AnyIsArray(x)` is `Array.isArray(x)` on a dynamic `x`: the class id word of an
  array's or tuple's `any` table is `u64::MAX - 1`. `Array.isArray(x)`, `x instanceof C` of a
  generic class and `typeof x === "function"` (on an `object`; an `unknown` narrows to
  `Function`, below) narrow a dynamic local with `Fact::Class(l, any)` (an `unknown` reads as
  `AnyTo(Share(x))` to `any`; an `any` stays as it is).
- Std's `Intrinsic::AnyIsBuffer(x)` reads bit 4 of the tag word in the program's `any` table.
  A `u8[]` has both the array bit (3) and this bit. Symbol field names start at bit 5 and
  share bit 63 once the word fills. Text conversions use the Buffer's `toString()` slot,
  including for a Buffer in a list. Calling `join` on the Buffer itself joins its bytes.
- `Intrinsic::AnyHas(x, key)` is `key in x` on an `any` `x` (key `string`, or `any`: a number
  names an element by its string), of type `bool`; `x` is borrowed. Lowering evaluates `key`
  before `x`, as JavaScript does, although `x` is the first argument. It runs user code (a
  proxy's `has` trap): in `effects::runs_user_code` and `replaced_holders::glue_args`.
  A third argument, the literal `true` (additive), says that a string key is a string: it finds no
  member kept under a well-known symbol's name (`"[Symbol.iterator]" in x`). Without it the key
  may be that name (std's own tests). A third argument of type `symbol` is the well-known symbol
  whose member `key` names (`Symbol.iterator in x`): a record looks for it among its symbol keys.
  The `any` tables get slot 11 `AnyHas (data, key, symbol) -> u8` (`symbol` null for any other
  key; velt_vir `lower/any_has.rs`; 0 no,
  1 yes, 2 not supported yet, 3 a member a well-known symbol names) only when the program has such
  a test.
- `Intrinsic::AnyDelete(x, key)` (std only, `anyDelete`) is `delete x[key]` with a
  `string` key on an `any` `x` that is not a proxy (borrowed), of type `bool`: a record's entry
  is removed (its `[RECORD_DELETE]`), an optional field made absent, a key the value does not have
  as its own is `true`, an array's `length` `false`. It changes memory (`effects`,
  `replaced_holders::glue_args`). The `any` tables get slot 15 `AnyDelete (data, key) -> u8`
  (velt_vir `lower/any_delete.rs`; 0 false, 1 true, 2 not supported yet, a `TypeError`) only when
  the program has such a call.
- `Intrinsic::AnyKeys(x)` is `Object.keys(x)` on an `any`, `object` or `Function` `x` (borrowed),
  of type `string[]`: the own enumerable string keys of the value held, in JavaScript's order.
  It sets `Program::dyn_members` (a record's keys are its `[RECORD_KEY_NAMES]()`). The `any` tables
  get slot 13 `AnyKeys (data, out: *string[]) -> u8` (velt_vir `lower/any_keys.rs`; 0 written, 1 not
  supported yet) only when the program has such a call; `null` / `undefined` are tested before the
  slot. An object literal spreading an `any` or `object` (`{ ...a }`) is a `Record<string, any>`
  literal whose spread is a call of the hook `spreadAny(r, a)` (std/lang/hooks). `JSON.stringify`
  accepts dynamic types anywhere in its argument's type: std's writer of dynamic values
  (std/encoding/json/any.velt) reads the value through velt/reflect, which is slot 18
  `AnyReflect (data, op, index, text: *string, value: *any) -> u64` of the value's table (velt_vir
  `lower/any_reflect.rs`; present only when the program reflects), after testing the tag for
  `undefined`, a function or a symbol (left out as a member, `null` as an element, a `TypeError` at
  the top).
- A nothing in a slot (#2350): `null!` / `undefined!` where a type without that nothing is
  expected, and `null as T` of such a `T`, are `AnyTo<T>` of the dynamic nothing; `null as any`
  is the plain cast. Either in a program's own code sets `Program::nothing_slots` (additive),
  and the loader then loads `Proxy`. Lowering treats such a program as one with `new Proxy`
  (proxiable types, velt_vir `lower/proxy_typed.rs`), and `AnyTo` of a nothing to a proxiable
  type is a view of that nothing (`lower/any_view.rs`): a tagged `Proxy` whose `get` / `set`
  traps throw Node's `TypeError`, one per nothing. `IsNull`, `IsNullish` and `Truthy` of a class
  or object type, which sema makes where it would otherwise give a constant (`x === null`,
  `x ?? d`, `if (x)`, `typeof x`), test for one; a pattern on a `T | null` holding one sees the
  nothing (`None`), and `String(x)` writes `null`. `x || d` of such a type is `IsNullish(x) ? d :
  x`, and `x && y` the `AnyTo` of a `null` where `x` is one. An interface or a union holding a
  view is tested the same way (the table of an interface value with one is that of a class that
  implements the interface and may be a proxy, else one of its own without methods, velt_vir
  `VtableKey::Nothing`), and becomes the nothing of a `T | null` it is stored in; where a
  narrowing reads the payload of such an option that has none, lowering makes the view again
  (`lower/view_options.rs`). Elsewhere `AnyTo` of a nothing to a
  type that can't hold one (`string`, numbers, a `struct`) stays the `TypeError`.
- Proxy and Reflect (#823): the `Proxy` class (std/lang/proxy/index.velt; `#target: any`, `#handler:
  ProxyHandler<any>`) and `Reflect` (static methods), globals that a program loads when a module
  names one of them (std/prelude/global/proxy.velt); a program that doesn't has no proxies, and
  sema calls the prelude's helpers below, which don't test for one. Sema converts `new
  Proxy(...)` (written outside the standard library; type arguments dropped) to `any` at once
  (`ToDyn`); `AnyTo` converts it to a typed value like any other `any`. The member slots of the
  `Proxy` class's `any` table call its `[PROXY_GET](key, receiver)`,
  `[PROXY_SET](key, value, receiver)` and `[PROXY_HAS](key)` (keys of std/lang/hooks/keys.velt;
  velt_vir `lower/any_proxy.rs`), which run the handler's traps or forward to the target; its
  keys slot (`AnyKeys`) calls `[PROXY_KEYS]()` (the `ownKeys` and `getOwnPropertyDescriptor`
  traps). A proxy of a function is a function (#3978): `typeof` asks `[PROXY_IS_FUNCTION]()`,
  and its `AnyApply` slot, a member call that reads one (`AnyCall` of an object or a proxy) and
  `AnyApplyThis` call `[PROXY_CALLEE]()`, then the handler's `apply` trap
  (`[PROXY_APPLY](thisArg, args)`) or the target with the same `this` (velt_vir
  `lower/proxy_apply.rs`); `p.call` / `p.apply` / `p.bind` of one with a trap are
  `[PROXY_FN_METHOD](key, args)`, after the `get` trap read `call` / `apply` / `bind` (which
  `Reflect.get` answers `undefined` for where the value has no such member: JavaScript's
  `Function.prototype` methods). An `apply` trap's error reaches the caller's `catch` for `f(args)` in a user module
  (`AnyApply` is a throw source of `[PROXY_APPLY]`, sema `any_op`; lowering calls it directly
  for a proxy whose call runs a trap); from glue (member calls, `call` / `apply`) it is
  uncaught. A class object called through `any` (`AnyApply` of a `classObject` closure, also
  through a proxy) answers status 3 with Node's message in `*out`, which the call site throws
  as a `TypeError` where a `catch` of the function takes one (std's `classCallError`; velt_vir
  `any_not_fn.rs`), else stops with it. The object of a class with static members of its own or
  of a base class (`classObjectStatics`, `classObjectMethods`) keeps a function sema writes for
  them as its capture `ask`, `(key: string, op: number, v: any) => any`: `op` 0 gives the member's
  value, 1 whether there is one, 2 writes it (false for one that isn't a field `any` can write), 3
  gives the names of its own static fields, each ended by a NUL. The member slots of those two function types ask it
  (std/lang/hooks/class_statics.velt; sema `body/expr/class_statics.rs`, velt_vir
  `lower/class_statics.rs`, #5478). `delete o.k` / `delete o[k]` of an `any` or `object` is a
  call of the hook `anyDeleteMember(o, k)` (`anyDeleteProxy` once `Proxy` is loaded: a proxy's
  `deleteProperty` trap; another value's `Intrinsic::AnyDelete`, std only, through slot 15
  `AnyDelete (data, key: *string) -> u8` of its table, velt_vir `lower/any_delete.rs`), and the
  versions of the prelude's spread, `Object.hasOwn`, `Object.values` and `Object.entries` helpers
  for `any` (std/lang/hooks) in velt/lang/hooks/proxy (`spreadAnyProxy`, …, called instead once
  `Proxy` is loaded) run a proxy's traps in Node's order. With a symbol constant as the key,
  `o[KEY]`, `o[KEY] = v`, `KEY in o`, `delete o[KEY]` and `Object.hasOwn(o, KEY)` of an `any` in a
  program that has loaded `Proxy` are calls of `anyGetSym` / `anySetSym` / `anyHasSym` /
  `anyDeleteSym` / `anyHasOwnSym(o, name, KEY)` (std/lang/hooks/proxy.velt), which pass the symbol
  to a proxy and use the member name `name` on other values; `new Proxy(t, h)` with an `h` typed
  `any` is `proxyNewAny(t, h)`. In a program whose own code has a `new Proxy`, `Object.keys(x)` of a
  class instance or object `x` is `IsTypedProxy(x) ? proxyKeysOf(x) : Object.keys(x)`
  (`Intrinsic::IsTypedProxy`, made by sema: a test of the pointer's tag bit, `false` for a type that
  cannot hold a proxy). A spread `{ ...x }` (and an object pattern's `...rest`) of such an `x` makes
  the same test, once: `const <source> = IsTypedProxy(x) ? proxySpreadFields(x, names, taken) as T :
  x`, an `AnyTo` of a list, which no other `AnyTo` is (velt_sema's `spread_sources.rs`). Lowering
  gives the variable `x` itself, not counted, or an object of the proxy's entries
  (`Glue::SpreadCopy`, spread_source.rs), and the literal reads its fields either way as those of a
  plain object. `FieldPresent` of a required field of it says whether the proxy has the key; the
  key order comes from the entries (`key_order::PLAN_PROXY`). A class instance's entries are a list
  instead (`proxySpread(x, taken)`), and each field, its presence and the order are looked up in it
  (`proxySpreadGet`, `proxySpreadHas`, `proxySpreadOrder`; `spread_proxy.rs`).
  Reflection on a
  proxy for `JSON.stringify` (`AnyReflect`'s hook operation) gives what `[PROXY_JSON](self)`
  returns. The prelude's own dynamic operations don't set `Program::dyn_members`; a `new Proxy` or a
  `Reflect.*` call in the program's own code does, and a `Reflect.set` call counts as a write of
  every field for `object_copies` (a `new Proxy` does not: every write reaching a target through a
  proxy starts at a noted write). Lowering recognizes the two classes by their qualified names
  (`std/lang/proxy::Proxy`, `std/lang/proxy/reflect::Reflect`; a program's own class named `Proxy`
  is its own) and numbers them last among class ids, so programs without them keep theirs.
- Traps that throw (#1174): the function types of `ProxyHandler`'s traps
  (std/lang/proxy/descriptor.velt) are sites like the function types a user module writes
  without `throws` (sema `throws/fn_types.rs`): a closure stored into one adds its errors
  (`Error` classes) to it, so a call of a trap in `Proxy[PROXY_GET]` & co. throws them and the
  `Proxy` methods' error types are inferred as any function's. `Intrinsic::AnyGet` /
  `AnyIndex` (`[PROXY_GET]`), `AnySet` / `AnySetIndex` (`[PROXY_SET]`), `AnyHas`
  (`[PROXY_HAS]`) and `AnyKeys` (`[PROXY_KEYS]`) in a user module or in std/lang/proxy (whose
  `Reflect` functions reach a target that may be a proxy) of a program that has loaded `Proxy`
  are a throw source `ThrowSrc::Call` of that `Proxy` method at the operation (sema `any_op`):
  the operation throws what the method throws, empty when no trap throws. The HIR encoding is
  the same either way. Lowering derives the same error type from the method's final `throws`
  (velt_vir `lower/proxy_throws.rs`): when it is not empty, such an operation in a function of
  a user module or of std/lang/proxy tests whether the value's descriptor is the `Proxy` class's
  table and then calls the method directly, as a call of a throwing function (its error goes to
  the innermost handler or leaves the function, errors.rs); other values take the slot. A
  program whose traps throw nothing has no such test. An operation sema
  writes as a call of a prelude helper instead (`x.constructor` as `anyConstructor`, a symbol
  key as `anyGetSym` / `anySetSym`, `anyIsArrayProxy`, the text and operator helpers of an
  `any`) is a throw source `ThrowSrc::Call` of that helper, as a written call is: its caller
  throws what the helper's body (the class dispatch of `anyConstructor`, say) is inferred to
  throw. `Intrinsic::AnyCall` (`o.m(args)`) in a user module, in a body
  whose error type is inferred (not a written `throws` clause or a closure's expected one) or
  inside a `try` of the body that has a `catch`, is also a throw source of what the traps throw: `[PROXY_GET]`, and for one of the array methods
  a proxy of an array runs (`velt_common::std_modules::PROXY_ARRAY_METHODS`) `[PROXY_SET]`,
  `[PROXY_HAS]` and `[PROXY_DELETE_PROPERTY]`; none for `call`, `apply` and `bind`. Lowering
  (velt_vir `lower/proxy_member_call.rs`), where `[PROXY_GET]` or `[PROXY_ARRAY_CALL]` throws
  and the error has a `catch` or a throwing function to go to, tests for a proxy with traps and
  runs the call's steps at the site, calling those methods directly: an error goes there when
  that error type holds it, else it is reported as uncaught. The array methods' algorithms
  throw Node's `TypeError`s (std/lang/proxy/array*.velt), which are not counted: a `catch` takes
  one when it takes a `TypeError`, as for a missing method, and a `catch` that only those
  counted sources make more than `never` takes `TypeError` besides them (`proxy_call_catch_type`,
  as `not_fn_catch_type` gives a `never` one it, #1422); the call slot (a call with
  nowhere to route its error) panics on them, as before (`finish_ready_call`). The modules
  that call their callbacks and comparators are `ANY_CALL_MODULES`. Everywhere else a
  `Proxy` method that throws is called from (descriptor slots, including `AnyCall`, typed
  proxies, JSON, printing, the rest of the standard library) its error ends the process with
  Node's `Uncaught …` report (`ScopeKind::Uncaught` around the call).
- Typed proxies (#823, velt_vir `lower/proxy_typed.rs`): in a program that lowers a `ToDyn` of
  a `Proxy`, the class hierarchies and object types that `AnyTo` in the program's own code
  converts to, and what values of those types are upcast to (`Upcast`), are *proxiable*
  (`VELT_DEBUG_PROXY=1` lists them). Of the classes only those a proxy of the program can stand for
  (#7708, `lower/proxy_close/origin.rs`): the target of a `new Proxy` may be an instance of it, by
  the target's type or what was put into the `const` of type `any` it is, or the proxy is cast to
  it (or to an option or a union of it) in the function that makes it. Where a target's origin isn't known, all of them. Any other
  proxy cast to a class is a `TypeError`. A value of a proxiable type is the object's address, or the
  `Proxy` object's address with bit 0 set: `AnyTo` of an `any` holding a `Proxy` sets the bit,
  boxing clears it again. Field reads, writes and compound assignments on a proxiable type test
  the bit and call the `get` / `set` traps (glue `ProxyGet` / `ProxySet` per field type), counts
  clear the bit, and drop and format glue handle the `Proxy` object. Transfer, many-threads
  check and clone glue of a proxiable type (and of interface values, which may hold one) handle
  the `Proxy` object as an `any` holding it, then set the bit again; `instanceof` reads the
  target's class; weak map keys are the untagged `Proxy` object (values of a proxiable type are
  boxed), and a `WeakRef` keeps the tagged word (rt_abi.md). Sema's update-as-value blocks
  (`{ let tmp = s.f; s.f += 1; tmp }`, `{ s.f += 1; s.f }`) on a proxiable field are lowered
  with one read, and assignment-as-value blocks (`{ s.f = v; s.f }`) with none (the value is
  `v`); a field read on a proxiable type counts as running user code when lowering orders
  operands (`sequence.rs`). Without proxiable types none of this code exists.
  Method calls through a proxy whose handler has a `get` trap (velt_vir
  `lower/proxy_method.rs`): in a program with proxiable types, `AnyGet` of a method name on a
  class object gives the method read as a value, a function value whose code is the method's
  unbound thunk and whose env is one static object with null drop and clone entries, shared by
  all of them (called on its own it throws a `TypeError`). That env is what
  `Intrinsic::AnyUnboundMethod` tests: `(x: borrow any) -> bool`, whether `x` holds such a value,
  which no other function value does. `f.call(o)` of a value read as `o.m` uses it to call a
  function value as read and to read a method again (velt_sema `call_apply.rs`). A method with
  no value (generic, throwing, async, a generator) stops at the read. A method call on a
  proxiable class whose receiver holds such a proxy first runs `[PROXY_GET](name, receiver)`
  (after the receiver, before the other arguments) and checks that the answer is the method
  about to run read as a value (for a virtual call, the instance in the target's vtable entry);
  the call then runs with `this` the proxy. A `super.m()` call (`Program::super_calls`) does not
  read through the proxy, as in JavaScript. An async method, or one that owns its receiver,
  cannot be read as a value: a call of one through a proxy with a `get` trap is a `TypeError`
  naming #823. A call of a function-typed field of a proxiable object type (`Callee::Indirect`
  of a `Field`) whose base holds a proxy reads the field with `[PROXY_GET]` (before the
  arguments) and calls the answer through its `AnyApply` slot with the arguments boxed, its
  result converted to the field's result type (velt_vir `lower/proxy_call.rs`). Object
  conversions keep a proxy's identity: `AdtLit` has `converted` ("Object conversions" below),
  and a converted literal whose source has a proxiable type gives the source's proxy when it
  holds one (and makes the target type proxiable, as `Upcast` does).
  Accessors (velt_vir `lower/proxy_getter.rs`): a class's getter read, or setter written, on a
  receiver that holds a proxy is `[PROXY_GET]` or `[PROXY_SET]` of its name, as a field's is.
  `Reflect.get` and `Reflect.set` with a receiver run the target's accessor with `this` the
  receiver (velt_vir `lower/any_receiver.rs`, std/lang/proxy/receiver.velt): `Intrinsic::AnyAccessor`,
  `(x: borrow any, key: borrow any, setter: bool) -> any`, gives it from slot 21 of the `any`
  table as a function that takes its `this` first (`Intrinsic::AnyHasAccessor`: whether there may be one). For
  another `this` than the literal, a literal stores each member that uses `this` a second time, in a
  hidden field (`#get k`, `#set k`, `#call k`) with `this` an `any` (velt_sema `literal_receiver.rs`).
- Views (#1485, velt_vir `lower/any_view.rs`): in a program with typed proxies, `AnyTo` to a
  proxiable object type (not a class) of an `any` holding an object or function of another type
  (and not a proxy) is the tagged result of the prelude's `Proxy[PROXY_VIEW](x)`, a `Proxy`
  without traps whose `#view` is set: field reads and writes run its forwarding `[PROXY_GET]` /
  `[PROXY_SET]` and check the value as the field's type. A tagged value whose `Proxy` is a view
  converts to `any` as the `any` it holds (`[PROXY_TARGET]()`, the view released), so the view
  is the object to every dynamic operation. The conversion gives the object's live view when it
  has one (std's table of views, rt_abi.md "Views", which `[PROXY_VIEW]`'s result
  enters and a view's drop leaves), so an object has at most one view at a time, and `===` and
  key hashes on a proxiable type compare the pointer, as on any object type. A weak key of such
  a type goes the way of an `object` key, by the `any` the value converts to (velt_vir
  `lower/weak_view.rs`). Object patterns, `FieldPresent` and `JSON.stringify` on a proxiable
  type read a tagged value through its traps (`JSON` as the `any` it converts to). The
  prelude's `proxyKeysOf`, `proxyHas`, `proxyHasOwnOf` and `proxyAny`, which sema calls behind
  `IsTypedProxy`, take such a value (not a proxy once in an `any`) as a plain one.
  A program with views and no `new Proxy` (nor an array method of `Array.prototype` called through
  `any`) compiles none of the code that runs traps: `new Proxy` in the program's own code is a
  block that notes `noteStdUse("proxy")` before it, std's code that runs a trap is behind
  `stdUsed("proxy")`, and the `Proxy` methods go to the object viewed (std/lang/proxy/view.velt).
- Array views (#1485, velt_vir `lower/array_view.rs`, std/lang/hooks; additive): the
  array types that `AnyTo` targets in the program's own code (also as a union's array member),
  and the arrays their elements hold, are boxed *view types*. `AnyTo` to a view type of an `any`
  holding an array (or tuple) that is no such value is a box whose header is
  `{ data: view | 1, len: 0, cap: 0 }`, `view` the hook object `ArrayView<T>`
  (std/lang/hooks/array_view.velt; `target`: the original as an `any`, `seen`: a mirror `T[]`). A
  view's own header has length 0, so an `Index` read or target below the header's length, a
  `for...of` step below it and a `push` with room are a plain array's, with no test; past the length
  (a view always is), for `ArrayLen` when the header's length is 0, before a `push` grows the array,
  and for every other access to the contents (`content`), the header is tested: a view's is bit 0
  of `data` set **and** `len | cap == 0` (bit 0 alone is not enough: an array over memory it
  doesn't own, `addressArray`, starts wherever that memory does, at an odd address for a string's
  bytes, and has elements; an empty one has bit 0 of its address cleared where it is made, and an
  owned one, `addressArrayOwned`, has a capacity). A view first
  syncs the mirror as far as the access needs (`arrayViewSyncAt` for an `Index` or a `for...of`
  step, `arrayViewSyncSet` before a store over an element, which reads none, `arrayViewSyncLen`
  before a `push` / `pop` / `truncate`, `arrayViewSync` for the rest: an
  element still `===` the original's is kept, others are converted again; elements are converted in
  order as first reached) and the access runs on the mirror; `ArrayLen` is the original's length
  (`arrayViewLen`). A loop with such tests runs as a copy without the view side
  (`lower/view_unswitch/`): a test of a box in a local the loop does not change (by assignment or
  through its address) is false in the copy, entered after one test before the loop (a box never
  becomes a view); any other test that finds a view, and an `Index` past the header's length, go on
  in the original loop at the same point, except an `Index` of a header the copy knows is plain
  (`lower/view_unswitch/plain.rs`: one a test before found plain, with nothing in between that may
  write memory), where it is a plain array's out-of-bounds error. The copy's locals are its own,
  except those whose address the loop takes (a string buffer, a captured `let`), which the copy and
  the original share. Array intrinsics that change the array, and assignments whose target goes
  through a view type, write the mirror back after the change, only the written element for an
  `Index` target and a swap (`arrayViewFlushAt`), the new tail or length for `push` / `pop` /
  `truncate` (`arrayViewFlushFrom`), else all of it (`arrayViewFlush`). A call of
  `std/lang/sort/stable::stableSort` on a view sorts a copy of the mirror instead (`arrayViewSort`);
  `ArrayMove` / `ArraySetLen` / `ArrayCopyBytes` on a view stop with a `TypeError`. std's
  table of array views (rt_abi.md "Views") keeps one live view per (original, view type), so two
  conversions give one box. A view converts to `any` as its `target`, drops by leaving the table and
  releasing the view object, and deep-copies or transfers as a plain array of the mirror (a transfer
  in place leaves the table first). Sema writes a cast `xs as U[]` of an `S[]` with comparable
  element types (or to a union with one array member `U[]`) as `AnyTo(U[], xs as any)`, upcast to
  the union. An existing tuple where a read-only array is expected (`body/expr/tuple_to_array.rs`:
  a place or a call's result, each element converting, or read as the new type by a view of its
  own, and read out of an `any` as its own type: `taken_twice` there has the tests of a union's
  members) is the same `AnyTo(U[], t as any)`. The elements with a view of their own
  (`body/expr/viewed_elements.rs`, #5408) are arrays and tuples as a wider read-only array, and
  objects of an object literal type and records as a record with string keys, at any depth
  (`[string, { id: number }]` as `readonly Json[]`); so are those of an existing array. A function
  with properties read as the same shape whose call takes only `never` (`never_call.rs`, #5373) is
  the one box: `AnyTo` such a type, alone or in a union, takes an `any` of every callable object
  type with the same fields (`Glue::AnyNeverCall`, built once those are known), and `===` of two
  `any`s holding one box at two such types is true (`Boxing::any_never_calls`). The
  tuple types such an `AnyTo` reads from, with the tuple types of their elements, are boxed, so the
  `any` holds the tuple itself and a later write to the tuple shows through the view. Where a
  mutable array is expected, a fresh tuple is rebuilt as an array literal and an existing one is
  an error.
- Record views (#379, velt_vir `lower/record_view.rs`, std/lang/hooks/any_record.velt;
  additive): the record types with `any` values (after `unknown` is erased) that `AnyTo` targets
  in the program's own code are *view types*. `AnyTo` to one of an `any` holding an object or
  another record is a view of that object, not a copy: a `Record<string, any>` whose entries
  (field 0) mirror the source's and whose field 4 (`view`, a `u64`, 0 in every other record) is a
  counted pointer to the hook object `RecordViewSource` (`target`: the source as an `any`).
  Sema converts a record of other values, or an object of an object literal type, where such a
  record is expected through `any` the same way. In a program that
  makes proxies, the record types with string keys and other values that `AnyTo` targets are view
  types too, for a proxy alone (no such type is proxiable), so a proxy held as a record runs its
  traps. std's `Record` methods call eight intrinsics:
  `RecordViewIs(r)` (a test of field 4) guards `RecordViewGet`, `RecordViewHas`, `RecordViewSet`
  and `RecordViewDelete` (a key read, tested, written or deleted on the source through `any`; a
  symbol key where `RecordViewProxy(r)`, the source is a proxy) and `RecordViewKeys` (the
  source's keys). `RecordViewKeys(r, own)` and `RecordViewHas(r, k, enumerable)` take a literal
  flag: `true` asks a proxy source's `ownKeys` trap alone (its string and symbol keys, an
  array of `string | symbol`), and its `getOwnPropertyDescriptor` trap for an enumerable
  property (`Object.assign`'s order), any other source as with `false`.
  `RecordViewSync(r)` (the mirror rebuilt from the source, before a read of the
  whole record) tests field 4 itself. In any other record type `RecordViewIs`, `RecordViewProxy`
  and `RecordViewHas` are `false`, `RecordViewGet` and `RecordViewKeys` a zero value (behind that
  `false`) and the others no code at all. Field 0 is `Map<K, V> | null`: a record makes its
  map at its first write (a shaped record, an empty one and a spread copy of a shaped one have
  none). The glue that reads field 0 directly (formatting, `AnyReflect`, string conversion's
  null-prototype test) syncs a view first and reads a null field 0 as no entries. It never makes
  the map: the record may be a `readonly` or `frozen` parameter.
  Only a write makes it, with `[RECORD_MAP]()` (a view's write through `recordViewTrySetOne`
  included); a deep copy or a view sent to another task is a plain record (field 4 zero), its
  field 0 copied as the `Map | null` it is.
  std's `Record` methods throw nothing, so in a program whose proxies may have the trap an
  operation runs, the program's own code runs it at the operation (#5424, velt_sema
  `body/expr/proxy_record_errors.rs`), and the body throws what the trap throws. A keyed read,
  write or test with a string key, and `Object.keys`, stay calls of the `Record` method, before
  which velt_vir tests for a view of a proxy and calls the `Proxy` method
  (`lower/record_routed.rs`), where that throws. Any other operation (a delete, `in` and a
  symbol key, `Object.values` and `entries`, a spread, `Object.assign`, own keys and
  descriptors, a `for...in` step) calls the hook of std/lang/hooks/proxy_record.velt that stands
  for the method. `JSON.stringify` reads a view of a proxy, or a proxy held as `any`, as
  it writes it, keeps the first error a trap throws and runs no trap after it
  (std/encoding/json/generate/entries.velt, std/lang/hooks/proxy_json.velt); the calling function
  throws that error, as any other operation's (`json_trap_src`). Node's own `TypeError`s stay
  faults: only a `catch` of the function that holds the operation takes one. That of a write or a
  delete whose `set` or `deleteProperty` trap answers `false` is an error the function throws too,
  in a program with such a trap that may answer something else than `true` (#5474, velt_sema
  `body/expr/proxy_refusals.rs`). In glue and in std's code given a record (printing one, say) a trap's error still
  ends the process, as does what a getter of a source that is no proxy throws in any view operation.
  Identity: std's table of object views (rt_abi.md "Views"), keyed by the source object's
  address with bit 0 set; the view's drop removes its entry and releases the source.
- Tuple views (#3055, velt_vir `lower/tuple_view.rs`, std/lang/hooks/tuple_view.velt;
  additive): the tuple types that `AnyTo` targets in the program's own code, and the tuple types
  among their elements, are boxed *tuple view types*. Sema writes an existing tuple used where a
  tuple of other element types is expected (`body/expr/tuple_view_cast.rs`
  `dynamic_tuple_view`: a place, or a call whose callee returns a type parameter, each element
  type converting to the target's; a union with one tuple member takes it as that member) as
  `AnyTo(U, t as any)`, so a write through either name is seen through the other, as in Node. A
  tuple asserted with `as` to a tuple type whose elements are narrower or wider
  (`v as [St, string]` of a `v: [object, string]`, `body/expr/narrowing_casts.rs`
  `tuple_assertion`) is the same `AnyTo(U, v as any)`, its elements checked first as the
  assertion checks them (its message and location): any expression but a variable or field path
  (an element, a call's result) is first evaluated once into a temporary. A tuple literal
  asserted is rebuilt, and so is a call's fresh result used where the other tuple type is
  expected (a new tuple, as before). In a program with tuple view types,
  the tuple types such an `AnyTo` reads from, and every tuple type converted to `any`, are boxed
  too (VIR fact `tuple_view_sources`), so the `any` holds the tuple itself: a write through a
  view reaches a tuple original whichever way its `any` came, and so does `AnySetIndex` of an
  element. In a program without them that write stops with a `TypeError` (the `any` holds a
  copy). A view type's box has one word before the elements: 0 for a plain tuple, else the
  hook object `TupleView` (`target`: the original as an `any`) tagged with bit 0. The elements
  are the view's mirror. A read of element `i` of a view first brings it up to date
  (`tupleViewAt`, converted unless `tupleViewKeeps` finds the same value). A write writes the
  element, then that element only to the original (`tupleViewSet`, a `TypeError` when the
  original cannot hold the value, as for array views): the mirror's other elements may be stale. Any other access to the contents brings every element up to date.
  A conversion converts every element at once, but for the pairs `Object.entries` gives of an
  object with keys its type lacks: `TupleView.read` has a bit for each element the mirror
  holds, and another is converted where a read reaches it (velt_vir `lazy_parts.rs`). A name
  that a pattern binds to such an element is an `any` (velt_sema `kept_pairs.rs`): a `Binding` of
  type `any` in a `Tuple` pattern whose element has another type takes the original's element, and
  each read of the name is `AnyTo(T, Share(v))`.
  The runtime's table of array views (rt_abi.md "Views") holds tuple views too, keyed by the
  original's data pointer and the view type, so two conversions of one value give one box. A
  view converts to `any` as its `target`. It drops its elements, the view object and its table
  entry. It deep-copies or transfers as a plain tuple of its elements brought up to date. A
  loop that tests view words runs a copy without the tests while no `TupleView` is alive
  (`tupleViewsLive`, a count std keeps; velt_vir `lower/view_unswitch/mod.rs`). A
  program with no such conversion has no tuple view types, and its VIR is unchanged.
- Object conversions (#650, #651; sema `body/expr/object_copy.rs`): an object type converted to
  another object type whose fields it has (in another order, or only some of them) is an
  `AdtLit` of the expected type with `converted: Conversion::Copy`, whose fields each read the
  source place (`Field` of it, possibly under `Share`) or are absent (`null` for an optional
  field the source lacks); a source that is not a place is bound to a `let` first. Every other
  `AdtLit` has `Conversion::No`. Lowering builds the literal, except that when the source's type
  is proxiable (typed proxies, above) and the source holds a proxy, the value is that proxy (a
  new reference, the bit kept; #823). A conversion whose copy the program could
  tell from the original (`object_copies/`: a later write, `===`, ...) is a compile error,
  except in a program whose own code constructs a `Proxy` when no `AdtLit` in the program builds
  the source type: then it is `Conversion::ProxyOnly`, and a plain source throws a `TypeError`
  naming #823 instead of being copied (a proxy is still shared).
- Interface adapters (#1153): a value of `Dyn(I, A)` (or of a type implementing `I<A>`, made
  an interface value first) converted to `Dyn(I, B)`, where each of `B` is the same as in `A`
  or dynamic, is `ToDyn` of an `AdtLit` of a hidden struct `<I> adapter` with one field, the
  original interface value (moved in; dropping the adapter drops it), through an `ImplDef` of
  `I<B>` for that struct. Sema makes one struct and impl per `(I, A, B)` the program converts
  (`Ctx::iface_adapters`). Each impl method (`<I> adapter.<m>`, `this` borrowed) calls the same
  slot of the field (`Callee::Dyn`), its arguments converted with `AnyTo` (or, for a function,
  an arrow adapting each call) and its result boxed with `ToDyn` of `Program::any_impl` (or
  adapted in turn). The struct is in `Program::counted_objects`, so a share of the converted
  value shares the adapter and the one original it holds. A parameter of type `unknown[]`,
  `Map<unknown, unknown>` or `Set<unknown>` is passed as a `const` initialized by a call of the
  prelude's `unknownArrayIn` / `unknownMapIn` (std/lang/hooks) or
  `unknownSetIn` (std/collections/set.velt) on the `unknown` argument, and after the slot call
  (its result kept in a temporary) the matching `…Out` writes the copy back; the helpers use
  `AnyCall` / `AnyIndex` / `AnySetIndex`, and such an adapter sets `Program::dyn_members`.
  Once a field of `I` is written through an interface value (`iface_writes`), the impl gets a
  setter (`<I> adapter.<set f>`, `this` borrowed mutably, the value owned) per field, which
  calls the field's setter slot on the wrapped value with the value converted as an argument
  is. Likewise, once a method of `I` is written through an interface value
  (`iface_method_writes`), the impl gets a method setter (`<I> adapter.<set m()>`, slot
  `methods + 2 × fields + j`) per method: a written method's calls the wrapped value's method
  setter slot with the function converted as an argument is (`adapter_method_setter`), the
  others are empty setters, never called. Lowering sees only these ordinary forms, and finds the
  adapters by their struct (a name ending in ` adapter`, one interface field): their tables' class
  id word says so, and `===`, `Set`/`Map` key hashes, `instanceof` and the downcast after it look
  through them at the wrapped value, and a conversion of one to `any`, `unknown` or `object` holds
  the wrapped value instead. An `AnyTo` of `Dyn(I, B)` (or `Dyn(I, B) | null`) with a dynamic
  argument also gets one generic adapter, made once every body is checked (`iface_adapt_dynamic`): a
  struct over one type parameter per dynamic argument of `B` (`T0..`), wrapping a `Dyn(I, A)` whose
  arguments are those parameters there and `B`'s elsewhere, with a generic impl of `I<B>`; its slots
  box and check `T0..` as generic code does. Lowering takes a dynamic value holding a type that
  implements `I<A>` (itself or through its nearest implementing base class) through that
  implementation, then the adapter's instance at `A`'s arguments; a generic adapter's struct is
  counted (`counted_objects`) at every instance. A field read through an adapter whose type is an
  array of `I` values at other arguments (`kids: Tree<T>[]`) is a new array of the elements, each
  adapted (`map`), and so is a method's result of such a type; such a field has a setter that is
  never called. Once every body is checked, each read of such a field or method result through `I`
  at a dynamic argument or one naming a type parameter is a compile error unless the array is used
  in place without changing it (an element, `.length`, a test, a method that leaves it unchanged and
  keeps no iterator: `body/expr/iface_field.rs`; not `for…of`), and so is a write of the field. An
  interface whose function types take or give such an array has no adapter to other arguments.
- `Program::type_names` names structural types as messages do: a type alias's (`type P = …`)
  and a field-only interface's object type, after `readonly` erasure; a type two names reach
  has none. Lowering's `TypeError`s use it.
- `object` and `Function` (issue #926) are two more interfaces of `prelude/dynamic.velt`:
  `TyKind::Dyn(object | Function, [])`, named by `Program::object` / `Program::function` (set
  with `any_impl`). They are dynamic types like `any`: the same representation, `ToDyn` with
  `any_impl`, the same tables, `AnyTo` to convert out, and lowering's `is_dynamic` covers them.
  Sema only lets objects (classes, object types, arrays, tuples, maps, functions, interface
  values) into `object` and functions into `Function`; `find_impl` of either interface answers
  for the type, so `T extends object` is a bound that primitives fail. A `ToDyn` operand may then
  be a type parameter bound by `object` / `Function`; when its instantiation is itself dynamic,
  lowering keeps the value as it is. `x as object` of a type parameter without that bound (or
  of one `| null`) is such a `ToDyn` too; lowering unpacks an option or union instantiation and
  stops with a `TypeError` on a primitive. The one `ToDyn` with a dynamic operand is a weak
  operation's key (`WeakMap.set(k, v)` and the others, `new WeakRef(k)`) written `any` and
  converted to `object` unchecked: a primitive reaches the operation, which behaves as in
  JavaScript. A variable passed there as the key is shared (`Intrinsic::Share`), not moved.
  A call of a `Function` is `AnyApply` (result `any`).
  `AnyTo` from `any` / `unknown` to `object` checks the tag: a boolean, number, string or
  symbol is a `TypeError`. `typeof x === "function"` narrows an `unknown` local with
  `Fact::Class(l, Function)`. Once
  any value converts to `object` / `Function`, lowering converts objects to every dynamic type by
  identity (one counted object, as with a write through `any`), so `Set<object>` keys compare by
  identity whichever dynamic type a value went through. So does a program that compares two `any`s
  neither of which is a literal or a primitive made dynamic (`AnyStrictEq` / `AnyLooseEq`), compares
  `any`s in generic code, or keys a `Set` / `Map` by them (#1256).
- Compile errors (#924): a change in place of a member of an `any` other than an assignment, a
  compound assignment or `++` / `--` (`x.f.push(v)`: "changing a member of an `any` in place is
  not supported yet"), `JSON.parse` into a dynamic type (the decoder's generator,
  std/encoding/json/generate/parse_check.velt) and `JSON.parse(text, reviver)`. `for...of` over
  an `any` iterates an array and stops with a `TypeError` on any other value (velt_sema
  `body/for_any.rs`).
- `Program::object_views` (additive, #4709) lists where an object becomes a view at an object
  type of another layout (velt_vir `lower/any_view.rs`): an `AnyTo` of a value at one of `casts`
  (the value's span), or in one of the interface-field getters `getters`, and a field read through
  such a view. It makes one of an object of type `s` converted to `t` for a pair `(s, t)` of
  `pairs`, which velt_sema `view_refusal.rs` accepts (`s` may be a record with string keys,
  whose entries the fields are, `record_cast_views.rs`); an object of class `s` held as a base class
  of `s` is one too, told by its class id. Any other conversion, and one of another
  object, is what it is in a program without views, but that a view the program holds, converted
  to `any` and back, is that view. Where a program constructs a `Proxy` or puts a nothing in a
  slot, every conversion to a proxiable type makes a view instead (typed proxies). At a type of
  `uncopied` an object that becomes no view is not copied either: the conversion fails, as a write
  to the copy would be lost. So does the read of a view's part, an object of type `s`, as a `t` for a
  pair `(s, t)` of `unkept` (a cast the program writes still copies it).
  An object literal with accessors where an object type or a fields-only interface is expected is
  such a pair too, of the literal's struct and that type, accepted without `view_refusal.rs`
  (velt_sema `object_view_cast.rs`): the check counts its program as one that makes proxies
  (`Assumed::literal_views`), lowering tests only the types of the pairs. `anywhere`: the type is
  known only per instantiation, so every conversion may make a view.
- `Program::any_fn_views` (additive, #1935) lists functions `(f: any) => F` (one `Owned`
  parameter), one per function type `F`, their result type, with no other function of that
  result type. Each returns the closure calling `f` through `any` that a conversion of an `any`
  to `F` makes in sema. Lowering calls the one whose result is the target when an `AnyTo` it
  makes inside another conversion (a field of an object type filled from a record or object, an
  array view's element, a record's value, a type parameter's type at an instantiation) meets a function of another type than `F`, if only for what it throws;
  it passes the `any`, which the function takes. The glue of a write or a call through `any`
  (`AnySet`, `AnySetIndex`, `AnyCall`, `AnyApply`) converts a value to a member's or a parameter's
  type the same way (#5444): sema lists those function types too, where they are written without
  `throws` (`dynamic_write_views.rs`). A union with one function member converts such a function
  to that member. For an `F` returning a `Generator<T>` or an `AsyncGenerator<T>` the closure
  passes the result through std's `anyGenerator` or `anyAsyncGenerator`
  (std/lang/hooks/any_generator_view.velt), as a generator's results are laid out by its element
  type. `F` may be a `Generator<T>` or an `AsyncGenerator<T>` itself (#5864): a cast of an `any`
  to it, or to a type holding it, passes a generator of another type through the same function; a
  value that is no generator is the cast's `TypeError`. Empty in a program without such conversions.
  A function whose name begins with `hir::METHOD_VIEW` (#7925) is another one for its result type: the
  closure it returns calls `f` without its first argument, and passes that as `f`'s `this` where `f`
  takes one. The glue of a write through `any` calls it for a field that holds an object literal's
  method using `this`; a read or call there takes the `f` it holds (`FnWrapped::Method`).

## Object built-ins (issue #925)

- `Intrinsic::SameValue(a, b)` (additive), `(borrow T, borrow T) -> bool`, is JavaScript's
  `Object.is`: `Intrinsic::Same`, except that a float compares by value with `NaN` equal to
  itself and `0` unequal to `-0`, part by part through `T | null`, unions and tuples. Sema emits it
  with both operands of one type, also in generic code; lowering resolves it per instantiation
  (`Glue::SameValue`).
- `Program::null_proto_records` (additive): the program calls `Object.create(null)` (sema's scan
  of the user modules, `null` in any parentheses; sema accepts the call only when the scan found
  it). Such a call is an empty `Record<string, V>` whose map is marked with the top bit of its
  `edits` counter (`[RECORD_MARK_NULL_PROTO]`, std/prelude/record.velt, which makes the map and
  calls its `[MAP_MARK_NULL_PROTO]`, std/prelude/map.velt; a record with no map is not marked). Only when the flag is set does sema test the
  mark (`in` on a record with a key known only at run time or one `Object.prototype` has;
  `structuredClone` of a record is an error then) and lowering print a marked record as
  `[Object: null prototype] { … }`; other programs have neither.
- `Program::record_fills` (additive): the program builds an object type known per
  instantiation with `{} as D` ("Spreads and conversions in generic bodies"): lowering's `AnyTo`
  of a record to an object type then builds the object from the record's entries.
- `Intrinsic::KeysInOrder(d)(x, names)` (additive, #1593), `(borrow T, string[]) -> string[]`:
  `Object.keys(x)` of a value of the struct or object type `d`, `names` being its keys in
  declaration order (array indices first, an optional key tested for presence). Lowering lists
  the keys in the order the program's literals write them (`Program::key_orders`), each object's
  own order when its type's objects carry one, else `names` as given.
- `Program::key_orders` (additive, #1593): `(type, field indices in the order a literal writes
  them)` per literal of a struct or object type of two keys or more; `[u32::MAX]` for an
  assignment of an optional field; for a spread literal (`{ ...a, k: v }`) its plan,
  `[u32::MAX - 2, part...]` (`key_order::SPREAD_PLAN`), the parts in the order the literal adds
  them: a field index of the result for a key written, or `u32::MAX - 3` (`PLAN_SOURCE`), the
  source type, the variable the source is or is read from (its index in the literal's
  `SpreadLit::sources`, `u32::MAX` when none), the number of steps from it to the source and that
  many pairs (a field `(type, field index)`, an array element `(u32::MAX, index variable)`, the
  variable again an index in `sources`, or the object an option holds `(u32::MAX - 1, 0)`, whose
  keys are added only while it holds one), a count and that
  many `(index in the result, index in the source)` pairs for a source's keys. Sema reads a
  spread source that is a call, an `await` or a module binding into a temporary, and an index
  of one that is not a variable into a temporary too, each once, so every source is such a
  path. An object made of another one (an object conversion, a fresh object widened) and a spread
  of values known only per instantiation note a plan with those sources. An entry of an
  anonymous object type under type parameters (`{ t: T }`) is also there for every type an
  instance of it may be (`{ t: number }`; velt_sema `key_order_shapes`).
  Lowering (velt_sema `key_order`) merges them into one order per type (a plan expanded with
  its sources' orders, a key added again keeping its first place), or decides that each object
  of the type carries its own (literals that disagree, an optional field assigned, a spread of
  a source whose objects carry their own; not a class, a declared `struct` or a C struct, at
  most 15 fields): such an object stores a
  `u64` after its presence flags, the number of fields in bits 0..4 and the field index of the
  `k`-th key in bits `4 + 4k`, every field once; an absent field keeps its place, a write that
  makes it present moves it last.
- `Program::literal_orders` (additive, #1593): `(span, field indices in written order)` of the
  literals that write their keys out of declaration order or leave one out, sorted by span: the
  word such a literal of a type whose objects carry their own order stores (the keys it leaves
  out after the others); for a spread literal its plan (as in `Program::key_orders`), from which
  lowering builds the word at run time out of its sources' words and the presence of their
  optional fields, read before the literal moves them. The fields a spread literal sets after it
  is built go to a temporary named `<spread result>` (`key_order::SPREAD_RESULT`), whose writes
  leave the word alone.
- `ExprKind::AdtLit::spread` (additive, #5565): a spread literal's `SpreadLit`, `None` for any other
  literal. `sources` are the variables its plan reads, so that renumbering a closure's locals or
  placing a default value in a body changes them with the rest (a plan is found by the literal's
  span, which every copy of a default shares). `finished_later`: fields are set after it is
  built, in the temporary above; a default's temporaries take their names from it where they
  become locals of a body. `copied` (additive, #5592): no spread, but the object at these fields of
  `sources[0]` as another type (`converted`, or a fresh object widened); the literal's word is
  that object's, not one `literal_orders` has for the span.
- `Intrinsic::KeyOrderWord(x)` (additive, #1593), `(borrow T) -> u64`: generated code's
  `__keyOrder(x)` (docs/internals/design/source-generators.md), the word of `x` described under
  `Program::key_orders`; the declaration order for a type whose objects carry none.
  `Intrinsic::KeyOrderWord(x, k)` (additive, #4866), `(borrow T, u64) -> u64`: `__keyOrder(x, k)`,
  the field index of `x`'s `k`-th key (the absent declared fields after the present keys, the
  field count past the end). It also takes a class whose objects order their declared fields
  (a class's order record ranks any number of them, so it has no fixed nibble layout).
- `Intrinsic::WorkerInstall(value)` (additive, #5224), `(owned T) -> T`, std only (velt/task
  `installOnWorkers`): each worker gets its own copy of `value`, made with its isolate's copy of
  module state. A boundary of its own for the ownership passes (`local_async`, `boundary`).

- `Intrinsic::WholeSource(x, into, k...)` (additive, #6860), `(borrow T, L, string literal...) -> T`:
  the class instance `x`, which a literal of type `L` spreads and whose type `T` hides some of its
  keys; `into` stands for that type alone. The variable it initializes is a source of the
  literal's `SpreadLit::kept`: the hidden keys are read here, but for the `k` that an object rest
  took, where objects of `L` keep such keys. Nothing is stored.
- `Intrinsic::KeyOrderSet(x, w)` (additive, #1593), `(borrow T, u64) -> void`: generated code's
  `__setKeyOrder(x, w)`, which stores `w` as the word of `x` (encoded as `KeyOrderWord` gives
  it); nothing for a type whose objects carry none. `JSON.parse<T>`'s reader sets the order of
  the keys of the text. The types the reader builds carry a word: sema notes a
  `[u32::MAX; 3]` entry in `Program::key_orders` (`key_order::PARSED`) for each object and
  struct type `T` holds, before the generators' models are made.

## Functions with properties (issue #921)

No new HIR form. A callable object type (an interface or object type with one call signature
and members, `interface Runner { (): T; stop(): void }`) is an `AdtKind::Anon` object type
whose first field is named `#call` and holds the function value (`TyKind::FnPtr`), followed
by the members (`velt_sema` `callables.rs`). Values are built as ordinary `AdtLit`s; a call
`f()` is `Callee::Indirect` through a `Field` read of `#call`, and a conversion to the plain
function type is that field read (shared). As for an ES private name, the `#` keeps the field
out of `Object.keys`, `JSON.stringify` and printing. Held as `any` or `unknown`, its `typeof` tag
is `function`. With several call signatures `#call` holds an overload set (below).

## Overload sets (issues #2617, #379, #5461)

No new HIR form. A type of several call signatures (`interface F { (x: A): R; (x: B): S }`, or
`typeof f` of an overloaded function) is an `AdtKind::Anon` object type of one field per
signature, `#0`, `#1`, …, each of that signature's function type, and last `#fn`, an `any`: the
function they were made from (`velt_sema` `typeof_generic.rs`). A set converted to `any` or
`unknown`, by `ToDyn` or in glue, is the value of its `#fn` (`velt_vir` `set_identity.rs`), so
`typeof`, `===` and calls there see the one function; `AnyTo` a set calls its conversion function
in `Program::any_fn_views`. Where lowering converts no set so, `#fn` is zero-sized and an `AdtLit`
doesn't evaluate its value, which has no effects.

## Copies for calls that say a union's member (additive)

No new HIR form. Where a failed type assertion is an error to catch, a function whose body tells the
members of a union (or a value from `undefined`) apart with assertions may throw, and every function
that calls it. A call whose arguments say which member they are (a `Variant`, a `WrapSome`, `null`)
calls a copy of the function in which the tests they decide and what those rule out are gone, if no
assertion that may fail is left (`velt_sema` `call_copies.rs`). A copy is a `Def::Fn` after all others
of the program, named after its function (`vec3#!0v1_1s`: `#!`, then what is known of each parameter
the body asks about), with the same parameters, modes and span. A signature of an overload set
(`vec3#1`, a function that calls the shared body) is such a call. Copies are made last, when the
program is checked: no rule of the checker sees them, and a save under `velt dev` after which another
one is needed, or one isn't, is built anew.

## Classes as values (issue #943)

No new HIR form. A construct signature type (`new (n: number) => A`) is an `AdtKind::Anon`
object type of three hidden fields: `#new` (the signature's function type: a closure that
constructs an instance), `#is` (`(v: unknown) => boolean`, the `instanceof` test) and `#name`
(the class's name) (`velt_sema` `fn_types.rs`). A class used as a value of such a type is a
`Global` of the module state, one per class and signature type, whose initializer is the
`AdtLit` of the three closures (`body/expr/ctor_values.rs`); for a class declared in a function,
and one used at a signature type over type parameters, it is a local instead, bound by a `Let`
at the start of the class's block or of the function's body (`body/expr/ctor_locals.rs`) and
captured by closures like any local. `new C(x)` calls `#new`
(`Callee::Indirect` through a `Field` read) and `v instanceof C` calls `#is`. Held as `any` or
`unknown`, its `typeof` tag is `function` (lowering tells by the first field, `#new`).

## Type tests (std/prelude/type_tests.velt; additive)

`typeIs<A, B>()` and `asType<B>(x)` are ordinary `Call { Def(prelude fn, [A, B]) }` /
`Call { Def(prelude fn, [B, A]), [x] }` nodes (sema `body/type_guards.rs` checks `asType`'s
guard and refuses both as values). Lowering replaces them per instance (velt_vir
`lower/type_tests.rs`): `typeIs` by the constant `A == B` (the `if` it guards then lowers one
branch), `asType` by `x` itself when `A == B` and by a trap otherwise (only reachable in a
branch the constant made dead).

## Decorators (additive)

`Program::decorators` maps what a decorator is written on (`DecoratorTarget`: a definition, a field
of a type, a written parameter of a function) to its compile-time decorators, in source order. Each
is `Decorator { def, args, span }`: `def` is the `declare decorator function`, a `Def::ExternFn`
that nothing calls and lowering never declares, whose `name` is qualified as a function's;
`args` has one `ConstTree` per parameter of the declaration, defaults filled in, each as the
parameter's type has it (an enum member where a number or a string is expected is that number
or string; for `any` or `unknown`, the tree as written). An abstract property
(`abstract x: T;`) has no field: its decorators, a field's, are on its getter's
`DecoratorTarget::Def`. The map is a side table, so a program without decorators has an empty
one and no other HIR type changes. Lowering reads only the decorators the compiler acts on, each
found by its `def`'s qualified name from the hook table (`std_hooks`, `decorator_*`): `@inline`
and `@noInline` on a `Def(f)` set `vir::Function::inline`, and `@cold` sets
`vir::Function::rare` (contracts README "Inlining decorators"); `@repr("transparent")` and
`@align(n)` on a struct's `Def` (velt/compiler, `decorator_repr`, `decorator_align`;
docs/internals/design/package-machine-code.md §5) are read for its layout and its C crossing:
`@align`'s one argument is an `Int`, a power of two from 1 to 4096, which raises the value
aggregate's alignment and pads its size; a transparent struct has exactly one field, neither
optional nor `void`, and where it crosses to C the `CTy` is its field's (lowering passes the field
and builds the struct around a result); sema reports both on anything but a struct, and the pair
together. `@intrinsic` is sema's alone. A TC39 run-time decorator is a compile error (#2204), so
it never gets here.

`@export("c_name")` (velt/ffi, `std_hooks` `decorator_export`, #2203) is read through its
own side table, `Program::c_exports: Vec<CExport>`, in the order sema checked them (empty without
any). `CExport { def, name, params: Vec<CTy>, ret: CTy, span }`: `def` is a top-level `Def::Fn`
that is neither generic, async nor a generator and throws nothing (`throws` is `None` or
`never`); `name` a C identifier no other export, `declare c` function, the runtime (`velt_…`) or
C (`__…`, `_X…`, `main`, keywords, the common C library names) has; `params` and `ret` what
crosses for each parameter and the result, as for a `declare c` function by value (integers,
`F32`, `F64`, `Bool`, `Ptr`, a `@repr("transparent")` struct's field's, and `Void` for the
result). Lowering builds a C function for each
(docs/internals/design/c-ffi.md "Exported functions"). `Intrinsic::ExportedAddress` (std only,
`exportedAddress(f)`) has one argument, a `Lit::Int`: the index of `f`'s `CExport` there; its
value is the C function's address as a `usize`.

## SIMD types

`TyKind::Simd(SimdTy)` is a SIMD vector or mask (`i32x4`, `f64x2`, `f16x8`, `mask8x16`, …;
`SimdTy::ALL` lists them, `hir/numeric.rs`): a Copy value of 16 bytes.

## Other program tables (additive)

- `Program::changes_held`: the closures that change what they captured, and the classes'
  `clone()`s that may change their object (all but std's that don't). Sema fills it when the
  program puts a function in `shared(...)` (velt_sema `ownership/local_async/record.rs`): each
  call of one runs on a copy of what it captured, so a change would be lost, and the
  many-threads check panics on it (velt_vir `lower/glue/many.rs`).
- `Program::runs_code` and `Program::code_written`: the functions that may run code of the
  program not known where they are called (a conversion of a value that may be an object, an
  operation on an `any`, a call of a function value, an `await`, or a call of such a function),
  and the classes and structs whose objects such code may write: those with a hook
  (`toString`, `valueOf`, `[Symbol.toPrimitive]`, `toJSON`, the inspect hook) whose `this` is
  inferred `BorrowMut` (declared by the class, a base or a subclass), those of the params and
  captures a function value writes (`LocalDef::mutable`, or a method's `this`), and those whose
  objects either may reach below them (through fields, elements, payloads, type arguments, the
  types implementing an interface and class hierarchies; every class past a type operator
  sema left open), from velt_sema
  `ownership/exclusive/runs_code.rs`. Lowering marks no param of such a function read-only or
  frozen when its value is or holds inline an object of such a class (velt_vir
  `lower/param_attrs.rs`). Empty in a program without such code. A known function that changes
  a param or capture it only borrows (a closure's, one written through an upcast) counts as such
  code here, and so does each function that may call it: another param of the caller may be the
  same object, and no mode tells (#5375). `Program::code_writes_values`: such code may write an
  array or a tuple, which have no definition to be in `code_written`.
- `Program::glue_bodies`: the library functions whose checked bodies sema writes per program,
  a dispatch over the program's classes (`String(x)`, `x + ""`, `x.constructor`,
  `Object.prototype.toString` of an `any`). They differ in every program, so a cache of checked
  or compiled library code leaves them to each program.
- `Program::cpu_targets`: the gated functions (`targetFeature`) and the CPU extension
  (`CpuTarget`, `hir/numeric.rs`) each is compiled for; lowering gives the VIR function that
  target.
- `Program::generated`: the instances of generated functions (`declare generated(…) function`,
  docs/internals/design/source-generators.md), `(function, concrete type arguments)` → the
  generated, non-generic definition lowering builds for that instance instead of the function's
  own body, which it never builds.

## Intrinsics in detail

The full contract of the `Intrinsic` variants whose doc in `hir/intrinsic.rs` is a summary.

- `Subarray`: `xs.subarray(begin, end)` (design/c-ffi.md "A position in an array") as a C or host
  function buffer argument: `(xs: u8[] (borrowed, modified if written), begin, end) -> u8[]`, bytes
  `begin..end` by JS's `subarray` positions (negative from the end, clamped; `i64`, or `usize` when
  never negative), a borrowed view: lowering passes their address and length. Sema makes it only
  there (`system_args.rs`), no copy, no object. Additive (#1718).
- `SymbolStatic`: Compiler-internal (std: `symbolStatic(id, desc, described)`): `(id: i64 literal,
  desc: string literal, described: bool literal) -> symbol`, the address of a read-only record made
  at compile time (rt_abi.md "Symbols"), one per `id` in a program: every evaluation gives the same
  symbol. Ids below 64 are well-known (`Symbol.iterator`), from 64 module constants of `Symbol()` /
  `Symbol("d")`, from 2^40 registry symbols of `Symbol.for("k")` (`desc` is the key;
  `SymbolRegistry`). With `described` false, no description (`desc` `""`).
- `AddressArray`: std only: `addressArray<T>(address: usize, length: usize) -> T[]`, `T` a number
  type, `bool` or `string`, of strings that own nothing (sema checks the type): an array over memory it does not own (`cap == 0`, velt_vir
  `lower/array`): dropping it frees nothing, a copy is an ordinary array. Unchecked, never written
  or grown: std hands it out only as `shared<T[]>` (`MappedFile`), or to a `for...in` loop, which
  borrows its list of keys (`recordLoopKeys`). Additive.
- `StrbufPushAsciiWords`: std only: `(buf: Mut<string>, w0: u64, w1: u64, w2: u64, len: usize)`:
  appends the first `len` (at most 24) bytes of the words, ASCII, to the builder `buf` (which the
  call writes): stored after its text when its plain heap buffer has room for 24 more bytes, shifted
  in and OR'd in an inline builder that fits, else by value to std's `strPushWords`.
- `StrbufPushAsciiWord`: std only: `(buf: Mut<string>, w: u64, len: usize)`: appends the first `len`
  (at most 8) bytes of `w`, ASCII, to the builder `buf`: an inline ASCII builder of fewer than 16
  bytes gets the word stored where its text ends and byte 23 raised; a plain heap builder with room
  for 8 more gets it after its text; else std's `strPushWords` is called.
- `Yield`: Compiler-internal: `yield v` in a generator body (`v: T` owned, the generator's yield
  type) → unit. Suspends the generator with `v` in its value slot. In a `Generator<T, E, N>` the
  call has type `N`: the value `next(value)` resumes it with, and its second argument (owned,
  evaluated only then) is the value when `next()` passes none.
- `GeneratorThrow`: std only: `generatorThrow<T, E, N>(g: Generator<T, E, N> (modified), error: any
  (borrowed)): u32`, throws `E`: resumes the body with `error` thrown at the paused `yield`. 1:
  caught and yielded again (value in the slot); 0: caught and finished; 3: not caught (closed as by
  `return()`, or not started or finished): the caller throws it. A later throw throws here.
- `YieldDelegate`: Compiler-internal: `(g: Generator<T, E, N> (modified)): bool`, throws `E` — one
  step of `yield* g` in a generator that takes `next(value)` or may be thrown into (after a first
  `GeneratorResume(g)` returned true): yield `g`'s value; then resume `g` the way this generator is
  resumed (`next(value)` passes the value on, `throw(e)` throws `e` into `g` and, if `g` did not
  catch it, at the `yield*`, closing closes `g`). True when `g` yielded again.
- `GeneratorDispose`: std only: `GeneratorReturn` for a drop, where `GeneratorClosing` is false.
- `GeneratorClosing`: std only: `generatorClosing(): bool` — in a `finally` of a generator: true where
  it runs because `return()` closes the generator, false where the generator is dropped, ended or
  threw. For a generator that passes on another's values, which may be held elsewhere: `return()`
  closes that one too, a drop doesn't. Also the condition of an `if` that is the body's first
  statement, which an explicit close then runs for a generator that has not started.
  Compiler-internal with an operand, `GeneratorClosing(true)`: true where the generator is dropped
  at a `yield`, and nowhere else. The `finally` of a `using` is `[If { cond: GeneratorClosing(true),
  then: [], els: dispose }]`: it may throw where the body goes on or the generator is closed; where
  that is dropped, the value's drop disposes of it.
- `AsyncGeneratorReturn`: std only: `asyncGeneratorReturn<T, E>(g: AsyncGenerator<T, E> (modified)):
  Promise<bool>` (`Promise<void>` where sema builds it, `for await`), only as the operand of `await`
  — close it: a body at a `yield` runs its `finally` blocks and disposals (which may `await`) as if
  the `yield` were a `return`; one at an `await` is cancelled. True: a `return` ended it. Rejects
  with what a `finally` or a disposal threw.

## Absent definitions (additive)

`Def::Absent` stands in `Program::defs` for a function or module constant of std's unit in a std
module the program doesn't load, in a build by units (`VELT_UNITS=2`;
docs/internals/design/build-architecture.md "Units in sema"). std's unit holds every std module,
and a build with std loaded on demand has none of these definitions: no code the program has calls
or reads one. Types stay, whatever their module: the program's tables name types of every module
(`Program::impls` among them), and an implementation for a type of such a module may list absent
methods, which lowering never builds (the program has no value of that type). Sema marks them
without decoding them from the unit (`finalize::mark_absent`). Lowering and every other reader of
`Program::defs` skip them like a definition of a kind they don't handle; reaching one through a
call or a read is an internal error.
