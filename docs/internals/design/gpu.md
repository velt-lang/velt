# Functions that run on the graphics card

Status: partly implemented. Issues: [#5800](https://github.com/velt-lang/velt/issues/5800), [#1866](https://github.com/velt-lang/velt/issues/1866).

## Summary

`@gpu` on a function says that it can run on the graphics card. It stays an ordinary function,
with one meaning on both sides: the mark limits what the function, and everything it calls, may
do, and allows `gpuCode` to take it. `gpuCode(f)` is a constant of the program: the function and
all it calls, printed in the graphics card's language (WGSL), and a description of its parameters.
A library opens the device, declares the buffers, writes the entry point and runs it; the compiler
knows no graphics API.

This note settles what the compiler gives a library, for functions over numbers and arrays of
numbers, which may calculate with structs. Structs in arrays, textures and atomics extend it ("Not
yet implemented").

## Motivation

Without it, code for the graphics card is WGSL in a string: no completion, no shared types, numbers
for groups and bindings that must fit by hand, and mistakes that show only when the program runs.

## Design

### An example

```ts ignore
import { gpu, gpuCode, index } from "velt/gpu";

@gpu
function scale(xs: f32[], by: f32, @index i: u32): void {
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

/** On a `u32` parameter of a `@gpu` function: the number of the run, which the card gives. */
export declare decorator function index(): ParamDecorator;

/** The languages `gpuCode` prints. */
export type GpuTarget = "wgsl";

/** The code of the `@gpu` function `f` for `target`, a constant of the program. */
export function gpuCode<F>(f: F, target: GpuTarget = "wgsl", options: GpuCodeOptions = {}): GpuCode<F>;

export struct GpuCodeOptions {
  /** For a debug run: the text notes the first index outside an array ("Checked indices"). */
  checked: bool = false;
}

/** The items of several codes as one module: each once, where it first appears. */
export function gpuText(codes: readonly (readonly GpuItem[])[]): string;

/** Where each of `params` lies in one uniform block, `variable` in the text, in their order. */
export function gpuBlock(params: readonly GpuParam[], variable: string = "gpu_block"): GpuBlock;

export struct GpuCode<F> {
  target: GpuTarget;
  /** The function's name in Velt, and in the text. */
  name: string;
  symbol: string;
  /** In the order they are declared. */
  params: GpuParam[];
  /** It reads a texture without a level, so it runs for pixels only. */
  pixelOnly: bool;
  /** It returns `null` for some pixels, which get no colour. */
  discards: bool;
  /** What it returns, without that `null`; `null` for `void`. */
  result: GpuType | null;
  /** The structs, constants and helpers it uses, each before what uses it, and last the function. */
  items: GpuItem[];
  /** The loop whose turns are the runs, for a function that has one and no `@index`. */
  loop: GpuLoop | null;
  /** Its indices are checked: the library declares `velt_faults` and reads it after the run. */
  checked: bool;
  /** The function, to be called on the processor: a library runs either with the same arguments. */
  call: F;
  /** `gpuText([this.items])`. */
  get text(): string;
  /** What the numbers in `velt_faults` say; `null` if no index was outside. */
  faultOf(numbers: readonly u32[]): GpuFault | null;
}

/** The first index outside its array that a checked code came to. */
export struct GpuFault {
  /** The array's name in Velt; of a small one that a function made, that in the text. */
  array: string;
  index: i64;
  length: u32;
  /** Where the statement with the index begins in Velt. */
  file: string;
  line: u32;
}

/** One function, struct or constant of the text. */
export struct GpuItem {
  /** Its name in Velt, and in the text. */
  name: string;
  symbol: string;
  /** Whole lines: the last one ends with a newline, too. */
  text: string;
  /** Where it stands in Velt: the file as a panic names it, and the line of each line of `text`. */
  file: string;
  lines: u32[];
}

/** The runs are the turns of a loop: their number is the last parameter, behind `params`. */
export struct GpuLoop {
  /** The loop variable's name in Velt, and the parameter's in the text, a `u32`. */
  name: string;
  symbol: string;
  /** The place in `params` of what counts them: a buffer its elements, a value itself, a texture its pixels. */
  count: u32;
  /** For pixels the parameter behind it, for the row; else `null`. */
  row: string | null;
  /** For the pixels of an array of textures the one behind that, for the layer; else `null`. */
  layer: string | null;
}

export struct GpuParam {
  /** Its name in Velt, for messages. */
  name: string;
  /** Its name in the text: a buffer's variable, which the library declares, or a parameter. */
  symbol: string;
  /**
   * `"buffer"`: a `T[]`, in a storage buffer. `"value"`: a number, `bool` or struct, passed in the
   * call. `"texture"`, `"sampler"`: a variable the library declares as `type.name`.
   */
  kind: "buffer" | "value" | "texture" | "sampler";
  /** The function, or one it calls, writes to the buffer: `read_write`; otherwise `read`. */
  written: bool;
  /** The elements of a buffer that belong to each run: 1, or `N` for `xs[i * N + c]`; else 0. */
  perRun: u32;
  /** Marked `@index`. */
  index: bool;
  /** The function asks for the buffer's `length`: it can't lie in uniform memory. */
  measured: bool;
  /** It has to be the same for every pixel: a condition around a `sample` is made of it. */
  uniform: bool;
  /** A value's type; for a buffer, that of its elements. */
  type: GpuType;
}

export struct GpuType {
  /** The type in the text: `"f32"`, `"i32"`, `"u32"`, `"bool"`, `"vec3<f32>"` or a struct's name. */
  name: string;
  /**
   * The type it has in a buffer: `"u32"` for a `bool`, `"velt_vec3f"` for a `Vec3f`, `"Body_numbers_…"`
   * for a struct whose vectors WGSL would lay somewhere else, `"atomic<u32>"` or `"atomic<i32>"` for
   * the elements of an array that several runs add to, else `name`.
   */
  stored: string;
  /** Of `stored`, in bytes; `stride` from one element of an array to the next. */
  size: i64;
  align: i64;
  stride: i64;
  /** An array of it has the same bytes in Velt's memory, so it can be copied as it is. */
  sameInMemory: bool;
  /** What a struct lacks at its end so that an array holds it as it is ("Vectors and matrices"). */
  missingBytes: i64 = 0;
  /** The fields of a struct or vector; empty for a number. */
  fields: GpuField[];
}

export struct GpuField {
  /** In Velt, and in the text. */
  name: string;
  symbol: string;
  type: GpuType;
  /** In the graphics card's layout, and in Velt's memory. */
  offset: i64;
  memoryOffset: i64;
}

export struct GpuBlock {
  /** `value` is what the entry point passes: `gpu_block.by`, or a struct made of the members. */
  fields: { param: GpuParam; offset: i64; value: string }[];
  size: i64;
  /** What stands between the braces of the block's struct: a line for each member. */
  members: string;
  /** Writes `value`, that of the parameter `fields[k]`, to its place in `bytes`. */
  write<T>(bytes: u8[], k: u32, value: T): void;
}
```

`gpuCode` is known to the compiler; its first argument is the name of a `@gpu` function, its
second and its options, when given, are written out. Anything else is an error: the code is made while compiling. A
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
| Functions, constants and structs | the compiler, in `items` |
| A buffer's declaration with `@group`, `@binding` and `read` or `read_write` | the library, under `symbol` |
| The uniform block, and passing its fields | the library, with `gpuBlock` |
| The entry point, its workgroup size and builtins | the library |

**Buffers.** WGSL passes no array of unknown length by value, and pointers into storage only with an
extension. So a `T[]` parameter is no parameter in the text: the function names the module's
variable `symbol` directly. The variable is `array<stored>`. `xs.length` prints as
`arrayLength(&symbol)`, so the library binds exactly the array's elements. An empty array can't be
bound in WebGPU, and there is nothing to run for one.

**An array in uniform memory.** A few lamps, planes or matrices that every run reads are faster there on
some cards, and count against another limit. The function is the same: it names the variable, and the
library declares it. `gpuUniformArray(param, 8)` gives the type for that, `array<vec4<f32>, 8>`:

```wgsl
@group(0) @binding(2) var<uniform> lit_ehc43y_planes: array<vec4<f32>, 8>;
```

The bytes are those of a storage buffer, of as many elements as are declared. It throws, and says what
to change, for an array that

- the function writes, or whose `length` it asks for (`GpuParam.measured`): only a storage buffer has one;
- has elements whose size is no multiple of 16;
- has structs with a vector or a struct in them at another place than uniform memory allows, 16, or 8
  for a `Vec2f`; a `Mat3f` in one never fits;
- takes more than the 64 KiB that WebGPU promises.

An index outside is as in every array: the program stops on the processor, and there some element is
read. So the processor's array has as many elements as are declared.

**Values.** All other parameters stay parameters, in their order, and the entry point passes them.
The usual way is one uniform block with those the caller gives. `gpuBlock` lays it out as WGSL
itself lays out a struct with its `members`: each at the next multiple of its `align`, the size a
multiple of the largest. For the numbers of this step each field has size and alignment 4, so
`(by: f32, count: u32, on: bool)` lies at 0, 4 and 8 and the block has 12 bytes.

**A struct** as a parameter, a camera or a material, lies in the block as its numbers, one behind
the other: the bytes it has in Velt's memory, so a library copies it to `offset` as it is. As one
member WGSL would align it, and each struct in it, to 16, and leave gaps that Velt's memory doesn't
have. The entry point makes the struct of the members, and `gpuBlock` gives both texts, so a library
writes neither:

```ts ignore
struct Vec3 { x: f32; y: f32; z: f32 }
struct Camera { eye: Vec3; zoom: f32 }

@gpu
function lit(scale: f32, camera: Camera, near: bool): f32 { … }
```

| `param.name` | `offset` | `value` |
|---|---|---|
| `scale` | 0 | `gpu_block.scale` |
| `camera` | 4 | `Camera_wn0srz(Vec3_n7pm5q(gpu_block.gpu_camera_0, gpu_block.gpu_camera_1, gpu_block.gpu_camera_2), gpu_block.gpu_camera_3)` |
| `near` | 20 | `gpu_block.near != 0u` |

`size` is 24, and `members` has a line for each of the six. `param.type.fields` says where the
fields lie from the struct's start. A `bool` in such a struct is an error where `gpuCode` is called
for the function: its byte would not be the block's `u32`.

**The index** is a `u32` parameter marked `@index` (`GpuParam.index`): the number of the run, from
0, which the graphics card gives. The compiler can't tell it from another `u32`, and a library that
took the last one would run `total(a, n)` with the wrong `n` and say nothing. The library leaves it
out of the block and passes the builtin. On the processor it is an ordinary parameter. A function
without one has a loop (below), or is a library's to refuse, or to run once.

**A buffer that is too short.** On the processor an index outside an array stops the program; there
it reads or writes something else and says nothing. So `GpuParam.perRun` tells how many elements of
a buffer belong to each run: 1 where the function, or one it calls, uses `xs[i]`, and `N` for
`xs[i * N + c]` with whole numbers `c < N`: written out, constants, or what an inner loop counts
with (`k < 3`). Where there are several it is the largest. The library compares `perRun` times the number of runs with the buffer's length before
it starts, in 64 bits, which also keeps `i * N` within 32 bits. A buffer that is used at other
places only is a table (0) and may have any length, and so may one that the runs add to together
("Adding to one element").

**Checked indices.** `gpuCode(f, "wgsl", { checked: true })` gives another text, for debug runs, in
which the indices go through a function: `xs[velt_at(793061837u, 0u, bitcast<u32>(i), arrayLength(&xs))]`.
Only those written out, in an array whose length is known, don't. It notes the first index outside
and goes on with the last element. The library declares the memory for the note once for each module,
fills it with zeros and reads it after the run:

```wgsl
@group(1) @binding(0) var<storage, read_write> velt_faults: array<atomic<u32>, 5>;
```

`code.faultOf(numbers)` says what the five numbers mean: `null`, or a `GpuFault` with the array, the
index, its length and the file and line in Velt. The numbers are 1, which function of the text it was
(a hash of its symbol), which of its indices, the index and the length, so two codes in one module
share the memory, and each knows its own faults. "First" is the first to be noted, as the runs have
no order. The checked text has names of its own, and the text without checks stays as it is.

- `options` is written out, as the text is made while compiling. A library that wants both makes both
  codes and takes one: the program then holds two texts. There is no switch by the build's kind, since
  a library may well want the checks in a release build, or none in a debug one.
- The function for vertices can't have checks, as it can't write a buffer; nor can an array lie in
  uniform memory, whose length the text can't ask for (`gpuUniformArray` refuses it).
- The index is given as an `i32`: a `u32` that fell below 0 reads -1, as it was meant.
- The line is that of the statement. An index of a vector's part is none of an array.

**`bool`** can't lie in a buffer in WGSL. A `bool` parameter is a `u32` in the block, 0 or 1
(`stored`), and the entry point passes `gpu_block.on != 0u`. A `bool[]` parameter is an error that
suggests `u32[]`: in Velt's memory a `bool` is one byte, so the two would never be the same array.

**The number of buffers.** WebGPU promises 8 storage buffers for a stage, and a device may offer
more when the library asks. The compiler sets no limit; the library compares the buffers in
`params` with the limit of the device it opened.

### A loop

A marked function may have an ordinary loop instead of an `@index`:

```ts
import { gpu } from "velt/gpu";

@gpu
function rise(y: f32[], speed: readonly f32[], dt: f32): void {
  for (let i = 0; i < y.length; i++) {
    y[i] = y[i] + speed[i] * dt;
  }
}
```

```wgsl
fn rise_73b5aa(dt: f32, i: u32) {
  rise_73b5aa_y[i] = rise_73b5aa_y[i] + rise_73b5aa_speed[i] * dt;
}
```

Called by its name it is a function like any other. For the graphics card the loop is split: a run
is one turn, the loop variable is the last parameter, `continue` is `return`, and `GpuCode.loop`
says which parameter counts the runs. `@index` stays for what isn't a loop over an array: a function
that is called for each pixel, or one that writes several elements.

**When.** The function returns nothing, takes an array, has no `@index` and has a loop among its
own statements. Called by another marked function it is an ordinary function with a loop.

**It means what it means without the mark**, so the loop is split only where nobody can tell in
which order its turns ran. These are errors, each at its line with what to write instead:

- a write to another element than the turn's own, `y[i]`, or `y[i * N + c]` with the same `N`
  wherever the loop uses `y`; `c` is a constant, or what an inner loop counts with below one:
  `for (let k = 0; k < 3; k++)` around `y[i * 3 + k]`. `const k = i * 4` and `put(y, k + 1)` are
  followed;
- a read of another element of an array that is written: the processor sees what an earlier turn
  wrote there;
- a change of a variable declared outside the loop, a sum among them (one in an array's element can
  be split, see below), or of `i` itself;
- `break` and `return` in it. Loops inside it have theirs;
- a statement before the loop that isn't a declaration, a second loop beside it, and anything after
  it. What is declared before it, each run works out for itself, so it may write to no array, also not
  in a function it calls;
- a loop that doesn't count from 0, by one, to an array's length or a parameter: `i < y.length`,
  `i < n`, or a `const` made of either.

**Adding to one element.** Turns may add to the same element where nobody can tell which did first:

```ts
@gpu
function histogram(counts: u32[], total: i32[], xs: readonly i32[]): void {
  for (let i = 0; i < xs.length; i++) {
    counts[(xs[i] & 0xff) / 64]++;
    total[0] += xs[i];
  }
}
```

An array of `u32` or `i32` can be used so when everything the function, and those it calls, does
with its elements is a statement of one of these groups: `+=`, `-=`, `++` and `--`; `|=`; `&=`; `^=`.
Then the text has `atomicAdd(&histogram_ft4e79_counts[…], 1u);`, and `GpuType.stored` is
`atomic<u32>` (`name` stays `u32`, and the bytes are the same), so a library that declares
`array<stored>` has nothing to do. `perRun` is 0: which elements are used depends on the data. Such a
loop costs more on the card than one in which each turn writes its own element, and where all
elements used are the turn's own, the array stays a plain one.

What it costs when all runs add to one element depends on the card: on an NVIDIA card that was the
cheapest way to count, on an Intel one it took 26 to 560 times as long as a counter for each thread.
So measure on the cards a program is for before choosing between one element and many.

Errors are a read of the array in the loop, the value of `counts[k]++`, two of the groups on one array
or a plain `=` beside them, each of which shows the order; and `f32`, whose sums depend on it: the
error suggests whole numbers, `(x * 1024.0) as i32`. With an `@index` the same arrays are atomic, as two
runs that added to one element would lose one of the two; where the uses don't fit, the function
stays as it is written, since its author numbers the runs.

**Taking a place.** The value of `counts[k]++` depends on the order of the runs, so it is an error.
`atomicAdd(xs, i, by)` says by its name that it does: it adds to an element of a `u32[]` and gives the
number before, as WGSL's function of that name. With `by` 1 no two runs get the same, so each has a place
in a list of its own:

```ts
@gpu
function spawn(born: u32[], out: Particle[], seeds: readonly Seed[]): void {
  for (let i = 0; i < seeds.length; i++) {
    const slot = atomicAdd(born, 0, 1);
    if (slot < out.length) {
      out[slot] = start(seeds[i]);
    }
  }
}
```

On the processor the runs come one after another, and it is a plain addition. The list there has the
same elements in the order of the runs; on the graphics card the order is open. That is the one thing a
marked function may do whose result differs from that without the mark.

- The array is an atomic one, as for `+=`, and only added to. Anything else done with it is an error, with
  an `@index` too, as WGSL has no plain use of an atomic number.
- In a split loop `out[slot]` is the turn's own element where that can be seen: `slot` is a `const`, `by`
  is 1 and the element of `born` a constant, both written out, only such calls change that element, and
  `out` is used at places from it only. The error names what is missing. `slot` may be passed to a helper.
  Such an array has `perRun` 0. With an `@index` the author numbers the runs, and any place may be written.
- Setting the count to 0 before a run is the library's or the program's, as is comparing `slot` with the
  length.
- A function for pixels can't take a number: it may run twice for a pixel, or for one beside it that is
  never seen. Nor can one without runs.

**`let i = 0` is a `number`**, an `f64`, and the run's number is a `u32`. They mean the same as an
index (`y[i]`, and `x[i * 4 + 1]` with whole numbers from 0), beside a whole number in a comparison,
and in `i as u32`, `i as i32` and `i as f32`, so nothing has to be written there: no buffer has 2^31
elements. Any other use (`x[i - 1]`, `i % 2`, `i * 0.1`) asks for one of these conversions or for
`let i: u32 = 0`. The same holds for a loop inside a function that starts at a whole number from 0,
or at another loop's, counts by one below a whole number and changes its variable nowhere else, and
for a `const at = i * 3 + k` made of such variables.

**One array for two parameters.** `rise(a, a, dt)` is fine where the elements are the same one, but
two views of an array may overlap. The compiler doesn't see what a library is called with: it has
`written` for each buffer, and WebGPU refuses a buffer that is bound twice and written.

**Later:** the largest and the smallest of many, other starts and steps, a loop in a loop over rows.

### Names

- A function, struct or constant is called by its name in Velt and a tag of six characters: `scale_1m0c8p`.
  The tag is a hash of the printed text and of all the text it uses. So **a name says what it stands
  for, in every program**: one function has the same name and text wherever it is printed, two that
  differ have different names, and nothing elsewhere in a program changes the text of a function.
  Texts can be joined: `gpuText([a.items, b.items])` writes each symbol once, in the order they
  first appear, which is what a vertex and a pixel function in one module need, with an empty line
  between two items, so a line of the joined text is found again by counting the items' lines.
- A buffer is called `<function>_<parameter>`, the function's name with its tag: `scale_1m0c8p_xs`.
- Parameters, local variables and the fields of a struct keep their names. One that WGSL reserves (`from`, `self`) or
  the text uses (`min`, `select`) gets a `_` behind it, and a `$` is a `_`. Messages keep Velt's
  names.
- **Names beginning with `gpu_` belong to the library.** The text declares none, so whatever the
  library adds under such names meets nothing. Names beginning with `velt_` belong to the compiler,
  for functions a printer may need. A function or variable of the program with such a name gets `v_`
  in front of it.
- No local variable has the name of a function, constant or buffer of the text, and none is declared
  twice in a function: WGSL forbids a local with a parameter's name in the same scope.

The library uses `symbol`, never a name it guesses; `name` is Velt's, for messages.

### Helpers

A helper needs no mark and is printed because a marked function calls it. It may come from another
module or package, of the same workspace or installed: packages are compiled from their source. It
may be written as a `const` of a module, too: `const mix = (a: f32, b: f32, t: f32) => …`. With a
default or optional parameter it has to be a `function` for now. A marked helper is also checked by
itself, whether or not something calls it.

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

### Structs

A function may calculate with the program's own `struct`s, of numbers, `bool`s and such structs:

```ts ignore
struct Vec2 {
  x: f32;
  y: f32;

  [Symbol.add](o: Vec2): Vec2 {
    return { x: this.x + o.x, y: this.y + o.y };
  }
}

function along(at: Vec2, speed: Vec2, t: f32): Vec2 {
  return at + ({ x: speed.x * t, y: speed.y * t } as Vec2);
}
```

```wgsl
struct Vec2_kx7qdf {
  x: f32,
  y: f32,
}

fn add_nw8y8j(this_: Vec2_kx7qdf, o: Vec2_kx7qdf) -> Vec2_kx7qdf {
  return Vec2_kx7qdf(this_.x + o.x, this_.y + o.y);
}

fn along_b5aavk(at: Vec2_kx7qdf, speed: Vec2_kx7qdf, t: f32) -> Vec2_kx7qdf {
  let t_1: Vec2_kx7qdf = Vec2_kx7qdf(speed.x * t, speed.y * t);
  return add_nw8y8j(at, t_1);
}
```

So a helper gives several numbers at once. A struct is made, spread (`{ ...hit, below: true }`), kept
in a variable, chosen by `?:`, taken apart, passed and returned; its methods, getters, static
functions and operators are helpers like any other. A constant of the module that is a struct of
literals is written where it is read. With type arguments each copy is a struct of its own.

**Only a `struct`.** Its fields never change, so nobody can tell a copy from the struct itself, there
or on the processor. The object of an interface, an object type or a class can be written to through
one name and read through another, which no copy does, so these are errors that suggest a `struct`.

**In an array.** A parameter may be an array of such structs, `bodies: Body[]`, which is read and
written by element: `const b = bodies[i]`, `bodies[i].at.x`, `bodies[i] = { ...b, speed }`. Every
number has 4 bytes and Velt keeps the fields in their order, so an array has the same bytes on both
sides (`sameInMemory`), and a library copies it as it is. WGSL's own layout agrees: a struct of
32-bit numbers is aligned to 4, and `array<Body>` has no gaps. A `bool`, which is a byte in Velt and
has no place in a buffer there, is an error that names the field. `GpuType.name` and `stored` are the
struct's name in the text, `items` holds it whether or not the function uses the array, and `fields`
says where each field lies, by its name in Velt. A struct with a vector may have a `stored` of its own
("Vectors and matrices" below).

**As a plain parameter** of the marked function a struct lies in the uniform block ("Values" above).

Not yet: a table of the module, and compared as a whole.

### Vectors and matrices

`Vec2f`, `Vec3f` and `Vec4f` of velt/gpu are `struct`s of `f32`, called `x`, `y`, `z` and `w`:

```ts ignore
import { vec3f } from "velt/gpu";
import type { Vec3f } from "velt/gpu";

function bounce(at: Vec3f, speed: Vec3f, dt: f32): Vec3f {
  const next = at + speed * dt;
  return next.y < 0 ? next * vec3f(1, -0.5, 1) : next.clamp(-10, 10);
}
```

- **Made** by `vec3f(x, y, z)`, of a smaller one, `vec3f(v.xy, z)`, `vec4f(v.xyz, w)`, of one number,
  `vec3f(0)` or `Vec3f.splat(0)`, or written out, `{ x: 0, y: 1, z: 0 }`. `.xy`, `.zw` and `.xyz` read
  a smaller one.
- **`+ - * /` work part by part**, as in WGSL: `a * b` is a vector, `a.dot(b)` the sum of its parts.
  With a number on either side the compiler splats it, by the rule of velt/simd: a literal takes the
  type, a variable has to be an `f32`. So there is one method for an operator, and none takes a union
  of a vector and a number, which a debug build would take apart in each call.
- **Methods**, not functions, so one import is enough: `dot`, `cross`, `length()`, `distance`,
  `normalize`, `reflect`, `refract`; and part by part `min`, `max`, `clamp`, `mix`, `step`,
  `smoothstep`, `pow`, each with a vector or a number, `abs`, `floor`, `ceil`, `trunc`, `roundEven`,
  `fract`, `sqrt`, `inverseSqrt`, `exp`, `exp2`, `sin` and `cos`.
- **A part by its number:** `v.component(i)`, and `v.withComponent(i, x)`, the vector with another one
  there. Outside the vector it is the nearest part, the first or the last. WGSL promises only some
  value for `v[i]` there, so the text says `v[min(max(i, 0i), 3i)]`, but `v[i]` where the number is
  known to be a part's, as in a loop to 4 or for `i % 4`. The names aren't `at` and `with`, as an
  array's `at(-1)` is its last element.
- **In memory** they are their numbers, 8, 12 and 16 bytes aligned to 4, in an array and in another
  struct. WGSL aligns its own vectors to 8 and 16. Nothing is padded for that where a program would
  see it.
- **Comparisons are methods**, as in velt/simd: `a.lt(b)`, `le`, `gt`, `ge`, `eq` and `ne`, with a
  vector or a number, give a `Vec3b`, a `bool` for each part. It has `any()`, `all()`, `not()`, `&` and
  `|`, and `Vec3f.select(mask, a, b)` takes the parts of `a` where it is true. It lies in no buffer, as a
  `bool` doesn't. `a == b` is one `bool`, as for every struct.
- **`Vec2i`, `Vec3i` and `Vec4i`** are of `i32`, with `+ - * /` by its rules, `min`, `max`, `clamp`, the
  comparisons and `select`. `vec4f(v)` and `vec4i(v)` turn one into the other.
- **`Mat3f` and `Mat4f`** are `struct`s of their columns, `c0`, `c1` and so on, each a `Vec3f` or a
  `Vec4f`: 36 and 64 bytes. `m * v` and `m * n`, `transpose()`, `Mat4f.identity()`, and
  `mat4f(c0, c1, c2, c3)` to make one.
- **`normalize` of a zero vector** is `NaN` in each part on the processor, and undefined there.
- **`clamp` with `low` above `high`** gives `high`; in the text it may give the one in the middle, unless the
  compiler knows both ("`Math`").

**In the text** a vector is the graphics card's own type, and its operators and methods are its
operators and functions, also in a struct that is a value: a parameter, a result, a `const`. In a
buffer it is its numbers, so `Body[]` and `Vec3f[]` have the same bytes on both sides without a gap. An
element is changed over once, where it is read or written, and only the field that is read of `b[i].at`.
A `const` whose element is only written back, or read number by number, as in a swap or a filter, holds
it as it lies there (`kept.rs`):

```ts ignore
struct Body { at: Vec3f; speed: Vec3f; kind: u32 }

@gpu
function step(bodies: Body[], wind: Vec3f, dt: f32): void {
  for (let i = 0; i < bodies.length; i++) {
    const b = bodies[i];
    const speed = b.speed + wind * dt;
    bodies[i] = { at: b.at + speed * dt, speed, kind: b.kind };
  }
}
```

```wgsl
struct velt_vec3f {
  x: f32,
  y: f32,
  z: f32,
}

struct Body_numbers_q4hcx3 {
  at: velt_vec3f,
  speed: velt_vec3f,
  kind: u32,
}

struct Body_7w3ts5 {
  at: vec3<f32>,
  speed: vec3<f32>,
  kind: u32,
}

fn velt_load3(v: velt_vec3f) -> vec3<f32> {
  return vec3<f32>(v.x, v.y, v.z);
}

fn load_Body_numbers_k12nk0(v: Body_numbers_q4hcx3) -> Body_7w3ts5 {
  return Body_7w3ts5(velt_load3(v.at), velt_load3(v.speed), v.kind);
}

fn velt_store3(v: vec3<f32>) -> velt_vec3f {
  return velt_vec3f(v.x, v.y, v.z);
}

fn store_Body_numbers_t3rb3r(v: Body_7w3ts5) -> Body_numbers_q4hcx3 {
  return Body_numbers_q4hcx3(velt_store3(v.at), velt_store3(v.speed), v.kind);
}

fn step_zk092m(wind: vec3<f32>, dt: f32, i: u32) {
  let b: Body_7w3ts5 = load_Body_numbers_k12nk0(step_zk092m_bodies[i]);
  let speed: vec3<f32> = b.speed + wind * dt;
  step_zk092m_bodies[i] = store_Body_numbers_t3rb3r(Body_7w3ts5(b.at + speed * dt, speed, b.kind));
}
```

**A vector lies there as WGSL's own** where that has the same bytes: one of two parts at a multiple of
8, one of three or four and a `Mat4f` at a multiple of 16, in a struct whose size is a multiple of the
same, or as an element of an array by itself, but for a `Vec3f`, whose elements have 12 bytes. There it
is a `vec3<f32>` or `mat4x4<f32>`, read at once; with the numbers of a matrix, each vertex of an object
would read 16. So a struct has up to three forms in the text:

- `Item_…`, the value, with WGSL's own vectors only. An array holds it as well where all of them lie as
  Velt's do, and nothing is changed over.
- `Item_placed_…`, where some do: WGSL's own there, and the numbers of the others. It begins at such a
  multiple itself.
- `Item_numbers_…`, where none do, or where a larger struct has it at another place.

`load_Item_…` and `store_Item_…` make one of the other. The bytes in memory are Velt's in every
case, which `velt_gpu_check` holds against naga's layout, and nothing of it shows in the program.

For a struct that is read often: matrices and `Vec4f`s first, and a size that is a multiple of 16.
`GpuType.missingBytes` says how many bytes that is short of where nothing else is wrong. A
loop that read a matrix 16.8 million times took 2.7 to 4.7 times as long with the 16 numbers on an
NVIDIA card, and the same on an Intel one.

| Field at | In a struct of | `Vec2f` | `Vec3f` | `Vec4f` | `Mat4f` |
|---|---|---|---|---|---|
| 0, 16, 32, … | 16, 32, 48, … bytes | `vec2<f32>` | `vec3<f32>` | `vec4<f32>` | `mat4x4<f32>` |
| 8, 24, 40, … | 8, 16, 24, … bytes | `vec2<f32>` | `velt_vec3f` | `velt_vec4f` | `velt_mat4f` |
| elsewhere, or | another size | `velt_vec2f` | `velt_vec3f` | `velt_vec4f` | `velt_mat4f` |

One part, `b.at.x`, is read without making the vector. `GpuType.name` is `vec3<f32>` and `stored`
`velt_vec3f`, with the fields `x`, `y` and `z`; these items have no tag, as their text is the same in
every program. In the uniform block a vector is what it is in memory, one member or its numbers, and
`gpuBlock` gives `vec3<f32>(…)` for those. A value that holds a `vec4<f32>` has `align` 16 and begins
at a multiple of it in the block. A function may return a vector, a colour.

| | Text |
|---|---|
| `a.clamp(low, high)` | `clamp(a, low, high)`, and `min(max(a, low), high)` where a part of `low` is known to be above that of `high` ("`Math`") |
| `a.pow(b)` | by the rules of `Math.pow` below, one `pow(a, b)` for all parts, unless a base may be below 0 and the exponent isn't known |
| `m.transpose() * v` | `v * m` |
| `a == b` | `all(a == b)` |
| `a.withComponent(i, x)` | `select(a, vec3<f32>(x), vec3<i32>(0i, 1i, 2i) == vec3<i32>(i))` |
| `a.mix(b, t)` | `mix(a, b, t)`, which may be `a + (b - a) * t` there: the last bits |
| `a.normalize()`, `a.length()` | `normalize(a)`, `length(a)`, which may be right where the squares overflow on the processor |

Operands of constants alone (`vec3f(3, 0, 4).normalize()`) are kept in a variable first: WGSL would
work them out while it makes the program, and refuses one that overflows.

The compiler knows them by where they are defined, never by a name or by their fields: a program's
own `struct Vec3` is a struct like any other, on both sides.

### Small arrays

```ts
import { gpu } from "velt/gpu";

/** Four values, mixed along a cubic curve. */
@gpu
function cubic(t: f32, a: f32, b: f32, c: f32, d: f32): f32 {
  const s = 1 - t;
  const weights = [s * s * s, 3 * s * s * t, 3 * s * t * t, t * t * t];
  const values: f32[] = [a, b, c, d];
  let sum: f32 = 0;
  for (let k: u32 = 0; k < weights.length; k++) {
    sum += weights[k] * values[k];
  }
  return sum;
}
```

An array that a function writes out for a variable of its own is a variable there, too (`arrays.rs`):
`var weights: array<f32, 4> = array<f32, 4>(…);`. Its elements may be numbers, `bool`s, vectors,
matrices and structs, and are read and written; `length` is a number in the text.

- **The length is that of the literal.** Such an array never grows, and one without elements is an error.
- **It stays with the function.** Velt passes and keeps the array itself, WGSL a copy, so passing it on,
  returning it or giving it a second name is an error. A helper takes the elements, or makes the
  array itself.
- **An index outside** is an error where it is known. Otherwise it is as in every array: the program
  stops on the processor, and there some element is read or written.
- A table that never changes is better a `const` of the module, which isn't made anew in each call.

### Textures and samplers

```ts
import { gpu, vec2i } from "velt/gpu";
import type { Sampler, Texture2D, Vec2f, Vec4f } from "velt/gpu";

@gpu
function shade(albedo: Texture2D, smooth: Sampler, at: Vec2f, light: f32): Vec4f {
  return albedo.sampleLevel(smooth, at, 0) * light + albedo.load(vec2i(0, 0), 0);
}
```

```wgsl
fn shade_43vbb6(at: vec2<f32>, light: f32) -> vec4<f32> {
  return textureSampleLevel(shade_43vbb6_albedo, shade_43vbb6_smooth, at, 0.0f) * light + textureLoad(shade_43vbb6_albedo, vec2<i32>(0i, 0i), 0i);
}
```

| In Velt | WGSL |
|---|---|
| `t.sampleLevel(s, at, level)`, a `Vec4f` | `textureSampleLevel(t, s, at, level)` |
| `t.sample(s, at)`, a `Vec4f` | `textureSample(t, s, at)`, in functions for pixels (below) |
| `t.load(at, level)`, `at` a `Vec2i`: a `Vec4f` | `textureLoad(t, at, level)` |
| `t.size(level)`, a `Vec2i` | `vec2<i32>(textureDimensions(t, level))` |

**A texture or sampler is a parameter**, of the marked function and of helpers, and nothing else: one
kept in a variable, chosen, or put in a struct is an error at its line. As an array it is a variable
of the module in the text, which the function names (`GpuParam.symbol`), so a helper is printed once
for each it is called with. `GpuParam.kind` is `"texture"` or `"sampler"`, and `type.name` what the
library declares: `var shade_43vbb6_albedo: texture_2d<f32>;`. They aren't in the uniform block. The
format of the pixels, whether it can be filtered, and the number of textures are the library's to
check.

**On the processor** `Texture2D` is a class with its pixels, `Texture2D.of(width, height, pixels,
smaller)`, and `Sampler` a struct that says how to read between them: `filter` (`"linear"`),
`between` two levels (`"nearest"`) and `wrap` (`"clamp"`), in brackets what each is when left out.
`sampleLevel` works as WebGPU describes it, so a function can be tested without a graphics card. A
program that only draws makes neither.

**Arrays of textures.** A `Texture2DArray` (`texture_2d_array<f32>`) has layers of one size, and its
methods take the number of one behind the place: `sample(s, at, layer)`, `sampleLevel(s, at, layer,
level)` and `load(at, layer, level)`, with `size(level)` and `layers()`. A layer outside is the first or
the last for the first two; for `load` it is as a pixel outside.

A `WritableTexture2DArray` has `store(at, layer, color)`, `size()` and `layers()`. A function that takes
one has a third loop, over the layers, around the two over the pixels:

```ts
import { gpu, vec2i, vec4f } from "velt/gpu";
import type { WritableTexture2DArray } from "velt/gpu";

/** The six faces of a cube map in one go. */
@gpu
function faces(out: WritableTexture2DArray, by: f32): void {
  for (let face: i32 = 0; face < out.layers(); face++) {
    const bright = by * (face as f32);
    for (let y: i32 = 0; y < out.size().y; y++) {
      for (let x: i32 = 0; x < out.size().x; x++) {
        out.store(vec2i(x, y), face, vec4f(bright));
      }
    }
  }
}
```

Its runs are width times height times layers. `GpuLoop.layer` is the name of the last parameter then,
behind `row`: the library passes `gpu_id.z`. A store's layer is the loop's variable, as its place is
`vec2i(x, y)`, and a texture without layers can't be written there, as each layer's turn would.

**A cube map**, `TextureCube` (`texture_cube<f32>`), is what is all around: a sky, or what a surface
mirrors. `sampleLevel(s, towards, level)`, `sample(s, towards)` and `size(level)` are those of a
`Texture2D`, with a direction, a `Vec3f` of any length but 0, for the place. On the processor
`TextureCube.of(wide, faces, smaller)` has the six images in WebGPU's order and layout, and mixes two
faces at an edge and three at a corner, as WebGPU does; `Sampler.wrap` has no say.

**Textures of depths** are read for shadows, and for what lies before the picture that is drawn. Their
pixels are one `f32`, and `compare` gives how much of the four pixels around a place passes, 0 to 1:

| In Velt | WGSL |
|---|---|
| `DepthTexture2D` | `texture_depth_2d` |
| `DepthTexture2DArray`, layers of one size | `texture_depth_2d_array` |
| `DepthTextureMultisampled2D`, several depths for a pixel | `texture_depth_multisampled_2d` |
| `CompareSampler` | `sampler_comparison` |
| `t.compare(s, at, depth)`, of an array `t.compare(s, at, layer, depth)` | `textureSampleCompareLevel(t, s, at, layer, depth)` |
| `t.load(at)`, `t.load(at, layer)`, `t.load(at, sample)` | `textureLoad(t, at, 0i)`, `textureLoad(t, at, layer, 0i)`, `textureLoad(t, at, sample)` |
| `t.size()`, `t.layers()`, `t.samples()` | `vec2<i32>(textureDimensions(t))`, `i32(textureNumLayers(t))`, `i32(textureNumSamples(t))` |

`compare` reads the only level there is, so it may stand anywhere, also under a condition that differs
between pixels and in a function that isn't for pixels. `CompareSampler` says when `depth` passes
(`compare`, `"less-equal"` when left out: `depth <= pixel`), and has the `filter` and `wrap` of a
`Sampler`. A layer outside is the first or the last for `compare`; for `load` it is as a pixel outside.

**`Vec2i`** is a place in pixels, two `i32` with `+ - * /` by the rules of `i32`; `vec2f(v)` and
`vec2i(v)` turn one into the other. A size is one, too, though WGSL's is of `u32`: `at - vec2i(1, 0)`
has to work beside it.

| | Processor | Graphics card |
|---|---|---|
| `sampleLevel` between pixels | with `f32` | the place is rounded, often to 1/256 of a pixel, and a texture of 8 bits may be filtered in 8 bits: a colour may be a step of 1/255 off, and two between levels |
| `sampleLevel` with a level outside | the first or the last | the same |
| `load` outside the texture, or of a level it hasn't | stops the program | some pixel of the texture, or zeros |
| `size` of a level it hasn't | stops the program | not defined |

**Writing one.** A `WritableTexture2D` has `store(at, color)` and `size()`, and nothing that reads:
WebGPU lets a texture be written or sampled in one pass. A function that takes one has a loop over
its pixels, which is split as a loop over an array is, a run for each pixel:

```ts
import { gpu, vec2i } from "velt/gpu";
import type { Texture2D, WritableTexture2D } from "velt/gpu";

@gpu
function darker(out: WritableTexture2D, from: Texture2D, by: f32): void {
  for (let y: i32 = 0; y < out.size().y; y++) {
    for (let x: i32 = 0; x < out.size().x; x++) {
      out.store(vec2i(x, y), from.load(vec2i(x, y), 0) * by);
    }
  }
}
```

```wgsl
fn darker_nsq793(by: f32, x: u32, y: u32) {
  let y_1: i32 = i32(y);
  let x_1: i32 = i32(x);
  textureStore(darker_nsq793_out, vec2<i32>(x_1, y_1), textureLoad(darker_nsq793_from, vec2<i32>(x_1, y_1), 0i) * by);
}
```

- **A store's place is `vec2i(x, y)`**, of the two loops' variables, by itself, as a constant, or in a
  helper that is passed the place or the numbers. So no two turns write one pixel, and nobody can tell
  in which order they ran. Any other place is an error, as is an array that is written there, but for
  one that all turns only add to (`counts[k] += 1`, "A loop" above).
- Between the two loops, and before them, only constants are declared, which each run works out.
- `GpuCode.loop` has the texture's place in `params` as `count`, and `row`, the symbol of the second of
  the two last parameters: the library runs width times height and passes `gpu_id.x` and `gpu_id.y`.
- **The format is the library's:** `type.name` is `texture_storage_2d<{format}, write>`, and the text
  of a store is the same for every format of floats. The graphics card keeps the nearest colour the
  format has, `WritableTexture2D.of(width, height)` on the processor the `f32`s.
- A `store` outside the texture stops the program on the processor, and does nothing there.

**`t.sample(s, at)`, without a level**, is what a material reads its textures with
(`textureSample`). The graphics card runs four neighbouring pixels together and takes the level from
how far `at` moves between them. So this one doesn't mean the same on both sides: the processor
colours one pixel and reads level 0. And it is for functions that colour pixels, where all four come
to the line together (`level.rs`):

- `GpuCode.pixelOnly` is true for a function that reads so, itself or in a helper: a library runs it
  for pixels, not for vertices or in a compute pass. In a loop that is split, and beside an `@index`,
  it is an error.
- **Under a condition**, an `if`, `?:`, `&&`, a loop, or behind a `return` or `break` in one, it is
  allowed when the condition is made of constants and of the structs, numbers and `bool`s the marked
  function takes: `if (material.textured == 1)`, `if (shadows)`. Vectors come from the vertices, and
  what is read from a buffer or a texture may differ, so a condition of those is an error at the line
  of the marked function, which says to read the texture before it or to write `sampleLevel`. Values
  are followed through variables, helpers and their results.
- **`GpuParam.uniform` is true for each parameter such a condition is made of, and a library must obey
  it**: the compiler can't see where the value comes from. It passes it from the uniform block or a
  pipeline constant (below), and refuses with an error of its own a caller that binds it to something
  from the vertices or a buffer. Otherwise the graphics card refuses the pipeline. A parameter where
  it is false may come from anywhere.

WGSL's validators ask for the same, but name a line of the text, and only when it is run.

**Constants of a pipeline** need nothing in the language. A number or a `bool` that picks a variant of
the function, such as whether there are shadows, is a parameter like any other, and the processor's run
is the same. The library may declare a constant for it and pass that:

```wgsl
override gpu_shadows: bool = false;
…
return shade_43vbb6(gpu_in.at, gpu_shadows);
```

The text stays one for all variants, and the driver leaves out the code the constant switches off.

### From corners to pixels, and into images

A marked function may return a struct: what a corner of a triangle hands to the pixels between them,
or the colours of several images. The text returns it as it is. What makes it an entry point's output
is the library's, and `gpuPassed` gives it the texts, as `gpuBlock` does for the uniform block:

```ts ignore
struct Corner { place: Vec4f; at: Vec2f; normal: Vec3f; material: u32 }

@gpu
function corner(mesh: readonly Vertex[], view: Mat4f, @index i: u32): Corner { … }

@gpu
function shade(from: Corner, albedo: Texture2D, smooth: Sampler): Vec4f { … }

const { result } = gpuCode(corner);
if (result != null) { // it isn't `void`
  const passed = gpuPassed(result, {
    builtins: { place: "position" },
    mix: { normal: "perspective, centroid" },
  });
}
```

```wgsl
struct gpu_Passed {
  // passed.members
  @builtin(position) gpu_0: vec4<f32>,
  @location(0) gpu_1: vec2<f32>,
  @location(1) @interpolate(perspective, centroid) gpu_2: vec3<f32>,
  @location(2) @interpolate(flat) gpu_3: u32,
}

@vertex
fn gpu_corners(@builtin(vertex_index) gpu_i: u32) -> gpu_Passed {
  let gpu_result = corner_x1y2z3(…);
  return gpu_Passed(…); // passed.give
}

@fragment
fn gpu_pixels(gpu_in: gpu_Passed) -> @location(0) vec4<f32> {
  return shade_a1b2c3(Corner_k3x9aa(…)); // passed.take
}
```

- Each number, vector and column of a matrix has a `@location`, in their order, also in a struct in the
  struct. `locations` says how many there are; a device promises 16.
- **Which field is the position**, a sample mask or a depth, and how a field is mixed between corners, is
  the library's rule, told by the fields' names. A name the struct doesn't have throws, so that a
  misspelt one isn't left out in silence. Whole numbers are never mixed (`flat`): the rule of a struct
  is for each `f32` in it, and one for a field without any throws, as does a builtin for a matrix or a
  struct.
- A `bool` in the struct is an error that says `u32`, as in the uniform block.
- `GpuField.symbol` is a field's name in the text, which differs where WGSL keeps the name.

### A pixel without a colour

A function for pixels may return `Vec4f | null`, or another result or `null`. `null` is a pixel that
stays as it was: `discard` in the text, and on the processor the caller sees it. `GpuCode.discards` is
true for such a function and `pixelOnly` with it. Only what the marked function itself returns may be
`null` (`return null`, or `?:` in a `return`); anywhere else it is an error, as is a call of a function
that returns it.

A pixel that is discarded has to go on where one beside it still needs it for the level of a texture
(`Texture2D.sample`), and a `return` would end it. So there are two forms (`build/discard.rs`):

```wgsl
  if (color.w < material.cut) {
    discard;              // a `sample` follows: the pixel goes on
    gone = true;
  }
  let fine: vec4<f32> = textureSample(leaf_0d6d5k_detail, leaf_0d6d5k_smooth, at * 8.0f);
  if (gone) {             // the last one is passed
    discard;
    return vec4<f32>();
  }
```

- Everywhere else it is `discard;` and a `return` of zeros, as `return null` ends the function in Velt.
- What a discarded pixel writes to a buffer doesn't count, and what it reads outside of an array is
  some value there, so nothing shows of the lines it still runs. A loop could go on for ever, though,
  where the `null` was what kept it from that. So with a loop between the `return null` and the
  `sample` the `return` stays, and the `sample` is an error that says to read the texture before, unless
  the condition is the same for every pixel; and `gone` is there when a loop follows the last `sample`.

### What may be written

- `f32`, `i32`, `u32` and `bool`, and structs of them (above); `T[]` of these but `bool`, as a
  parameter only.
- `const` and `let`, assignments, `if`, `?:`, `while`, `do`, `for`, `break` and `continue`, also of an
  outer loop by its name (a variable says so behind the inner one, `if (leaves) { break; }`),
  `return`, `switch` over whole numbers (a `case` that runs on into the next is an
  error), the operators, conversions with `as` between these types, and calls of functions that keep
  to the same rules, generic ones included. One with overloads isn't: nothing there tells the types
  of a value apart. velt/gpu's own are known.
- `Math` on `f32` (below), `**` on `f32`, `x.toBits()` and `f32.fromBits(n)`.
- `let [a, b]: [u32, u32] = [n, 0]` is two variables; a tuple that is kept, passed or returned is an
  error.
- Constants of the module that are a number, a `bool`, a vector, a matrix, a struct, or an array of
  these, written out: `const PRIMES: readonly u32[] = [2, 3, 5]`, `const TAPS: readonly Tap[] = [{ at:
  vec2f(0, 1), weight: 0.5 }, …]`. An array prints as `const …: array<u32, 3>`, with the numbers of a
  vector in a struct as they lie in memory. Only `vec3f` and the like may be called in one. An array that isn't
  declared `readonly` is an error where the program writes to it, or passes or keeps it as a whole, and always
  if it holds structs or vectors: the text has the elements it began with. A constant
  or expression that is `NaN` or infinite is an error: WGSL can't write either.
- A field of a constant object (`GRID.width`, `GRID.cell.size as f32`) and a member of an enum of
  numbers (`Kind.Wall as u32`), printed as the value. The program may do nothing with the object that
  could change it: write to it, or pass or keep it as a whole. A `struct` never changes.

A marked function is top-level, not generic, and not `async` or a generator. Its parameters have no
default values, which whoever runs it there wouldn't know, and one at most is the `@index`.
Everything else is an error at its line: a string, a class, a closure or a captured variable,
`await`, `throw`, recursion, an allocation (`push`, an array that is no variable's own), `f64`, 64-bit
and small integers, a `let` of the module, an extern function. A call of something only the
processor has is named as it is written (`performance.now`). In a helper the error names the path
from the marked function.

A number keeps its ordinary type: `const k = 0.5` is a `number`, which is `f64`, and is refused with
the fix `const k: f32 = 0.5`.

### What it means there

The text means what the function means on the processor, except where WGSL can't:

| | On the processor | On the graphics card |
|---|---|---|
| `+`, `-`, `*` of `i32` and `u32` | wrap, in debug builds as well | the same |
| `/` and `%` of integers | towards 0; the smallest `i32` divided by -1 is itself | the same |
| Integer `/` and `%` by zero | stops the program | gives the first operand, and 0 |
| `%` of `i32` | takes the sign of the first operand | the same, printed as `a - b * (a / b)`: WGSL's `%` is wrong for numbers below 0 on some cards. It is `a % b` where `b` is a constant above 0 and `a` is known not to be below it, as the number of the run is |
| `<<`, `>>`, `>>>` | the count modulo 32 | the same |
| `i32` ↔ `u32` | the same bits | the same |
| `f32` to an integer | towards 0; too large or small gives the largest or smallest | the same, but the largest `f32` that fits: 2147483520 for `i32` |
| `NaN` to an integer | 0 | any value |
| `+`, `-`, `*`, `/` of `f32` | rounded to the nearest | rounded up or down, `/` less exact; `a * b + c` may be rounded once |
| `%` of `f32` | exact | `a - b * trunc(a / b)`, rounded at each step: far off where `a / b` is large (`-2147483648.0 % 3.0` gives 64) |
| `NaN`, infinity | as in JavaScript | may be taken not to occur; the sign of a zero may be lost |
| An index outside the array | stops the program | some other element, or nothing, is read or written; in a checked text it is noted |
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

### `Math`

A call of `Math` with `f32`s gives an `f32` ([#3375](https://github.com/velt-lang/velt/issues/3375))
and prints as the graphics card's own function: `abs`, `sign`, `min`, `max`, `floor`, `ceil`,
`trunc`, `sqrt`, `exp`, `log`, `log2`, `sin`, `cos`, `tan`, their inverses and hyperbolic forms, and
`atan2`. Where there is one that means something else, or none, the text says what Velt means:

| Velt | In the text |
|---|---|
| `Math.round(x)` | `floor(x)`, and 1 more from a half on. WGSL's `round` takes a half to the even number, and `floor(x + 0.5)` rounds its sum |
| `Math.pow(x, 2.0)` | `x * x` |
| `Math.pow(x, 3.0)` | `pow(abs(x), 3.0)` with the sign of `x`: WGSL's `pow` is for a base above 0 only. `pow(x, 3.0)` where `x` is known not to be below 0 |
| `Math.pow(x, 0.5)`, a fraction written out | `pow(x, 0.5)`. For a base below 0, where Velt gives `NaN`, it may be any value |
| `Math.pow(x, y)` | `pow(abs(x), y)`, with the sign where `y` is odd, and 1 where it is 0. For a base below 0 and a fraction, which is `NaN` in Velt, it gives the power of `abs(x)` |
| `Math.pow(x, y)`, `x` known not to be below 0 | `pow(x, y)`, and 1 where `y` is 0: WGSL's may be `exp2(0 * log2(0))`. Without that where `x` or `y` is known to be above 0 |
| `Math.hypot(x, y)` | `sqrt(x * x + y * y)`, which may overflow where Velt's doesn't |

`cbrt`, `expm1`, `log1p`, `log10`, `random` and the functions on integers are errors. `min` and
`max` may give either value where one is a `NaN`.

**A number known not to be below 0** (velt_sema gpu/build/sign.rs) is a constant, `Math.max(x, 0)`,
`Math.abs`, `sqrt`, `exp`, a length, `x * x`, a `u32`, `clamp` between two such, and sums, products and
quotients of them; a `const` holds what is known of its value, a `let` or a parameter nothing. Above 0
are a constant, `Math.max` with one, and a sum with one. For what the compiler can't see there is
`pow(x, y)` of velt/gpu, the card's own whatever `x` is: on the processor an `x` below 0 stops the
program, as an index outside an array does.

**How exact they are.** This is what the [WGSL specification](https://www.w3.org/TR/WGSL/) promises
at worst; a device may do better. One ULP is one step of the last digit.

| | Error there |
|---|---|
| `floor`, `ceil`, `trunc`, `abs`, `sign`, `min`, `max` | none |
| `+`, `-`, `*` | rounded up or down, where the processor takes the nearest |
| `/` | 2.5 ULP |
| `sqrt` | that of `1 / inverseSqrt(x)`: 2 ULP, then the division |
| `exp` | `3 + 2 * abs(x)` ULP |
| `log2` | 3 ULP; from 0.5 to 2 an absolute 2^-21 |
| `pow` | that of `exp2(y * log2(x))`, which grows with the exponent |
| `sin`, `cos` | an absolute 2^-11 (0.0005), **for `x` from -π to π only**; nothing is promised outside |

So a test compares `sin` and `cos` with an absolute tolerance, and a program brings a large angle,
such as a growing time, into that range first. `exp` and `pow` need a relative tolerance.

**`fract`, `clamp`, `mix` and `smoothstep`** aren't in JavaScript's `Math`. velt/gpu has them for
numbers (std/gpu/fract.velt, blend.velt), and they print as the card's own words, as `clamp` and `mix`
of the vectors do. The specification defines `mix(a, b, t)` as `a * (1 - t) + b * t`, and
`smoothstep(low, high, x)` as `t * t * (3 - 2 * t)` with `t = clamp((x - low) / (high - low), 0, 1)`:
what the processor computes, with the same errors. Two things are different:

- **`clamp` with `low` above `high`** gives `high` on the processor; WGSL's may give the one of the three
  in the middle, and refuses two such constants. Where the compiler knows both and `low` is above, the
  text has `min(max(x, low), high)`.
- **`smoothstep` with `low` equal to `high`** divides 0 by 0 at `x = low`. Two such constants are an
  error; `low` above `high` is fine and falls from 1 to 0.

More of the card's words that `Math` lacks, or has with more to do (std/gpu/numbers.velt, pack.velt):

| In velt/gpu | On the processor | On the card |
|---|---|---|
| `step(edge, x)` | `edge <= x ? 1 : 0` | the same |
| `exp2(x)` | `Math.pow(2, x)` | the last bits |
| `inverseSqrt(x)` | `1 / Math.sqrt(x)` | the last bits; any number for an `x` that isn't above 0, and such a constant is an error |
| `roundEven(x)` | a half to the even number | the same: WGSL's `round`. `Math.round` rounds a half up, which takes a `floor` and a `select` |
| `reverseBits(x)` of a `u32` | the bits in the opposite order | the same |
| `pack4x8unorm(v)`, `pack2x16unorm(v)` | `floor(0.5 + 255 * x)` of each part, kept between 0 and 1 | the same |
| `pack4x8snorm(v)`, `pack2x16snorm(v)` | `floor(0.5 + 127 * x)`, between -1 and 1 | a half may go the other way |
| `pack2x16float(v)` | the nearest float of 16 bits | may be the one on the other side; any for one above 65504 |
| `unpack4x8unorm(p)` and so on | the way back, a `Vec4f` or a `Vec2f` | the last bits |

### Two more examples

```ts ignore
const LIMIT: f32 = 100.0;

@gpu
function add(a: f32[], b: readonly f32[], by: f32, twice: bool, @index i: u32): void {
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

`i` alone has `index`, and the library adds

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
function move(from: readonly u32[], to: u32[], @index i: u32): void {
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

Here `code.symbol` is `move_7hn2ba`. A value parameter's `symbol` is what it is called in the text,
`n_in` for one that is assigned. The last `return` is never reached; validators ask for it.

## Compilation

All of it is in `crates/velt_sema/src/gpu/`.

1. **The decorator** is found by its role in `velt_common::std_hooks` (`decorator_gpu`), as
   `@export` of velt/ffi is, and `gpuCode` by its definition in velt/gpu. The parser knows neither.
   `mark.rs` checks where the mark stands. `site.rs` checks a call of `gpuCode`, whose
   argument has to be the function's name.
2. **The check** (`build/`) walks the checked HIR of each marked function and of all it calls, with
   type arguments put in and each array followed to a parameter of the marked function. HIR still
   has `if`, loops and names; VIR is basic blocks, and WGSL has no jumps. The walk tells what is not
   allowed, and makes the rest into a small form of its own (`ir.rs`), in which an expression has no
   effect: a call that writes is a statement before it. `structs.rs` has what is done with structs. It knows by itself what is allowed and
   doesn't lean on a validator of the target. `split.rs` takes the loop of a function
   apart, `loops.rs` finds what the loops inside count with, and `own.rs` which elements are the
   run's own, through every call. std's functions that are a word there are known by their names,
   before their bodies are asked for: the functions behind `Math` of `f32`s, which sema calls by
   itself, are unchecked where only a package's function that the program doesn't use calls them
   ([lazy std](lazy-std.md)).
3. **The names** (`names.rs`) are made from the printed texts without tags.
4. **The printer** of a target (`target.rs`) writes constants and functions of that form; WGSL's is
   `wgsl.rs`. It gives a place in Velt for each line.
5. **`gpuCode(f)`** becomes a call of velt/gpu's `gpuCodeOf`, a function that makes a `GpuCode` from
   a constant text, which is put in when the program is finished (`encode.rs`), and from `f`.

`GpuCode.call` makes `f` a function value: it may be called from anywhere, with one array for two of
its parameters. The ownership check takes the parameters of a function value for possibly one value
and refuses `copy(a, b)` in it, unless `copy` allows for that as well. So before that check, each
function of the program that `f` calls, at any depth, with two array parameters or more is counted
as a function value too (`site.rs`, `share_params`).

The goldens `tests/golden/std/gpu_*` hold printed texts, `crates/velt_gpu_check` runs them through
naga, and `bench/gpu/` compares the graphics card with the processor.

## Runtime cost

`gpuCode(f)` makes its value from a constant of the program: call it once and keep it. The marked
function compiles as it does without the mark. A program that calls `gpuCode(f)` holds `f` for the
processor too, compiled as a function value is: nothing in it relies on two of its arrays being
different ones. A program that doesn't import `velt/gpu` doesn't load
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

These extend the design without changing it:

- **Values of an enum type**, as parameters and in arrays.
- **An array written pixel by pixel** in a loop over a texture.
- **Workgroup memory and barriers**, and atomic numbers beyond `+=` and `atomicAdd`: the largest, the
  smallest, an exchange.
- **A ring of places**, `out[slot % out.length]`, and a block of several places taken at once, in a split
  loop: two turns meet where the loop takes more places than the array has.
