//! Only a program that can hold a bigint as `any` compiles the bigint side of the `any` operators
//! (std/lang/hooks/any_bigint.velt), and comparing one with a string brings no Unicode case mapping
//! (#4233). What decides is whether the `any` table of `BigInt` is built (velt_vir bigint_eq.rs
//! `ANY_BIGINT`), so every way a bigint gets into an `any` has to turn it on.

mod no_window;
mod test_dir;

/// The debug LLVM IR (nothing is inlined) of `src`, compiled as `main.velt`.
fn debug_ir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "llvm"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{src}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Is a function whose name holds one of `names` defined in `ir`?
fn defines(ir: &str, names: &[&str]) -> Option<String> {
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .find(|l| names.iter().any(|n| l.contains(n)))
        .map(str::to_string)
}

const BIG: [&str; 6] = [
    "anyBigNumber",
    "anyBigAdd",
    "anyBigCompare",
    "anyBigLooseEq",
    "bigCompare",
    "bigCompareText",
];
const CASE: [&str; 3] = ["mapWide", "withCase", "caseKind"];

/// Every operator whose hook can meet a bigint, on `any`s.
const OPERATORS: &str = "const t: any = \"12\";\nconst o: any = { valueOf: () => 3 };\n\
    console.log(o < 4, o > t, o <= t, o >= t, o == 3, t == 12, o + t, o - t, +o, Number(o));\n\
    console.log(typeof o === \"bigint\", JSON.stringify(o), `${o}`);\n";

#[test]
fn the_operators_of_any_carry_no_bigint_code_without_one() {
    let ir = debug_ir(OPERATORS);
    assert!(defines(&ir, &["anyRelational"]).is_some());
    assert_eq!(defines(&ir, &BIG), None);
    assert_eq!(defines(&ir, &CASE), None);
    for stop in [
        "Do not know how to serialize a BigInt",
        "Cannot convert a BigInt value to a number",
    ] {
        assert!(!ir.contains(stop), "{stop:?} in a program without a bigint");
    }
}

#[test]
fn a_typed_bigint_alone_brings_none_of_it() {
    let ir = debug_ir(&format!(
        "const b = BigInt(3);\nconsole.log(b + BigInt(4), b > BigInt(2));\n{OPERATORS}"
    ));
    assert_eq!(defines(&ir, &BIG), None);
}

#[test]
fn every_way_into_an_any_brings_it() {
    for source in [
        "const a: any = BigInt(3);",
        "const u: string | bigint = Math.random() < 2 ? BigInt(3) : \"x\";\nconst a: any = u;",
        "const u: bigint | undefined = Math.random() < 2 ? BigInt(3) : undefined;\nconst a: any = u;",
        "function box<T>(v: T): unknown {\n  return v;\n}\nconst a: any = box(BigInt(3));",
        "const r: any = { v: BigInt(3) };\nconst a: any = r.v;",
        "class C {\n  get v(): bigint {\n    return BigInt(3);\n  }\n}\nconst r: any = new C();\nconst a: any = r.v;",
        "class C {\n  v(): bigint {\n    return BigInt(3);\n  }\n}\nconst r: any = new C();\nconst a: any = r.v();",
        "const f: any = () => BigInt(3);\nconst a: any = f();",
        "const xs: any = [BigInt(3)];\nconst a: any = xs[0];",
        "const xs: any = [1, BigInt(3)] as [number, bigint];\nconst a: any = xs[1];",
        "const a: any = structuredClone({ v: BigInt(3) }).v;",
        "const m: any = new Map<string, bigint>([[\"k\", BigInt(3)]]);\nconst a: any = m.get(\"k\");",
        "const p: any = new Proxy({} as any, { get: () => BigInt(3) });\nconst a: any = p.v;",
        "let a: any = 0;\ntry {\n  throw new Error(\"big\", { cause: BigInt(3) });\n} catch (e) {\n  a = e.cause;\n}",
        "async function f(): Promise<bigint> {\n  return BigInt(3);\n}\nconst p: any = f();\nconst a: any = await p;",
        "const a: any = { valueOf: () => BigInt(3) };",
    ] {
        let ir = debug_ir(&format!("{source}\nconst t: any = \"2\";\nconsole.log(a < t);\n"));
        for name in ["anyBigCompare", "bigCompareText"] {
            assert!(defines(&ir, &[name]).is_some(), "no `{name}`:\n{source}");
        }
        assert_eq!(defines(&ir, &CASE), None, "{source}");
    }
}
