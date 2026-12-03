//! The fields whose reads lowering tests (`hir::Program::unset_fields`, ctor_reads): a
//! constructor lets `this` escape (a method called on it) before assigning them, and only fields
//! whose slot holds no value before (a class instance, a `Map`, a function, or a type parameter
//! that lowering decides on).

mod common;

use common::programs::ok_src;
use velt_sema::hir::{Def, Program};

/// Whether field `field` of class `class` is in `Program::unset_fields`.
fn marked(p: &Program, class: &str, field: &str) -> bool {
    let (d, a) = (p.defs.iter().enumerate())
        .find_map(|(i, d)| match d {
            Def::Adt(a) if a.name.rsplit("::").next() == Some(class) => Some((i, a)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no class {class}"));
    let f = (a.fields.iter().position(|f| f.name == field))
        .unwrap_or_else(|| panic!("no field {class}.{field}"));
    p.unset_fields
        .contains(&(velt_sema::hir::DefId(d as u32), f as u32))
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
fn only_fields_this_escaped_before_without_a_value_are_marked() {
    let p = ok_src(SRC);
    assert!(
        marked(&p, "C", "box"),
        "`direct` is called before `box` is set"
    );
    assert!(marked(&p, "C", "m"), "and before `m`");
    for f in ["n", "c", "t"] {
        assert!(
            !marked(&p, "C", f),
            "a number, enum or tuple reads its zero: {f}"
        );
    }
    assert!(
        !marked(&p, "D", "box"),
        "`this` escapes after every assignment"
    );
    assert!(
        marked(&p, "G", "v"),
        "a type parameter, decided per instantiation"
    );
}
