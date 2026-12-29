//! A read of an `any` as what a test before it found can't fail where nothing assigns the variable
//! (`hir::Program::tested_reads`), nor can what only looks at an `any`.

use super::*;

const SRC: &str = "class Shape { size = 1; }
function text(v: unknown): number { if (typeof v === \"string\") { return v.length; } return 0; }
function twice(v: any): number { if (typeof v === \"number\") { return v * 2; } return 0; }
function flag(v: unknown): number { return typeof v === \"boolean\" && v ? 1 : 0; }
function shape(v: unknown): number { if (v instanceof Shape) { return v.size; } return 0; }
function written(v: unknown): number { if (typeof v === \"string\") { return (v as string).length; } return 0; }
function within(v: unknown): number { if (typeof v === \"string\") { return [1, 2].map((n) => n + v.length)[0]; } return 0; }
function isText(x: unknown): x is string { return x !== undefined; }
function believed(v: unknown): number { if (isText(v)) { return v.length; } return 0; }
function untested(v: unknown): number { return (v as string).length; }
function assigned(from: unknown): number {
  let v: any = from;
  const change = (): void => { v = 1; };
  if (typeof v === \"string\") { change(); return v.length; }
  return 0;
}
function same(v: unknown): number { return Object.is(v, 1) ? 1 : 2; }
function nan(v: any): number { return Number.isNaN(v) ? 1 : 2; }
function whole(v: any): number { return Number.isInteger(v) ? 1 : 2; }
function none(v: any): number { return v == null ? 1 : 2; }
function either(v: any): number { return (v ?? 1) === 1 ? 1 : 2; }
try {
  for (const v of [\"a\", 1, true, new Shape()] as unknown[]) {
    console.log(text(v), twice(v), flag(v), shape(v), written(v), within(v), same(v), nan(v), whole(v), none(v), either(v));
    console.log(assigned(v), believed(v), untested(v));
  }
} catch { console.log(\"caught\"); }
";

#[test]
fn a_tested_value_is_read_without_an_error() {
    let v = lower_src(SRC);
    let throws = |name: &str| {
        let symbol = format!("_V{}{name}", name.len());
        let f = v.funcs.iter().find(|f| f.symbol == symbol);
        f.unwrap_or_else(|| panic!("no `{name}`:\n{v}")).ret != vir::Ty::F64
    };
    let quiet = ["text", "twice", "flag", "shape", "written", "within"];
    let looks = ["same", "nan", "whole", "none", "either"];
    let loud: Vec<_> = quiet.iter().chain(&looks).filter(|n| throws(n)).collect();
    assert!(loud.is_empty(), "{loud:?} throw");
    for name in ["untested", "assigned", "believed"] {
        assert!(throws(name), "{name}");
    }
}
