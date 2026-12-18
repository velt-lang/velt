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
                callee: vir::Callee::Ptr { .. },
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
