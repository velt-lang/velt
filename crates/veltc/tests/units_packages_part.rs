//! A program that loads more of its packages than the unit on disk has (velt_sema `units::disk::part`, #7066):
//! two entries of a package, or two packages. It takes the unit with a part of their modules, and checks the
//! others with its own: it prints and reports what a whole-program build of it does.

mod no_window;
mod test_dir;
mod units_packages_ways;

use units_packages_ways::*;

const TAKES: &str = "modules of the program's packages: the others are checked with it";
const NONE: &str = "no unit on disk with the program's packages";

/// By units, where no check makes one.
const FINDS: How = How::Units {
    packages: "all",
    make: false,
};

/// Uses `lib/more` beside what [`APP`] does of `lib`.
fn uses_more(more: &str) -> String {
    format!("import {{ more }} from \"lib/more\";\n{more}{APP}console.log(more(3));\n")
}

const MORE: &str = "import { helper } from \"./helper\";
import { Square } from \"./lib\";

export function more(n: number): number {
  return new Square(helper(n)).area();
}
";

/// A program of its own directory, with std's unit on disk, which every check without a unit made for it needs.
fn project() -> test_dir::TestDir {
    let dir = test_dir::TestDir::new();
    write(dir.path(), "a", "n + 1", "console.log(\"std\");\n");
    assert!(run(dir.path(), ALL).said.contains("written to disk"));
    dir
}

fn put(dir: &std::path::Path, path: &str, text: &str) {
    std::fs::write(dir.join(path), text).unwrap();
}

#[test]
fn a_program_with_a_second_entry_takes_the_unit_of_the_first() {
    let dir = project();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    put(dir, "lib/src/more.velt", MORE);
    assert!(same(dir, ALL).said.contains("written to disk"));

    write(dir, "a", "n + 1", &uses_more(""));
    let part = same(dir, FINDS);
    assert_eq!(part.out, "a2 2 13\n16\n");
    assert!(
        part.said.contains(TAKES) && part.loaded == 1,
        "{}",
        part.said
    );

    // An error in the program and one in the module left outside are where a whole check has them.
    put(dir, "lib/src/more.velt", &MORE.replace("helper(n)", "\"\""));
    let refused = same(dir, FINDS);
    assert!(
        !refused.ok && refused.err.contains("more.velt"),
        "{}",
        refused.err
    );
    put(dir, "lib/src/more.velt", MORE);
    assert_eq!(same(dir, FINDS).out, part.out);

    // Another text of a module of the part, or another constant in it, is another package's.
    write(dir, "a", "n + 2", &uses_more(""));
    let edited = same(dir, FINDS);
    assert_eq!(edited.out, "a3 2 13\n25\n");
    assert!(edited.said.contains(NONE), "{}", edited.said);
    write(dir, "b", "n + 1", &uses_more(""));
    let defined = same(dir, FINDS);
    assert_eq!(defined.out, "b2 2 13\n16\n");
    assert!(defined.said.contains(NONE), "{}", defined.said);

    // The unit with all of them, once there is one.
    write(dir, "a", "n + 1", &uses_more(""));
    assert!(same(dir, ALL).said.contains("written to disk"));
    let all = same(dir, FINDS);
    assert_eq!(all.out, part.out);
    assert!(!all.said.contains(TAKES) && all.loaded == 1, "{}", all.said);
}

/// The top level of each module runs in the order the imports give, whichever of them are in the unit.
#[test]
fn modules_in_the_unit_and_outside_run_in_the_imports_order() {
    let dir = project();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    let says = |name: &str, text: &str| format!("console.log(\"{name}\");\n{text}");
    put(
        dir,
        "lib/src/more.velt",
        &says("more", &format!("import \"./first\";\n{MORE}")),
    );
    put(
        dir,
        "lib/src/first.velt",
        "console.log(\"first\");\nexport const one = 1;\n",
    );
    let helper = std::fs::read_to_string(dir.join("lib/src/helper.velt")).unwrap();
    put(dir, "lib/src/helper.velt", &says("helper", &helper));
    put(dir, "lib/src/lib.velt", &says("lib", LIB));
    assert_eq!(same(dir, ALL).out, "helper\nlib\na2 2 13\n");

    let text = |app: String| {
        app.replace(
            "function main() {}",
            "function main() {}\nconsole.log(\"app\");",
        )
    };
    for app in [
        uses_more(""),
        format!("{APP}import {{ more }} from \"lib/more\";\nconsole.log(more(3));\n"),
    ] {
        put(dir, "app/main.velt", &text(app));
        let part = same(dir, FINDS);
        assert!(part.said.contains(TAKES), "{}", part.said);
        assert!(
            part.out.starts_with("first\nhelper\nlib\nmore\napp\n")
                || part.out.starts_with("helper\nlib\nfirst\nmore\napp\n"),
            "{}",
            part.out
        );
    }
}

