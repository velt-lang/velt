//! What functions ask is said by names that hold from build to build (#5249; velt_vir
//! lower/names.rs, `velt_sema::ModuleNames`): a function of a package or of the program itself
//! asks the same in a program in another folder, and after an edit elsewhere, and one that has
//! something else under the name gets another answer.
//!
//! Each test lowers two or more programs and compares: functions that asked the same must have the
//! same code (`wrong`), and enough of those that aren't std's must have asked the same.
//!
//! For a compiler that records (`velt_vir::RECORDS_ASKED`).
#![cfg(any(debug_assertions, feature = "asked"))]

mod asked_codes;
mod no_window;
mod test_dir;

use std::collections::BTreeSet;

use asked_codes::{add, add_from, wrong, Codes};

const SHAPES: &str = "\
export class Circle {
  constructor(public r: number, public label: string) {}
  area(): number { return Math.round(3 * this.r * this.r); }
  name(): string { return this.label + this.area(); }
}
export type Size = { w: number; h: number };
export function grow(s: Size, by: number): Size { return { w: s.w * by, h: s.h * by }; }
export function nth(xs: Circle[], i: number): Circle { return xs[i]; }
export function each(xs: Circle[], f: (c: Circle) => void): void { for (const x of xs) f(x); }
";

const MAIN: &str = "\
import { Circle, each, grow, nth } from \"./shapes\";
function count(xs: Circle[]): number { let n = 0; each(xs, (c) => { n += c.area(); }); return n; }
const all = [new Circle(1, \"a\"), new Circle(2, \"b\")];
function second(xs: Circle[], i: number): number { return nth(xs, i).area() + xs[i].r; }
console.log(second(all, 1), count(all), all.map((c) => c.name()).join(), grow({ w: 1, h: 2 }, 3).h);
";

/// The programs `files` (each a list of paths and contents, `main.velt` among them), lowered in a
/// folder each: what their functions asked, and the code.
fn lower(programs: &[&[(&str, String)]]) -> Codes {
    let dir = test_dir::TestDir::new();
    let mut codes = Codes::new();
    for (i, files) in programs.iter().enumerate() {
        let root = dir.path().join(format!("folder{i}"));
        for (name, text) in *files {
            let file = root.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let n = add(&root.join("main.velt"), &root, None, &mut codes);
        n.unwrap_or_else(|| panic!("program {i} does not build"));
    }
    codes
}

/// Is `symbol` a function whose name has `part` in it, of the last pass?
fn has(symbol: &str, part: &str) -> bool {
    symbol.contains(part) && !symbol.ends_with('\'')
}

/// The functions named with `part`, each with how many versions there are of it.
fn versions<'a>(codes: &'a Codes, part: &str) -> Vec<(&'a str, usize)> {
    let of = codes.keys().map(|(s, _)| s.as_str());
    let of: Vec<&str> = of.filter(|s| has(s, part)).collect();
    let names: BTreeSet<&str> = of.iter().copied().collect();
    (names.into_iter())
        .map(|n| (n, of.iter().filter(|s| **s == n).count()))
        .collect()
}

fn no_wrong(codes: &Codes) {
    assert_eq!(wrong(codes), Vec::<String>::new());
}

fn main_and(main: String, shapes: String) -> [(&'static str, String); 2] {
    [("main.velt", main), ("shapes.velt", shapes)]
}

/// The folder is no part of a name.
#[test]
fn a_program_in_another_folder_asks_the_same() {
    let program = main_and(MAIN.into(), SHAPES.into());
    let codes = lower(&[&program, &program]);
    no_wrong(&codes);
    for (part, least) in [("6shapes", 4), ("count", 2)] {
        let all = versions(&codes, part);
        assert!(
            all.len() >= least,
            "functions of `{part}` may be kept: {all:?}"
        );
        assert!(all.iter().all(|(_, n)| *n == 1), "{all:?}");
    }
}

/// An edit of the root file leaves the functions of the other as they are, and theirs move down
/// with the line: they are lowered again, as their code has their lines.
#[test]
fn an_edit_of_one_file_is_none_of_the_other() {
    let edited = MAIN.replace("const all", "const more = 1;\nconst all");
    let codes = lower(&[
        &main_and(MAIN.into(), SHAPES.into()),
        &main_and(edited, SHAPES.into()),
    ]);
    no_wrong(&codes);
    let all = versions(&codes, "6shapes");
    assert!(all.len() > 3 && all.iter().all(|(_, n)| *n == 1), "{all:?}");
}

/// A line before a class changes no answer about it: who only uses it is kept.
#[test]
fn a_line_before_a_class_is_no_change_of_it() {
    let moved = format!("// A comment.\n{SHAPES}");
    let codes = lower(&[
        &main_and(MAIN.into(), SHAPES.into()),
        &main_and(MAIN.into(), moved),
    ]);
    no_wrong(&codes);
    let glue: Vec<_> = (versions(&codes, "Circle").into_iter())
        .filter(|(s, _)| s.starts_with("_G"))
        .collect();
    assert!(
        !glue.is_empty() && glue.iter().all(|(_, n)| *n == 1),
        "{glue:?}"
    );
}

/// Files of one name and with other contents: each program has its own versions, where they say
/// something else.
#[test]
fn another_file_of_the_name_gets_other_answers() {
    let changes = [
        ("public r: number", "public r: f32"),
        ("3 * this.r", "4 * this.r"),
        (
            "public label: string",
            "public label: string, public more: number[] = []",
        ),
        ("w: number; h: number", "h: number; w: number"),
        ("w: number; h: number", "w: number; h: number; d?: string"),
        (
            "export class Circle {",
            "class Base { id: number = 1; }\nexport class Circle extends Base {",
        ),
    ];
    for (from, to) in changes {
        let mut other = SHAPES.replace(from, to);
        if to.contains("extends Base") {
            other = other.replace("string) {}", "string) { super(); }");
        }
        let codes = lower(&[
            &main_and(MAIN.into(), SHAPES.into()),
            &main_and(MAIN.into(), other),
        ]);
        let wrong = wrong(&codes);
        assert!(wrong.is_empty(), "`{from}` as `{to}`: {wrong:?}");
    }
}

/// The same file, with another type behind what it imports.
#[test]
fn a_type_behind_an_import_counts() {
    let uses = "import { Item } from \"./item\";\n\
        export function first(xs: Item[]): Item { return xs[0]; }\n\
        export function copy(x: Item): Item { const y = { ...x }; return y.id ? x : first([x]); }\n\
        export function text(x: Item): string { return JSON.stringify(x); }\n";
    let main =
        "import { copy, first, text } from \"./shapes\";\nimport { make } from \"./item\";\n\
        console.log(text(copy(first([make()]))));\n";
    let items = [
        "export type Item = { id: number };\nexport const make = (): Item => ({ id: 1 });\n",
        "export type Item = { id: string };\nexport const make = (): Item => ({ id: \"a\" });\n",
        "export type Item = { id: number; tags: string[] };\nexport const make = (): Item => ({ id: 1, tags: [] });\n",
        "export interface Item { id: number }\nexport const make = (): Item => ({ id: 1 });\n",
        "export class Item { id: number = 1; }\nexport const make = (): Item => new Item();\n",
        "export class Item { id: number = 1; toJSON(): string { return \"x\"; } }\nexport const make = (): Item => new Item();\n",
    ];
    let programs: Vec<[(&str, String); 3]> = (items.iter())
        .map(|i| {
            [
                ("main.velt", main.to_string()),
                ("shapes.velt", uses.to_string()),
                ("item.velt", i.to_string()),
            ]
        })
        .collect();
    let programs: Vec<&[(&str, String)]> = programs.iter().map(|p| p.as_slice()).collect();
    no_wrong(&lower(&programs));
}

/// A closure is called by its function and its number there: one put before it takes its name.
#[test]
fn a_closure_before_another_takes_its_name_and_not_its_code() {
    let main = "\
function run(f: () => number): number { return f(); }
function all(a: number, b: string): number {
  // HERE
  return run(() => a + 1) + run(() => b.length);
}
console.log(all(1, \"b\"));
";
    let more = main.replace("  // HERE\n", "  const x = run(() => a * 7);\n");
    let one = |main: String| [("main.velt", main)];
    let codes = lower(&[&one(main.into()), &one(more)]);
    no_wrong(&codes);
}

/// Where a file is, seen from the folder the build runs in, shows in the text of a panic and in debug
/// information: a program built from the folder above it has another answer, and other code, in the
/// functions that show it.
#[test]
fn the_path_of_a_file_is_an_answer() {
    let dir = test_dir::TestDir::new();
    let mut codes = Codes::new();
    for folder in ["one", "two"] {
        let root = dir.path().join(folder);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("shapes.velt"), SHAPES).unwrap();
        std::fs::write(root.join("main.velt"), MAIN).unwrap();
        let file = root.join("main.velt");
        add_from(dir.path(), &file, &root, None, &mut codes).expect("it builds");
    }
    no_wrong(&codes);
    let nth = versions(&codes, "3nth");
    assert!(
        !nth.is_empty() && nth.iter().all(|(_, n)| *n == 2),
        "{nth:?}"
    );
}

/// The line a C function is declared at is in the error for one that isn't there: who calls it asks.
#[test]
fn a_line_before_a_c_declaration_is_an_answer() {
    let main = "import { size } from \"sizes\";\nconsole.log(size(-3));\n";
    let manifest = "export const pkg: Package = {\n  name: \"app\", version: \"1.0.0\",\n  \
        dependencies: { sizes: { path: \"./sizes\" } }, allowNative: [\"sizes\"],\n};\n";
    let sizes =
        "export const pkg: Package = { name: \"sizes\", version: \"1.0.0\", native: { c: { c: { headers: [\"<stdlib.h>\"] } } } };\n";
    // The function stays where it is.
    let code = "export function size(n: i32): i32 {\n  // SAFETY: it reads its argument alone.\n  \
        return unsafe { abs(n) };\n}\ndeclare c(\"c\") function abs(n: i32): i32;\n";
    let program = |code: String| {
        [
            ("main.velt", main.to_string()),
            ("package.velt", manifest.to_string()),
            ("sizes/package.velt", sizes.to_string()),
            ("sizes/src/lib.velt", code),
        ]
    };
    let moved = code.replace("declare c", "// A comment.\ndeclare c");
    let codes = lower(&[&program(code.into()), &program(moved)]);
    no_wrong(&codes);
    let size = versions(&codes, "4size");
    assert!(
        !size.is_empty() && size.iter().all(|(_, n)| *n == 2),
        "{size:?}"
    );
}
