//! The process statics' table (rt_abi.md "Process statics"): with std's checking allocator the
//! table, holding the release of the static atomics, is `heapEnd`'s argument, under the JIT as in
//! a linked program; without the checks there is none. The runtime is handed nothing.

use std::path::Path;

use crate::vir::{self, Callee, Const, Operand, Terminator};
use crate::LowerOptions;

const LINUX: &str = "x86_64-unknown-linux-gnu";

/// A program with a static atomic holding a reference, which it uses.
const HOLDS: &str = "interface Config {\n  name: string;\n}\n\n\
    const CURRENT = new Atomic<shared<Config> | null>(null);\n\n\
    function main() {\n  CURRENT.store(shared({ name: \"a\" }));\n  \
    console.log(CURRENT.load()?.name);\n}\n";

/// `HOLDS` lowered for Linux with the checking allocator (`heap_checks`, on a std loaded as a
/// debug runtime's builds load it) or for the JIT.
fn lower(heap_checks: bool, jit: bool) -> vir::Program {
    lower_source(HOLDS, heap_checks, jit)
}

/// `src` lowered as [`lower`] lowers `HOLDS`.
pub(super) fn lower_source(src: &str, heap_checks: bool, jit: bool) -> vir::Program {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sm = velt_common::SourceMap::new();
    let mut diags = vec![];
    // Spelled as the loader spells the files it reaches (c_wasi.rs `std_root`).
    let std = manifest.join("../../std");
    let std = std.canonicalize().unwrap_or(std);
    // No loader serves a module in the middle of the check, as velt dev's does: the JIT build's
    // demand is loaded up front (mutex_held.rs).
    let preload = match jit {
        true => vec!["std/lang/hooks/mutex_held".to_string()],
        false => vec![],
    };
    let opts = velt_loader::LoadOptions {
        std_root: Some(std.clone()),
        root_source: Some(src.to_string()),
        target: Some(LINUX.to_string()),
        debug_runtime: heap_checks,
        preload: &preload,
        ..Default::default()
    };
    let root = manifest.join("src/tests/main.velt");
    let loaded = velt_loader::load_program(&mut sm, &root, opts, &mut diags)
        .unwrap_or_else(|e| panic!("load: {e}"));
    assert!(diags.iter().all(|d| !d.is_error()), "load:\n{diags:#?}");
    let check = velt_sema::CheckOptions {
        jit,
        ..Default::default()
    };
    let (p, diags) = velt_sema::check_with(&loaded.modules, loaded.root, check);
    let p = p.unwrap_or_else(|| panic!("check:\n{diags:#?}"));
    let opts = LowerOptions {
        source_map: Some(&sm),
        std_root: Some(&std),
        target: Some(LINUX),
        heap_hooks: heap_checks,
        heap_checks,
        jit,
        ..Default::default()
    };
    let v = crate::lower_checked(&p, &opts).unwrap_or_else(|d| panic!("lower: {d:?}"));
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    v
}

/// In a program with a lock set, whose functions have a version for read mode (`_K`), the hooks
/// the optimizer finds by their symbol have only the plain one.
#[test]
fn the_hooks_found_by_symbol_have_one_version_beside_locks() {
    const LOCKED: &str = "class Box {
  items: number[][] = [[1]];
}
function main() {
  const rw = new RwLock(new Box());
  const n = rw.read((b) => b.items.length);
  const stop = [() => { process.exit(3); }];
  if (n > 5) stop[0]!();
  console.log(n);
}
";
    let v = lower_source(LOCKED, true, false);
    let has = |symbol: &str| v.funcs.iter().any(|f| f.symbol == symbol);
    // The lock set is there: some function has the version.
    assert!(v.funcs.iter().any(|f| f.symbol.ends_with("_K")));
    for hook in [
        velt_common::std_hook!(heap_alloc),
        velt_common::std_hook!(heap_free),
        velt_common::std_hook!(heap_exit),
        velt_common::std_hook!(process_exit),
    ] {
        let symbol = crate::mangle::mangle(hook);
        assert!(has(&symbol), "{hook}");
        assert!(!has(&format!("{symbol}_K")), "{hook}");
    }
}

