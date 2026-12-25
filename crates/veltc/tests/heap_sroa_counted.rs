//! Short-lived counted objects kept in locals by `heap_sroa` (#1718), end to end: a debug
//! `velt`'s release builds, whose checking allocator counts every block and reports a use after
//! free or a double free. Debug builds do not optimize, so these are the runs that check the pass.
//! - Views made and dropped in a loop (`subarray`, `new DataView`) are not allocated: their
//!   counts, their buffer's counts and their drops stay, as locals, and every block balances.
//! - A view alive across a caught throw (unwinding through the cleanup pads), a view returned
//!   (its buffer outlives the page), and `using` objects whose dispose prints, in Node's order.
//! - An object a `WeakRef` holds stays on the heap: the weak table knows it by its address.
//! - Objects disposed of explicitly while another variable holds them are not allocated.
//!
//! Objects only LLVM would keep in locals (plain ones that don't escape) stay allocated here:
//! std's checking allocator is a call LLVM doesn't remove.

mod no_window;
#[allow(dead_code)] // its in-process `release_ir` and `values`
mod optimized_ir;
mod rc_stats;
mod test_dir;

use std::path::{Path, PathBuf};

const VIEWS: &str = r#"// Short-lived counted objects (#1718): views made and dropped in a loop, a view alive across a
// caught throw, a view's buffer outliving the page it came from, and objects with a dispose
// that has side effects. The leak check counts every block.

class Logged {
  name: string;
  constructor(name: string) {
    this.name = name;
  }
  [Symbol.dispose]() {
    console.log(`dispose ${this.name}`);
  }
}

function sumViews(page: Uint8Array, cells: number): number {
  let s = 0;
  for (let i = 0; i < cells; i++) {
    const body = page.subarray(i, i + 8);
    const dv = new DataView(body.buffer, body.byteOffset, body.byteLength);
    s += body[0] + dv.getUint16(1) + body.length;
  }
  return s;
}

function check(n: number): number {
  if (n > 5) {
    throw new RangeError(`too big: ${n}`);
  }
  return n;
}

function viewAcrossThrow(page: Uint8Array, at: number): string {
  const v = page.subarray(at, at + 4);
  try {
    return `${check(v[0]) + v.length}`;
  } catch (e) {
    return `${(e as Error).message} (${v.length})`;
  }
}

function lastView(): Uint8Array {
  const page = new Uint8Array(16);
  page[3] = 7;
  return page.subarray(2, 6);
}

function disposeOrder(): number {
  using a = new Logged("a");
  using b = new Logged("b");
  console.log(`body ${a.name}${b.name}`);
  return a.name.length + b.name.length;
}

function main() {
  const page = new Uint8Array(64);
  for (let i = 0; i < 64; i++) {
    page[i] = (i * 7) & 0xff;
  }
  console.log(sumViews(page, 40), sumViews(page, 0));
  console.log(viewAcrossThrow(page, 0), viewAcrossThrow(page, 1));
  const kept = lastView();
  console.log(kept.length, kept[1], kept.byteOffset, kept.buffer.byteLength);
  console.log(disposeOrder());
}
"#;

const WEAK: &str = r#"class Cell {
  v: number = 1;
  next: Cell | null = null;
}

function weakly(n: number): number {
  const c = new Cell();
  c.v = n;
  const w = new WeakRef(c);
  return (w.deref()?.v ?? 0) + c.v;
}

function cyclic(n: number): number {
  const c = new Cell();
  c.v = n;
  c.next = c;
  const r = c.next!.v;
  c.next = null;
  return r;
}

function main() {
  let s = 0;
  for (let i = 0; i < 10; i++) {
    s += weakly(i) + cyclic(i);
  }
  console.log(s);
}
"#;

/// A counted class whose object refers to itself for a while, and which the cycle collector doesn't
/// track, as its objects are a weak map's keys. (An object of a tracked class may join the
/// collector's set when a release leaves it shared, so it stays on the heap.)
const CYCLIC: &str = r#"class Cell {
  v: number = 1;
  next: Cell | null = null;
}

const seen = new WeakMap<Cell, number>();

function keyed(n: number): number {
  const c = new Cell();
  c.v = n;
  seen.set(c, n);
  return (seen.get(c) ?? 0) + c.v;
}

function cyclic(n: number): number {
  const c = new Cell();
  c.v = n;
  c.next = c;
  const r = c.next!.v;
  c.next = null;
  return r;
}

function main() {
  let s = 0;
  for (let i = 0; i < 10; i++) {
    s += keyed(i) + cyclic(i);
  }
  console.log(s);
}
"#;

fn std_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std")
}

/// `velt <args> main.velt` with `src`, its blocks checked and counted: (stdout, stderr).
fn velt(src: &str, args: &[&str]) -> (String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .arg("main.velt")
        .env("VELT_STD", std_dir())
        .env("VELT_RC_STATS", "1")
        .env("VELT_DEBUG_ALLOC", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&out.stdout), text(&out.stderr))
}

