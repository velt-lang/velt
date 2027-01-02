//! A module constant that nothing reads is left out of the program, with what only it calls, where
//! making its value does nothing else (#7647, velt_vir `module_state/unread.rs`); one whose
//! initializer does something is not.

mod no_window;
mod test_dir;

/// What the module `part` declares beside the constant.
const PART: &str = "function heavy(n: number): number { console.log(\"heavy\"); return n; }
function maker(): () => number { return () => heavy(2); }
function again(n: number): number { return n <= 0 ? 0 : again(n - 1); }
function looped(): () => number { for (let i = 0; i < 2; i++) {} return () => heavy(3); }
function thrower(n: number): () => number { if (n > 1) { throw new Error(\"no\"); } return () => heavy(4); }
let calls = 0;
function counted(): () => number { calls += 1; return () => heavy(5); }
class Made { n: number; constructor(n: number) { this.n = n; } run(): number { return heavy(this.n); } }
class Loud { n: number; constructor(n: number) { this.n = heavy(n); } }
class Held { n = 1; run(): number { return heavy(1); } [Symbol.dispose](): void { this.run(); } }
type Options = { name?: string; at?: i64; run?: () => number };
function part(run: () => number, options: Options = {}): () => number { return run; }
let lowest: i64 = 1;
function numbered(options: { name?: string; n: number } = { n: ++calls }): () => number { return () => heavy(options.n); }
export function used(): number { return 1; }
";

fn vir(part: &str, main: &str, units: bool) -> String {
    vir_in(&test_dir::TestDir::new(), part, main, units)
}

fn vir_in(dir: &test_dir::TestDir, part: &str, main: &str, units: bool) -> String {
    std::fs::write(dir.path().join("part.velt"), part).unwrap();
    std::fs::write(dir.path().join("main.velt"), main).unwrap();
    let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .env("VELT_BUILD_STAMP", "off");
    if units {
        cmd.env("VELT_UNITS", "2");
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Is a function whose name has `name` in the program?
fn has(vir: &str, name: &str) -> bool {
    (vir.lines()).any(|l| l.starts_with("fn#") && l.split('(').next().unwrap().contains(name))
}

const MAIN: &str = "import { used } from \"./part\";\nconsole.log(used());\n";

#[test]
fn a_constant_nothing_reads_is_left_out_with_what_it_calls() {
    for constant in [
        "export const unread = (): number => heavy(9);",
        "export const unread = async (): Promise<number> => heavy(9);",
        "export const unread = heavy;",
        "export const unread = maker();",
        "export const unread = [(): number => heavy(9)];",
        "export const unread = new Map<string, () => number>([[\"a\", () => heavy(9)]]);",
        "export const unread: Made[] = [new Made(1)];\nexport const other = () => unread[0].run();",
        "export let unread = (): number => heavy(9);",
        // What an object literal leaves out, and a negative number, do nothing.
        "export const unread = part(() => heavy(9));",
        "export const unread = part(() => heavy(9), { name: \"a\" });",
        "export const unread: Options[] = [{ at: -1, run: () => heavy(9) }];",
        // A module's pattern, and a function called where it is written.
        "export const [unread, other]: [() => number, number] = [() => heavy(9), 1];",
        "export const [unread, other] = [() => heavy(9), () => 1];",
        "export const { unread, other } = { unread: () => heavy(9), other: 1 };",
        "export const { a: { unread }, other } = { a: { unread: () => heavy(9) }, other: 1 };",
        "export const unread = (() => { const n = 1; return () => heavy(n); })();",
        // One read by one that is left out.
        "export const inner = (): number => heavy(9);\nexport const unread = (): number => inner();",
    ] {
        for units in [false, true] {
            let v = vir(&format!("{PART}{constant}\n"), MAIN, units);
            assert!(!has(&v, "heavy"), "{constant} (units: {units})");
            assert!(!has(&v, "_Gmodule_init"), "{constant} (units: {units})");
        }
    }
}

#[test]
fn a_constant_whose_making_does_something_stays() {
    for constant in [
        "export const unread = heavy(9);",
        "export const unread = [heavy(9)];",
        "export const unread = looped();",
        "export const unread = thrower(1);",
        "export const unread = counted();",
        "export const unread = new Loud(1);",
        "export const unread = { deep: again(3), run: () => heavy(9) };\nexport const same = unread;",
        // A default that counts, a field beside one left out that writes, and a number that may be too
        // small to be negated.
        "export const unread = numbered();",
        "export const unread: Options = { name: `${heavy(1)}`, run: () => 1 };",
        "export const unread: Options = { at: -lowest, run: () => heavy(9) };",
        "export const [unread, other]: [() => number, number] = [() => 1, heavy(9)];",
        "export const { unread, other = heavy(9) }: { unread: number; other?: number } = { unread: 1 };",
        "export const unread = (() => heavy(9))();",
        // A list that may be shorter than its pattern stops the program.
        "const some = [(): number => heavy(9)];\nexport const [unread, other] = some;",
        // Its dispose runs at exit where the program drops its module state.
        "export const unread: Held[] = [new Held()];",
        "class Sub extends Held {}\nexport const unread: Sub[] = [new Sub()];",
    ] {
        let v = vir(&format!("{PART}{constant}\n"), MAIN, false);
        assert!(has(&v, "heavy"), "{constant}");
        assert!(has(&v, "_Gmodule_init"), "{constant}");
    }
}

/// A C function may do anything. Only a package may declare one.
#[test]
fn a_constant_made_by_a_c_function_stays() {
    let part = "declare c(\"c\") function abs(n: i32): i32;
// SAFETY: `abs` reads its argument alone.
function fromLibc(): i32 { return unsafe { abs(1) }; }
export const unread = [fromLibc()];
export function used(): number { return 1; }
";
    let dir = test_dir::TestDir::new();
    let package = "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"p\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } } };
";
    std::fs::write(dir.path().join("package.velt"), package).unwrap();
    assert!(has(&vir_in(&dir, part, MAIN, false), "fromLibc"));
}

/// A chain of constants that only the one before reads, and the names of an `import *`.
#[test]
fn a_constant_read_stays_however_it_is_reached() {
    let part = "export const a = (): number => b() + 1;
const b = (): number => c.get(\"c\")!();
const c = new Map<string, () => number>([[\"c\", () => d[0].run()]]);
class Last { run(): number { return e(); } }
const d: Last[] = [new Last()];
const e = (): number => 41;
export const unread = (): number => gone();
const gone = (): number => a();
";
    let main = "import * as part from \"./part\";\nconsole.log(part.a());\n";
    for units in [false, true] {
        let v = vir(part, main, units);
        assert!(has(&v, "Last"), "units: {units}");
        assert!(!has(&v, "unread"), "units: {units}");
        assert!(!has(&v, "gone"), "units: {units}");
        for name in ["1a", "1b", "1c", "1e"] {
            assert!(
                has(&v, &format!("P4partN{name}N")) || has(&v, &format!("V4partN{name}N")),
                "{name}"
            );
        }
    }
}

/// What `part` declares in a program that makes a proxy of a `Seen`, which its main module uses.
const SEEN: &str = "function heavy(n: number): number { console.log(\"heavy\"); return n; }
class Theme { size: number = 1; }
export class Seen { size: number = 1; }
class Under extends Seen { more: number = 2; }
interface Sized { size: number }
function run(size: number): () => number { return () => heavy(size); }
function ofTheme(t: Theme): () => number { return run(t.size); }
function ofSeen(s: Seen): () => number { return run(s.size); }
function ofUnder(s: Under): () => number { return run(s.more); }
function ofAny<T extends Sized>(t: T): () => number { return run(t.size); }
export const theme = new Theme();
export const seen: Seen = new Proxy(new Seen() as any, {
  get(t: any, k: any): any { console.log(\"asked\"); return t[k]; },
}) as Seen;
const under = new Under();
export function used(): number { return seen.size; }
";

/// A field read asks a handler where its type may be a proxy's, and only there.
#[test]
fn beside_a_proxy_a_constant_that_reads_a_field_of_another_type_is_left_out() {
    for units in [false, true] {
        let v = vir(
            &format!("{SEEN}export const unread = ofTheme(theme);\n"),
            MAIN,
            units,
        );
        assert!(!has(&v, "heavy"), "units: {units}");
        for constant in ["ofSeen(seen)", "ofUnder(under)", "ofAny(seen)"] {
            let v = vir(
                &format!("{SEEN}export const unread = {constant};\n"),
                MAIN,
                units,
            );
            assert!(has(&v, "heavy"), "{constant} (units: {units})");
        }
    }
}

/// Which member of a union a value is, is asked of no proxy, whatever the union holds: a function with an
/// argument that may be a function or a name.
#[test]
fn beside_a_proxy_a_constant_that_asks_which_member_a_value_is_is_left_out() {
    let named = "function named<T>(make: (() => T) | string): () => T {
  const name = typeof make === \"string\" ? make : \"none\";
  return () => { if (typeof make === \"string\") { throw new Error(name); } return make(); };
}
function given(of: Seen | null): () => number { const n = of === null ? 1 : 2; return () => heavy(n); }
";
    for constant in [
        "named<number>(() => heavy(9))",
        "given(null)",
        "given(seen)",
    ] {
        for units in [false, true] {
            let part = format!("{SEEN}{named}export const unread = {constant};\n");
            let v = vir(&part, MAIN, units);
            assert!(!has(&v, "heavy"), "{constant} (units: {units})");
        }
    }
}