/// The arguments of `velt_main`'s calls of the extern or function named `name`.
fn main_calls<'a>(v: &'a vir::Program, name: &str) -> Vec<&'a [Operand]> {
    let main = v.funcs.iter().find(|f| f.symbol == "velt_main").unwrap();
    let named = |c: &Callee| match c {
        Callee::Extern(e) => v.externs[e.0 as usize].symbol == name,
        Callee::Func(f) => v.funcs[f.0 as usize].symbol.contains(name),
        _ => false,
    };
    (main.blocks.iter())
        .filter_map(|b| match &b.term {
            Terminator::Call { callee, args, .. } if named(callee) => Some(&args[..]),
            _ => None,
        })
        .collect()
}

/// The end of a program collects where the program can tell: a ring holds something with a dispose, be it
/// of a class or of object types alone. (A leak-checked build, which a debug `velt` makes, always does.)
#[test]
fn the_end_collects_a_ring_that_holds_something_with_a_dispose() {
    fn object(held: &str) -> String {
        format!(
            "class Res {{ n = 1; {held} }}\n\
             type Props = {{ res: Res; on?: () => number }};\n\
             function main() {{\n  const p: Props = {{ res: new Res() }};\n  p.on = () => p.res.n;\n  \
             console.log(p.on());\n}}\n"
        )
    }
    fn class(held: &str) -> String {
        format!(
            "class Res {{ n = 1; {held} }}\n\
             class View {{ res = new Res(); on: () => number = () => 0; }}\n\
             function main() {{\n  const v = new View();\n  v.on = () => v.res.n;\n  \
             console.log(v.on());\n}}\n"
        )
    }
    let dispose = "[Symbol.dispose](): void { console.log(this.n); }";
    for source in [object as fn(&str) -> String, class] {
        for (held, collects) in [(dispose, 1), ("", 0)] {
            let v = lower_source(&source(held), false, false);
            let calls = main_calls(&v, "cyclesExit").len();
            assert_eq!(calls, collects, "{}", source(held));
        }
    }
}

/// Whether static `id` is a statics table whose release slot holds `_Gstatics_drop`.
fn holds_release(v: &vir::Program, id: vir::StaticId) -> bool {
    let s = &v.statics[id.0 as usize];
    s.relocs.iter().any(|(at, c)| {
        *at == 8 && matches!(c, Const::Func(f) if v.funcs[f.0 as usize].symbol == "_Gstatics_drop")
    })
}

/// `v`'s `velt_main` hands `heapEnd` the table, which holds the release, and nothing else
/// takes it.
fn hands_heap_end_the_table(v: &vir::Program) {
    assert!(main_calls(v, "velt_rt_statics").is_empty(), "{v}");
    let main = v.funcs.iter().find(|f| f.symbol == "velt_main").unwrap();
    // `heapEnd(code, table)`: the table's address is cast to `u64` before the call.
    let table = (main.blocks.iter())
        .flat_map(|b| &b.stmts)
        .find_map(|s| match s {
            vir::Stmt::Assign(_, vir::Rvalue::Cast(Operand::Const(Const::Static(id), _), _)) => {
                Some(*id)
            }
            _ => None,
        });
    let table = table.unwrap_or_else(|| panic!("no table cast in velt_main:\n{v}"));
    assert!(holds_release(v, table), "{v}");
    assert_eq!(main_calls(v, "heapEnd").len(), 1, "{v}");
}

#[test]
fn a_linked_program_hands_its_statics_table_to_heap_end_only() {
    hands_heap_end_the_table(&lower(true, false));
}

#[test]
fn a_program_without_the_checks_has_no_table() {
    for jit in [false, true] {
        let v = lower(false, jit);
        assert!(main_calls(&v, "velt_rt_statics").is_empty(), "{v}");
        assert!(!v.funcs.iter().any(|f| f.symbol == "_Gstatics_drop"), "{v}");
    }
}

/// velt dev's programs allocate through std's checking allocator in a debug velt, whose end
/// releases the static atomics' references before it counts leaks.
#[test]
fn the_jit_hands_its_statics_table_to_heap_end() {
    hands_heap_end_the_table(&lower(true, true));
}
