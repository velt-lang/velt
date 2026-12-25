//! An `any` never gives out a private field of a standard library class nor an `#x`, so the type of
//! one is no type an `any` holds: a map's iterator held as `any` made slots for the walks behind it,
//! three classes and an interface for every type of map (#7196).

use super::std_src::check_src;

const ITERATORS: &str = r#"
class Inner { constructor(public n: number) {} }
interface Hidden { get(): Inner; }
class Impl implements Hidden { get(): Inner { return new Inner(1); } }
interface Shown { size(): number; }
class Own implements Shown {
  #hidden: Hidden = new Impl();
  size(): number { return this.#hidden.get().n; }
}
const m = new Map<string, number>([["a", 1]]);
const it: Iterator<string> = m.keys();
const held: any = it;
const s: Iterator<number> = new Set<number>([1]).values();
const more: any = s;
const own: Shown = new Own();
const third: any = own;
console.log(held.next().value, more.next().value, third.size());
"#;

#[test]
fn a_private_field_makes_no_any() {
    let hir = check_src(ITERATORS);
    let program = crate::lower(&hir);
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let slots = |of: &str| {
        let slot = |s: &&str| s.starts_with("_Gany") && s.contains(of);
        (program.funcs.iter())
            .map(|f| f.symbol.as_str())
            .filter(slot)
            .count()
    };
    assert!(
        slots("MapIterator") > 0 && slots("3Own") > 0,
        "the iterators are held as any"
    );
    for hidden in ["MapWalk", "KeyWalk", "4Impl", "Hidden"] {
        assert_eq!(slots(hidden), 0, "{hidden}");
    }
}
