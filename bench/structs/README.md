# Struct benchmarks

Measures what the immutable `struct` value type wins. Each workload is written several ways,
all printing the same output (`ab/` holds more programs, each against Rust alone: see below):

| file | what it is |
|---|---|
| `<name>_struct.velt` | a `struct`: new values from small methods, whole elements replaced |
| `<name>_mut.velt` | an object type updated field by field (`bs[i].vel = …`, `p.y = -p.y`), which an immutable `struct` does not allow |
| `particles_shared.velt` | `particles_mut.velt` plus one second reference to an element: the object type becomes a counted heap object |
| `<name>_class.velt` | a `class` with `new` for every value, the usual TypeScript style (valid TypeScript) |
| `<name>_flat.velt` | the objects flattened by hand into parallel `number[]` arrays or a packed number key: the code a guaranteed-inline value type should reach (valid TypeScript) |
| `rust/<name>.rs` | Rust with a `#[derive(Clone, Copy)]` struct |

Workloads:
- **vecmath**: n-body style `Vec3` math (sub, dot, scale, add) over a `Body[]` of 5 bodies,
  1M steps.
- **particles**: 10,000 particles in `Vec2[]` position and velocity arrays, 500 steps of gravity
  and a bounce.
- **points**: build an array of 1M `{ x, y }` points with `push` and sum it, 5 times.
- **mapkey**: a 1M-step random walk counting visits per grid cell in a `Map` keyed by a
  two-number struct. The class version keys by the string `"x,y"` (class instances are
  identity keys, in TypeScript and in Velt); the flat version by `x * 65536 + y`.

