//! A closure a `read` callback makes and only another closure of the callback calls (frame_envs.rs
//! `Found::called_here`) runs as the callback's own code, `Work::ReadOwn` (closure.rs
//! `closure_value`, `inner`), which knows the caller's array it captured: not the `Work::ByMode`
//! code of a closure that may outlive the callback, which asks the thread's mode at each call.
//! Both free what they take out of the caller's array, so only the code tells them apart (#3126).

use std::path::Path;

use velt_common::SourceMap;

use crate::vir;
use crate::LowerOptions;

/// `take` (the callback's second closure) is called only by `tw` (its third), which the
/// callback calls.
const SRC: &str = "function main() {\n  \
    const lock = new RwLock<{ items: number[] }>({ items: [1, 2] });\n  \
    const out: number[][] = [[1], [2], [3]];\n  let n = 0;\n  lock.read((x) => {\n    \
    const take = (): number => out.pop()!.length;\n    const tw = () => take() + take();\n    \
    n += tw() + x.items.length;\n  });\n  console.log(n, out.length);\n}\n";

/// `src` checked and lowered for the native target.
fn lower(src: &str) -> vir::Program {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let std = manifest.join("../../std");
    let mut sm = SourceMap::new();
    let mut diags = vec![];
    let opts = velt_loader::LoadOptions {
        std_root: Some(std.clone()),
        root_source: Some(src.to_string()),
        ..Default::default()
    };
    let root = manifest.join("src/tests/main.velt");
    let loaded = velt_loader::load_program(&mut sm, &root, opts, &mut diags)
        .unwrap_or_else(|e| panic!("load: {e}"));
    assert!(diags.iter().all(|d| !d.is_error()), "load:\n{diags:#?}");
    let check = velt_sema::CheckOptions::default();
    let (program, diags) = velt_sema::check_with(&loaded.modules, loaded.root, check);
    let program = program.unwrap_or_else(|| panic!("check:\n{diags:#?}"));
    let opts = LowerOptions {
        source_map: Some(&sm),
        std_root: Some(&std),
        ..Default::default()
    };
    crate::lower_checked(&program, &opts).unwrap_or_else(|ds| panic!("lower: {ds:#?}"))
}

/// The symbols of `main`'s closure number `k` (`{closure#k}` in a symbol: `_7bclosure_23k_7d`).
fn closure_fns(p: &vir::Program, k: u32) -> Vec<&str> {
    let name = format!("_V4mainN17_7bclosure_23{k}_7d_");
    (p.funcs.iter())
        .map(|f| f.symbol.as_str())
        .filter(|s| s.starts_with(&name))
        .collect()
}

#[test]
fn closure_called_by_a_called_closure_is_the_callbacks_own_code() {
    let p = lower(SRC);
    for k in [1, 2] {
        let fns = closure_fns(&p, k);
        assert!(
            fns.iter().any(|s| s.ends_with("_O")),
            "closure {k} has no ReadOwn instance: {fns:?}"
        );
        assert!(
            !fns.iter().any(|s| s.ends_with("_M")),
            "closure {k} asks the thread's mode at each call: {fns:?}"
        );
    }
}
