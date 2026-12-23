# Functions that run on the graphics card

Status: proposed. Issues: [#5800](https://github.com/velt-lang/velt/issues/5800), [#1866](https://github.com/velt-lang/velt/issues/1866).

## Summary

`@gpu` on a function says that it can run on the graphics card. It stays an ordinary function,
with one meaning on both sides: the mark limits what the function, and everything it calls, may
do, and allows `gpuCode` to take it. `gpuCode(f)` is a constant of the program: the function and
all it calls, printed in the graphics card's language (WGSL), and a description of its parameters.
A library opens the device, declares the buffers, writes the entry point and runs it; the compiler
knows no graphics API.

This note settles what the compiler gives a library, for functions over numbers and arrays of
numbers. Vectors, structs, textures and atomics extend it ("Later steps").

## Motivation

Without it, code for the graphics card is WGSL in a string: no completion, no shared types, numbers
for groups and bindings that must fit by hand, and mistakes that show only when the program runs.

## Design

### An example

```ts ignore
import { gpu, gpuCode } from "velt/gpu";

@gpu
function scale(xs: f32[], by: f32, i: u32): void {
  xs[i] = xs[i] * by;
}

const code = gpuCode(scale);
```

`code.text` is

```wgsl
fn scale_1m0c8p(by: f32, i: u32) {
  scale_1m0c8p_xs[i] = scale_1m0c8p_xs[i] * by;
}
```

and the library puts in front of it, or behind it, what makes it a program:

```wgsl
struct gpu_Block { by: f32 }
@group(0) @binding(0) var<storage, read_write> scale_1m0c8p_xs: array<f32>;
@group(0) @binding(1) var<uniform> gpu_block: gpu_Block;

@compute @workgroup_size(64)
fn gpu_main(@builtin(global_invocation_id) gpu_id: vec3<u32>) {
  scale_1m0c8p(gpu_block.by, gpu_id.x);
}
```

### `velt/gpu`

```ts ignore
/** On a top-level function: it can run on the graphics card. */
export declare decorator function gpu(): FunctionDecorator;

/** The languages `gpuCode` prints. */
export type GpuTarget = "wgsl";

/** The code of the `@gpu` function `f` for `target`, a constant of the program. */
export function gpuCode<F>(f: F, target: GpuTarget = "wgsl"): GpuCode<F>;

/** The items of several codes as one module: each once, where it first appears. */
export function gpuText(codes: readonly (readonly GpuItem[])[]): string;

/** Where each of `params` lies in one uniform block, in their order. */
export function gpuBlock(params: readonly GpuParam[]): GpuBlock;

/** `F` is the function's type. No field uses it: it is for a library's own signatures. */
export struct GpuCode<F> {
  target: GpuTarget;
  /** What the function is called in the text. */
  name: string;
  /** In the order they are declared. */
  params: GpuParam[];
  /** What it returns, `null` for `void`. */
  result: GpuType | null;
  /** The function, the helpers and the constants it uses, one each. */
  items: GpuItem[];
  /** `gpuText([this.items])`. */
  get text(): string;
}

/** One function or constant of the text. */
export struct GpuItem {
  name: string;
  text: string;
  /** Where it stands in Velt: the file as a panic names it, and the line of each line of `text`. */
  file: string;
  lines: u32[];
}

export struct GpuParam {
  /** Its name in Velt, for messages. */
  name: string;
  /** Its name in the text: a buffer's variable, which the library declares, or a parameter. */
  symbol: string;
  /** `"buffer"`: a `T[]`, in a storage buffer. `"value"`: a number or `bool`, passed in the call. */
  kind: "buffer" | "value";
  /** The function, or one it calls, writes to the buffer: `read_write`; otherwise `read`. */
  written: bool;
  /** A value's type; for a buffer, that of its elements. */
  type: GpuType;
}

export struct GpuType {
  /** The type in the text: `"f32"`, `"i32"`, `"u32"` or `"bool"`. */
  name: string;
  /** The type it has in a buffer or a block: `"u32"` for a `bool`, else `name`. */
  stored: string;
  /** Of `stored`, in bytes; `stride` from one element of an array to the next. */
  size: i64;
  align: i64;
  stride: i64;
  /** An array of it has the same bytes in Velt's memory, so it can be copied as it is. */
  sameInMemory: bool;
  /** A struct's fields; empty for a number. */
  fields: GpuField[];
}

export struct GpuField {
  name: string;
  type: GpuType;
  /** In the graphics card's layout, and in Velt's memory. */
  offset: i64;
  memoryOffset: i64;
}

export struct GpuBlock {
  fields: { param: GpuParam; offset: i64 }[];
  size: i64;
}
```

`gpuCode` is known to the compiler; its first argument is the name of a `@gpu` function, its
second, when given, a literal. Anything else is an error: the code is made while compiling. A
further target is one more member of `GpuTarget`, printed from the same checked function, and
`gpuCode(f, "metal")` asks for it. The types stay as they are; `stored`, `size`, `align`, `stride`
and `offset` are the target's.

`F` lets a library check a call's arguments against the function's parameters:

```ts ignore
function pipeline<A extends unknown[]>(code: GpuCode<(...args: A) => void>): Pipeline<A>;
```

### Who writes what

| | |
|---|---|
| Functions, constants, and later structs | the compiler, in `items` |
| A buffer's declaration with `@group`, `@binding` and `read` or `read_write` | the library, under `symbol` |
| The uniform block, and passing its fields | the library, with `gpuBlock` |
| The entry point, its workgroup size and builtins | the library |

**Buffers.** WGSL passes no array of unknown length by value, and pointers into storage only with an
extension. So a `T[]` parameter is no parameter in the text: the function names the module's
variable `symbol` directly. The variable is `array<stored>`. `xs.length` prints as
`arrayLength(&symbol)`, so the library binds exactly the array's elements. An empty array can't be
bound in WebGPU, and there is nothing to run for one.

**Values.** All other parameters stay parameters, in their order, and the entry point passes them.
The usual way is one uniform block with those the caller gives. `gpuBlock` lays it out as WGSL
itself lays out a struct with these fields: each at the next multiple of its `align`, the size a
multiple of the largest. For the numbers of this step each field has size and alignment 4, so
`(by: f32, count: u32, on: bool)` lies at 0, 4 and 8 and the block has 12 bytes.

**The index** is a `u32` parameter like any other. Nothing in its description sets it apart: the
caller tells the library which parameter is the index, and the library leaves it out of the block
and passes the builtin. So a function may have two indices, or none.

**`bool`** can't lie in a buffer in WGSL. A `bool` parameter is a `u32` in the block, 0 or 1
(`stored`), and the entry point passes `gpu_block.on != 0u`. A `bool[]` parameter is an error that
suggests `u32[]`: in Velt's memory a `bool` is one byte, so the two would never be the same array.

**The number of buffers.** WebGPU promises 8 storage buffers for a stage, and a device may offer
more when the library asks. The compiler sets no limit; the library compares the buffers in
`params` with the limit of the device it opened.

### Names

- A function or constant is called by its name in Velt and a tag of six characters: `scale_1m0c8p`.
  The tag is a hash of the printed text and of all the text it uses. So **a name says what it stands
  for, in every program**: one function has the same name and text wherever it is printed, two that
  differ have different names, and nothing elsewhere in a program changes the text of a function.
  Texts can be joined: `gpuText([a.items, b.items])` writes each name once, in the order they first
  appear, which is what a vertex and a pixel function in one module need, and a line of the joined
  text is found again by counting the items' lines.
- A buffer is called `<function>_<parameter>`, the function's name with its tag: `scale_1m0c8p_xs`.
- Parameters and local variables keep their names. One that WGSL reserves (`from`, `self`) or
  predeclares (`min`, `vec3f`) gets a `_` behind it. Characters other than ASCII letters, digits and
  `_` are written as their code. Messages keep Velt's names.
- **Names beginning with `gpu_` belong to the library.** The text declares none, so whatever the
  library adds under such names meets nothing. Names beginning with `velt_` belong to the compiler,
  for functions a printer may need. A function or variable of the program with such a name gets `_`
  in front of it.
- No local variable has the name of a function, constant or buffer of the text, and none is declared
  twice in a function: WGSL forbids a local with a parameter's name in the same scope.

The library uses `name` and `symbol`, never a name it guesses.

### Helpers

A helper needs no mark and is printed because a marked function calls it. A marked helper is also
checked by itself, whether or not something calls it.

A helper that takes a `T[]` names a variable of the module, too, so it is printed once for each
buffer, or combination of buffers, it is called with. Each copy has a tag of its own:

```ts ignore
function total(xs: readonly f32[], n: u32): f32 {
  let sum: f32 = 0.0;
  for (let k: u32 = 0; k < n; k++) {
    sum += xs[k];
  }
  return sum;
}

@gpu
function totals(out: f32[], a: readonly f32[], b: readonly f32[], n: u32): void {
  out[0] = total(a, n) - total(b, n);
}
```

```wgsl
fn total_5yk7fd(n: u32) -> f32 {
  var sum: f32 = 0.0f;
  for (var k: u32 = 0u; k < n; k += 1u) {
    sum += totals_r5ddk2_a[k];
  }
  return sum;
}

fn total_z2e6mq(n: u32) -> f32 {
  var sum: f32 = 0.0f;
  for (var k: u32 = 0u; k < n; k += 1u) {
    sum += totals_r5ddk2_b[k];
  }
  return sum;
}

fn totals_r5ddk2(n: u32) {
  totals_r5ddk2_out[0u] = total_5yk7fd(n) - total_z2e6mq(n);
}
```

An array is indexed, asked for its length or passed on, nothing else: it can't be kept in a
variable, chosen by `?:`, returned or made. Passing one array for two parameters when one of them is
written is refused as everywhere in Velt, and WebGPU refuses such a binding, too.

### What may be written

- `f32`, `i32`, `u32` and `bool`; `T[]` of the first three, as a parameter only.
- `const` and `let`, assignments, `if`, `?:`, `while`, `do`, `for`, `break`, `continue`, `return`,
  `switch` over whole numbers (a `case` that runs on into the next is an error), the operators,
  conversions with `as` between these types, and calls of functions that keep to the same rules,
  generic ones included.
- `Math`'s functions on `f32`, printed as WGSL's own (`abs`, `min`, `max`, `floor`, `ceil`, `sqrt`,
  `sin`, `cos`, `pow`, `exp`, …) where one means the same.
- `let [a, b]: [u32, u32] = [n, 0]` is two variables; a tuple that is kept, passed or returned is an
  error.
- Constants of the module that are a number, a `bool`, or an array of them written out
  (`const PRIMES: readonly u32[] = [2, 3, 5]`). An array prints as `const …: array<u32, 3>`. A
  constant or expression that is `NaN` or infinite is an error: WGSL can't write either.

A marked function is top-level, not generic, and not `async` or a generator. Everything else is an
error at its line: a string, a class, a closure or a captured variable, `await`, `throw`, recursion,
an allocation (an array made in the function, `push`), `f64`, 64-bit and small integers, a `let` of
the module, an extern function. In a helper it names the path from the marked function.

A number keeps its ordinary type: `const k = 0.5` is a `number`, which is `f64`, and is refused with
the fix `const k: f32 = 0.5`.

### What it means there

The text means what the function means on the processor, except where WGSL can't:

| | On the processor | On the graphics card |
|---|---|---|
| `+`, `-`, `*` of `i32` and `u32` | wrap, in debug builds as well | the same |
| `/` and `%` of integers | towards 0; the smallest `i32` divided by -1 is itself | the same |
| Integer `/` and `%` by zero | stops the program | gives the first operand, and 0 |
| `<<`, `>>`, `>>>` | the count modulo 32 | the same |
| `i32` ↔ `u32` | the same bits | the same |
| `f32` to an integer | towards 0; too large or small gives the largest or smallest | the same, but the largest `f32` that fits: 2147483520 for `i32` |
| `NaN` to an integer | 0 | any value |
| `+`, `-`, `*`, `/` of `f32` | rounded to the nearest | rounded up or down, `/` less exact; `a * b + c` may be rounded once |
| `Math.sin`, `cos`, `exp`, `pow` and their like | accurate to the last bit or nearly | less exact, by how much depends on the device |
| `Math.min`, `max` with a `NaN` | `NaN` | either |
| `NaN`, infinity | as in JavaScript | may be taken not to occur; the sign of a zero may be lost |
| An index outside the array | stops the program | some other element, or nothing, is read or written |
| The order of the runs | the caller's | none |
| Order inside an expression, `&&`, `||`, `?:` | left to right; only what is needed is evaluated | the same |

So integer code gives the same results to the bit, and `f32` code results that are close. A test
compares with a tolerance and, where a comparison decides between two ways, allows for a few
elements that took the other one.

WGSL evaluates an expression of constants while it makes the program, and there an overflow, a
division by zero or a shift by 32 is an error. Such an expression prints as its value in Velt, and
an integer division by a constant 0 is an error of the check. The smallest `i32` prints as
`(-2147483647i - 1i)`, since WGSL reads the number without its sign.

WGSL's order inside a statement is Velt's: the target of an assignment, then the value, operands and
arguments from the left. A call that writes to a buffer is still printed as a statement of its own,
with what was read before it kept in a `let`, so the order doesn't depend on what a driver makes of
the text.

### Two more examples

```ts ignore
const LIMIT: f32 = 100.0;

@gpu
function add(a: f32[], b: readonly f32[], by: f32, twice: bool, i: u32): void {
  let sum = a[i] + b[i] * by;
  if (twice && sum < LIMIT) {
    sum = sum * 2.0;
  } else if (sum >= LIMIT) {
    sum = LIMIT;
  }
  a[i] = sum;
}
```

```wgsl
const LIMIT_g8w1ju: f32 = 100.0f;

fn add_9qv3xe(by: f32, twice: bool, i: u32) {
  var sum: f32 = add_9qv3xe_a[i] + add_9qv3xe_b[i] * by;
  if (twice && (sum < LIMIT_g8w1ju)) {
    sum = sum * 2.0f;
  } else if (sum >= LIMIT_g8w1ju) {
    sum = LIMIT_g8w1ju;
  }
  add_9qv3xe_a[i] = sum;
}
```

Its `params` are

| `name` | `symbol` | `kind` | `written` | `type.name` | `type.stored` |
|---|---|---|---|---|---|
| `a` | `add_9qv3xe_a` | `buffer` | `true` | `f32` | `f32` |
| `b` | `add_9qv3xe_b` | `buffer` | `false` | `f32` | `f32` |
| `by` | `by` | `value` | `false` | `f32` | `f32` |
| `twice` | `twice` | `value` | `false` | `bool` | `u32` |
| `i` | `i` | `value` | `false` | `u32` | `u32` |

and with `i` as the index the library adds

```wgsl
struct gpu_Block { by: f32, twice: u32 }
@group(0) @binding(0) var<storage, read_write> add_9qv3xe_a: array<f32>;
@group(0) @binding(1) var<storage, read> add_9qv3xe_b: array<f32>;
@group(0) @binding(2) var<uniform> gpu_block: gpu_Block;

@compute @workgroup_size(64)
fn gpu_main(@builtin(global_invocation_id) gpu_id: vec3<u32>) {
  if (gpu_id.x < arrayLength(&add_9qv3xe_a)) {
    add_9qv3xe(gpu_block.by, gpu_block.twice != 0u, gpu_id.x);
  }
}
```

A parameter that is assigned (WGSL's can't be) and a helper that returns early:

```ts ignore
function halvings(n: u32): u32 {
  let count: u32 = 0;
  while (true) {
    if (n <= 1) {
      return count;
    }
    n = n >> 1;
    count++;
  }
}

@gpu
function move(from: readonly u32[], to: u32[], i: u32): void {
  to[i] = halvings(from[i]);
}
```

```wgsl
fn halvings_c04tzs(n_in: u32) -> u32 {
  var n: u32 = n_in;
  var count: u32 = 0u;
  loop {
    if (n <= 1u) {
      return count;
    }
    n = n >> 1u;
    count += 1u;
  }
  return 0u;
}

fn move_7hn2ba(i: u32) {
  move_7hn2ba_to[i] = halvings_c04tzs(move_7hn2ba_from[i]);
}
```

Here `code.name` is `move_7hn2ba`. A value parameter's `symbol` is what it is called in the text,
`n_in` for one that is assigned. The last `return` is never reached; validators ask for it.

## Compilation

1. **The decorator** is found by its role in `velt_common::std_hooks`, as `@export` of velt/ffi is
   (`crates/velt_sema/src/decorators/export.rs`), and so is `gpuCode`. The parser knows neither.
2. **The check** walks the checked HIR of each marked function and of all it calls, with type
   arguments put in. HIR still has `if`, loops and names; VIR is basic blocks, and WGSL has no
   jumps. The check knows by itself what is allowed and doesn't lean on a validator of the target.
3. **The printer** writes types, expressions, statements and layouts of the checked functions. WGSL
   is the first behind that interface.
4. **`gpuCode(f)`** becomes a call of a function of `velt/gpu` that makes a `GpuCode` from a
   constant text.

## Runtime cost

`gpuCode(f)` makes its value from a constant of the program: call it once and keep it. The marked
function compiles as it does without the mark. A program that doesn't import `velt/gpu` doesn't load
it, and the check starts from the decorator's uses, so it does nothing there.

## Alternatives considered

- **Names without a tag, numbered where two meet.** They read better, but then a function added
  elsewhere changes the text of one nobody touched, and stored pipelines with it; or two texts
  can't be joined without renaming inside them, which a library can't do safely.
- **A tag from the module's path.** The path depends on the file the program starts with, so a test
  and the program would see different texts.
- **`gpuCode([vertex, pixel])` instead of `gpuText`.** It joins only what is written in one place.
  An engine gets a material's function from a program and joins it with its own.
- **The compiler lays out the uniform block.** It would have to know which parameter is the index,
  and libraries that pass values another way would undo it.
- **`array<T>` pointers as parameters of helpers.** They need `unrestricted_pointer_parameters`,
  which not every WebGPU implementation has.
- **An error of the compiler for a ninth buffer.** It would refuse programs that run on most desktop
  devices, whose limits are higher.
- **`bool[]` as `array<u32>`.** Every upload would convert the array, unseen.

## Not yet implemented

All of the above. Later steps extend it without changing it:

- **Vectors, matrices and structs.** `fields` is filled, `items` holds the structs, a struct in the
  block is aligned to 16, and `sameInMemory` says whether an array can be copied as it is.
- **Constants of an object** (`Kind.Spark`), printed as their value.
- **Textures and samplers** as further kinds of parameters, and what a pixel function returns.
- **Atomics, workgroup memory and barriers.**
- **Indices checked in debug builds:** the text notes the first bad index and its line in a small
  buffer the library reads. That buffer is one more name beginning with `velt_`, given in `GpuCode`.
