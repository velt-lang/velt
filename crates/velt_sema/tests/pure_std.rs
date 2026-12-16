//! The std functions marked pure (velt_common `pure_std.rs`) name functions of std, and a module
//! constant one initializes is a value where the call's arguments pass the function's own checks,
//! and module state otherwise (velt_sema `body/pure_hooks.rs`).

mod common;

use common::programs::load_src;
use velt_common::pure_std::{module_of, PURE_STD};
use velt_sema::hir::Def;

/// `src` checked with every std body, its definitions' names.
fn checked_names(src: &str) -> Vec<String> {
    let l = load_src(src);
    let opts = velt_sema::CheckOptions {
        eager_std: true,
        ..Default::default()
    };
    let (p, d) = velt_sema::check_with(&l.modules, l.root, opts);
    assert!(
        d.iter().all(|d| !d.is_error()),
        "unexpected diagnostics:\n{}",
        l.render(&d)
    );
    (p.expect("a program").defs.iter())
        .filter_map(|d| match d {
            Def::Fn(f) => Some(f.name.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn every_std_function_marked_pure_is_a_function_of_std() {
    let mut src = imports();
    src.push_str(
        "function main() {\n  console.log((1.5).toFixed(1), \"a\".localeCompare(\"b\"));\n}\n",
    );
    let names = checked_names(&src);
    for p in PURE_STD {
        assert!(
            names.iter().any(|n| n == p.qualified),
            "no function `{}`",
            p.qualified
        );
    }
}

/// Whether module constant `name` of `src` is module state (a slot) in the checked program.
fn is_slot(src: &str, name: &str) -> bool {
    let l = load_src(&format!("{}{src}", imports()));
    let (p, d) = l.check();
    let p = p.unwrap_or_else(|| panic!("unexpected diagnostics:\n{}", l.render(&d)));
    let found = p.defs.iter().find_map(|d| match d {
        Def::Global(g) if g.name.ends_with(&format!("::{name}")) || g.name == name => {
            Some(g.is_slot)
        }
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no constant `{name}`"))
}

const CONSTANTS: &str = r#"const fixed = (12.5).toFixed(2);
const fixedDefault = (12.5).toFixed();
const fixedF32 = (0.5 as f32).toFixed(3);
const order = "b".localeCompare("a");
const tooMany = (1.5).toFixed(200);
const digits: i64 = 2;
const fromConstant = (1.5).toFixed(digits);

function wide(): string {
  return (1.5).toFixed(200);
}

function wideF32(): string {
  return (0.5 as f32).toFixed(200);
}

function narrow(): string {
  return (1.5).toFixed(2) + (0.5 as f32).toFixed(1);
}

const tooManyInCall = wide();
const tooManyInCallF32 = wideF32();
const inCall = narrow();

function main() {
  console.log(fixed, fixedDefault, fixedF32, order, tooMany, fromConstant);
  console.log(tooManyInCall, tooManyInCallF32, inCall);
}
"#;

/// `toFixed` with digits it accepts and `localeCompare` are values evaluated at each use; a
/// `toFixed` whose digits it may refuse (out of range, or not a literal) stays module state,
/// evaluated once at the module's start, where Node throws its `RangeError`. The same holds for
/// the calls inside a function the constant's initializer calls.
#[test]
fn a_constant_of_a_pure_std_call_is_a_value_when_its_arguments_pass() {
    for name in ["fixed", "fixedDefault", "fixedF32", "order", "inCall"] {
        assert!(!is_slot(CONSTANTS, name), "`{name}` is module state");
    }
    for name in [
        "tooMany",
        "fromConstant",
        "tooManyInCall",
        "tooManyInCallF32",
    ] {
        assert!(is_slot(CONSTANTS, name), "`{name}` is a value");
    }
}

/// Imports of the modules of [`PURE_STD`]: this test's loader doesn't add the globals that load
/// them for a program that mentions `toFixed` or `localeCompare`.
fn imports() -> String {
    let mut src = String::new();
    for p in PURE_STD {
        let rel = module_of(p.qualified)
            .strip_prefix("std/")
            .expect("a std path");
        src.push_str(&format!("import \"velt/{rel}\";\n"));
    }
    src
}
