//! `deepEqual` compares a proxy through its traps (std/lang/hooks/proxy_equal.velt, #4274) only
//! in a program that makes a proxy (`stdUsed("proxy")`, which the `Proxy` constructor notes). A
//! program comparing `any` values without one compiles none of it: no `deepEqProxy`, no function
//! of `velt/lang/proxy`, and `equalDynamic` keeps borrowing its operands, as before the proxy
//! path existed (a review of #4295 found 227 functions grow to 828 when the hook's module was
//! demanded by the guarded call).

use std::path::Path;

use no_window::command;

mod no_window;
mod test_dir;

/// The VIR of `src`, built with `--emit vir`.
fn vir(dir: &Path, name: &str, src: &str) -> String {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit", "vir"])
        .arg(&file)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// The names of the functions in `vir`.
fn functions(vir: &str) -> Vec<&str> {
    vir.lines()
        .filter(|l| l.starts_with("fn#"))
        .filter_map(|l| l.split_whitespace().nth(2))
        .collect()
}

/// The parameter lines of `equalDynamic` in `vir`.
fn equal_dynamic_params(vir: &str) -> Vec<&str> {
    let mut lines = vir
        .lines()
        .skip_while(|l| !(l.starts_with("fn#") && l.contains("equalDynamic")));
    lines.next();
    lines
        .take_while(|l| l.trim_start().starts_with("param "))
        .collect()
}

const ANY_PAIRS: &str = "console.log(deepEqual({ a: 1 }, { a: 1 }));\n\
    const x: any = { a: [1, 2], m: new Map([[\"k\", 1]]) };\n\
    const y: any = { a: [1, 2], m: new Map([[\"k\", 1]]) };\n\
    console.log(deepEqual(x, y));\n";

#[test]
fn a_program_without_a_proxy_compiles_no_proxy_comparison() {
    let dir = test_dir::TestDir::new();
    let v = vir(dir.path(), "no_proxy", ANY_PAIRS);
    let fns = functions(&v);
    assert!(fns.iter().any(|f| f.contains("equalDynamic")), "{fns:?}");
    let proxy: Vec<&&str> = (fns.iter())
        .filter(|f| f.contains("deepEqProxy") || f.contains("P4langP5proxy"))
        .collect();
    assert!(proxy.is_empty(), "proxy code without a proxy: {proxy:?}");
    // Its operands stay borrowed (read-only), as with no proxy path at all.
    let params = equal_dynamic_params(&v);
    assert!(params.len() >= 3, "{params:?}");
    for p in &params[..2] {
        assert!(p.contains("readonly"), "{p}");
    }
}

#[test]
fn a_program_with_a_proxy_compares_through_the_traps() {
    let dir = test_dir::TestDir::new();
    let src =
        format!("{ANY_PAIRS}const p: any = new Proxy(x, {{}});\nconsole.log(deepEqual(p, y));\n");
    let fns = functions(&vir(dir.path(), "with_proxy", &src)).join(" ");
    assert!(fns.contains("deepEqProxy"), "{fns}");
}
