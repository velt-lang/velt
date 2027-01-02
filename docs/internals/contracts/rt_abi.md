# Runtime C ABI — CONTRACT

Implemented by std (its hooks and `declare c` functions); no program has a Rust runtime since
#2196 M5: every program links `crates/velt_support`'s archive (mimalloc natively, Rust's
compiler helpers on every target). Called by code emitted
from VIR (`vir::ExternFn` entries created by lowering). All pointers are 64-bit. `bool` is `u8`
(0/1). Integers narrower than 64 bits are sign/zero-extended by the caller to the parameter type
listed.

## Process entry
- The runtime defines no `main` (#2196 M3). The compiler links a small entry object into every
  native executable, whatever runtime it links (velt_codegen_cl `emit_entry_object`, one per
  target): `int main(int argc, char **argv) { return velt_main(); }`. std reads the arguments from
  the OS itself (std/process/args_read.velt).
- Generated code exports `int32_t velt_main(void)` (created by lowering; returns 0 for `void`
  mains). On a native target its first call is std's `processStart` (std/lang/hooks/exit.velt:
  `SIGPIPE` ignored on macOS and Linux); at each of its returns it flushes stdout. On
  WebAssembly the LLVM backend gives `velt_main` a second name, which the module's start calls:
  `__main_void` on `wasm32-wasip1` (wasi-libc's `_start` exits with what it returns), and the
  export `velt_start` on `wasm32-unknown-unknown` (the JS glue ends the program with it).
- The `velt dev` host calls a JIT program's `velt_main` itself.

## Strings
Strings are immutable values ([design/semantics.md](../design/semantics.md)): copying one never
copies its bytes.
```c
typedef struct { uint64_t w0, w1, w2; } VeltStr;   // size 24, align 8 (vir::STR_AGG); little-endian
```
The bytes are **canonical WTF-8**: UTF-8 that may also hold a lone surrogate as a 3-byte sequence
(`ED A0..BF xx`), where a surrogate pair is always stored as its 4-byte code point (so byte
equality is code-unit equality). Every value also carries its **UTF-16 length** (code units,
[design/strings.md](../design/strings.md)); a string is ASCII exactly when its unit count equals
its byte count. `length` and every position count code units.

Three forms, told apart by **byte 23** (the top byte of `w2`) and `w2`:

| Form | Test | Layout | Copy / drop |
|---|---|---|---|
| static / borrowed | byte 23 < 0x80 and `w2 == 0` | `{ptr, units << 32 \| len, 0}` | bitwise copy / nothing |
| inline, ASCII (≤ 23 bytes) | byte 23 ≥ 0x80, bit 0x40 clear | bytes 0..len hold the text, byte 23 = `0x80 \| len` (units = len) | bitwise copy / nothing |
| inline, non-ASCII (≤ 22 bytes) | byte 23 ≥ 0x80, bit 0x40 set | bytes 0..len hold the text, byte 22 = units, byte 23 = `0xC0 \| len`, plus `0x20` when it may hold lone surrogates | bitwise copy / nothing |
| heap | byte 23 < 0x80 and `w2 != 0` | `{ptr, units << 32 \| len, cap}`; `ptr` points into a refcounted buffer; a **slice** has bit 62 of `w2` set and other bits there (below) | count +1 / count −1, free at 0 |

- `w1` of the static and heap forms packs the unit count in its high 32 bits and the byte length
  in its low 32 bits. A string is shorter than 2 GiB (at most `i32::MAX` bytes): allocating a
  larger buffer is a fatal `string too long` (checked once, where the runtime computes a buffer's
  layout), and so is a borrowed view that long.
- The all-zero value is the empty static string. Literals are built by lowering as
  `{ &static_bytes, units << 32 | len, 0 }` (units counted from the literal's text). Sub-ranges of
  static strings may borrow them (same lifetime). A static string may also point into a heap
  buffer that something else keeps alive for as long as the string and its copies are used: the
  views `velt_opt` gives a family of locals over a heap ASCII string it proves alive and unchanged
  (design/strings.md "Views"). Such a string is never stored, returned or passed where it could be
  kept, and it is ASCII.
- Heap buffers come from the runtime's raw allocator (mem.rs `raw`: mimalloc's `mi_malloc` when
  the runtime is built with it, else Rust's; align 8), which the debug block counts leave out;
  `ptr` is the address of the first byte (of the buffer's own string; a slice's `ptr` points
  further in, see below), and the count is always the 8 bytes before the buffer's first byte:
  - ASCII strings (units == len): `[count: u64 (atomic)][cap bytes]`;
  - non-ASCII strings: `[crumbs: pointer (atomic)][lone: u64][count: u64 (atomic)][cap bytes]`.
    `lone` is the number of lone surrogates in the text, or all ones when unknown (the buffer
    absorbed text from a static string, which has no room to record its count; whoever needs the
    number counts then, and records it: the field is accessed atomically, relaxed); `crumbs` is
    the breadcrumb table (below), null until a position in the string is first translated, and
    freed with the buffer (or the value 1 when there is no table but a thread remembers a
    position in a slice of the buffer, which makes freeing it bump the epoch, as a table does).

  Which layout a buffer has follows from the value (units != len), so retaining needs nothing but
  `ptr`, and release, growth and free derive the header from the value. An inline string has
  no room for a lone count; its `0x20` bit is clear when it has none (set conservatively after
  a join, and for text from a static string, which can't tell without a scan). An ASCII buffer
  that receives its first non-ASCII byte moves the text behind a header at that append (into a new
  buffer, with one copy, and the old one freed), even when it is unique and has room. Only runtime
  functions allocate, share or free buffers.
  Counts are **atomic** (any string may cross threads: `spawn`, HTTP handlers, `shared`). The
  common case pays no atomic read-modify-write: dropping the only reference (count 1) frees
  after a plain load; an increment happens only when a string is copied while its source stays
  alive (the compiler moves instead when the source is dead).
- A **slice** is a heap string whose bytes lie inside another heap string's buffer, which
  it shares through the buffer's count: `{ptr, units << 32 | len, w2}`, with `ptr` at the
  slice's first byte and `w1` its own counts. `w2` tells the two heap forms apart:

  | bits of `w2` | plain heap string | slice |
  |---|---|---|
  | 63 | 0 | 0 |
  | 62 | 0 | 1 |
  | 61 | 0 | 1 when the buffer has a header (its text is not ASCII, whatever the slice's is) |
  | 31..60 | 0 | the byte offset of `ptr` from the buffer's first byte |
  | 30 | capacity (bits 0..30) | 0 |
  | 0..29 | capacity | the buffer's capacity |

  For every heap string the buffer's first byte is `ptr - ((w2 >> 31) & (2^30 - 1))` (0 for a
  plain one, whose capacity is below 2^31), and its count is the 8 bytes before that.
- **Which pieces share.** Exactly one function returns a slice of a heap string: std's
  `byteSlice` (std/lang/string/byte_slice.velt, which writes the slice's words with its copy of
  the bits above, std/lang/string/value_bits.velt; the runtime reads them to release one), with
  which std cuts the results of `slice`, `substring`, `charAt`,
  `at` and `s[i]` (std/prelude/string.velt, std/lang/string/positions.velt, #2816), of `trim`,
  `trimStart`, `trimEnd`, and of `split` when its separator is not empty and cannot match half of
  a surrogate pair (std/lang/string/). It returns a slice when the piece is too
  long to be inline, at least a quarter of the buffer's capacity, and the buffer is below 1 GiB
  (2^30 bytes); otherwise it copies (inline when short). Every other function copies the pieces it
  returns: `split("")` and the characters of `for (const c of s)` (pieces of one character, always
  inline), a split by a lone surrogate. In every function the whole string is shared as it is (count
  +1, same value), a piece of a static string borrows it, and a piece that ends between the halves
  of a surrogate pair is a copy (the half is re-encoded). So live slices pin at most four times
  their own size (a short piece of a huge string never keeps it alive), and a parser that consumes
  its input from the front (`rest = rest.slice(n)`) copies at most a third of its buffer's capacity
  in all: a third of the input when the capacity is its length, up to about two thirds when appends
  grew the buffer (capacity up to twice the length). Linear either way.
- **Counts and threads.** A buffer's count counts every string that references it, slices
  included: a slice retains the buffer when made and releases it when dropped, and the last
  reference, plain or slice, frees it with the buffer's layout (bit 61 says which for a
  slice). Counts are atomic, so slices cross threads like any string.
- **Never written in place.** A slice is never appended to in place, nor moved behind a header:
  appending to one copies it, even when it holds the buffer's only reference. A plain heap
  string is appended to in place only when its count is 1, which a live slice of it prevents.
  So neither a slice nor its parent ever writes bytes the other can see.
- **Header fields.** A slice has no breadcrumbs of its own: the buffer's describe the whole text,
  and positions in a non-ASCII slice are translated by scanning from its nearer end and the
  per-thread cursor (remembering a position in a slice sets the buffer's `crumbs` field to 1
  unless it has a table, so freeing the buffer bumps the epoch). The buffer's `lone` counts the
  whole buffer, so a slice reads it only as "none" when it is 0, and otherwise counts its own
  text when asked, without recording it.
- **Generated code** needs no change for slices and must not assume more: a slice tests as a
  heap string (`(int64_t)w2 > 0`), its `w0`/`w1` read as for any heap string, and dropping it
  calls std's `strDrop`. `w2` of a heap string is not its capacity, and its count is not at
  `w0 - 8`: only the runtime and std's string core find the buffer.
- A buffer with count > 1 is never written. The builder (§12.1 of rt_abi_async.md) appends in
  place only to an inline string with room or a plain heap string (not a slice) whose buffer has
  count 1 (of the right layout).
- Bytes enter a string through one append routine (std's `append`, std/lang/string/append.velt,
  for `s += t` and the builder), which keeps the unit
  count, the lone count and the form in step in O(1) per append (geometric growth), and joins a
  high surrogate ending the string with a low one starting the appended text into the pair's
  4-byte code point (only when both sides have lone surrogates: units are unchanged, bytes and
  lone count shrink by 2). Code outside the runtime's string module never writes `w1`/`w2`.
- Generated code reads the length (code units) inline:
  `byte23 ≥ 0x80 ? (byte23 & 0x40 ? byte22 : byte23 & 0x1f) : (int64_t)w1 >> 32` (the high
  half by an arithmetic shift, exact because strings are below 2 GiB; a zero-extending read
  lets LLVM vectorize index loops badly). `charCodeAt(i)` tests the form: an inline string with
  bit 0x40 of byte 23 clear, or a static/heap string whose halves of `w1` are equal, is ASCII,
  and the byte at `i` is loaded inline (bounds-checked against the length); any other string
  calls std's `charCodeAtWide` (std/lang/string/positions.velt, the `string_char_code_at` hook,
  #2816), which translates the position over the breadcrumbs. The byte length (`Buffer.byteLength(s)`, intrinsic
  `StrByteLen`) is read inline too: `byte23 ≥ 0x80 ? byte23 & 0x1f : w1 & 0xffffffff`. std code
  reads the words themselves with `strWord0`/`strWord1`/`strWord2`, and the address of the bytes
  with `strDataAddress` (`byte23 ≥ 0x80 ? &value : w0`), the layout above being what they
  return. Strings are passed to the runtime by pointer for everything else. Test a form through
  byte 23: inline appends write single bytes into `w2`, and reading `w2` as a word right after
  would stall on store forwarding.
- Generated code also writes the inline form: std's intrinsic `strAsciiWords(w0, w1, w2,
  len)` makes an ASCII string of at most 23 bytes as three word stores, `w2`'s top byte replaced
  by `0x80 | len`. The bytes past `len` are 0, as in every inline string the runtime makes (std
  guarantees it; the words are compared and hashed whole).
- Generated code also writes the static form: std's intrinsic `strBorrowedWords(ptr, w1)` makes
  `{ptr, w1, 0}`, and `slice` / `substring` of a static ASCII string use it for the sub-range,
  exactly as the runtime's slice of a static string returns it (a borrow of the same bytes, with
  their lifetime).
- std's string core makes and updates every form itself with `strFromWords(w0, w1, w2)` (the owned
  string of three words, taking over a heap form's reference) and `strStoreWords(s, w0, w1, w2)`
  (the words stored as `s` in place, the old value not dropped): no call (hir_encodings.md).
- Invariants, checked by a **debug** runtime on every append (each appended piece is canonical
  WTF-8 with the unit and lone counts it is given, and the seam is canonical: O(piece), never a
  recount of the whole string) and in full after every operation by the runtime's own tests: the
  bytes are canonical WTF-8; the stored unit count is the text's; a non-ASCII heap buffer's
  `lone`, unless unknown, is its number of lone surrogates; an inline string fits its form, and
  has no lone surrogates when its `0x20` bit is clear.
- **Well-formed text and output**. A string is well-formed (valid UTF-16, so
  its bytes are UTF-8) exactly when it has no lone surrogates: decided by the value for ASCII,
  by the header's `lone` for a heap buffer, and by a scan of the bytes for a non-ASCII static
  string, an inline string with its `0x20` bit set or an unknown `lone`. std's operations
  that search, slice, split or build text work on the bytes, and the pieces a result is
  assembled from join at their seams (the append routine above). Wherever text leaves the
  program or needs UTF-8 (stdout and stderr, files,
  sockets, WebSocket frames, HTTP bodies and headers, child-process arguments, environment and
  stdin, paths, process environment and working directory, database text and parameters,
  `TextEncoder`-style `u8[]` copies, panic and error messages, native packages) each
  lone surrogate becomes **one** U+FFFD (`EF BF BD`, 3 bytes like the surrogate, so the output
  is as long as the string's bytes); well-formed text is written as it is (a heap string's
  buffer becomes an HTTP body without a copy). `JSON.stringify` writes a lone surrogate as a
  lowercase `\udxxx` escape, and `console.log` of a string nested in a container (`inspect`
  quoting) as `\udxxx`; a top-level string prints U+FFFD. Text from outside (files, sockets,
  HTTP, stdin, child output, databases, `u8[]` decoding, native `str_new`, OS arguments,
  environment, paths and directory entries) is decoded as UTF-8, where a surrogate's encoding
  (`ED A0..BF xx`) is invalid: strict decoding refuses it, lossy decoding replaces it (WHATWG:
  one U+FFFD per maximal invalid subsequence, so a surrogate's three bytes give three U+FFFD),
  and nothing from outside ever makes a lone surrogate. On Windows the OS strings (arguments,
  environment, paths, directory entries) are UTF-16: they decode with one U+FFFD per unpaired
  surrogate.
- **Breadcrumbs** (`crumbs`; layout in "Breadcrumbs" below): for translating a code-unit index to a
  byte offset and back in a non-ASCII heap string of more than 64 units, the runtime builds on first
  use a table of `u32` byte offsets, one per 64th unit (top bit: that unit is the low half of the
  4-byte sequence at the offset), publishes it in the header with a compare-and-swap and frees it
  with the buffer. A buffer that is appended to keeps its table (the prefix never changes), and a
  translation extends it when needed without trusting the count (a count-1 string may be read by two
  threads at once without a retain): entries are atomics written before the table's length covers
  them, and a table without room is replaced by a published copy twice its size, the old one kept
  alive until the buffer is freed. ASCII strings translate in O(1), other strings (short, inline,
  static) by a scan. Every code-unit position the runtime takes or returns goes through it. Each
  thread also remembers its last two translations of non-ASCII strings of more than 64 units, heap
  (with a table) or static (address, `w1`, form, position); a translation near one steps from it, so
  sequential index loops decode one character per step (in a static string, any forward step unless
  the end is closer). Freeing or growing a buffer that has a table first bumps a global epoch, which
  forgets every remembered position in a heap string (a new string at the same address is never
  taken for the old one). Positions in static strings never expire: a static non-ASCII string of
  more than 64 units points at a literal (nothing makes a static string over freeable memory since
  the runtime's JSON reader went, #3318), and so must any other producer of borrowed views.
- `VELT_RC_STATS=1` with a **debug** `velt` prints one line to stderr at exit,
  `rc stats: retain=<n> release=<n> alloc=<n> free=<n> blocks=<allocated>/<freed>`
  (retain = increments, release = decrements of shared buffers, alloc/free = heap string
  buffers, blocks = every non-empty `velt_heap_alloc`/`velt_heap_free` and array buffer handed over).
  A release `velt` compiles the counters out; to count optimized code, build the program with a
  debug `velt` and `--release`.
- `VELT_STDOUT_STATS=1` prints `stdout stats: writes=<n>` to stderr at exit, in any build of a
  native program: how many times buffered stdout was written to the OS. std's writer prints it in
  `flushForExit` (std/lang/hooks/out_native.velt), not the runtime. Tests check buffering with it
  (piped output goes out in blocks: far fewer writes than lines) instead of timing a program.

| Symbol | Signature | Notes |
|---|---|---|
| `velt_hook_str_concat` | `(const VeltStr* a, const VeltStr* b, VeltStr* out)` | std's `strConcat` (std/lang/hooks/str_core.velt; the prebuilt entry, or the function compiled in): a new string of exactly its size (an empty operand: the other one, shared) |
| `velt_hook_str_append` | `(VeltStr* s, const VeltStr* t)` | std's `strAppend` (as `strConcat`; its `&mut string` crosses as the caller's address): `s += t` on the owned string `*s`, whose old value is dead: in place when `*s` is inline with room or holds the only reference to its heap buffer (which grows geometrically); a static or shared `*s` is first copied into a buffer of its own. `t` may be `s` or lie in `*s`'s buffer. Emitted for `s += x`, `s = s + x` and `` s = `${s}${x}` `` on variables and fields (rt_abi_async.md §12.1) |
| `velt_hook_str_clone` | `(const VeltStr* s, VeltStr* out)` | std's `strClone` (std/lang/hooks/str_core.velt; the prebuilt entry, or the function compiled in): a copy, bitwise, plus count +1 for heap strings (never a deep copy); generated code calls it for heap strings only (`(int64_t)w2 > 0`) and copies the three words of any other |
| `velt_hook_str_drop` | `(const VeltStr* s)` | std's `strDrop` (as `strClone`): count −1 for heap strings, freeing the buffer with the last reference; it leaves `*s` as it was: generated code calls it for heap strings only, and zeroes `*s` after it on every path |

A number has no text here: an integer's is std's `intText` / `uintText` (velt/lang/hooks/number_text), a float's std's `numberText` / `floatText` over velt/lang/number/format (std/lang/hooks/number_shortest's `shortestText` where the printer isn't loaded). A boolean's is std's `boolText` (std/lang/hooks/string.velt), the literal `"true"` or `"false"`, static. Std copies a static-form string that may borrow its bytes (a JSON key pointing into the parsed text) into an inline or heap string itself, where it must outlive them (std/lang/string/case.velt).

## Counted objects
Compiled code only (no runtime functions): values the program shares
([design/semantics.md](../design/semantics.md#which-types-are-counted)) live in heap blocks
`[count: u64][value]` allocated with `velt_heap_alloc(8 + size, 8)`; the value pointer is the
block address + 8, so it is also what a borrow of the value passes (`T*`). Counts are plain
(non-atomic) — counted objects never cross threads — and are updated inline. The runtime only
ever sees values in their unboxed layout: an extern parameter or result whose type holds boxed
values crosses as an unboxed view (arguments) or is boxed after the call (results). Closure
environments on the heap are counted blocks too; the drop function in their header releases one
reference.

**Frozen mark** (#2623). Bit 60 (`RC_FROZEN`) of the count word of a counted object of a
freezable type (hir `Program::freezable`, or an array type the program freezes, #3513) is set
once `Object.freeze` froze it, and stays set
for the object's life; compiled code reads it before each write of the type's fields
(`Object.isFrozen`, the write check). Such a type's count is bits 0..58: its release tests
`(c & !RC_FROZEN) == 1` (and its weak-capable release, below, compares the count without the bit
the same way); a decrement keeps the bit; a uniqueness test compares the whole word with 1, so a
frozen object is never unique; the transfer glue's copy of a frozen object is frozen. A
freezable type is never in a lock set, so bits 61 and 62's read-mode meanings (`STORED`,
`LOCAL`) never meet it. The runtime never reads the bit.

**Count word.** A counted object's count word holds, from the top: bit 63 `RC_WEAK` and bit 62
`RC_GATED` (weak references, below; bit 62 and bit 61 are `LOCAL` and `STORED` of a lock-set
type's read mode instead), bit 60 `RC_FROZEN` (above), and the count proper in bits 0..58 (std's `RC_COUNT`). A count at or above `RC_IMMORTAL`
(`1 << 40`, velt_vir `undefined_array.rs` `IMMORTAL`) marks a block that is never freed (static
data, the `undefined` box, the box a string literal held as `any` shares, velt_vir `str_box.rs`):
the cold release paths in std never write such a word (it may be read-only), and the cycle
collector never decrements, frees or enters such a block. A static block with a count
(a static string box) uses that count.

**Cycle collector** (#3119; [cycles.md](../design/cycles.md) "Tracked sets"; std
`std/lang/hooks/cycles*.velt`). An object of a tracked cycle-capable class (velt_vir
`boxing/cycles.rs` `tracked_class`; or an object type's box) has the header of any counted object, one count word, and no
marks in it: bits 0 to 33 are its count, bits 34 to 61 the number of its slot in its owner's
tracked set, 0 in none. So a uniqueness test of such an object leaves the upper bits out, and a
retain adds 1 as elsewhere. Allocation writes the count 1 and zeroes the payload (a collection may
reach the object through a field before its constructor has written the others). At its release a
count of 1 is the last reference; any other is decremented, and an object with no slot then joins the running owner's set through `cycleAdopt(obj, desc)` (cold; it notes
that a collection is due and never collects). A due collection starts in `cycleSafepoint()`,
called before the allocation of each `new` of a tracked class in the program's own code (never
std's), and before a call copies what its closure captured (cycles.md); before an object literal of a tracked type
it starts in `cycleSafepoint()` or, where collections may run code of the program, in `cycleSafepointKeeping()`, which
frees nothing that does. Code of the program that a drop runs (a dispose hook, the close of an embedded generator)
is called between `cycleHold()` and `cycleUnhold(before)`, which is given the first's result, also when a panic leaves it: no collection
starts in between. The callback of a `with`, `write` or exclusive `read` whose lock may hold a tracked object
runs between `cycleLocked(at, open)` and `cycleUnlocked(before)` (`cycleUnlockedUnwinding(before)` where a panic
leaves it), and so does that of a shared `read` whose code makes tracked objects around what the lock holds:
`at` is the address of the lock's `suspects` word, `open` 1 where the callback can reach a tracked object that
is not behind the lock, and the result of the first goes to the second. In between, `cycleAdopt` adds to the
set that word leads to or to one of the callback's own (cycles_callback.velt), and no collection of a task's
set starts. Before the value of a lock with a set drops, `cycleLockGone(at)` gives its set up. A tracked
object's free empties its slot inline: the slot's first word (its object) is set
to 0. A transfer that moves it in place to another task calls `cycleUntrack(obj)` for that, which clears its slot
number too. A
slot is two words, object and descriptor, whose upper 16 bits are a count used by collections (0 in
an emptied one's first word). Slot `n` is at
`T[n >> 15] + 16 * (n & 0x7fff)`, `T` a table of segments std makes: the program has a writable
word for `T`'s address, which std sets before it hands out a number, and again when it replaces
a full `T` by a larger copy (the old one stays allocated).
While a collection in steps is under way (cycles.md "A collection in steps"), that count is a note of
the search, and slots move only in its first pass; compiled code reads neither.
The collector finds a child's descriptor by its trace glue in the program's table
(`cycleTableSet(at, n, slots)`: `n` pairs `(trace, descriptor)`, which the first collection copies
and sorts by trace; `slots`: the program's word for `T`); the word 1 for a descriptor is a counted
block of no class (a shared array, an object of an object type), which has no slot and which a
collection looks through. A descriptor is six
words: trace glue, dispose glue (0: the class has no `[Symbol.dispose]()`), field drop glue, free
glue (the last three take the object as one 64-bit word), and 1 where an object may hold
references its trace glue does not report (a function's captures, an `any`), else 0, and the glue that clears the weak references to the
object (`weakGone`; 0: the class is no target of any). An object of a class that `WeakRef`s and `weak`
references alone refer to may have `RC_WEAK` set above its slot's number: its last release calls
`weakGone` before the drop, and a uniqueness test takes in that bit. Not tracked,
so a cycle through only such blocks stays allocated: cycles.md "What stays allocated".

**The vtable word.** An object whose class has a vtable (its first field, which `Callee::Virtual`
calls and the drop glue of a class with subclasses read; hir_encodings.md) gets that word from its
construction: lowering's `new` stores the class's vtable right after the allocation, the count and
the zero fill, before anything reads the object. No method, function value, glue (drop, clone,
transfer, equality) or runtime function stores into the word afterwards, with two exceptions. The
first is a copy: the clone glue (`obj_clone_body`, `_Gobjclone_*`, for `clone()` and a transfer's
deep copy) copies a whole object onto a new object of the same class, so the word is that class's
vtable again (and `devirt` keeps the loads of a local whose object is stored whole). The second is a
dispose: an object disposed of by `x[Symbol.dispose]()`, or by its last reference's drop, that
something still holds afterwards gets its class's second table (velt_vir `glue/dispose_keeps.rs`),
the class's in every slot but the drop's, which is `_Gobjdropdisposed_<class>`. `velt_opt`'s
`heap_sroa::devirt` depends on this: where every allocation a local can hold stores the same vtable
first, it reads that vtable as a constant, so the drop through it becomes a direct call (#1718); for
a class with a second table the drop's only where the function gives the object to no call but its
drop (`heap_sroa/second_table.rs`). A change that writes the word in another place must change
`devirt` with it.
`velt_vir`'s test `tests/vtable_word.rs` checks a lowered program for other writes into the word:
stores, whole stores, fills and copies, as its header lists.

**Debug check of captured variables' cells**. A captured variable that a closure assigns
lives in a counted *cell* (`LocalDef::boxed`), which must never be used by two tasks: the
transfer glue gives a value crossing to another task cells of its own, and sema rejects the
shapes that would share one. Debug programs built by a debug compiler (as every debug
golden run is; `LowerOptions::cell_checks`) also report each cell to the executor in Velt's
check (std/lang/hooks/sched_cells.velt), which records its owning **task** (its task id) in a side
table keyed by the cell's address. The
owner is a task, not an OS thread: a task (with its local promises) may resume on another worker,
which is not a race. The first use by a task other than the owner prints ``velt debug-cells:
captured variable `<name>` was used by two tasks: …`` (both tasks and their threads, and the fix:
`shared(...)`) to stderr and aborts. A cell made outside any task is claimed by the
first task that uses it; uses outside any task are not checked. A cell reached through module
state (a closure stored in a module-level variable) is the exception: a use by another task while
that task holds the module lock (below) makes the cell *guarded*, and from then on every use must
hold the module lock; one that does not prints ``velt debug-cells: captured variable `<name>` is
shared through module state, and task … used it without the module lock`` and aborts. A use in the
callback of a `Mutex` or an `RwLock` (but a `read` that runs beside others) makes the cell that task's:
what lies behind a lock belongs to whoever has it.
Lowering calls the check's hooks directly (`schedCellNew`, `schedCellUse`, `schedCellGive`,
`schedCellCopy`, `schedCellFree`, `schedCellHanding`, `schedCellLocked`; velt_vir `lower/cells.rs`): a new cell, each
count change and each entry to a closure that assigns the captured variable, the transfer glue's
hand-over of the only reference and its fresh copy of a shared cell, the last reference's free, and
the start and end of a call whose promise goes to another task (`spawn(run())`), whose copies no
use in between claims, and of a lock's callback. A program that
runs nothing on the executor (it doesn't load it) has no task to tell apart and reports nothing,
nor does a WebAssembly program (one thread); release builds report nothing either, and the cell
layout is the same. The runtimes have no cell entries.

## Weak references
std's weak core (`std/lang/hooks/weak*.velt`) does this work. Lowering (`velt_vir`
`lower/weak.rs`, `lower/weak_object.rs`) reaches it through the `weak_*` hooks
(`crates/velt_common/src/std_hooks/weak_hooks.rs`), and std's `WeakMap`, `WeakSet` and `WeakRef`
(std/prelude/weak.velt, weak_set.velt, weak_ref.velt) reach their drop hooks through intrinsics.
The hooks are `prebuilt`: where the build links the core's object, each is a call of its entry
point `velt_hook_<hook>` (numbers and `bool`s by value), and the program defines the storage of
the object's thread-local values (`velt_tls_data_<id>`). Design:
[weak-refs.md](../design/weak-refs.md).

- **Count word.** Bit 63 (`RC_WEAK`) of a counted object's count is set while the object is weakly
  held. Bit 62 (`RC_GATED`) is set besides once its record has a release gate (a weak map key, or
  an object on an entry's path back to its key): a release of an object without one needs the
  core only when it frees the object. The count proper is bits 0..58 (std's `RC_COUNT`); bit 60
  is a frozen object's `RC_FROZEN`. The core keeps every bit but its own two (a tracked object's
  slot number is among them, "Cycle collector" above). Retain is unchanged
  (`count += 1`).
- **Release** of a *weak-capable* type (decided program-wide: weak keys, `WeakRef` targets, `weak`
  targets and every type reachable from a weak map's key and value types): `c = count; if (int64_t)c
  > 1 { count = c - 1 } else if c == 1 { drop; free } else if (int64_t)(c << 1) > 2 { count = c -
  1 } else if weakRelease(obj) { drop; free }` (`RC_WEAK` is the sign bit, so the shared path keeps
  one compare; the third test, with `RC_GATED` shifted into the sign bit, is a weakly held object
  without it whose count stays above 0, emitted for the classes `weak` fields refer to; other
  types leave it out and `weakRelease` makes that decrement). Other types release with the plain sequence.
- **Trace glue** per counted type that can be a weak key or value, or be reached from one:
  `void trace(uint8_t* obj, VisitFn visit, void* ctx)` calls `visit(ctx, child, child_trace)` once
  for each counted reference `obj` owns (`child_trace` may be null: opaque), each argument a
  `uint64_t` (a pointer widened: on wasm32 an indirect call must match the callee's signature). Map values are
  retained with `void retain(uint64_t value)` and released with `void release(uint64_t value)`.
  These are C functions the core calls through their addresses (`addressCall3`,
  `addressCallWord`); `visit` is a std function (`fnAddress`).
  A trace glue may leave references out (the target then looks referenced from outside and stays
  alive: a leak at worst) but must never report a word that is not a counted reference `obj` owns,
  or report one twice: the trial would count it as internal and could free a live object. So the
  glue of a type whose objects can have more fields than it knows (a class in a hierarchy with a
  vtable, an interface value, a function value's environment) is null, or dispatches on the object's
  dynamic type. Velt's walks an uncounted object's fields as its owner's (the owner holds the only
  reference). A class with a vtable's glue calls the glue in its object's class table (slot −8,
  which no class table uses otherwise: the walk of exactly that class's fields, or null when it
  refers to nothing). An interface value's glue compares its table with the tables built for classes
  implementing the interface and visits the data pointer with the matching class's glue; a boxed
  value's table matches none and is left out. A function value's glue dispatches on its
  environment's drop entry (header word 0, one function per closure instance): it visits the
  environment with the trace glue of the closure whose drop entry it is, among those made at the
  value's function type, and leaves out an environment that matches none (one the runtime made, or
  one whose drop entry a function property replaced, std/lang/hooks/fn_props_env.velt). In a program
  with the cycle collector the collector's table names those closures, and the glue calls
  `cycleEnvTrace` (std/lang/hooks/cycles.velt) for the one to visit with, in place of the
  comparisons. An environment's trace visits what its captures own and its captured variables' cells (counted `[count][value]` blocks, traced
  like a map value's box). In a program with such glue, environments and cells may be weakly held,
  and their releases take the three-way sequence below.
- **Map values.** A value word of a map with value release glue is 0 (`null`, `undefined`) or a
  counted object pointer. The compiler stores a value whose type is a counted object (or
  `T | null` of one) as its pointer, a value without drop glue that fits in 8 bytes (numbers,
  `bool`) as its bits with no value glue, and any other value (strings, unions, tuples, function
  values) in a counted box of its own, `[count][value]`, whose glue retains and releases the box
  (the box is weak-capable) and traces the value in it. The core never retains, releases or
  traces a 0 value.
- **Threads.** Handles of maps and `WeakRef`s are nonzero `uint32_t`s (generated code keeps 0
  for "not created yet"), valid on every thread until dropped: the core's table is one per
  process, behind a lock taken only in these hooks, so a task that resumes on another worker, or
  a value reached through a `shared` `Mutex`, keeps its entries. The compiler keeps `WeakMap`,
  `WeakSet` and `WeakRef` values out of transfers (sema rejects them, or the transfer glue
  panics): a handle is used by one task at a time. Weak-capable types are never atomic. An object
  with `RC_WEAK` set and no record is an ICE (`weakRelease` panics before it changes the count;
  without `RC_GATED`, at its last release, the first that calls it).
  Trace glue runs with the table locked and must only call `visit`.
- **Compiler rules** for weak-capable types: a uniqueness test compares the whole count word with
  1 (a weakly held object is never unique), and every site that decrements a count directly
  (`c - 1`) uses the release sequence above instead (`velt_vir` asks `Cx::weak_capable` at each:
  `lower/rc.rs`, `lower/drops.rs`, `lower/boxes.rs`, the drop and transfer glue).

| Hook | Signature | Semantics |
|---|---|---|
| `weakMapNew` | `(key_trace, value_retain, value_release, value_trace: usize) -> u32` | a new map; 0 `value_retain` and `value_release` (both or neither) mean values are plain words (`WeakMap<K, number>`, `WeakSet`), a 0 `value_trace` that values never refer to keys (a `value_trace` needs value glue) |
| `weakMapSet` | `(m: u32, key: usize, value: u64)` | takes over the value's reference; the key is not counted; releases a replaced value |
| `weakMapSetTraced` | `(m: u32, key: usize, value: u64, key_trace: usize)` | `weakMapSet` with the key's own trace glue instead of the map's (keys of a map whose key type is `object` differ in type; the map is made with a 0 `key_trace`) |
| `weakMapGet` | `(m: u32, key: usize) -> u64` | the value, counted (retained with `value_retain`; the caller releases it), or 0 |
| `weakMapHas` | `(m: u32, key: usize) -> bool` | |
| `weakMapDelete` | `(m: u32, key: usize) -> bool` | whether there was an entry; its value is released |
| `weakMapDrop` | `(m: u32)` | releases every value |
| `weakRefNew` | `(obj: usize) -> u32` | does not count `obj`; bit 0 of `obj` may be set (a typed proxy, the object being `obj` with it clear), and `weakRefDeref` returns the word as given |
| `weakRefNewWith` | `(obj: usize, word: u64) -> u32` | `weakRefNew`, keeping `word` with the slot (the descriptor of an `object` target) |
| `weakRefWord` | `(r: u32) -> u64` | the word given to `weakRefNewWith` (0 for `weakRefNew`), also after the target was freed |
| `weakRefDeref` | `(r: u32) -> usize` | the target with count + 1, or 0 once freed |
| `weakRefDrop` | `(r: u32)` | |
| `weakSlot` | `(obj: usize) -> usize` | the slot of a `weak T` reference to `obj`, a block `[count: usize][target: usize]` shared by every weak reference to it, with its count raised by one (the caller's); does not count `obj`; the slot's target reads 0 once `obj` was freed; 0 (`null`) gives 0, without the lock |
| `weakSlotDrop` | `(slot: usize)` | gives up a reference to `slot`; 0 is none; takes no lock |
| `weakGone` | `(obj: usize)` | an object of a class the cycle collector tracks is about to be freed: it leaves every `WeakRef` and `weak` slot, and loses `RC_WEAK` |
| `weakRelease` | `(obj: usize) -> bool` | cold release of an object with `RC_WEAK` set, given the caller's reference: true = it was the last one (the object has left every map and `WeakRef`; the caller drops and frees it), false = the count was decremented (and an ephemeron cycle the object belonged to may have been freed; the release sequence makes a decrement of an object without `RC_GATED` itself); panics (ICE) when the object has no record |

## Symbols

A `symbol` (HIR `TyKind::Symbol`, VIR `Ptr`) is the address of a record, never null, compared by
identity (equality, hashing):

```text
struct SymbolRec { desc: VeltStr /* empty without a description */, key: u64 }   // 32 bytes
```

`key` (without bit 63) is 0 for a record `Symbol(desc)` made at run time, 1 for a record of the registry
(`Symbol.for`, the compiler's or std's), and 2 and up for another read-only record the compiler emits
(`Intrinsic::SymbolStatic`; its id + 2, so no two records have the same bytes); bit 63 is set when
the symbol has a description (`Symbol("")` has one, `Symbol()` has none). The compiler emits the
registry's records of module constants `const R = Symbol.for("r")` too (`key` 1, one per key, the
description being the key, in the static string form), and lists them in a read-only table
(`Intrinsic::SymbolRegistry`): their addresses, one per 8-byte slot, then a null slot. Records are
never freed. On wasm32 each table address takes the
first half of its 8-byte slot.

Symbols are std code (`std/lang/symbol/`); the runtime has none. `Symbol(desc)` at run time
makes a record in `record.velt`, carved from a 4 KiB chunk of `#sym-mem`'s memory (one
chunk at a time per thread): the C library's `calloc`, outside the leak counts, or in the browser
the compiled code's allocator, which does not zero it, so `record.velt` writes all four words
itself. The description moves into the record's first three words, which keep that reference
for good. The registry
(`registry.velt`) is a process-wide map from key to symbol behind a lock, which starts with the
table's records and makes a record for a key seen first at run time (its description words those
of the key the map keeps). std reads and writes records with `Intrinsic::SymbolAddress` (a
symbol's record address), `Intrinsic::SymbolAt` (the symbol at an address) and
`Intrinsic::StrAt` (another reference to the string at an address: a description), all unsafe
and std-only, at the offsets above (`RECORD_KEY_AT` = 24, `KEY_REGISTERED`, `DESCRIBED`), which a
std test pins against the compiler's records. Generated code writes a symbol as text
(`console.log`, `String(s)`) as `Symbol(`, the record's description, `)`, appending the string
at the record's address (velt_vir `push_symbol`).

## CPU check

std's start-up hook `cpuStart` (std/lang/hooks/cpu.velt, velt_common `std_hooks` `cpu_start`),
which `velt_main` calls right after `processStart` and before any other Velt code, does the
start-up check of the CPU's features (#3222 step 3; no runtime code is involved), in every build for x86-64 and arm64, Cranelift's too (`#cpu-start`; on wasm it does
nothing). The check (std/lang/cpu/start.velt) calls the hooks of std/lang/hooks/cpu_found.velt for
its work: `cpu_found` (the feature word, `#cpu-detect` picking the architecture's detection, without
what `VELT_CPU_DISABLE` names), `cpu_word_of` (without what `VELT_SIMD_DISABLE` names too) and
`cpu_refuse` (the error and the exit). They are prebuilt hooks, so a build that finds the module's
object (the toolchain's `lib/hooks`, or the cache's) links it instead of compiling the module; only
the comparison with `velt_simd_cpu_required()`, which differs between programs, stays in the
program. The check reaches no code of another module, whose object a build may link compiled for
`--cpu`: `cpu_refuse` puts the error's bytes in a buffer of the C library's `malloc`, writes them
to the OS itself (`#cpu-err`: `write`, or `WriteFile` on Windows) and ends the process with
`#exit`'s call, never through std's writer or string core.
The hook and everything it reaches run before
anything knows what the CPU has, so they are compiled for the architecture's baseline CPU
whatever `--cpu` says (`vir::Function::baseline`, `velt_vir::start_up`): LLVM gives them, and the
helpers of their module, clang's `x86-64` (on arm64 the target's default CPU) as `target-cpu`
with its features only; Cranelift compiles them with a second ISA for that CPU; the std cache
serves none of them. The prebuilt object of cpu_found.velt is compiled the same way: its entries
are start-up code in its world too. It computes the CPU's **feature word** (std/lang/cpu, velt_common
`cpu_features`): bit 0
SSE3, 1 SSSE3, 2 SSE4.1, 3 SSE4.2, 4 POPCNT, 5 CMPXCHG16B, 6 AVX, 7 AVX2, 8 BMI1, 9 BMI2, 10 FMA,
11 LZCNT, 12 MOVBE, 13 F16C, 14 AVX512F, 15 AVX512BW, 16 AVX512CD, 17 AVX512DQ, 18 AVX512VL,
19 AVX512VBMI, 20 AVX512BITALG, 21 SHA, 22 PCLMULQDQ, 23 AES, 24 ADX (`velt_codegen_cl::X86_FEATURES`; a
feature whose registers the OS must save counts only where XCR0 says it does), from CPUID and
XGETBV on x86-64 (`velt_simd_cpuid` and `velt_simd_xgetbv`, "SIMD": inline assembly under
LLVM; under Cranelift, which has no instruction for either, a function of fixed SSE2 code each
that the module defines, velt_codegen_cl `cpuid.rs`); on arm64 bit 32 DOTPROD, 33 SHA2, 34 PMULL, 35 CRC32, 36 SHA3 (with SHA512), 37
FP16, 38 I8MM, 39 BF16, 40 AES, from `getauxval(AT_HWCAP, AT_HWCAP2)` on Linux, `hw.optional`
sysctls on macOS and `IsProcessorFeaturePresent` on Windows (`PF_ARM_SHA3_INSTRUCTIONS_AVAILABLE`
to `PF_ARM_V86_BF16_INSTRUCTIONS_AVAILABLE` for SHA3 to BF16, which an older Windows reports as
absent).
`VELT_CPU_DISABLE` (comma-separated names of this architecture's list, any case) clears bits, to
test the check.

It then compares the word with `velt_simd_cpu_required() -> u64`, the bits the program was built
for (`--cpu`, https://veltlang.com/docs/tooling/platforms/ "CPU"; x86-64-v2 is bits 0–5, v3
0–13, v4 0–18; on arm64 the mask over `velt_codegen_cl::ARM_FEATURES` shifted to bit 32, bit 0
DOTPROD). The driver fills that call in with a constant right before code generation (`veltc`
`driver/cpu_check.rs`, `--emit llvm` included; a function that reads it is never served from the
std cache). A feature is in the mask when generated code uses it (FEAT_FHM, FEAT_BF16 and
AVX512-BF16 are not: "SIMD"). When the CPU lacks a feature of the mask, it prints to stderr
``error: this program was built for <what>; this CPU lacks <missing>; rebuild it with
`--cpu <lower>` `` and exits with code 1 (`processExit`). `<what>` is `<level> (<features>)`
when the mask is exactly an x86-64 level, else `an x86-64 CPU with <features>` (`an arm64 CPU
with DOTPROD`); `<lower>` is the highest level the CPU has, or `baseline` (always on arm64).
Finally `VELT_SIMD_DISABLE` (`sha`, `clmul`, `aes`) clears those instructions' bits on both
architectures, and the word is stored once with `velt_simd_cpu_word_set(word)`, which every
run-time check reads as invariant (`velt_simd_cpu_word`, "SIMD"). The LLVM backend keeps it in
`velt_cpu_word`, a `linkonce_odr hidden` `i64` that every object reading or setting it defines,
so a program has one; no runtime code is involved (a std static would be an `Atomic`, which
brings velt/sync's reclaimer into every program). The hook's reads of the operating system and of the two variables
are not input: a program that reaches nothing else still reaches nothing (`veltc`
`driver/outside.rs`, for `velt test`'s results and source generators).

Under Cranelift (and on wasm) `velt_simd_on_x86()` and `velt_simd_on_arm()` are `false`,
`velt_simd_cpu_word()` is 0 and `velt_simd_cpu_word_set` does nothing, so every run-time check is
false: no gated code runs there, though the requirement is checked. Code whose features hold a feature's mask (SHA with SSE4.1 and down
for `sha-x86`) takes its check (`velt_simd_has_<feature>`, "SIMD") as true; the LLVM backend folds
it. The field operations' helpers read the word for their fast form the same way ("Field
arithmetic").

## Field arithmetic

The prime-field operations of std's elliptic curves (std/crypto/field_p256.velt, x25519.velt) are
externs `velt_field_*` that, like the SIMD externs, **no runtime defines**: `velt_vir::field`
gives each symbol's operation and VIR signature (`FieldOp`), the verifier rejects a
`velt_field_*` extern that is not one, and both backends emit every call inline (Cranelift
declares no symbol; LLVM defines internal helpers). `FieldOp::eval`, `double_p256` and
`x25519_ladder` are the reference every form matches.

| extern | signature | does |
|---|---|---|
| `velt_field_p256_mul` | `(r: u64[], d, a, b: u64)` | register `d` = `a * b / 2^256` mod p (P-256, Montgomery) |
| `velt_field_p256_sqr` | `(r: u64[], d, a: u64)` | register `d` = `a * a / 2^256` mod p |
| `velt_field_p256_add` | `(r: u64[], d, a, b: u64)` | register `d` = `a + b` mod p |
| `velt_field_p256_sub` | `(r: u64[], d, a, b: u64)` | register `d` = `a - b` mod p |
| `velt_field_p256_double` | `(r: u64[], d, p: u64): bool` | the Jacobian point at registers `d`..`d + 2` (X, Y, Z) = twice the one at `p`..`p + 2` |
| `velt_field_x25519_ladder` | `(r: u64[], d, u, k: u64): bool` | registers `d`, `d + 1` = X2, Z2 after RFC 7748's ladder for the u-coordinate at `u` and the clamped scalar at `k` |

- **Registers.** `r` is the field's register array (`FeP256.r`). Register `n` is four `u64` limbs,
  little-endian, at elements `4n` to `4n + 3` of its data. No index is checked: std checks its
  registers against the array's length once, where it makes them.
- **Inputs and results.** P-256 operands are fully reduced (below p) and the results are too. The
  ladder's u is any value below 2^256; its X2 and Z2 are fully reduced mod 2^255 - 19.
- **Aliasing.** An operation reads its operand registers whole before it writes its result, so
  the result register may be an operand's (`mul(d, d, d)`, a doubling in place).
- **Memory.** It touches nothing but those registers (and a stack scratch area of its own), keeps
  no pointer and never unwinds. Nothing in it branches on or indexes by a secret: the limbs' values
  choose no path or address.
- **The `bool`.** `p256_double` and `x25519_ladder` return true when they did the operation, and
  false where the target has no fused form; std then runs the same formula with the other
  operations (its own ladder for X25519). No register is written when false.

Which form runs:

- **LLVM on x86-64.** `mul` and `sqr` are hand-scheduled assembly in two forms: with BMI2 and ADX,
  `mulx` and the two carry chains of `adcx`/`adox`; without them, `mul`. `double` and the ladder
  have only the first form and return false without it. The choice reads the CPU feature word
  ("CPU check": `adx-x86`'s mask, ADX's bit 24 with BMI2's bit 9), so `VELT_CPU_DISABLE=ADX` or
  `BMI2` selects the other form; where `--cpu` guarantees both, the check is folded away. `add`
  and `sub` are one form (`add`/`adc`, `sub`/`sbb`) on every x86-64 CPU. The ladder's final
  reduction subtracts p by a mask behind an empty inline-asm value barrier.
- **LLVM elsewhere (arm64, wasm32).** Portable IR with 128-bit multiplies (the same interleaved
  Montgomery multiplication); `double` and the ladder return false. Whether to keep the reduced
  result is a secret (a carry), so the optimizer never sees that choice as a `select` it could
  make a branch: on arm64 the whole final reduction is one inline-asm block, p subtracted (or
  added) with its borrow and a `csel` per limb on the flags it leaves (veltc's `p256_masks` test
  reads the optimized arm64 IR). On
  wasm32, which has no inline assembly, it is a `select`, and the engine decides how that
  compiles.
- **Cranelift.** The same algorithm in Cranelift IR; `double` and the ladder return false.

## Math operations

The scalar math operations `velt_math_*` (`sqrt floor ceil round trunc fabs f64_bits bits_f64
umulh to_int32 mul_int32 add_int32 clz32 clz64 ctz64 popcount64`) have **no runtime function**
(#2196):
`velt_vir::math::MathOp` gives each symbol's operation and VIR signature, the verifier rejects one
of these externs with another signature, and every backend emits all of them inline (an
instruction, or a short sequence: JS's `Math.round`, and ToInt32 whose cold path for |x| ≥ 2^63,
NaN and ±Infinity reads the low 32 bits off the double's bits). `MathOp::eval` is the reference
for what each computes. `**` is no math
operation: lowering calls std's hooks, `powI64` on integers (std/lang/hooks/pow_int.velt) and
`powF64` on floats (std/lang/hooks/pow.velt, which calls `pow` of std/lang/math/pow.velt).
`velt_vir::math::effects` is the one list of what a runtime function may do to memory (none for
every math operation; read-only, read-caching or cold for some string and array functions),
which LLVM's declarations and `velt_opt` both read. `velt_opt` folds a call whose arguments are
constants (`MathOp::eval`, which a test of velt_codegen_cl checks against Cranelift's code), except
a double operation with a NaN argument or result, whose bits the hardware chooses. Lowering
emits a math operation as `Rvalue::Intrinsic(Intrinsic::Math(op), …)` (vir.rs invariant 12), a
statement that means the same as the call, and never as a direct call (the verifier rejects
one); the extern stays declared but no backend calls it or links its symbol.

The newer math operations have no runtime function either: like
the SIMD externs, std declares them and every backend emits them inline, so no runtime defines
them and nothing may call them. They are `f32_bits bits_f32` (`x.toBits()` / `f32.fromBits(b)` on `f32`),
`f16_bits bits_f16 bf16_bits bits_bf16` (`(u16) -> u16`, the identity: an `f16` or `bf16` value
is its bits) and the f16/bf16 conversions, each 16-bit value its bit pattern in a `u16`:
`f16_to_f32(h: u16): f32`, `f32_to_f16(x: f32): u16`, `f64_to_f16(x: f64): u16`,
`bf16_to_f32(b: u16): f32`, `f32_to_bf16(x: f32): u16`, `f64_to_bf16(x: f64): u16`,
`i64_to_bf16(x: i64): u16` and `u64_to_bf16(x: u64): u16`. Widening is exact; narrowing rounds
to nearest even once, from the exact source (an f64 or an integer is not rounded through f32 or
f64 first), keeps subnormals, overflows to infinity, and keeps a NaN as a quiet NaN with its sign
and the payload's top bits; widening a NaN sets the quiet bit (Arm's `fcvt`/`bfcvt` and x86's
F16C give the same bits; `velt_common::half`, re-exported as `velt_vir::math::half`, is the
reference). LLVM emits `fcvt` on arm64
and F16C under a `--cpu` with it, and the reference's branchless integer sequences elsewhere
(never compiler-rt's `__extendhfsf2` & co.); Cranelift always emits the sequences. F16C's
`vcvtps2ph` rounds by its immediate (nearest even); on AVX512-FP16 CPUs LLVM picks `vcvtss2sh`,
which rounds by MXCSR: the same bits, since Velt never changes MXCSR from round-to-nearest (code
that does, through a native package, changes these conversions too).
`sqrt_f32(x: f32): f32` is not a conversion: the correctly rounded f32 square root (LLVM's
`llvm.sqrt.f32`, Cranelift's `sqrt`), which lowering emits for `Math.sqrt(x) as f16` (or
`as bf16`) of a value of that format, before the one narrowing (`velt_vir` `lower/half.rs`), and
for `Math.sqrt` of an `f32`.
`floor_f32 ceil_f32 trunc_f32 round_f32 fabs_f32 sign_f32` (`(f32) -> f32`) and `min_f32 max_f32`
(`(f32, f32) -> f32`) are the `Math` functions of `f32`s (#3375), as is `sqrt_f32`: each gives the
bits of the f64 operation rounded once, computed in f32 (bench/math_f32/exhaustive.velt compares
them on every `f32`). `min_f32` and `max_f32` are NaN if either value is, and order `-0` below `0`:
one instruction on arm64 and WebAssembly, comparisons on x86-64.
`fma_f64(a: f64, b: f64, c: f64): f64` is `a * b + c` rounded once (IEEE 754's
fusedMultiplyAdd): LLVM's `llvm.fma.f64` and Cranelift's `fma`, one instruction where the target
has FMA (arm64, x86-64 with `--cpu x86-64-v3`, a function gated on `fma-x86`) and C's `fma`
elsewhere. std declares it in std/lang/math/fma.velt, and std's `pow` (std/lang/math/pow.velt)
is built on it.

## SIMD

A SIMD value (HIR `TyKind::Simd`, the twelve vector and four mask types) is a VIR `V128`: 16 bytes,
8-byte aligned in memory (loads and stores are unaligned), passed and returned by value between
Velt functions. Lanes are in memory order: lane 0 is the lowest-addressed bytes, as in an array.
A mask lane is all ones or all zeros.

The operations are externs `velt_simd_<type>_<op>` (`velt_simd_u8x16_add`,
`velt_simd_mask8x16_any`) declared by `std/simd/*.velt` (`velt/simd`). **No runtime defines
them**: `velt_vir::simd` gives each symbol's operation and VIR signature (`SimdCall`), the
verifier rejects a `velt_simd_*` extern that is not one, and both backends emit every call
inline. They never cross the C ABI, so no target's vector calling convention is involved. The field
operations (`velt_field_*`, "Field arithmetic") are externs of the same kind.
velt/arch's instructions are externs too, `velt_arch_<class>_<method>`
(`velt_arch_sse42_crc32_u64`), declared by `std/arch/x86` and `std/arch/arm` (#3222 step 4) and
defined by no runtime: `velt_vir::arch` gives each one's row (`SimdCall::Arch`), with its
feature, its VIR signature (scalars, or `V128` for a 128-bit lane type) and how LLVM computes it.
Only a function gated on the row's feature calls one (`vir::Function::target`; the verifier
checks it). LLVM emits it inline; Cranelift, which never runs gated code, gives a zero. A row on
velt/arch/x86's `Vector256<T>` or `Vector512<T>` (std structs of two or four `V128`s) takes each
by address, as `f32x8`'s operations do: a `Ptr` per operand, and a result through one more `Ptr`,
the last parameter.
A 256-bit vector (`f32x8`) is not a VIR type: it is a value of two `V128` halves,
the low lanes first (32 bytes, 8-byte aligned as a `V128` is; the helpers' loads and stores are
unaligned), and `velt_simd_f32x8_<op>` (`SimdCall::Wide`, `velt_vir::simd::wide`)
takes it by address: each vector operand of the 128-bit operation is a `Ptr` to such a value, and a
vector result is written through one more `Ptr`, the last parameter (`add(a, b, out)`,
`splat(x, out)`, `load(array, at, out)`, `store(v, array, at)`). The operation reads the 32 bytes at
each operand pointer, writes the 32 bytes at the result pointer, and does nothing else: it keeps no
pointer, never unwinds and touches no other memory (but for `load` and `store`, their array).
Lowering gives each result a slot of its own; backends read every operand before they write, so a
result pointer equal to an operand's is harmless. Each lane is the 128-bit operation's lane of the
matching half on every target. LLVM computes one vector of twice the lanes (a `ymm` instruction
with AVX; two halves where legalization splits it), Cranelift the two halves in turn, both inline.
To the optimizer a wide operation is a call that writes memory (`math::effects` is `Any`). A local
of this shape is never split into field locals (`velt_opt::sroa`) and is written whole (`dce`'s
zero initialization, the LLVM backend's aggregate assignment), so that LLVM keeps it one value.
The operations are `splat`, `load`, `store`, `add`, `sub`, `mul`, `div`, `min`, `max`, `neg`,
`abs`, `sqrt`, `mul_add` and `mul_add_fast`; the rest of the type is std code on the halves.

`fits_both(a, b, at)` is `fits(a, at) && fits(b, at)` as one test against the smaller
length; no std file declares it: `velt_opt` writes it where the two tests have one lane type and
one index (`fits_pair`). It reads both headers whatever the first length is, so neither array may
be null: where the second can be (an array field read during construction), `fits_pair` tests it
in front of the call, and a null gives false, since the two tests never read it where the first
fails.
`velt_opt` may also decide `fits` and `fits_both` without calling them (`range_versions`): in a
copy of a loop that writes no header, behind one test in front of it that reads each length as
the helpers do (the header's second word, after a null test) and proves every index of the loop
plus the lane count at most that length, with no sum wrapping.
`load` and `store` take the array (a pointer to its header) and an element index, and do not
check it: the prelude's methods do. `load_partial` and `store_partial` take a count of elements
too, below the lane count, and touch only those elements. `load_optimistic` is `load`
from an array of `Atomic` words other threads may be storing to (`T.loadOptimistic`): LLVM
emits a plain vector load, without an alias tag, and `freeze`s it, so a lane read while a store
raced it is some value rather than `undef` and nothing computed from it is undefined; Cranelift
emits a plain load. Correctness does not depend on how the hardware splits the load: a lane no
thread wrote during the load is the word, whatever the width of the accesses, and a lane a store
raced is rejected by the latch check whatever its bytes are (arm64 happens to read a 128-bit load
as two single-copy-atomic 64-bit reads; x86-64 documents no such guarantee for a 16-byte SSE
load; Velt's wasm targets have no threads).

What the latch check relies on: a racing plain load reads from no store, so in LLVM's model
nothing makes the version re-read see the writer's lock. It works, as Linux's seqlock and
crossbeam's `AtomicCell` do, because the load stays where the source puts it, between the
latch's acquire load and its acquire fence, and the hardware keeps that order (x86-64 TSO; on
arm64 the fence is `dmb ishld`, before the re-read). So no backend or VIR pass may hoist a
`load_optimistic` out of a loop, merge two of them, or move one across an atomic operation or a
fence. LLVM and Cranelift treat acquire loads and fences as clobbers of all memory, and velt_opt
moves no call.

`velt_simd_prefetch(void* addr)` (`-> void`) starts loading the cache line at `addr`
for a read soon, as a hint: LLVM emits `llvm.prefetch` (read, every cache level, data), which
never faults; Cranelift emits nothing. Std reaches it through `arrayPrefetch(xs, i)`
(HIR `Intrinsic::ArrayPrefetch`, the address of element `i`, not bounds-checked).

A shuffle is `velt_simd_<type>_shuffle_<i0>_<i1>…`, one lane index per lane spelled in the symbol
(`velt_simd_u32x4_shuffle_1_0_7_6`; indices below twice the lane count, a lane of the first
argument then of the second), so the mask is a constant wherever the call is: `(a, b) -> v`. No
std file declares one: sema checks the literals of `T.shuffle(a, b, …)` and lowering declares the
extern (HIR `Intrinsic::SimdShuffle`). `velt_simd_<type>_reverse_bytes` (16-, 32- and 64-bit
integer lanes) reverses the bytes within each lane.

`velt_simd_f32x4_mul_add` and `velt_simd_f64x2_mul_add` compute `a * b + c` with one
rounding on every target: the FMA instruction where the CPU has it, and otherwise libm's `fmaf` /
`fma` per lane (which the link provides: `-lm`, the C runtime, wasi-libc on wasm).
`_mul_add_fast` may fuse or not, whichever is faster (LLVM's `llvm.fmuladd`; a multiply and an add
in Cranelift).

`velt_simd_<type>_sum` (integer lanes, `(v) -> lane`) adds the lanes in the lane type,
wrapping; `velt_simd_<type>_sum_wide` (8-, 16- and 32-bit integer lanes) adds them
extended to `velt_vir::simd::sum_wide_lane`: 32 bits for 8- and 16-bit lanes, 64 for 32-bit ones,
with the lanes' signedness, so it never overflows. LLVM emits `llvm.vector.reduce.add` (of the
extended vector); Cranelift adds the lanes one by one.

`f16x8` and `bf16x8` are 16-bit lanes (`u16` in VIR, as `f16` and `bf16` are): `splat`,
`load`, `store`, `load_partial`, `store_partial`, `fits`, `lane`, `with_lane`, shuffles and
`as_<type>` (and `velt_simd_u16x8_as_f16x8`, `_as_bf16x8`) move their bits. `_widen_low` and
`_widen_high` give `f32x4`, exactly, a NaN quieted. `velt_simd_f32x4_narrow_f16x8` and
`_narrow_bf16x8` `(a, b)` give the lanes of `a` then `b` rounded once to nearest even.
`velt_simd_f32x4_dot_add_f16x8` and `_dot_add_bf16x8` `(acc, a, b)` give lane `k` as
`fma(a[k + 4], b[k + 4], fma(a[k], b[k], acc[k]))`: `llvm.aarch64.neon.fmlal` then `fmlal2` for f16
where the CPU has FEAT_FHM (Apple arm64 with no `--cpu` or `baseline`, or a `--cpu` for which clang
defines `__ARM_FEATURE_FP16_FML`), and otherwise both operands widened and `llvm.fma` twice. A lane
is the same bits on every target unless it is a NaN from more than one NaN operand or from an
invalid operation, where the NaN depends on the CPU and the path (`fmlal` lets a signalling f16 NaN
win over a NaN accumulator, widening first does not), or a signalling NaN, which may or may not
come out quiet (LLVM folds `llvm.fma(1, -0, x)` to `x`, as in `f32x4.mulAdd`).
`velt_simd_f32x4_dot_add_fast_bf16x8` is
`llvm.aarch64.neon.bfdot` where clang defines `__ARM_FEATURE_BF16_VECTOR_ARITHMETIC` for `--cpu`
or in a function gated on `bf16-arm` (the LLVM backend calls `velt_simd_f32x4_bfdot`'s helper there),
`llvm.x86.avx512bf16.dpbf16ps.128` where it defines `__AVX512BF16__` and `__AVX512VL__`, and
otherwise `_dot_add_bf16x8`. The start-up check ("CPU check") does not know FEAT_FHM, FEAT_BF16 or
AVX512-BF16: code built for a `--cpu` that has them stops with an illegal instruction on a CPU that
has not. Cranelift always widens and uses `fma`.

**bf16 dot product at run time.** `velt_simd_f32x4_bfdot` `(acc, a, b) -> acc`
is Arm's `bfdot` itself (`velt_vir::simd::ExtOp::Bfdot`, `llvm.aarch64.neon.bfdot`), an
instruction of the extension `bf16-arm` (FEAT_BF16, LLVM's `+bf16`): a caller runs it only where
the CPU has FEAT_BF16, and on another architecture, on wasm and under Cranelift it gives zeros.
It is checked like any other feature ("Checks"; velt/arch/arm's `Bf16.isSupported()`, which
`bf16x8.hasBf16Arm()` calls): the feature word's bit 39, from `getauxval(AT_HWCAP2)` bit 14 on
Linux and the `hw.optional.arm.FEAT_BF16` sysctl on macOS; `false` on Windows, off arm64 and
under Cranelift.
velt/half's `dotBf16Fast` and `dotBf16FastAt` ask once for a dot product and run a function gated
on `bf16-arm`, whose loops are `bf16x8.dotAddFast` and so `bfdot`, where the answer is yes, and
`velt_simd_f32x4_dot_add_fast_bf16x8` otherwise, so a build for any arm64 CPU runs `bfdot` where
the CPU has it. `bf16x8.dotAddFast`, a step of a caller's loop, asks nothing: it is `bfdot` in a
function gated on `bf16-arm` and the latter elsewhere. In code built for a `--cpu` for which clang defines
`__ARM_FEATURE_BF16_VECTOR_ARITHMETIC`, `velt_simd_has_bf16_arm()` is `1` everywhere and nothing
is asked.

`velt_simd_f16x8_<op>` for `add`, `sub`, `mul`, `div`, `mul_add`, `mul_add_fast`, `min`,
`max`, `neg`, `abs`, `sqrt` and the comparisons `eq`, `ne`, `lt`, `le`, `gt`, `ge` (giving a
`mask16x8`) take `(v)` for `neg`, `abs` and `sqrt`, `(a, b, c)` giving `a * b + c` for `mul_add` and
`mul_add_fast`, and `(a, b)` for the rest, and read the lanes as binary16, rounded to nearest even
with subnormals kept, and `_select` moves their bits. They are the same bits on every target but for
which NaN a NaN is, `_mul_add_fast` excepted. LLVM uses `<8 x half>` where the target has the
instructions (Apple arm64 with no `--cpu` or `baseline`, a `--cpu` for which clang defines
`__ARM_FEATURE_FP16_VECTOR_ARITHMETIC`, or `__AVX512FP16__` with `__AVX512VL__`); elsewhere, and
always under Cranelift, each half is widened, computed in `f32` and narrowed, which rounds the same
(f32 has at least 2p + 2 bits), and `neg` and `abs` change the sign bits. `_mul_add` there
multiplies and adds in `f64` and narrows once, which gives the fused result (the argument is at
`half_arith::fused`; in `f32` it would round twice), with no FMA and no library call;
`_mul_add_fast` there computes in `f32` and narrows. The start-up check does not know these
extensions either. `bf16x8` has none of them.

**CPU extensions.** `velt_simd_u32x4_<op>` for the SHA instructions (`sha1c`, `sha1p`,
`sha1m`, `sha1h`, `sha1su0`, `sha1su1`, `sha256h`, `sha256h2`, `sha256su0`, `sha256su1` on
aarch64; `sha256rnds2`, `sha256msg1`, `sha256msg2`, `sha1rnds4_<0-3>`, `sha1nexte`, `sha1msg1`,
`sha1msg2` on x86-64), and `velt_simd_u64x2_<op>` for the carry-less multiplications
(`pclmulqdq_<imm>` on x86-64, `pmull_<imm>` on aarch64, `imm` 0, 1, 16 or 17 choosing the 64-bit
lanes as PCLMULQDQ's immediate does), `velt_vir::simd::ExtOp`, are the instructions
themselves: a caller runs one only where its check is true (velt/arch's `Sha256.isSupported()`,
`Sha.isSupported()`, `Pclmulqdq.isSupported()`, `Pmull.isSupported()`). On another architecture,
wasm and Cranelift the check is `false` and the operation, dead behind it, gives zeros.

**Checks.** A feature's check is `velt_simd_has_<feature>() || (velt_simd_on_<arch>() &&
(word & mask) == mask)`, one static method per feature in velt/arch/x86 and velt/arch/arm, with
`mask` its bit and those of the features it implies (std/lang/cpu/masks.velt):

- `velt_simd_has_<feature>() -> bool` (`<feature>` the `@targetFeature` name with `-` and `.` as
  `_`: `velt_simd_has_sse4_2_x86`) is `true` only where the build guarantees the feature: in a
  function gated on a set that covers it (and `velt_opt`'s clones for it), or in code built for a
  CPU whose features hold its mask (`--cpu`, "CPU check"). It is `false` everywhere else; the
  runtime keeps no flags.
- `velt_simd_on_x86() -> bool` / `velt_simd_on_arm() -> bool` are `true` in LLVM code of that
  architecture and `false` on the other one, on wasm and under Cranelift (lowering knows the
  `false` ones, so a run-time check folds away there).
- `velt_simd_cpu_word() -> u64` loads the word (`velt_cpu_word` under LLVM, written once by
  `cpuStart` with `velt_simd_cpu_word_set(word)` before any other Velt code and never after, "CPU
  check") as invariant, so the load leaves loops. 0 under Cranelift and on wasm, where the set
  does nothing.

**AES.** `velt_simd_u8x16_<op>` for the AES round instructions (`aesenc`,
`aesenclast`, `aesdec`, `aesdeclast`, `aesimc`, `aeskeygenassist` (immediate 0) on x86-64;
`aese`, `aesd`, `aesmc`, `aesimc_arm` on aarch64), `(state, key) -> state` or `(a) -> a` on the
bytes. Their features `aes-x86` (AES-NI with PCLMULQDQ, SSSE3 and SSE4.1) and `aes-arm`
(FEAT_AES with FEAT_PMULL) are checked like any other ("Checks"). `velt_simd_cpuid(leaf,
subleaf) -> u32x4` is x86's `CPUID` (EAX, EBX, ECX, EDX in lanes 0 to 3), emitted
inline (no runtime function) and pure; it gives zeros on another architecture, on wasm and under
Cranelift. A function gated on `aes-x86` (`aes-arm`) has the carry-less extension of its
architecture too (`Ext::covers`): its `velt_simd_has_clmul_x86` (`_arm`) is `1` as well, and in
any gated function the checks of the other architecture's features are `0`. `--cpu` makes the
x86 check constant where the CPU it names has AES (bit 23).

**FMA.** The extension `fma-x86` (FMA3 with AVX) has no instructions of its
own: a function gated on it compiles `velt_math_fma_f64` (Math operations) to one `vfmadd`,
where the default x86-64 level calls C's `fma`. It is checked like any other feature
("Checks"; velt/arch/x86's `Fma.isSupported()`, which std's `hasFmaX86()` calls): FMA with AVX,
whose bits the feature word sets only where XCR0 says the OS saves the AVX state.
`velt_simd_xgetbv(xcr: u32) -> u64` is x86's `XGETBV`
(EDX:EAX), emitted inline (no runtime function) and pure, valid only where CPUID says OSXSAVE;
it gives 0 on another architecture, on wasm and under Cranelift. With an FMA level (`x86-64-v3`)
the check is constant and `velt_math_fma_f64` is one instruction everywhere.

LLVM gives a function that calls one of these operations the extension's own feature (`+sha2`,
`+sha`, `+pclmul`, `+aes`), which it uses for nothing else; a *gated* function (VIR
`Function::target`, HIR `Program::cpu_targets`, from the decorator `@targetFeature("sha-arm" |
"sha-x86" | "clmul-x86" | "clmul-arm" | "aes-x86" | "aes-arm" | "fma-x86" | "bf16-arm")` in any
module, every call of which sema keeps behind the check) gets the extension's whole set
(`+sha,+ssse3,+sse4.1` on x86), and the check of its own extension (`velt_simd_has_<ext>`) is the
constant `1` there, so the emulation behind it is dead code. The ordinary functions it calls that
check that extension (the `velt/simd` methods), themselves or through their callees, are cloned for
it by `velt_opt` with the check `true`, so this holds whether or not they would be inlined. A gated
function is never inlined into an ordinary one
or one gated on another target (`velt_opt`, and `noinline` on the call for LLVM); ordinary code may
be inlined into a gated function.

## Atomics

The atomic operations ([design/atomics.md](../design/atomics.md)) are externs
`velt_atomic_<op>_<bits>_<order>` on the address of a naturally aligned word, which lowering
calls for `Atomic<T>` (std/prelude/atomic.velt) and for `shared<int>`'s `add`, `get` and `set`
(rt_abi_async.md §9): `load`, `store`, the read-modify-writes `xchg add sub and or xor max min umax
umin` (`max`/`min` compare signed, `umax`/`umin` unsigned; `add`/`sub` wrap), and
`cas`/`casweak` with a failure ordering after the ordering (`velt_atomic_cas_64_acqrel_acq`),
with `bits` 8, 16, 32 or 64 and the orderings `rlx acq rel acqrel seqcst` (a load or a failure
ordering never `rel`/`acqrel`, a store never `acq`/`acqrel`). Also `velt_atomic_fence_<order>`
(never `rlx`) and `velt_atomic_spin_hint`. **No runtime defines them**, as for SIMD:
`velt_vir::atomic` gives each symbol's operation and VIR signature (`AtomicCall`), the verifier
rejects a `velt_atomic_*` extern that is not one, and both backends emit every call inline.
Values are passed as unsigned integers of the word's width (`U8` … `U64`; a `bool` is a `U8`
0 or 1); `load` and the read-modify-writes give the word (the *previous* value), `cas` the
previous value and `casweak` a `Bool`, whether it swapped (it may fail spuriously).

| Operation | VIR signature | LLVM | Cranelift |
|---|---|---|---|
| `load` | `(ptr) -> uN` | `load atomic iN, ptr, align N/8` with the ordering | `atomic_load` |
| `store` | `(ptr, uN)` | `store atomic` | `atomic_store` |
| `xchg` … `umin` | `(ptr, uN) -> uN` | `atomicrmw` | `atomic_rmw` |
| `cas` / `casweak` | `(ptr, uN expected, uN v) -> uN` / `-> bool` | `cmpxchg [weak]` with both orderings | `atomic_cas` (+ a compare) |
| `fence_<order>` | `()` | `fence` | `fence` |
| `spin_hint` | `()` | `llvm.aarch64.isb(15)` / `llvm.x86.sse2.pause`, nothing elsewhere (Rust's `spin_loop`) | nothing |

Orderings map one to one to LLVM's (`monotonic acquire release acq_rel seq_cst`). On Apple
arm64 (LSE and RCpc in every CPU) and x86-64, release builds get the instructions Rust's
`core::sync::atomic` gets (`ldapr`, `stlr`, `ldadd`, `casal`; `mov`, `lock xadd`). On arm64
Linux (generic armv8-a) clang compiles with `-moutline-atomics`, as Rust does: a
read-modify-write calls an `__aarch64_*` helper (libgcc's or compiler-rt's, the one in
velt_support's archive included) that uses LSE when the CPU has it; `max` and `min` have no helper and stay
LL/SC loops, as in Rust. Cranelift's atomics are all sequentially consistent, which is correct
for every ordering. On wasm without threads they are plain loads and stores.
`velt/sync`'s `Backoff` (std/sync/backoff.velt) yields the thread with std's `#thread-yield`:
`sched_yield`, on Windows `SwitchToThread`, and nothing on WebAssembly's one thread.

## Thread-local values

A module constant `new ThreadLocal<T>(init)` (std/prelude/thread_local.velt; `T` a number type
or `bool`, `init` a literal) is one value per thread. Lowering calls
`velt_tls_get_<id>_<bits>_<init>` (`() -> uN`, this thread's value) and
`velt_tls_set_<id>_<bits>_<init>` (`(uN)`): `id` is the 64-bit FNV-1a hash of
`<qualified name>:<VIR type>` (decimal; `velt_vir::tls::stable_id`, called from
`lower/thread_local.rs`, so it stays the same when other declarations change and changes with
the constant's type), `bits` 8, 16, 32 or 64, and `init` the starting
word in lowercase hex. Values are passed as unsigned integers of the width, as for the atomics (a
float's bits, a `bool` as 0 or 1). **No runtime defines them**: `velt_vir::tls` gives each
symbol's meaning and VIR signature (`TlsCall`), and each backend implements them.

| Backend and target | Storage | A call |
|---|---|---|
| LLVM (every target) | `@velt_tls_data_<id> = hidden thread_local(initialexec) global iN init`, defined by the unit that defines `velt_main` and declared by the others | a load or store through `llvm.threadlocal.address` |
| Cranelift on ELF, Mach-O, x86-64 COFF | a `hidden` thread-local data object `velt_tls_data_<id>` (`tls_model` `elf_gd`, `macho`, `coff`), which LLVM-built objects of the std cache use too | a load or store through `tls_value` |
| Cranelift JIT (`velt dev`), arm64 COFF | an operating system thread key, made the first time it is used, in `velt_tls_key_<id>` (the key plus one): defined by the object, or, in `velt dev`, a slot the session owns and every version imports, so all versions use one key | a call of the extern, which the module defines on `pthread_getspecific`/`pthread_setspecific` (`TlsGetValue`/`TlsSetValue` on Windows); the key holds the word XOR `init`, so a thread that never set it reads `init`. A failed key creation traps rather than use another key |

LLVM strips thread-local globals to plain ones for single-threaded WebAssembly.

## WebAssembly's instructions

`velt_wasm_memory_size() -> u32` is WebAssembly's `memory.size` of memory 0: the linear memory's
size in 64 KiB pages (std/process/memory_wasm.velt, `process.memoryUsage()`). **No runtime
defines it**: `velt_vir::wasm` gives the symbol's meaning and VIR signature (`WasmCall`), the
verifier checks a declaration against it, and the LLVM backend emits the call as
`llvm.wasm.memory.size.i32` when it builds for WebAssembly, and refuses it for any other target
(std declares it only in its WebAssembly variants; Cranelift builds no WebAssembly). The size grows
as the allocator or the host grows the memory, so passes treat the call as any other extern, not
as arithmetic.

Three more are the same way WebAssembly's, for a program of several threads
([wasm-threads.md](../design/wasm-threads.md)); addresses are `u32`:

| Extern | Instruction |
|---|---|
| `velt_wasm_memory_grow(pages: u32) -> i32` | `memory.grow` of memory 0: its size before in pages, -1 when it can't grow; in a program of several threads it also tells the others the size (wasm-threads.md "Growth") |
| `velt_wasm_atomic_wait32(address: u32, expected: u32, ns: i64) -> i32` | `memory.atomic.wait32`: sleeps while the word is `expected`; 0 woken, 1 another value, 2 after `ns` nanoseconds (negative: no limit) |
| `velt_wasm_atomic_notify(address: u32, count: u32) -> i32` | `memory.atomic.notify`: wakes up to `count` waiting threads; how many it woke |

## Module state

```c
struct ModuleDesc {
  uint64_t size, align;
  void (*init)(void *state);
  void (*drop)(void *state);
  const char *names;   /* each slot's name, NUL-terminated, in the order of initialization */
  void (*rest)(void *state); /* the root file's slots, or NULL */
  void **refresh;     /* `velt dev`: the word with the last reload's record, else NULL */
  const uint64_t *keys; /* there only where `refresh` isn't NULL: the number each of the names' slots is asked for by */
};
/* no runtime defines these: lowering calls std's hooks (#2196 9c): */
void *velt_module_state(const struct ModuleDesc *desc, uint64_t slot);
void *velt_module_block(const struct ModuleDesc *desc);
void velt_module_ready(void *state, uint64_t n);
```

On native targets the three are std's hooks instead (#2196 9c; no runtime entry): the executor
in Velt's `schedModuleState`, `schedModuleBlock` and `schedModuleReady` (sched_module.velt, which
takes the lock below) for a program that runs on it, and module_blocks.velt's `moduleState`,
`moduleBlock` and `moduleReady` for one that doesn't (no tasks, so no lock); they take the
descriptor and the block as `usize`. Lowering calls `moduleExit(code)` after a synchronous
`main` returns, also with 1 after reporting the error a throwing `main` left uncaught, which
drops the blocks as below whatever the code. Everything this section says of the entries holds
for the hooks.

module_blocks.velt's hooks are `prebuilt` (velt_common `std_hooks/prebuilt.rs`): where the build
links the module's object, each is a call of its entry point (`velt_hook_module_state`,
`_block`, `_ready`, `_exit`, and `_drop` for the executor's counted end), as the runtime's entry
was, and the program loads none of the module. The blocks and their table are that module's own
state: the executor's lock reaches them by role (`hookCall`), never by import, so a program has
one copy, the object's or the loaded module's. velt_opt's pass (#1571) knows the entry point
`velt_hook_module_state` as it knows the hooks.

`velt_module_state` returns the process's module state block, for an access to slot `slot`:
allocated zeroed with `size`/`align` and filled by `init` on the first call (the block is current
while `init` runs). `init` calls `velt_module_ready(state, i + 1)` after it stored slot `i`
(`u64::MAX` after the last slot), which the word before the block then holds: compiled code that
has the block reads there how many of its slots are initialized, without a further call (velt_opt
`module_state`). `init` stops before the root file's slots, which the root file's
`main` initializes where its statements reach them, on the block `velt_module_block` returns
(the same block, allocated and initialized the same way, without the slot check). An access to a
slot whose initializer has not run yet (through a function an earlier initializer or statement
calls) prints `Uncaught ReferenceError: Cannot access '<name>' before initialization` and exits
with code 1. The block is not dropped while the program runs (only at exit under the debug
runtime's `VELT_RC_STATS=1`, for the leak counters, and only once every slot is initialized:
`drop` takes the last slot first and calls `velt_module_ready(state, i)` before a slot `i` whose
drop may run code (it holds a class, a function, an interface value or an `any`), which reaches
the slots below `i`; one from `i` on is the `ReferenceError` above). A
call with a different descriptor than the block was made with (code swapped in by `velt dev`)
gets a block of its own, which `rest` (when not null) completes after `init`, as that code's
`main` does not run again; or, when the record in the word at `refresh` names the descriptor, it
takes over the block of the version before and runs the initializers the record lists over it
(module_blocks.velt `takeOver`, design/hot-reload.md decision 2). Only a program for `velt dev` has
that word.

The call takes the process-wide *module lock* unless the thread holds it: inside a task until
the end of the poll, and every later poll of that task takes it at its start; outside a task (a
synchronous `main`) until `main`'s root starts (std's `schedBlockOn`, `schedBlockOn` on
WebAssembly) or until `main` returns. The lock is std's, the executor's
(std/lang/hooks/sched_module.velt): a program without the executor has one thread and no lock,
and neither has WebAssembly. A program that never reaches module state pays nothing per task.
A `Mutex`'s lock keeps the module lock while it blocks; sema rejects module state in a `with`
callback. The module lock (sched_module.velt `take`) stops with a panic, not an `ICE:`, when the
thread is about to wait for it while it holds a `Mutex` (#3467): a `with` counts its `Mutex`
(std/lang/hooks/mutex_held.velt) only in a build for the `velt dev` JIT. Other builds lower no
call, and their check is one relaxed load of a flag only the count sets. `RwLock` holds are not
counted.

A module constant that holds a function without captures, or a class as a value, is the same value
whenever it is made, so reading it takes no lock (velt_vir `module_state/fixed.rs`): the read calls
`schedModuleFixed(desc, slot)`, which answers as `schedModuleState` does and takes the lock only
where the slot is not initialized yet, and then uses the function itself. `velt_module_ready` stores
its count with release order for that. A constant of a type without counts or with atomic ones (numbers,
booleans, texts, `shared<T>`, `null` and unions of them) is read through its slot in the block that
`schedModuleFixed` answers, without the lock too. With the leak counters on, which drop the block at the
end, `schedModuleFixed` always takes the lock. As before are a program without the executor, a `velt dev`
version, a worker's isolate, and a variable the program assigns. In a program that compares functions,
such a function has no environment either: its code, which makes one function only, is its identity, as
a declared function's is ("Function properties" below).

A module constant whose function has captures (`const Page = component(setup)`) keeps its environment in
its slot. Once an initializer has filled the slot, and `schedModuleLasting()` says so (not with the leak
counters on), the function is made to *last*: the three header words of its environment go to null and its
count to `RC_IMMORTAL`, so a share, a drop and a transfer leave it alone, as they do any environment without
these entries, and tasks use it at the same time. An environment lasts if all it captured does: values
without a count or with an atomic one, and functions whose environments last. The environment's drop entry
is asked, called with the count `1 << 42`: it answers with the count `RC_IMMORTAL`, or, as every entry that
doesn't know the question, with another one, and the count is put back (velt_vir `module_state/lasting.rs`).
A read calls `schedModuleFixed` and looks at the function's first header word: not null, it calls
`schedModuleState`, so a function whose captures change, or that captured a list, takes the lock.

A module constant that holds an object of a class whose fields never change (`const router = new
Injectable("router", make)`) is read without the lock as well, whatever the program does with the object.
The object is there until the process ends, so nobody needs its count: when the slot has been filled, glue
of each class (`asklast`; of a class that others extend, the entry of the object's own in its table, slot
-7) walks the value under the lock, asks the functions in it to last, and marks every object it meets: its
count word becomes `3 << 62 | walk << 2 | 2`, `walk` the slot's number. **A count word with the mark is never
written again**, by any thread. A retain and a release of an object of such a class look at the word's sign
first and do nothing where it is set; a uniqueness test never finds 1; a transfer to another task gives the
object itself; and the cycle collector, whose slot number goes out of the word when the mark comes, lets
such an object join no set (`cycles_roots.velt` `add`), so it counts as referenced from outside. The mark is
made of the bits `RC_WEAK` and `RC_GATED`, which no object of such a class has. An object met again is not
walked again, so what is shared is walked once and a ring ends. When all in the value lasts, a word beside
the slot gets the address of the module state's block, which a read loads (acquire): the one load says that the
slot is initialized, that it lasts and where it is; while it is 0, a read takes the lock. A value with a function
that doesn't last, or a walk more than 500 objects deep (a chain in the last field of its class counts as one),
leaves it 0. With the leak counters on nothing is marked.

Which classes have that test in their counts is one answer for a family, a class without a base and all that
extend it, since a count through a base type doesn't know the object's class. It is asked of the classes as
declared: a constant nothing assigns has a class of the family as its type, in a field of such a class, or
holds a function that may have captured its object; none has a `dispose`; nothing else marks their count words
or stands for the objects (weak references and weak maps, `Object.freeze`, a lock set, extra keys, a proxy);
and each field is `#` or `readonly`, set in the constructor alone, and declared as a value without a count or
with an atomic one, a class of such a family, or a function. Every other class counts as ever, and so does
every class of a program without the executor and of a `velt dev` version (velt_vir
`module_state/lasting_class.rs`, `module_state/lasting_deep.rs`, `rc_lasting.rs`).

A program that gives functions properties through `any` takes the module lock around each
`with`, `read` and `write` whose callback may reach a declared function's properties (below),
which are module state: every callback sema does not list in `Program::lock_free_callbacks`
(hir_encodings.md "Module state"). Lowering calls std's `schedModuleWith` before the `Mutex` or
`RwLock` lock, which takes the module lock unless the thread holds it and answers whether it took
it (1), and `schedModuleWithEnd` with that answer after the unlock, which gives it back (unless
the callback reached module state: the poll, or the code outside a task, keeps it then). Such a
callback holds the module lock already, so no thread waits for it while holding a `Mutex`; the
other callbacks never reach module state, so a thread holding the module lock that waits for
their `Mutex` only waits for them to finish. A catching poll that a panic ends gives back what a
callback took (std/task/catch_sched.velt).

Within one call of a compiled function (until the poll ends, or until `main`'s root starts or
`main` returns), a successful `velt_module_state(desc, s)` stays valid for every slot `<= s`:
the same block, still initialized up to `s`, with the lock still held. The compiler reuses it
instead of calling again (`velt_opt` `module_state`), so a runtime change must keep this.

**Isolates** (#5224). A program whose code calls std's `schedIsolateAsk` (velt/task
`installOnWorkers`, which lowering sees when it builds that function: velt_vir `module_state.rs`
`note_isolates`) reaches module state through `schedModuleStateIso(desc, copy, slot)` and
`schedModuleBlockIso(desc, copy)` (std/lang/hooks/sched_isolate.velt), where `copy` is the program's copy glue
`_Gmodule_copy(dst, src, n)`: each slot of block `src` below `n` cloned into block `dst`, zeroed
(a `weak` slot left empty), in a transfer the caller opens, so a value two slots reach is copied
once. A task flagged `ISOLATED` (sched_isolate_fields.velt) is in its worker's isolate: its accesses reach
that worker's copy of the block, made from a snapshot on the first one, without the module lock;
every other access is the one above, and the first one after an install's ask takes the snapshot
(the lock held). A program that never installs keeps the hooks above and builds no copy glue.
Within one call the block stays valid as above: a task in an isolate never leaves its worker.
Function properties held as `any` are the isolate's too (its own table, reached without the
table's lock: "Function properties" below), so `schedModuleTouch` and `schedModuleWith` take no
module lock in an isolate. A task in an isolate that installs takes its snapshot from its worker's
copy. The copies and the snapshot of a released install go with its last task (`copy` with `src` 0
drops the slots below `n`); what is left at a normal end with the debug counters on is dropped with
the shared block, identities too.

## Process statics

```c
typedef struct {
    uint64_t size;        // bytes of the table
    uint64_t drop;        // address of: void (*)(void), releasing the static atomics' references; or 0
} VeltStatics;            // std's heapEnd reads only the slots `size` covers
```

The address takes an 8-byte slot. `drop` is the table's one field: in a program with static atomics holding a reference (a module `const X = new
Atomic<shared<T> | null>(null)`, hir_encodings.md "Static atomics"), a generated function that
releases the reference each such word holds and stores null into it. It is called once at exit,
after the module state is dropped, and only when the module state is (the leak counters,
`VELT_RC_STATS=1`; § Module state). A program without such static atomics has no table.

No runtime reads the table. With std's checking allocator (a native build that links a debug
runtime, and `velt dev` in a debug `velt`) `velt_main` ends with `heapEnd(code, table)`
(std/lang/hooks/heap_check.velt), a read-only table in the program's data, which calls `drop`;
NULL when the program has none. Without the checks there is no table. WebAssembly programs have
none: their runtime has no leak counters.

std's process statics (velt_common `std_hooks.rs`, `process_static` entries;
std/lang/hooks/process_statics.velt), such as `STR_EPOCH`, the epoch of std's per-thread position
cache that std bumps when it frees or moves a string buffer the cache may remember, are std's own
words; no runtime reads them. Every program that has one defines its word and exports it as
`velt_process_<entry name>` (`velt_process_str_epoch`; velt_common `std_hooks/prebuilt.rs`
`static_symbol`), hidden: the objects of prebuilt hook modules import it instead of keeping a
copy of their own (`prebuilt.rs` "State").

## Breadcrumbs

The position translation of long non-ASCII heap strings (UTF-16 units ↔ WTF-8 bytes) is std's
(std/lang/string/`positions.velt`, `crumbs.velt`), which reads, builds and extends the tables,
frees a buffer's table with the buffer and bumps the epoch when it frees or moves one
(std/lang/string/buffer_count.velt, buffer_alloc.velt). The layout, byte for byte:

- **Header field.** A non-ASCII heap buffer is `[crumbs][lone: u64][count: u64][text]`: `crumbs`,
  an 8-byte word 24 bytes before the text on every target (wasm32 too: std's `usize` is 64-bit
  there), is 0 (none), 1 (no table, but a thread remembers a position in a slice of the buffer, so
  freeing it bumps the epoch) or a table's address.
- **Table.** `[len: u64][cap: u64][prev: u64][entries: u32 × cap]` on every target (`prev` an
  address, or 0), allocated with `velt_heap_alloc(size, 8)` (std's `rawAlloc`) and freed with
  `velt_heap_free`. Entry `k` is the byte offset of unit `k × 64`, with bit 31 set when that unit is
  the second half of the 4-byte sequence there; entry 0 is 0.
- **Publishing.** Entries below `len` never change. A writer stores an entry (relaxed) before `len`
  covers it, raising `len` with an atomic `max` (release); a reader loads `len` (acquire) first. A
  table with room is extended in place (two writers store the same values); one without is
  replaced by a copy twice its size (or as large as needed), whose `prev` is the table it
  replaces, published by a compare-and-swap of the header field (acquire-release; acquire on
  failure). A copy that loses is freed at once and the winner's table extended. std frees the
  chain with the buffer.
- **Epoch.** A thread's cache of its last translations (std's `ThreadLocal` words) holds an entry
  of a heap string under `STR_EPOCH` (§ Process statics), which std bumps before a buffer with a
  table or with `crumbs` 1 is freed or moved. Static strings' entries never expire.

## Array length limit

An array (`{ data, len, cap }`) holds at most `MAX_ARRAY_LEN` = 2^52 - 1 elements, and its buffer at
most 2^52 - 1 bytes (`cap * size(T)`), so a byte size never wraps. Generated code checks it where it
chooses a length (`velt_vir` `lower/array`: `with_capacity`, `reserve`, an array adopted from native
code, and the growth of an array of zero-sized elements); `velt_heap_realloc`, which generated code
calls only to grow an array, refuses a `new_size` past it (`velt_heap_alloc` does not check: it is on
every `new`). Past it, it stops with `panic:
RangeError: Invalid array length: an array holds at most 2^52 - 1 elements, and its elements at most
2^52 - 1 bytes` (exit code 101). Optimizations may rely on it: `velt_opt`'s `numrep` takes an
array's `len` to be at most 2^53 - 3 (all an index running to `len` inclusive needs). A typed
array's byte length is below 2^52 for the same reason (its buffer is a `u8[]`).
`Buffer.alloc(n)` and `allocUnsafe(n)` (std/lang/bytes/raw.velt) allocate through generated code's
array allocation (`Buffer.alloc` through `arrayZeroed`, hir_encodings.md), which checks `n` against
the limit too. A buffer within the limit that the target cannot allocate is out of memory
(`velt_heap_alloc` above), never a smaller block: on wasm32 a byte size past 2^31 - 1 stops the
program there or in `velt_heap_realloc` (and std checks it before allocating, `#bytes-limit`).

`cap` read as an `i64` says whose the buffer is: positive, a capacity in elements of a buffer the
array owns; 0, no buffer or memory the array does not own (a constant table, std's `addressArray`);
negative, memory with an owner, whose block's address is `cap` without bit 63 (std's
`addressArrayOwned`: dropping the array calls the function in the block's first word with the
block). An array of the last two kinds is never passed to the runtime by value: the runtime's
`cap > 0` test (`VeltBytes::take_vec`) is unsigned and would free it.

## Host values

```c
/* WebAssembly on a JS host: std's module exports (std/host/rt.velt), for the JS glue: */
const uint8_t *velt_host_str_ptr(const VeltStr *s);
size_t velt_host_str_len(const VeltStr *s);
uint8_t *velt_host_alloc(size_t len);
void velt_host_str_new(VeltStr *out, uint8_t *buf, size_t len);
void velt_host_bytes_new(VeltBytes *out, uint8_t *buf, size_t len);
```

What host functions (https://veltlang.com/docs/reference/host-functions/) need. A `HostRef`
(std/host/host_ref.velt) holds a slot of the JS glue's table of values (`velt_web.mjs`), 0 once
released (and natively); its drop and `clone()` call std's `hostRelease` / `hostClone`
(`#host-rt`), which on `wasm32-unknown-unknown` (std/host/rt.velt) are the host functions
`release` and `clone` of the glue's own module `velt:refs`. Natively and under WASI no `HostRef`
exists (no host function can be called): std's variant there (std/host/rt_native.velt) does
nothing and returns 0. No runtime takes part.

The glue reads a string argument (passed as `const VeltStr *`) through `velt_host_str_ptr` and
`velt_host_str_len`. A string or `u8[]` result goes through a trailing out-pointer: the glue
gets a buffer from `velt_host_alloc`, writes the bytes, and `velt_host_str_new` or
`velt_host_bytes_new` writes the value and frees the buffer. `velt_host_str_new` does not check
the bytes: it counts the string's UTF-16 units from the UTF-8 lead bytes, so the glue must write
valid UTF-8, as `TextEncoder.encode` gives (a lone surrogate of the JS string is already U+FFFD
there); other bytes give a string with a wrong unit count. std defines the five in
std/host/rt.velt, under the glue's names (`@export`, allowed for these in std only), which a
program loads with a `HostRef`, with a live host function whose values include a string or a
`u8[]` (velt_sema `lazy_std`), or by running the executor on `wasm32-unknown-unknown` (the
`sched_hooks` demand: the executor's own host functions pass strings); velt_link exports each
one a module defines, and for a release module only those that the host functions it still imports
need, as the turns only for one that runs tasks (crates/velt_link/src/wasm_host.rs).

std declares host functions of its own, whose module the glue provides itself, before (and
overridable by) the embedder's `imports`: `velt:fetch` (std/net/http/fetch/client/transport/
js_host.velt), `fetch`'s transport on JS hosts over the host's `fetch` (`fetchHost` in
velt_web.mjs, which a host such as the Workers glue can call with a `fetch` of its own). A call
is a JS object (a `HostRef`) holding the request's `AbortController`, then its `Response`, the
body's reader and the piece last read; its async functions fulfill with nothing and reject with
an error whose `name` is the `IoError` code native `fetch` gives the failure (`AbortError` once
the call was aborted). `velt:random` (std/lang/random/os_js.velt): `fill(buf: u8[])`, random
bytes for `Math.random()`'s seed, velt/crypto and UUIDs, which the glue fills with
`crypto.getRandomValues` 65,536 bytes a call, its limit (`randomHost` in velt_web.mjs); `buf`
crosses as a view of the program's memory, of any length. `velt:clock`
(std/lang/hooks/clock_js.velt): `now(): f64` and `date(): f64`, the host's `performance.now()`
and `Date.now()` in milliseconds, which `Date.now()` and `performance.now()` read (`clockHost`
in velt_web.mjs).

## Views

The live view of each object and array lives in std (std/lang/hooks/views.velt, #2196), which
lowering calls through the hooks `viewGet`, `viewPut`, `viewRemove`, `arrayViewGet`,
`arrayViewPut`, `arrayViewRemove`, `recordViewRemove` and `viewCold` (velt_common `std_hooks`, `Construct::View`:
sema demands them where live code has the `Proxy` class, the record conversion hooks, or a
conversion of an `any` in the program's own code; velt_vir `lower/view_table.rs`). A program that
can make no view loads none of it; a conversion that makes one where they were not demanded is
an internal compiler error.

The object table (velt_vir `lower/any_view.rs`): the `Proxy` that an `any` holding an object of
another type becomes when it is converted to an object type, so that converting an object again
while its view lives gives that view. The key is the data pointer of the `any`, the value the
untagged `Proxy` object. The table counts neither: the view holds the object, and the view's
drop glue (before its fields drop) calls `viewRemove`, so an entry lives exactly as long as its
view and its address is not reused meanwhile.

`viewGet(obj)` answers the view, not counted (the caller retains it), or 0; `viewPut(obj, view)`
records a view just made, copied or transferred, unless `obj` has one already;
`viewRemove(obj, view)` forgets the entry if it is `view`'s. A view's transfer glue removes its
entry before its `#target` may be replaced by a copy for another thread and puts it under the new
`#target` afterwards; its clone glue puts the copy under the copied target. One table for the
process, behind a lock (a task moves between worker threads at an `await`): two maps in static
atomics' words (this one an address map, std/lang/hooks/fn_props_map.velt; the array views' one
below keyed by pairs, std/lang/hooks/views_map.velt), whose blocks are freed as they empty.

Record views (velt_vir `lower/record_view.rs`) use the array views' table below, one per object
and record type (records of two value types are laid out differently, so one object's views as
`Record<string, number>` and `Record<string, any>` are two): keyed by the object's address with
bit 0 set (`obj | 1`), which no array's data pointer (always even) can be, and the record type's
number. `view` is the record object, put and read with `arrayViewPut` and `arrayViewGet`; its
drop glue (`[Symbol.dispose]` time, before its fields drop) removes the entry with
`recordViewRemove(obj, ty, view)`, which compares the entry with `view` itself (not a box's
header, as `arrayViewRemove` does), before it releases the source.

The `arrayView*` hooks keep a second table the same way for array views (velt_vir
`lower/array_view.rs`, hir_encodings.md "Array views"): from (`arr`, the data pointer of the
`any` holding the original array; `ty`, a number the compiler gives the view type, unique within
the program) to `view`, the view's box: one map for all arrays, keyed by (`arr`, `ty + 1`). The
map keeps the size its most entries at once needed until the last one goes. A conversion asks it
first and records the view it makes; the view's drop glue removes the entry, and so does a
transfer that turns the view into a plain array in place. `arrayViewRemove` takes the view's
view object (the `ArrayView`, untagged) and removes the entry if it is that object's view: if
the entry's box header holds `object | 1`. So the view's own box is never an argument, and the
backend need not assume that a call may change a box of a view type.

Tuple views (velt_vir `lower/tuple_view.rs`, hir_encodings.md "Tuple views") use the same
table, with the view's box as `view` and the tuple view type's number as `ty`. The box's first
word is the tagged `TupleView` object (`object | 1`), as an array view's header is, so
`arrayViewRemove` tells the entries apart the same way.

A view's header is told apart by bit 0 of its data pointer **and** a length and capacity of 0
(`len | cap == 0`): an array with elements, or one with a capacity, is never a view, whatever
its data pointer. So an empty array the runtime hands to generated code never has an odd data
pointer.

`viewCold()` does nothing a program sees. The test before a loop versioned for a box
(`lower/view_unswitch/mod.rs`) calls it when the box is a view, on the way into the loop's
original. It is `@cold` and `@noInline`, so that the backend treats the loop's copy for a plain
array as the one that runs. Its body is a compare-and-swap on a word of its own, an atomic
read-modify-write that the optimizer keeps, so that neither the function nor its calls are
deleted as without effects (a plain store to a word nothing reads would be).

## Function properties

Properties a program adds to a function value through `any` (velt_vir `lower/any_fn_props.rs`):
JavaScript functions are objects. They live in std (std/lang/hooks/fn_props*.velt, #2196), which
lowering calls through the hooks `fnPropIndex`, `fnPropAt`, `fnPropSet`, `fnPropDelete`,
`fnPropLen`, `fnPropKey`, `fnPropIdentity` and `fnPropIdentityOf` (velt_common `std_hooks`,
`Construct::FnProps`: a program without a write through `any` or a record view of a function
(`live_walk.rs`) loads none of it). The function's identity is its closure environment (a
program with writes through `any` that holds functions there gives every closure a counted one but
those a module's initializers make once, which are known by their code as declared functions are), so the table maps the environment's address (a `u64`)
to its properties in insertion order, each a name, an `any` value and Node's attributes (a word:
1 enumerable, 2 writable, 4 configurable, 8 an accessor, whose value is its getter, a function
taking nothing). `fnPropIndex(env, key)` answers the property's index or -1, and `fnPropAt(env,
i)` a share of its value (owned by the caller), or for an accessor what its getter answers,
called after the table's lock is given back. `fnPropSet` takes the value and drops the one it
replaces after the lock is given back, and answers a status (an `i64`): 0 done, 1 the property
is not writable, 2 it is an accessor, 3 a definition it refuses; a property a write makes is
enumerable, writable and configurable. When the value is std's descriptor (`FnPropDefine` of
fn_props_define.velt, which `addedDefine` writes through `any`, "Added properties"), `fnPropSet`
defines the property with it as Node's ValidateAndApplyPropertyDescriptor does: a new
property's attributes the descriptor leaves out are false, an existing one's are kept, and one
that is not configurable takes only a descriptor that changes nothing (`Object.is` for a value
or getter), or another value or `writable: false` while it is writable. For statuses 1 to 3 the
`AnySet` slot answers `ST_FN_READ_ONLY` (6) and the two after it, and the write site throws
Node's `TypeError`, a runtime fault a `catch` of the writing function takes (velt_vir
`any_set_site.rs`; class_object.velt's `classCallError`, which added_props.velt loads).
`fnPropDelete` answers false, removing nothing, for a property that is not configurable (the
`AnyDelete` slot stops with Node's `TypeError`), else true; `fnPropLen` and `fnPropKey` list the
names of the enumerable properties (`fnPropKey` answers an owned string).

A function value without an environment (a declared function's) is one function in
JavaScript, whichever reference reaches it: `fnPropIdentity(code)` answers the environment std
keeps for the function with that code address (an environment holding nothing, made on first
use, which the caller stores into the value as its environment), and `fnPropIdentityOf(code)` the
same without making one (0 when there is none). A value converted to `any` gets it there, so
`===`, `Map` keys and properties see one function. An identity's entries change no count (its
drop does nothing, its clone and transfer answer the same environment), so every thread may hold
it, and a value holding one takes it along to another task: the function there is the same one.
Its properties are module state (above), since their values are not atomic: generated code
calls std's `schedModuleTouch` before the hooks, on any function, which takes the module lock as
an access of a module-level `let` does, and the task keeps it in its polls from then on; a
program that may give functions properties calls `schedModuleWith` before each `Mutex` and
`RwLock` lock whose callback may reach them, so such a callback holds it already. The `fnPropSet`
on an identity keeps its entries. The table keeps identities to the end; with the leak counters
on (`VELT_RC_STATS=1`), `velt_main` calls `fnPropsExit` at a normal end, after module state
went, which frees them with their properties.

An environment that lasts (a module constant's function, "Module state" above) keeps its null entries when
it gets a property, as an identity keeps its own; one that has properties when it is asked to last is asked
with its original entries back in place, and keeps them null.

The first `fnPropSet` on an environment replaces its drop entry (its first word) and its transfer
entry (its third) with std's (`envDrop`, `envTransfer`: C-callable functions of
fn_props_env.velt, by `fnAddress`). The drop calls the original and, with the last reference (a
count of 1 in front of the environment), first removes the entry, puts the original entries
back and drops the names and values. The transfer (the function enters another thread) moves a
unique environment and transfers each value in place; a shared one is copied (by its original
transfer entry, or as a new environment holding nothing), and the copy gets a share of each
value, transferred, so every thread has properties of its own, as a copied object has members
of its own. A tagged pointer (the many-threads check) goes to the original entry. Values are
moved in and out of the table's blocks with `slotStore` and `slotTake` as they are, dropped and
shared as any `any` is and transferred through its table's transfer entry (as the function's own
transfer, which the checks see at the function), never under the table's lock. One table for the
process, behind its own lock, which never yields the core (a source generator may write through
`any`); its words are static atomics, its blocks the compiled code's allocator's (counted, and
given back as the table empties). Its entries take `Ptr<u8>`, pointer-sized on every target. A
worker's isolate (#5224, "Isolates" above) keeps the entries of the functions its tasks make or
copy, and its identities, in maps of its own, which only its thread reaches and so without the
lock (std/lang/hooks/fn_props_open.velt); a function leaving it for another thread takes its entry
to the process's map. As a worker's copy of module state is made, its copy glue
(`_Gmodule_copy`) calls `fnPropOwned(code)` for each declared function of
`hir::ModuleState::fns` whose value the program takes: the worker's identity of it is marked
(the word after the environment's header), and from then on `fnPropSet` on it answers 6 there
(the slot's 11, `ST_FN_IN_WORKER`: a `TypeError` at the write site), a definition 3 and
`fnPropDelete` false; `fnPropIndex` answers -2 for a property the program changed after the
snapshot (the member slot's 5, `ST_FN_CHANGED`: a `TypeError` where it is read or called), and
`in` and `Object.keys` panic with that text (std/lang/hooks/fn_props_late.velt, #5423).

## Added properties

Properties `Object.defineProperty` adds to an object, held as `object` or `any`, whose type
doesn't declare them (#2554; velt_sema `body/expr/added_props.rs`, velt_vir
`lower/any_added_props.rs`). They live in std (std/lang/hooks/added_props.velt), in a weak map
of the weak core ("Weak references") keyed by the object, so the table doesn't keep the object
alive and an entry goes with its object, also when a value refers back to it (an ephemeron:
each change stores the entry again, so the weak core traces it again at the key's next
decrements, and the trace glue of an `any` holding a function value traces its environment).
Its value is a counted class of the property names in the order they were added, their values
(each an `any`) and attributes (`enumerable`, `writable`, `configurable`). Sema calls
`addedDefine(x, key, value, getter, enumerable, writable, configurable, given)`, `given` a bit
for each attribute the descriptor names (1 `enumerable`, 2 `writable`, 4 `configurable`, 8
`value`, 16 `get`; `value` and `getter` are `undefined` when not given). A function value
(`typeof x === "function"`: of a function type, or held as `object` or `any`) gets the
descriptor in its table of properties ("Function properties"), written as `x[key] =
FnPropDefine(...)`, where it may also be enumerable or an accessor; sema takes `get` for a
function type only. For an object, a key the object's type has as an own field is
assigned through `any`, keeping the field's attributes; another key is added, or defined again
as Node's ValidateAndApplyPropertyDescriptor does for a data property: one that is not
configurable takes a descriptor that changes nothing (`Object.is` for the value), and a
writable one another value or `writable: false`; anything else stops with Node's
`TypeError: Cannot redefine property`. An attribute a later descriptor leaves out is kept.
Lowering calls `addedIndex(obj, key)`, the index or -1, and `addedAt(obj, i)`, a share of the
value owned by the caller, both by the object's data pointer (`usize`), from the `AnyGet`,
`AnyHas` and `AnyCall` slots of an object type after its members (a call goes through the
value's own `AnyApply` slot), `addedPut(obj, i, value)` from its `AnySet` slot: false for a
property that is not writable, where the slot stops with Node's `TypeError: Cannot assign to
read only property`, and `addedDelete(obj, i)` from its `AnyDelete` slot: the property removed
when it is configurable, else false, where the slot stops with Node's `TypeError: Cannot delete
property` (`Construct::AddedProps`: only in a program with such a call). The map's handle is a
static atomic, not module state, made by the first property of the process; the properties
belong to their object and are read and written where the object is. A transfer that would
copy an object to another thread (the sender still references it: a local a task's closure
captures, an argument of the task's call) asks `addedAny(obj)` and stops when it has added
properties, which the copy would not have. `Object.defineProperty` of an enumerable property, or with a key known only at
run time, is refused by sema; so is printing, serializing, listing the keys of or spreading a
value whose type declares a field named as a key the program adds non-enumerable
(velt_sema `object_copies/added_hidden.rs`). The keys the program adds are
`hir::Program::added_keys`: a generic cast whose value's type lacks a member of the target
(velt_vir `any_cast_lacks.rs`, #4957) counts one of them as possibly there, as an optional
member, and leaves the cast to the run-time conversion, which reads it through `AnyGet`.

## Extra keys

The keys an object has that its type lacks (#5360; velt_sema `extra_keys.rs`, velt_vir
`lower/extra_keys.rs`). Node's object keeps every key it was given; an object a conversion from
`any` builds (`v as T`, a typed parameter given an `any`, the `{} as D` record's) keeps the source's
other keys too. The types whose objects do are `hir::Program::extra_keys`: the targets of the
program's conversions of an `any` to an object type (a generic one's as each instantiation makes
it), those a call or write through `any` makes (the parameters of each function and method a value
held as `any` is, has or returns, its setters, its fields that are written through `any`, and the
elements, keys and values of an array, map, set or record; `any_iface_sites/taken.rs`), the object
types among a union's members, and their object fields' types, to the depth a fill goes, where a
value the program holds as `any` may have a key the type lacks (an object type with another field, a
record or a map) or the program writes another key through `any` (`any_iface_sites/key_sources.rs`;
where a value's types grow without end, past the bounds of the calls through `any`, any key counts
as possible and every such type as a target). So are the types of the objects a write through a view
adds a field to (#5791, velt_sema `view_refusal.rs` `extended_by`), an object literal whose methods use
`this` among them, though its hidden type is a class, and of those a write names (`extra_keys/named.rs`):
`(o as any).k = v`, and one through a constant made of the object where it is declared and seen as `any`
or as a record (`const o: any = { a: 1 }; o.b = 2`, #8084). Never a program's class, a function with
properties or a type std declares. In a program with proxies a proxiable type is one only when records fill objects: its
conversions make views. Each object of such a type has one more field after its presence flags and
its order word (after the fields of a literal that is a class), a pointer whose low three bits say what it points to (velt_vir
`lower/extra_tags.rs`): 0 is a nullable reference to std's counted class `ExtraKeys`
(std/lang/hooks/extra_keys.velt), null while the object has no source; `n` is the data of an `any`
holding the source, an object or record of the `n`th type of `Program::extra_sources` with a key
such a type lacks (at most seven, whose data is at a multiple of 8), whose table is so known. An
`ExtraKeys` holds any other source as an `any`. The keys are read in the source, as Node's converted
value is the source, one added later and the members its class gives it too. The first write or
delete of such a key makes an `ExtraKeys`, which has what is written and deleted over the source's
keys.
A literal, a copy that is no fill and a struct built in code have it null. The field's type is
`ExtraKeys | null`: drop, clone, share, transfer, the walk of a value going to many threads and
trace glue treat a tagged pointer as the `any` it stands for. In a program whose lock readers hold
objects uncounted no pointer is tagged.

The object and record fills compare the source's table with those of up to eight types of
`Program::extra_sources`: the object goes into the field itself, or null does where the type has
only the target's keys and keeps none itself (no key can be added to its objects). An object of
any other type is kept by `extraFrom(src)`. A member such a type has as a string, a number, a
boolean or an object of the target's very type is read from the object, not through its table
(velt_vir `lower/any_known_source.rs`). A `for…of` over a shared array whose body does nothing with
its element but convert it gives the object its own reference to it (velt_vir
`lower/loop_element.rs`). Two limits follow from the source being kept: it, and all it holds,
lives as long as the converted object, as in Node; and only sources of the first seven such types
of a program are kept without an allocation. The `AnyGet` slot of a type that keeps keys reads a key its members don't have
in the source with `extraRead(src, key)`, or in an `ExtraKeys` with `extraGet(e, key)` (`undefined`
for none), and an `AnyCall` calls it on the source, unless it was written through the object. The
`AnyHas`, `AnyCall` and `AnyDelete` slots ask `extraIndex(e, key)`: the index of a key that was
written, -2 for one of the source's, by `in`, -1 for none; so does `AnyGet` in a program that uses
`in`, to tell a key holding `undefined` from none. `extraAt(e, key, i)` is a share of its value and
`extraDelete(e, key)` deletes it. All this comes before the properties `Object.defineProperty`
added ("Added properties") and `Object.prototype`. The `AnySet` slot writes such a key with
`extraPut(e, key, value)`, or, for an object with no source yet, stores `extraNew(key, value)` in
the field, where a type that keeps none stops with the fixed shape's `TypeError` (#924). The
`AnyKeys` slot lists them too, in the source's order (`extraKeyNames(e, own, have)`; a field that
was absent at the conversion comes after the source's keys). An optional field that becomes present
while the object has an `ExtraKeys` is noted in it (`extraLate(e, key)`, velt_vir
`lower/extra_lists.rs`), which gives it its place after the keys there are. Other static field reads
and writes never read the field. The hooks are loaded where the program's own code converts an `any` to a type that
may get such a key (`Construct::ExtraKeys`).

What writes all the members of such an object goes by those keys too (velt_vir
`lower/extra_lists.rs`). Reflection's entries of one that has kept keys are all its keys
(`AnyReflect`'s count, names and values), so std's JSON and deep equality of an `any` see them. The
generated writers and comparisons of a type whose objects may have some (the model's
`Type.keepsKeys`) ask `Intrinsic::KeepsKeys(x)` first, a test of the field for null, `false` for a
type without it, and go on with the `any` the object converts to; an object without kept keys
keeps the generated path. `console.log` calls `extraInspect(buf, x, depth)` for its members, inside
the depth limit and the cycle check every object has. Two things are the type's and not the
source's: `console.log` shows no class name or `[Object: null prototype]`, and deep equality of two
converted objects doesn't compare their prototypes.

`Object.keys(x)` of the typed object, and `for…in` and `Object.hasOwn`, which use it, list the kept
keys as the `AnyKeys` slot does (`Intrinsic::KeysInOrder`). `k in x` of a key the type lacks is
`Intrinsic::KeptKey(x, k)`: `false` for a type whose objects keep none, else the test of the field
and the `AnyHas` slot. A union's members are told apart by the keys their types have, so `in` on
one looks at those alone.

An object spread takes the kept keys along (velt_vir `lower/extra_spread.rs`): `{ ...t, k: v }`,
the rest of a pattern, and an object made of another one by a conversion between object types. The
literal lists its parts (`SpreadLit::kept`), and its type keeps keys where a source's does
(velt_sema `extra_keys::with_spreads`). When a source has some, the new object's `ExtraKeys` is
made part by part, in the order the literal adds the keys: `extraSpread()`, then
`extraPlaced(e, keys)` for fields of the new type and `extraTaken(e, keys, own, fields, from)` for a
source that has kept keys. A kept key that the new type declares and no later part gives a value
(`extraClaims(e, key)`, asked once the object is made) gives the field its value, `extraClaim(e,
key)`, converted as `v as X` converts an `any`: a catchable `TypeError` where it doesn't fit.
A view that is spread has no such field: the object made of its entries (`Glue::SpreadCopy`) gets
one, `extraEntries(list, from, own)`, where they have keys its type lacks.
Where no value of the literal runs code of the program (`SpreadLit::quiet`), the object is made as one
without kept keys, and the sources' hidden fields are looked at last, or-ed in one test: an object
that gets none costs that test. In a literal whose optional fields are set after it
(`SpreadLit::finished_later`), `Intrinsic::SpreadClaims(x, fields...)` is the end of the object.
An element of an automatic JSX runtime has a record for its props: `Intrinsic::SpreadExtra(r, x)`, before
the fields of a spread `x` are set in `r`, gives it the keys of an `x` that keeps some, in their order
(`extraInto(r, e, own, have)`), where the type's fields then have their places.
The drop of the hidden field is out of line (`Glue::ExtrasDrop`) and counts its own depth, so the drop
of an object without kept keys is that of a type that keeps none, and a test.

The converted object is not the source (`t === src` is `false`, `true` in Node): a field of the
type written on one is not seen on the other. So a member of the source's that uses `this` could
run on neither, and stops with a catchable `TypeError` that says why: calling such a method,
reading a key whose getter does, and writing a key that has an accessor. One that uses only kept
keys (keys no type of `Program::extra_keys` has as a field) runs on the source while no kept key
was written or deleted through the object. A member that doesn't use `this` runs as it is, and a
function a key holds as a value is called with the converted object as `this`, as in Node.
velt_sema tells which members use `this` (`Program::source_members`, a `ThisUse` for each that
does or is an accessor), and slot 20 of the `any` table, `AnyMember (data, key: *string) -> u8`
(velt_vir `lower/extra_members.rs`), gives the answer for a key of the source; the tables have it
where the program has such members or calls through `any`.

A write into an element of an array view (`views[i].x = 1` with `views` an `arr as unknown as
T[]`) puts the element back in the array without its extra keys, so an array whose elements need
them stops with the `TypeError` of a missing key instead of getting a copy (`extras_aside`).

A number key (`x[5]`) is looked up as its text (`extraKeyText`, `any_index_key.rs`). Limits:

- A `struct` that may be copied as plain bits (every field `Copy`, for some type arguments) has no
  such field and keeps only its own: ownership lets its copies be made without a share.
- The object refers to its source, so `const t = pass(s); s.back = t` is a cycle, which reference
  counting doesn't free.
- `x as T` written on an `any` whose value goes straight back to `any` may stay the source object
  itself, with nothing converted: a write reaches the source, and a new key on a literal's fixed
  shape is refused (#924), where an object a typed parameter built takes it.

## Output
Standard output and standard error are std's (std/lang/hooks/stdout.velt, #2196): lowering calls
its hooks `writeStr(stream, s)`, `writeBool(stream, v)` and `writeByte(stream, b)` (`stream`: 1 =
stdout, buffered; 2 = stderr, written after what stdout holds), `initOutput()` first thing in
`velt_main`, and `flushForExit()` before every exit Velt code reaches: each return of
`velt_main`, `processExit` (`process.exit`, an uncaught error's exit, "Control") and a panic's
end. The writer is std's own on every target and no runtime has output functions: out_native.velt;
on WebAssembly over one buffer (stdout_buffer_one.velt) and wasi-libc's `write` under WASI
(out_wasi.velt), the glue's `velt:out` `write(stream, ptr, len)` on a JS host (out_js.velt). An
exit the runtime takes by itself (a fatal runtime error) flushes through the end of the process,
where `registerExitFlush()` (called at `velt_main`'s start, the dev JIT's too) registered std's
flush with the C library's `exit` (`__cxa_atexit`, wasi-libc's under WASI; rt_abi_async.md §10),
after the runtime's message. A JS host has no C library: every end of the program flushes first
there (`velt_main`'s, its turns', `processExit`'s).

`console.log(a, b)` lowers to
`write_<a>(1, a); write_byte(1, ' '); write_<b>(1, b); write_byte(1, '\n')`, except that a number
is written by std's hooks (std/lang/hooks/number_text.velt and number_write.velt) in one call
with the byte after it: `intWrite(1, a, ' ')`, `uintWrite` (integers, extended to 64-bit; their
text through `write_str`) and `numberWrite` (floats, `f32` converted to `f64`: a whole number
below 2^53 other than `-0` by `wholeNumberWrite` (through `write_str` below 10^8, `write_f64`
above), anything else through `write_f64`; `velt_opt` numrep calls `intWrite` in its place for a
known whole number where the program has `intWrite`, else `wholeNumberWrite`).

## Memory
| Symbol | Signature | Defined by |
|---|---|---|
| `velt_heap_alloc` | `(uint64_t size, uint64_t align) -> void*` — never null for size > 0: a request it cannot satisfy stops the program with `panic: memory allocation of <size> bytes failed` (exit code 101), as does `velt_heap_realloc`. On a 32-bit target (wasm32) a size past `isize::MAX` is such a request: the 64-bit size is never truncated | No runtime defines it: `velt_opt`'s `heap_calls` turns every call into std's hook (below) |
| `velt_heap_realloc` | `(void* p, uint64_t old_size, uint64_t align, uint64_t new_size) -> void*` | No runtime defines it: `velt_opt`'s `heap_calls` turns every call into std's hook (below) |
| `velt_heap_free` | `(void* p, uint64_t size, uint64_t align)` | No runtime defines it: `velt_opt`'s `heap_calls` turns every call into std's hook (below) |

In every build for a native target, debug or release, and under the `velt dev` JIT, every allocation, growth and free calls mimalloc directly: the optimizer's last step (`velt_opt` `heap_calls`) turns each call of the three
functions into a call of std's hook for it (std/lang/hooks/heap.velt: `heapAlloc`, `heapRealloc`,
`heapFree`), which calls mimalloc through `declare c` (`mi_malloc`, `mi_malloc_aligned`,
`mi_realloc`, `mi_realloc_aligned`, `mi_free`, in the archive programs link, crates/velt_support) with the same contract: a
size of 0 gives `align` back and its free does nothing, an alignment of 8 or less takes the plain
function, and growth past the array length limit or a request mimalloc refuses stops the program
with the runtime's message and exit code (through `flushForExit`, `writeStr` and `processExit`, not a
panic a `catchVeltPanic` could catch or that could unwind through a `nounwind` call). Array growth
calls `velt_heap_realloc` for an empty buffer too (an old size of 0 allocates).

A debug `velt`'s builds take std's checking variant of the hooks instead
(std/lang/hooks/heap_check.velt, the `debug-runtime` variant of `#heap-c`): mimalloc's functions
as above, and when the program runs with `VELT_DEBUG_ALLOC=1` every block is checked (the layout
of the runtime's own `DebugAlloc`: a header and canaries, the poison and the quarantine, the guard's
fault handler) and with `VELT_RC_STATS=1` counted. Its `heapStart` reads the variables, and
`velt_main` calls `heapEnd(code, statics table)` last (the counters' `rc stats:` report,
after the static atomics' release, and the quarantine's check), and `heap_calls` turns every call
of std's `processExit` into `heapExit`, which reports and checks before it exits. Behind the
variant's mode test an allocation is a call that stays, so a debug `velt`'s release build
keeps the objects that don't escape, which a release `velt`'s doesn't allocate. Every native build's
`velt_main` calls `heapStart` first, which sets mimalloc up: arenas commit memory as it is used
(`mi_option_set_default`).

Every WebAssembly build, debug or release, calls the same hooks, over wasi-libc's allocator
instead (std/lang/hooks/heap_wasm.velt, the `wasi` and `js` variants of `#heap-c`; a JS host's
module links wasi-libc's `libc.a` for it): `malloc` for an
alignment of 8 or less, `aligned_alloc` above it, `calloc` for `heapAllocZeroed`, `realloc` for
growth of a block aligned to 8 or less (a larger alignment allocates, copies and frees), and `free`.
A size past 2^31 - 1 is refused there and stops the program as above.

An allocation of a constant size and a free call the hook itself, inlined. An allocation of a
run-time size (an array buffer) and growth call a wrapper of the hook instead, `velt.heap.alloc`
and `velt.heap.realloc`: internal functions with `velt_heap_alloc`'s and `velt_heap_realloc`'s
signatures and contracts, whose bodies are the hook. velt_codegen_llvm gives the wrappers'
definitions and declarations the attributes it gives the runtime's two declarations, and keeps them
out of line (`noinline`), so to the loops that fill or grow an array they are the same call (with
the hook inlined there, LLVM compiled those loops worse: `heap_calls` says how). The attributes,
which later passes and backends must keep:

| Function | Result | Parameters | Function attributes |
|---|---|---|---|
| `velt_heap_alloc` | `noalias noundef` | `align` has `allocalign` | `nounwind allockind("alloc,uninitialized,aligned") allocsize(0) memory(inaccessiblemem: readwrite) "alloc-family"="velt_heap_alloc"` |
| `velt.heap.alloc` | `noalias noundef` | | `nounwind allocsize(0) memory(inaccessiblemem: readwrite)` |
| `velt_heap_realloc`, `velt.heap.realloc` | `noalias noundef` | `p` has `allocptr nocapture` except as described below, `align` has `allocalign` | `nounwind allockind("realloc,aligned") allocsize(3) memory(argmem: readwrite, inaccessiblemem: readwrite) "alloc-family"="velt_heap_alloc"` |
| `velt_heap_free` | | `p` has `allocptr nocapture` | `nounwind allockind("free") memory(argmem: readwrite, inaccessiblemem: readwrite) "alloc-family"="velt_heap_alloc"` |
| `mi_malloc`, `mi_malloc_aligned`, `mi_zalloc`, `mi_zalloc_aligned` | `noalias` | Any alignment has `allocalign` | `nounwind allocsize(0) memory(inaccessiblemem: readwrite)` and the mimalloc attributes below |
| `mi_realloc`, `mi_realloc_aligned` | `noalias` | `p` has `allocptr nocapture`, any alignment has `allocalign` | `nounwind allocsize(1) memory(argmem: readwrite, inaccessiblemem: readwrite)` and the mimalloc attributes below |
| `mi_free` | | `p` has `allocptr nocapture` | `nounwind memory(argmem: readwrite, inaccessiblemem: readwrite)` and the mimalloc attributes below |

LLVM reads `nocapture` as `captures(none)`. A successful reallocation returns a new
allocation even when its address is unchanged. A debug compiler omits `nocapture`
on the first parameter of `velt.heap.realloc`. Its checking allocator keeps the old
address in quarantine to check the freed block for writes.

All parameters except mimalloc's pointer inputs carry `noundef`. The `mi_*` declarations
have `"alloc-family"="mimalloc"` and the matching `allockind` (see `runtime::Allocator`).
LLVM may delete an unused allocation together with its null check. For a request
that may fail, an out-of-line wrapper keeps the check
(`tests/golden/lang/array_from_past_memory.velt`). Every native AOT build, debug or release,
calls std's hooks, and so do the prebuilt hook objects it links (veltc's
driver/heap_hooks.rs `prebuilt_heap`): no code of a linked native program calls the runtime's
allocator. A debug `velt` compiles std's checking variant (std/lang/hooks/heap_check.velt), which checks and counts
every block when the program runs with `VELT_DEBUG_ALLOC=1` or `VELT_RC_STATS=1`, its JIT's
too. Every WebAssembly build, WASI's or a JS host's, calls them over wasi-libc's `malloc`, its
prebuilt objects included. A toolchain ships the objects its builds take, in
`lib/hooks/<target>` (veltc's std_cache/shipped.rs).

An array buffer (generated code's `T[]`) has its element's alignment, or 128 bytes when the
element's size is a multiple of 64 (`velt_vir` `buffer_align`): each element of such an array is
then whole 64-byte lines, and an aligned pair of them one 128-byte block (one cache line on
Apple's CPUs, an adjacent pair that others fetch together), as a B-tree node's two lines are.
Every allocation, growth and free of one buffer passes the same alignment.

`VELT_DEBUG_ALLOC=1` with a **debug** `velt`'s program (a `velt` cargo built without `--release`,
e.g. every golden run) checks every allocation of the process (generated code and runtime alike):
blocks carry a header and canaries and start filled with `0xCD`; a free checks for double
frees, foreign pointers, a size different from the allocation's and overwritten canaries
(overflow/underflow), fills the block with a poison word and keeps it in a quarantine (64 MiB) so
a use after free reads the poison instead of a reused block. The poison is an address in the
middle of 512 MiB of address space the allocator reserved, inaccessible, when it turned on, so a
read of a freed block aborts with `velt debug-alloc: use after free: <what> (address …)` where
the value is used: following a pointer read from it (an object field, a string's or an array's
buffer) faults inside the reservation, which a fault handler reports as `followed a pointer read
from a freed block`; printing a number read from it, or making a string of it, is `a number
(an integer) read from a freed block` (the poison reads as a subnormal `f64`, so a
read-modify-write of a freed number changes its bytes); retaining or releasing a string whose
buffer was freed is `a string whose buffer was freed`. A value only computed from (or a
`bool`/32-bit field read from) a freed block goes unnoticed until it reaches one of those. A
write after free is detected when the block leaves the quarantine, or when the program ends
(`main` returned or `processExit`) for the blocks still in it. If the reservation fails the
poison is the byte `0xA5` (a tiny `f64` and a non-canonical pointer, which faults without a
message). Allocation sites are not recorded. The first violation prints `velt debug-alloc: <what>
(block …, size …)` to stderr and aborts. Release runtimes don't contain the check.

## Control
The process's end is std's `processExit(code)` (std/lang/hooks/exit.velt, out of line), which
lowering calls for `process.exit` and an uncaught error's exit after `flushForExit()`, and std's
own exits call (a panic's end, `abort`'s, a failed allocation). It calls `#exit`'s: the C library's
`exit` on macOS, Linux and WASI, `ExitProcess` on Windows, which run std's exit flush
(`registerExitFlush`), and on a JS host the glue's `velt:out` `exit(code)`, after a flush, which
throws out of the module. Cranelift's Windows unwind stop (`velt_eh_stop`) calls `ExitProcess(101)`.
No runtime exports an exit.

Where the last error was thrown on a thread and the report of an uncaught error are std's
(std/lang/hooks/uncaught.velt). At each `throw` compiled code calls `setThrownAt(loc)` with a
static ` at <path>:<line>:<col>` string's address, or null, and where a call in user code threw
`fillThrownAt(loc)`, which sets the call's place if none is set (std's throws record null); `velt
dev` leaves that argument out of a function's fingerprint, so `loc` is the call's own operand. A
report starts with `uncaughtReport()`, which returns on the first thread to report (and on it again)
and makes any other thread wait until the process ends, so one report is printed; it appends the
string at `thrownAt()` (null: none) and is written whole by `uncaughtWrite(text)`: a bounded flush
of stdout, then stderr straight to the OS, as a panic's line. The slot is a `ThreadLocal`
(std/lang/hooks/thrown_at.velt) on every target. A `TypeError` of one of lowering's checks that no
`catch` takes has no error object: `uncaughtFault(text)` reports it by its text (`TypeError: …`) the
same way, also where the check is in code many places share (a conversion out of `any`, a write's
slot), which has no location. The exit code is 1. That is said of the check, not of the program: a
read in a called function that has no way to give the error back ends so too, though a `catch`
stands around the call (#7702).

A panic (`panic(msg)`, and every check lowering emits that is no `TypeError`: an index out of range,
a division by zero) calls std's `panicExit(msg, flush)` (std/lang/hooks/panic.velt): it flushes
stdout (`flush` is false only in the writer's own code; the flush waits about two seconds at most
for a thread that holds the writer's lock), writes `panic: <msg>\n` to stderr straight to the OS,
past the writer's lock and buffers (stream 3, `STDERR_NOW`, std/lang/hooks/stdout.velt: another
thread blocked in a stdout write may hold the lock), and ends the process with `processExit(101)`; a
panic while that runs on the same thread exits with 101 at once. A member key naming a symbol shows
as `Symbol(desc)`, as Node's messages do, without its U+FFFF: lowering leaves it out of a message
known when compiling (`panic_lit`), std's `panicKeyText` out of a key known at run time. Since the
end is `processExit`'s, a panic ends as any exit does: with `VELT_RC_STATS=1` the debug runtime
prints its `rc stats:` line, and its quarantine check runs. In a program that calls `catchUnwind`
the panic calls `panicRaise` (docs/internals/design/unwinding.md) first, which calls `panicExit`
where no catch is running; with a catch running it writes the line the same way, after a flush that
waits for another thread's write about two seconds at most (`flushBounded`). The runtimes have no
panic entry; their own failures (a Rust panic inside them, an allocation they cannot make) print the
same way and exit 101 from Rust.

Division by zero: lowering emits a check that panics with message `division by zero`.
With source locations (`lower_with`), compiler-emitted panic messages end in
` at <path>:<line>:<col>` (e.g. `division by zero at examples/foo.velt:12:7`).

## Async, I/O, HTTP, sync helpers
See [rt_abi_async.md](rt_abi_async.md) (state-machine poll/drop protocol, `VeltFut`,
spawn/join, `Promise.all`, sleep/yield, fs/net/http/process, `VeltErr`/`IoResult`, refcounts,
mutex, hashing, the other string and byte-array functions).

## Byte arrays, number formatting, binary stdio
Declared in std (Velt signatures; `u8[]`/`string` are passed as in rt_abi_async.md, handles are
`u64`; `crates/velt_common/tests/std_externs.rs` checks that no runtime has to define them):
- `u8[]`: `Buffer.alloc`, `allocUnsafe`, `set`, `copy`, `copyWithin` and `slice` are Velt code
  (`std/lang/bytes/raw.velt`: generated code's array allocation, zeroed by `arrayZeroed`, and the
  C library's `memmove`), and so are searching (`indexOf`,
  `lastIndexOf`, `includes`), filling and concatenating (`std/lang/bytes/search.velt`,
  `copy.velt`) and XOR masking (`xorMask`) on SIMD vectors; UTF-8 validation (`utf8Valid`,
  `validPrefix`) is in `std/encoding/utf8.velt`.
- A range `[start, end)` as a string, so no slice is made (`u8[]`'s `utf8Slice`, an invalid
  sequence as U+FFFD, one per maximal invalid subpart) is Velt code
  (`std/lang/bytes/range_text.velt`, which the prelude calls by role, `bytes_range_text`, so it
  loads only where live code calls it): ASCII of up to 23 bytes as an inline string
  (`StrAsciiWords`), longer text checked in Velt (`std/encoding/utf8_run.velt`) with its UTF-16
  length counted and copied into std's builder (`strbufNew`, written in place and `commitBuilder`,
  or `pushU8s` with the length), which is the string.
  Writing a string's bytes and comparing them (`write`, `utf8Equals`) is Velt code that reads the
  string's bytes in place (intrinsics `StrByteAt`, `StrLoadU8x16`, `StrLoadPartialU8x16`).
  After `const n = strByteLen(s)` with a local `s`, in a function that is not async, a generator,
  generic or a constructor, `StrByteAt` of `s` in the rest of that block reads through a pointer
  worked out once, right after that statement, when the rest of the block reads a byte of `s` and
  is quiet (`lower/quiet.rs`, strict): nothing there can grow a builder or replace what `s` borrows
  (`lower/str_data.rs`).
- Numbers (`toFixed`, `toExponential`, `toPrecision` and `toString(radix)` are std's:
  velt/lang/number, velt/lang/hooks/number_digits):
  the math operations `velt_math_umulh(a: u64, b: u64): u64` (high 64 bits of the product),
  `velt_math_f64_bits(x: f64): u64` and `velt_math_bits_f64(b: u64): f64` (IEEE 754 bit
  casts, `x.toBits()` / `f64.fromBits(b)`; no runtime functions, "Math operations").
- Binary stdio: std's `stdoutWriteBytes(bytes: u8[])` (std/lang/hooks/stdout.velt; synchronous,
  ordered with `console.log`).
  Standard input is std code (rt_abi_async.md §14.4).
