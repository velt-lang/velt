//! The cleanup pad of a `Mutex.with` callback that took variables along (async_fn/sync.rs
//! `mutex_with`, #2438): an unwind out of the callback releases its environment, which holds what
//! it took along (references to objects the callback may have stored into the locked value),
//! before it unlocks, as the end of the `with` does. Released after the unlock, it changed counts
//! another thread holding the lock could change at once (#5077's review: blocks unbalanced, a
//! SIGSEGV now and then in `--release`, only under load, which is why the order is pinned here).

use crate::vir;

const SRC: &str = "import { catchPanic } from \"velt/task\";\n\
    class Item {\n  n: number = 0;\n}\n\
    class Db {\n  items: Item[] = [];\n}\n\
    function put(m: shared<Mutex<Db>>, k: number) {\n\
    \x20 const batch = [new Item(), new Item()];\n\
    \x20 m.with((d) => {\n\
    \x20   for (const x of batch) {\n      d.items.push(x);\n    }\n\
    \x20   if (k % 2 == 0) {\n      panic(\"full\");\n    }\n\
    \x20 });\n}\n\
    async function main() {\n\
    \x20 const m = shared(new Mutex<Db>(new Db()));\n\
    \x20 try {\n    await catchPanic(async () => {\n      put(m, 2);\n      return 0;\n    });\n\
    \x20 } catch (e) {\n    console.log(\"caught\");\n  }\n}\n";

/// The symbols of the functions the calls from block `b` on call, in order, until a block that
/// is not a call or a jump (the pad's end).
fn calls_from(f: &vir::Function, v: &vir::Program, mut b: vir::BlockId) -> Vec<String> {
    let mut out = vec![];
    for _ in 0..64 {
        match &f.blocks[b.0 as usize].term {
            vir::Terminator::Goto(n) => b = *n,
            vir::Terminator::Call { callee, next, .. } => {
                if let vir::Callee::Func(id) = callee {
                    out.push(v.funcs[id.0 as usize].symbol.clone());
                }
                b = *next;
            }
            _ => break,
        }
    }
    out
}

#[test]
fn a_callback_that_took_variables_along_is_released_before_the_unlock_on_an_unwind() {
    // A target whose calls get pads (Itanium unwinding; Windows x64 gives calls none).
    let target = "x86_64-unknown-linux-gnu";
    let p = super::std_src::check_src_for(SRC, Some(target));
    let opts = crate::LowerOptions {
        target: Some(target),
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    let put = super::user_fn(&v, "put");
    let pad = (put.blocks.iter())
        .find_map(|b| match &b.term {
            vir::Terminator::Call {
                callee: vir::Callee::Ptr(_),
                unwind,
                ..
            } => *unwind,
            _ => None,
        })
        .unwrap_or_else(|| panic!("the callback's call has a pad:\n{v}"));
    let calls = calls_from(put, &v, pad);
    let unlock = (calls.iter())
        .position(|s| s.contains("mutexUnlock"))
        .unwrap_or_else(|| panic!("the pad unlocks: {calls:?}\n{v}"));
    let env = (calls.iter())
        .position(|s| s.starts_with("_Gdrop"))
        .unwrap_or_else(|| panic!("the pad releases the environment: {calls:?}\n{v}"));
    assert!(
        env < unlock,
        "the environment is released before the unlock: {calls:?}\n{v}"
    );
}

const KEEPS: &str = "function half(n: number): number {\n\
    \x20 if (n % 2 != 0) {\n    panic(\"odd\");\n  }\n  return n / 2;\n}\n\
    function sum(n: number): number {\n\
    \x20 const xs = [n, n + 1];\n  return half(n) + xs.length;\n}\n";
const PLAIN: &str = "function main() {\n  console.log(sum(4));\n}\n";
const CATCHES: &str = "async function main() {\n\
    \x20 console.log(await catchPanic(async () => sum(4)));\n}\n";

/// `sum` of a program with `main` after it, on `target`: its code, and whether a call has a pad.
fn sum(main: &str, target: &str, pads: bool) -> (String, bool) {
    // (The import in both, on the first line: places are the same.)
    let src = format!("import {{ catchPanic }} from \"velt/task\";\n{KEEPS}{main}");
    // (With the places and std's root: on WebAssembly only std's own C calls lower.)
    let (p, sm) = super::c_wasi::check_for(&src, target);
    let std = super::c_wasi::std_root();
    let opts = crate::LowerOptions {
        source_map: Some(&sm),
        std_root: Some(&std),
        target: Some(target),
        pads,
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    let f = super::user_fn(&v, "sum");
    let padded = (f.blocks.iter())
        .any(|b| matches!(&b.term, vir::Terminator::Call { unwind, .. } if unwind.is_some()));
    // The functions it calls by name: a number is the program's own.
    let code = (f.blocks.iter())
        .map(|b| match &b.term {
            vir::Terminator::Call {
                callee: vir::Callee::Func(id),
                next,
                unwind,
                ..
            } => format!("{} {next:?} {unwind:?}", v.funcs[id.0 as usize].symbol),
            t => format!("{:?}", std::mem::discriminant(t)),
        })
        .collect::<Vec<_>>();
    (code.join("\n"), padded)
}

/// With `LowerOptions::pads` a function's code doesn't depend on whether its
/// program catches a panic (#5249). WebAssembly without exceptions has no pads either way.
#[test]
fn a_function_has_its_pads_whether_or_not_the_program_catches() {
    let native = "x86_64-unknown-linux-gnu";
    let (plain, padded) = sum(PLAIN, native, true);
    assert!(padded, "what `sum` holds has a pad:\n{plain}");
    assert_eq!(plain, sum(CATCHES, native, true).0);
    // Without it the program decides.
    assert!(!sum(PLAIN, native, false).1);
    assert!(sum(CATCHES, native, false).1);
    assert!(!sum(PLAIN, "wasm32-wasip1", true).1);
}