/// What the module left outside changes for those in the unit has the program checked over std's unit alone,
/// and the next check of it doesn't try again.
#[test]
fn a_module_outside_that_changes_the_part_has_it_left_out() {
    let cases = [
        // Found before anything is loaded.
        ("a brand", "export const KEY: unique symbol = Symbol(\"k\");\ninterface Cell {\n  v: number;\n}\nexport function mark(): Cell {\n  const cell: Cell = { v: 1 };\n  Object.defineProperty(cell, KEY, { value: true });\n  return cell;\n}\n", false),
        ("an interface of the unit's added to", "declare module \"./lib\" {\n  interface Shape {\n    more?: number;\n  }\n}\n", false),
        // Found by the check.
        ("a class of the unit's extended", "export class Cube extends Square {\n  override area(): number {\n    return super.area() * 6;\n  }\n}\n", true),
        ("an interface the unit calls through", "import type { Shape } from \"./lib\";\nexport class Dot implements Shape {\n  area(): number {\n    return 0;\n  }\n  grow(by: number) {}\n}\n", true),
    ];
    for (what, code, late) in cases {
        let dir = project();
        let dir = dir.path();
        write(dir, "a", "n + 1", APP);
        assert!(same(dir, ALL).said.contains("written to disk"));
        put(dir, "lib/src/more.velt", &format!("{MORE}{code}"));
        write(dir, "a", "n + 1", &uses_more(""));
        let ran = same(dir, FINDS);
        assert_eq!(ran.out, "a2 2 13\n16\n", "{what}: {}", ran.said);
        assert_eq!(ran.said.contains(TAKES), late, "{what}: {}", ran.said);
        let again = same(dir, FINDS);
        assert_eq!(again.out, ran.out);
        assert!(
            again.said.contains(NONE) && !again.said.contains(TAKES),
            "{what}: {}",
            again.said
        );
    }
}

/// Of several units that fit, the one with the most, whichever was made last; and of two packages each has
/// its own.
#[test]
fn the_unit_with_the_most_of_the_program_is_taken() {
    let dir = project();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    put(dir, "lib/src/more.velt", MORE);
    put(dir, "lib/src/last.velt", "export const last = 9;\n");
    let small = "import { helper } from \"lib/helper\";\nconsole.log(helper(1));\n";
    for (app, printed) in [(APP, "a2 2 13\n"), (small, "2\n")] {
        put(dir, "app/main.velt", app);
        let made = same(dir, ALL);
        assert!(
            made.out == printed && made.said.contains("written to disk"),
            "{}",
            made.said
        );
    }
    let all = format!(
        "{}import {{ last }} from \"lib/last\";\nconsole.log(last);\n",
        uses_more("")
    );
    put(dir, "app/main.velt", &all);
    let part = same(dir, FINDS);
    assert_eq!(part.out, "a2 2 13\n16\n9\n");
    assert!(
        part.said.contains(&format!("has 2 {TAKES}")),
        "{}",
        part.said
    );
}

/// Code generated for types of the part, of the module outside and of the program: with the part, with the unit of all, and
/// with the part again, over one build cache, each instance is there once and the program is the whole build's.
#[test]
fn generated_code_is_made_for_the_part_and_for_what_is_outside() {
    let read = "export type Point = { x: number; y: number };
export function readPoint(text: string): Point {
  return JSON.parse<Point>(text);
}
";
    let lines = "import { Point, readPoint } from \"./lib\";
export type Line = { from: Point; to: Point; name?: string };
export function readLine(text: string): Line {
  return JSON.parse<Line>(text);
}
export function more(n: number): number {
  return readPoint(`{\"x\":${n},\"y\":1}`).x;
}
";
    let app = "import { Point, readPoint } from \"lib\";
import { more, readLine } from \"lib/more\";

type Own = { points: Point[] };
const p = readPoint('{\"x\":1,\"y\":2}');
const line = readLine(JSON.stringify({ from: p, to: { x: 3, y: 4 } }));
const own = JSON.parse<Own>(JSON.stringify({ points: [line.from, line.to] }));
console.log(JSON.stringify(own), more(5), JSON.stringify(line));
try {
  readLine('{\"from\":{\"x\":1}}');
} catch (e) {
  console.log(`${e}`);
}
";
    let dir = project();
    let dir = dir.path();
    let first =
        "import { readPoint } from \"lib\";\nconsole.log(readPoint('{\"x\":1,\"y\":2}').y);\n";
    write(dir, "a", "n + 1", first);
    put(dir, "lib/src/lib.velt", &format!("{LIB}{read}"));
    put(dir, "lib/src/more.velt", lines);
    assert_eq!(same(dir, ALL).out, "2\n");
    let part_alone = units(dir);

    put(dir, "app/main.velt", app);
    let part = same(dir, FINDS);
    assert!(part.said.contains(TAKES), "{}", part.said);
    let printed = "{\"points\":[{\"x\":1,\"y\":2},{\"x\":3,\"y\":4}]} 5 {\"from\":{\"x\":1,\"y\":2},\"to\":{\"x\":3,\"y\":4}}\n";
    assert!(part.out.starts_with(printed), "{}", part.out);
    assert_eq!(part.out.lines().count(), 2, "{}", part.out);

    assert_eq!(same(dir, ALL).out, part.out);
    let all = same(dir, FINDS);
    assert!(!all.said.contains(TAKES) && all.loaded == 1, "{}", all.said);
    for (name, _) in units(dir).iter().filter(|u| !part_alone.contains(u)) {
        std::fs::remove_file(dir.join("units").join(name)).unwrap();
    }
    let again = same(dir, FINDS);
    assert!(again.said.contains(TAKES), "{}", again.said);
    assert_eq!(again.out, part.out);
}
