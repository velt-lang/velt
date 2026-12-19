//! `null` and `undefined` in an `any` cost no allocation (velt_vir `lower/nothing_box.rs`): a
//! comparison with the literal reads the tag of the value's table and calls nothing, and a
//! conversion, a copy and a container take the one immortal box.
//! `tests/golden/lang/any_nothing_box.velt` checks the output.

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

const SOURCE: &str = r#"
import { noInline } from "velt/compiler";

@noInline
function isNull(v: unknown): boolean {
  return v !== null;
}

@noInline
function isUndefined(v: any): boolean {
  return undefined === v;
}

@noInline
function isNothing(v: any): boolean {
  return v == null;
}

@noInline
function makeNull(): any {
  return null;
}

@noInline
function makeUndefined(): unknown {
  return undefined;
}

@noInline
function isText(v: any): boolean {
  return v === "text";
}

function main() {
  const v = makeNull();
  console.log(isNull(v), isUndefined(makeUndefined()), isNothing(v), isText(v));
}
"#;

/// The release VIR of the program above.
fn vir() -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let input = dir.path().join("nothings.velt");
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
fn nothings_in_an_any_allocate_nothing() {
    let vir = vir();
    for name in [
        "isNull",
        "isUndefined",
        "isNothing",
        "makeNull",
        "makeUndefined",
    ] {
        let f = function(&vir, name);
        assert!(!f.contains("call "), "{name} calls something:\n{f}");
    }
    // The check itself: a comparison with a string calls the string's `===`.
    let f = function(&vir, "isText");
    assert!(f.contains("call "), "isText calls nothing:\n{f}");
}
