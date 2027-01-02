//! The text of a value throws by the parts of its type (lower/can_throw/texts.rs): a number that may
//! be `null` is no object, though the program has a `toString()` that throws and an `any`'s text.

use super::*;

const SRC: &str = "class Loud { toString(): string { if (Math.random() < 2) { throw new RangeError(\"text\"); } return \"loud\"; } }
type Tree = number | Tree[];
function maybe(x: number | null): number { return `${x}`.length; }
function either(x: number | string): number { return `${x}`.length; }
function list(x: (number | null)[]): number { return `${x}`.length; }
function nested(x: Tree): number { return String(x).length; }
function joined(x: (number | null)[]): number { return x.join(\"-\").length; }
function date(x: Date): number { return x.toISOString().length; }
function joinedLoud(x: Loud[]): number { return x.join().length; }
function show<T>(x: T): number { return `${x}`.length; }
function one(x: Loud): number { return `${x}`.length; }
function some(x: (Loud | null)[]): number { return `${x}`.length; }
function anything(x: any): number { return `${x}`.length; }
const z: any = Math.random() < 2 ? 1 : new Loud();
try {
  console.log(maybe(1), either(1), list([1]), nested([1, [2]]), joined([1, null]), date(new Date(0)));
  console.log(anything(z), one(new Loud()), some([new Loud()]), joinedLoud([new Loud()]), show(Symbol(\"s\")));
} catch { console.log(\"caught\"); }
";

#[test]
fn a_text_throws_by_the_parts_of_its_type() {
    let v = lower_src(SRC);
    let throws = |name: &str| {
        let of = format!("_V{}{name}", name.len());
        let mut found: Vec<_> = (v.funcs.iter())
            .filter(|f| f.symbol.starts_with(&of))
            .map(|f| (f.symbol.clone(), f.ret != vir::Ty::F64))
            .collect();
        assert!(!found.is_empty(), "no `{name}`:\n{v}");
        found.sort();
        found
    };
    for name in ["maybe", "either", "list", "nested", "joined"] {
        assert!(throws(name).iter().all(|f| !f.1), "{:?}", throws(name));
    }
    // (`date`: the `RangeError` of an invalid date leaves the function.)
    for name in ["one", "some", "anything", "joinedLoud", "show", "date"] {
        assert!(throws(name).iter().all(|f| f.1), "{:?}", throws(name));
    }
}
