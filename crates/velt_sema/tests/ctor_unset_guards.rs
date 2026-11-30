//! The test a constructor-called method makes before reading a field the constructor has not
//! assigned yet (`Intrinsic::FieldUnset`, ctor_reads.rs): only those reads, and every read of a
//! field `this` escaped before, get it, and only for fields whose slot holds no value before (a
//! class instance, a `Map`, a function, or a type parameter that lowering decides on).

mod common;

use common::hir_walk::calls;
use common::programs::ok_src;
use velt_sema::hir::{Callee, Def, ExprKind, Intrinsic, Lit, Program};

/// The number of `FieldUnset` tests in the method `class.method`.
fn guards(p: &Program, class: &str, method: &str) -> usize {
    let names: Vec<&str> = p
        .defs
        .iter()
        .filter_map(|d| match d {
            Def::Fn(f) => Some(f.name.as_str()),
            _ => None,
        })
        .collect();
    let f = p
        .defs
        .iter()
        .find_map(|d| match d {
            Def::Fn(f) if f.name.ends_with(&format!("{class}.{method}")) => Some(f),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no method {class}.{method} in {names:?}"));
    calls(f)
        .into_iter()
        .filter(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::FieldUnset)))
        .count()
}

const SRC: &str = "
enum Color { Red, Green }
class Box { v: number; constructor(v: number) { this.v = v; } }
class C {
  box: Box;
  m: Map<string, number>;
  n: number;
  c: Color;
  t: [number, number];
  constructor(first: boolean) {
    if (first) this.direct();
    if (first) this.zeros();
    this.n = 1;
    this.c = Color.Red;
    this.t = [0, 0];
    this.box = new Box(1);
    this.m = new Map();
    this.okAfter();
  }
  direct(): void { console.log(this.box.v, this.n); }
  zeros(): void { console.log(this.n, this.c, this.t[0]); }
  okAfter(): void { console.log(this.box.v, this.m.size); }
  okLaterCall(): void { console.log(this.box.v); }
}
class D {
  box: Box;
  constructor() { this.box = new Box(1); this.okAfter(); }
  okAfter(): void { console.log(this.box.v); }
}
class G<T> {
  v: T;
  constructor(x: T) { this.show(); this.v = x; }
  show(): void { console.log(this.v); }
}
function main() {
  const c = new C(false);
  c.okLaterCall();
  new D();
  new G<number>(0);
}
";

#[test]
fn only_reads_before_the_assignment_of_a_field_without_a_value_are_tested() {
    let p = ok_src(SRC);
    assert_eq!(
        guards(&p, "C", "direct"),
        1,
        "direct reads `box` before it is set"
    );
    assert_eq!(
        guards(&p, "C", "zeros"),
        0,
        "a number, enum or tuple reads its zero"
    );
    // `this` escapes before `box` and `m` are assigned (the call of `direct`): every read of
    // them outside the constructor's straight-line code is tested.
    assert_eq!(
        guards(&p, "C", "okAfter"),
        2,
        "`this` escaped before `box` and `m` were assigned"
    );
    assert_eq!(
        guards(&p, "C", "okLaterCall"),
        1,
        "`this` escaped before `box` was assigned"
    );
    assert_eq!(
        guards(&p, "D", "okAfter"),
        0,
        "`this` escapes after every assignment"
    );
    assert_eq!(
        guards(&p, "G", "show"),
        1,
        "a type parameter is tested, and lowering keeps the test only for a class, Map or function"
    );
}

/// The stop messages in the method `class.method`.
fn messages(p: &Program, class: &str, method: &str) -> Vec<String> {
    let f = p
        .defs
        .iter()
        .find_map(|d| match d {
            Def::Fn(f) if f.name.ends_with(&format!("{class}.{method}")) => Some(f),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no method {class}.{method}"));
    calls(f)
        .into_iter()
        .filter(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::Panic)))
        .filter_map(|(_, args)| match args.first().map(|a| &a.kind) {
            Some(ExprKind::Lit(Lit::Str(s))) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_field_passed_to_a_function_is_not_named_as_its_member() {
    let p = ok_src(
        "
class Box { v: string; constructor(v: string) { this.v = v; } }
function take(b: Box): number { return b.v.length; }
class U {
  box: Box;
  m: Map<string, number>;
  constructor() { this.go(); this.box = new Box(\"x\"); this.m = new Map(); }
  go(): void { console.log(take(this.box), this.m.size); }
}
function main() { new U(); }
",
    );
    assert_eq!(
        messages(&p, "U", "go"),
        vec![
            "TypeError: this.box is read before the constructor assigns it".to_string(),
            "TypeError: Cannot read properties of undefined (reading 'size')".to_string(),
        ]
    );
}