Run (Linux, needs cargo, rustc, clang, valgrind, python3, and node 22.6+ for the wall-clock
table's Node columns, which `--no-node` leaves out; the results below have none):

```
bench/structs/run.sh                       # builds a release and a debug velt first
bench/structs/run.sh --velt target/release/velt --velt-debug target/debug/velt --only mapkey
```

It checks that every version prints the same output, then prints the instructions each one
executes (cachegrind, `VELT_THREADS=1`; counts repeat to within 0.1%) and the heap
allocations (Velt: `velt_heap_alloc` calls counted by the debug runtime linked into the same
optimized program, `VELT_RC_STATS=1`; Rust: valgrind DHAT).

## Results

Measured on 2026-11-05, commit 5e3a58fad (LLVM release, `VELT_THREADS=1`) in an Ubuntu 24.04
arm64 VM, valgrind 3.22, rustc 1.99 `-C opt-level=3`. Instruction counts are the measure (they
repeat to within 0.1%); the wall-clock table is from a shared machine and only indicative.

Instructions executed (millions):

| workload | struct | mut | shared | class | flat | Rust | struct / flat | class / flat | flat / Rust | struct / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| mapkey | 160 | – | – | 467 | 139 | 274 | 1.15 | 3.37 | 0.51 | 0.58 |
| particles | 49 | 91 | 93 | 1,063 | 54 | 48 | 0.91 | 19.83 | 1.11 | 1.00 |
| points | 106 | – | – | 641 | 131 | 112 | 0.81 | 4.88 | 1.18 | 0.95 |
| vecmath | 424 | 452 | – | 10,840 | 684 | 484 | 0.62 | 15.84 | 1.41 | 0.88 |

Heap blocks allocated:

| workload | struct | mut | shared | class | flat | Rust |
|---|---:|---:|---:|---:|---:|---:|
| mapkey | 22 | – | – | 22 | 22 | 27 |
| particles | 2 | 2 | 20,002 | 10,020,152 | 4 | 36 |
| points | 5 | – | – | 5,000,005 | 5 | 105 |
| vecmath | 1 | 1 | – | 95,000,016 | 7 | 11 |

Best wall-clock time of 3 interleaved runs (ms, including process start):

| workload | struct | mut | shared | class | flat | Rust |
|---|---:|---:|---:|---:|---:|---:|
| mapkey | 288 | – | – | 438 | 209 | 234 |
| particles | 7 | 6 | 27 | 191 | 5 | 9 |
| points | 21 | – | – | 59 | 21 | 17 |
| vecmath | 184 | 251 | – | 2,990 | 468 | 260 |

What it shows:
- **A `struct`** is stored inline (no allocation) and executes 0.58–1.00× Rust's instructions.
  One second reference to an element is not possible with a `struct`; with an object type it
  makes the element a counted heap object (`particles_shared`: 20,002 heap blocks).
- **Classes**, the TypeScript way of writing the same values, execute 3–20× the instructions of
  the flat code and allocate one block per value.
- **mapkey**: struct keys hash and compare by their bytes (a NaN key finds itself, `-0` and `0`
  are two keys), 1.15× a packed number key and well below Rust's SipHash.

### `ab/`: struct calls and arrays against Rust

`ab/` holds programs whose structs cross calls that are not inlined (`calls`: a recursive walk
passing and returning `Vec2`), are compared with `==` and kept in an array and a `Set` (`bfs`:
a grid search), or are replaced whole in an array (`nbody`, the Benchmarks Game algorithm).
`bench/structs/ab/run.sh` checks that each prints the same as its Rust version and counts
instructions (cachegrind on Linux, `/usr/bin/time -l` on macOS).

Instructions executed, same VM, date and commit:

| program | Velt | Rust | Velt / Rust |
|---|---:|---:|---:|
| bfs | 930.7M | 1,189.9M | 0.78 |
| calls | 210.7M | 210.5M | 1.00 |
| nbody | 1,115.4M | 1,855.3M | 0.60 |

A struct of at most 16 bytes without padding between its numbers, passed to a named function
(not a method or a closure), travels in registers: as its scalar fields when it has at most
four numbers or booleans (a `Vec2` in two float registers, as Rust passes it), otherwise as one
128-bit vector; results come back as one 128-bit vector (not from a throwing function). Not on
WebAssembly (`crates/velt_vir/src/lower/reg_args.rs`, `lower/abi.rs`).

### `backends/`: debug builds and Cranelift

`bench/structs/backends/run.sh --velt PATH` counts the instructions of the same program with a
`struct` (or a tuple) and with a variable for each number, built three ways:

- **step**: a particle step with `Vec3 { x: f32; y: f32; z: f32 }` and small helpers, over arrays with
  a `u32` index; **step_number** indexes them with a `number`, up to a count known only at run time.
- **tuple**: functions that return `[number, number]`.
- **vecmath** and **particles** from this folder, and **calls** from `ab/`, whose calls stay calls.

Instructions executed (millions), measured on 2026-12-24 at 4126b91845 on x86-64 Linux, valgrind
3.22, `VELT_THREADS=1`:

| program | debug | release, Cranelift | release, LLVM |
|---|---:|---:|---:|
| step_flat | 1771.9 | 429.0 | 358.1 |
| step_struct | 3184.1 | 429.0 | 358.1 |
| step_number_flat | 5111.9 | 979.1 | 205.8 |
| step_number_struct | 6334.1 | 979.1 | 205.8 |
| tuple_flat | 346.0 | 256.0 | 166.0 |
| tuple_struct | 596.0 | 226.0 | 171.0 |
| vecmath_flat | 2487.0 | 1531.0 | 717.0 |
| vecmath_struct | 4257.0 | 1190.0 | 599.0 |
| particles_flat | 447.9 | 127.2 | 66.6 |
| particles_struct | 742.7 | 147.6 | 97.2 |
| calls | 452.0 | 301.7 | 211.4 |

- With `--release` a struct in **step** costs what the separate numbers do, with either backend.
  In **particles**, whose arrays hold structs, it costs 1.16× them with Cranelift and 1.46× with LLVM;
  in **vecmath** it is the cheaper form.
- In a debug build a struct costs 1.2–1.8× the separate numbers: helpers stay calls there.
