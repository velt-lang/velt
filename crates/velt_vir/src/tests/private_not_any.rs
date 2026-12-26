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

/// Links that methods returning `any` give out one after another are found together, not each in a
/// pass of the lowering, of which there are 8.
#[test]
fn a_chain_of_private_fields_takes_no_pass_for_each() {
    const LINKS: usize = 20;
    let mut src = String::new();
    for i in 0..=LINKS {
        src += &format!("interface I{i} {{ id(): number; t{i}?: number }}\n");
    }
    for i in (0..LINKS).rev() {
        let next = i + 1;
        src += &format!(
            "class C{i} implements I{i} {{ #x: I{next} = new C{next}(); \
             id(): number {{ return {i}; }} m{i}(): any {{ return this.#x; }} }}\n"
        );
    }
    src += &format!("class C{LINKS} implements I{LINKS} {{ id(): number {{ return 1; }} }}\n");
    let calls: String = (0..LINKS).map(|i| format!(".m{i}()")).collect();
    src += &format!(
        "const start: I0 = new C0();\nconst a: any = start;\nconsole.log(a.id(), a{calls}.id());\n"
    );
    let program = crate::lower(&check_src(&src));
    assert!(crate::verify(&program).is_ok());
    let slot =
        |f: &crate::vir::Function| f.symbol.starts_with("_Gany") && f.symbol.contains("3C20");
    assert!(
        program.funcs.iter().any(slot),
        "the last one is held as any"
    );
}