/// The `blocks=allocated/freed` of the runtime's report.
fn blocks(stderr: &str) -> (u64, u64) {
    let line = stderr
        .lines()
        .rfind(|l| l.starts_with("rc stats:"))
        .unwrap_or_else(|| panic!("no rc stats: {stderr}"));
    let at = line.find(" blocks=").expect("blocks") + " blocks=".len();
    let (a, f) = line[at..]
        .split(' ')
        .next()
        .unwrap()
        .split_once('/')
        .unwrap();
    (a.parse().unwrap(), f.parse().unwrap())
}

/// The blocks and heap strings of the runtime's report, allocated and freed
/// (`rc_stats::balance`).
fn balance(stderr: &str) -> (u64, u64) {
    let line = rc_stats::last_report(stderr).unwrap_or_else(|| panic!("no rc stats: {stderr}"));
    rc_stats::balance(line).unwrap_or_else(|| panic!("no block counts: {line}"))
}

#[test]
fn views_in_a_loop_are_not_allocated_and_every_block_is_freed() {
    let want = "1217048 0\n4 too big: 7 (4)\n4 7 2 16\nbody ab\ndispose b\ndispose a\n2\n";
    let (debug, debug_err) = velt(VIEWS, &["run"]);
    let (release, release_err) = velt(VIEWS, &["run", "--release"]);
    assert_eq!(debug, want, "{debug_err}");
    assert_eq!(release, want, "{release_err}");
    assert!(!release_err.contains("debug-alloc"), "{release_err}");
    let (made, _) = blocks(&release_err);
    let (all, freed) = balance(&release_err);
    assert_eq!(all, freed, "a block leaked: {release_err}");
    // Debug builds allocate both views of each of the 40 rounds (94 blocks); release builds
    // only the pages, the returned view and what the error paths make.
    let (debug_made, _) = blocks(&debug_err);
    assert!(debug_made >= 94, "{debug_err}");
    assert!(
        made <= 20,
        "views were allocated: {made} blocks\n{release_err}"
    );
}

#[test]
fn an_object_a_weak_ref_holds_stays_on_the_heap() {
    let (out, err) = velt(WEAK, &["run", "--release"]);
    assert_eq!(out, "135\n", "{err}");
    let (made, _) = blocks(&err);
    // `weakly`'s ten cells, and `cyclic`'s: behind the checking allocator a block is a call that
    // stays (rt_abi.md "Memory").
    assert_eq!(made, 20, "{err}");
    let (all, freed) = balance(&err);
    assert_eq!(all, freed, "{err}");
}

/// `cyclic`'s plain objects stay in locals, as before #1718, where nothing but the program's own
/// code sees the allocation: `velt_main` (with `keyed` and `cyclic` inlined) allocates `keyed`'s
/// cell only. Read from the optimized IR of a JS host's module, which never has std's checking
/// allocator, whose call LLVM keeps.
#[test]
fn cyclic_objects_are_not_allocated() {
    let Some(clang) = velt_codegen_llvm::find_clang() else {
        eprintln!("skipped: clang is not available");
        return;
    };
    let target = "wasm32-unknown-unknown";
    let (ir, err) = velt(
        CYCLIC,
        &["build", "--release", "--emit", "llvm", "--target", target],
    );
    assert!(ir.contains("define "), "{err}");
    let Some(ir) = optimized_ir::optimized(&clang, ir, target) else {
        eprintln!("skipped: clang has no WebAssembly target");
        return;
    };
    let at = ir.find("@velt_main(").expect("velt_main");
    let main = &ir[at..at + ir[at..].find("\n}").expect("its end")];
    let allocators = [
        "@velt_heap_alloc(",
        "heapAlloc",
        "@malloc(",
        "velt.heap.alloc",
    ];
    let allocs: Vec<&str> = (main.lines())
        .filter(|l| l.contains("call") && allocators.iter().any(|a| l.contains(a)))
        .collect();
    assert_eq!(allocs.len(), 1, "{allocs:#?}\n{main}");
}

/// Objects disposed of explicitly while another variable holds them (#4920): the hook runs at the
/// call and the object lives on with its class's `Disposed` table. Its last drop calls the drop
/// of the table it has directly (velt_vir glue/dispose_keeps.rs `drop_kept_exact`), so the
/// objects stay in locals; through the table they were all allocated (41 blocks).
const DISPOSED_HELD: &str = r#"class Res {
  n: number;
  constructor(n: number) {
    this.n = n;
  }
  [Symbol.dispose]() {
    total += this.n;
  }
}

let total = 0;

function main() {
  let seen = 0;
  for (let i = 0; i < 40; i++) {
    const r = new Res(i);
    const held = r;
    r[Symbol.dispose]();
    seen += held.n;
  }
  console.log(total, seen);
}
"#;

#[test]
fn objects_disposed_while_held_are_not_allocated() {
    let (out, err) = velt(DISPOSED_HELD, &["run", "--release"]);
    assert_eq!(out, "780 780\n", "{err}");
    let (made, _) = blocks(&err);
    assert!(
        made <= 5,
        "the objects were allocated: {made} blocks\n{err}"
    );
    let (all, freed) = balance(&err);
    assert_eq!(all, freed, "{err}");
}
