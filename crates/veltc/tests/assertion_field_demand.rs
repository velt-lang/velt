//! A field read of a union value asserted to an object type, `(v as Pt).n`, reads the field of
//! the class the value is an instance of (sema `cast_member.rs`): a program that uses no `any`
//! gets none of its code, nor of `Proxy`'s views. Nor does an assertion to a member that no
//! other member's value fits.

mod no_window;
mod test_dir;

const READ: &str = "interface Loud { cry(): string }
interface Pt { n: number }
class Both implements Loud {
  n = 4;
  cry(): string { return \"b\"; }
}
const v: (Loud | Pt)[] = [new Both(), { n: 1 }];
console.log((v[0] as Pt).n, (v[1] as Pt).n);
";

#[test]
fn a_field_read_of_an_assertion_brings_in_no_any() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), READ).unwrap();
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .env("VELT_BUILD_CACHE", "off");
    let out = c.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let vir = String::from_utf8_lossy(&out.stdout);
    assert!(vir.contains("Both"), "{vir}");
    for name in ["Proxy", "anyHasOwn"] {
        assert!(!vir.contains(name), "the program has `{name}`");
    }
}

const UNRELATED: &str = "interface A { kind: \"a\"; x: number }
interface B { kind: \"b\"; y: string }
class C { z = 1; }
type U = A | B | C | string | number[];
function make(n: number): U {
  if (n === 0) return { kind: \"a\", x: 1 };
  if (n === 1) return new C();
  return [n];
}
const a = make(0) as A;
const c = make(1) as C;
const xs = make(2) as number[];
console.log(a.x, c.z, xs.length);
";

/// A member no other member's value fits is asserted with no conversion through `any`
/// (sema `assertion_fits.rs`).
#[test]
fn an_assertion_no_other_member_fits_brings_in_no_any() {
    let vir = vir_of(UNRELATED);
    for name in ["Proxy", "anyHasOwn", "ArrayView", "RecordView"] {
        assert!(!vir.contains(name), "the program has `{name}`");
    }
}

/// `Cfg` fits the record; the program makes none where `other` is empty.
fn with_fitting_member(other: &str) -> String {
    vir_of(&format!(
        "interface Cfg {{ host: string }}
function host(u: Cfg | Record<string, string>): string {{
  return (u as Record<string, string>)[\"host\"];
}}
const r: Record<string, string> = {{ host: \"h\" }};
{other}
console.log(host(r));
"
    ))
}

/// The arm for a value held by another member is there only in a program that makes one
/// (sema `fits_made.rs`): it makes the asserted type one whose reads test for a view.
#[test]
fn an_arm_for_a_member_the_program_never_makes_is_left_out() {
    let without = with_fitting_member("");
    let record = with_fitting_member("const c: Cfg = { host: \"c\" }; console.log(host(c));");
    assert!(record.contains("recordView"), "the arm is there");
    assert!(!without.contains("recordView"), "the arm was left in");
}

fn vir_of(program: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), program).unwrap();
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .env("VELT_BUILD_CACHE", "off");
    let out = c.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}
