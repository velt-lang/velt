//! `===` of an `any` and a typed string, boolean, symbol or number makes no heap box for the
//! typed operand (velt_vir `lower/any_eq.rs`, `any_strict_typed`).
//! `tests/golden/lang/any_typed_strict_eq.velt` checks the output.

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

const SOURCE: &str = r#"
import { noInline } from "velt/compiler";

@noInline
function isText(v: any): boolean {
  return v === "text";
}

@noInline
function isTrue(v: unknown): boolean {
  return true === v;
}

@noInline
function isNotSymbol(v: any, s: symbol): boolean {
  return v !== s;
}

@noInline
function isNumber(v: any, n: number): boolean {
  return v === n;
}

@noInline
function boxed(v: string): any {
  return v;
}

function main() {
  const v = boxed("text");
  console.log(isText(v), isTrue(v), isNotSymbol(v, Symbol.iterator), isNumber(v, 1));
}
"#;

/// The release VIR of the program above.
fn vir() -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let input = dir.path().join("typed.velt");
    std::fs::write(&input, SOURCE).expect("the program");
    let opts = BuildOptions {
        input,
        release: true,
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

fn function<'a>(vir: &'a str, name: &str) -> &'a str {
    let start = vir
        .find(&format!(" internal _V{}{name}(", name.len()))
        .unwrap_or_else(|| panic!("no function `{name}`"));
    let body = &vir[start..];
    &body[..body.find("\n}").expect("its end")]
}

#[test]
fn a_typed_operand_is_compared_without_a_box() {
    let vir = vir();
    for name in ["isText", "isTrue", "isNotSymbol", "isNumber"] {
        let f = function(&vir, name);
        assert!(!f.contains("heapAlloc"), "{name} allocates:\n{f}");
    }
    // The name the check looks for: making an `any` of a string allocates its box.
    let f = function(&vir, "boxed");
    assert!(f.contains("heapAlloc"), "boxed allocates nothing:\n{f}");
}
