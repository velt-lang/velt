//! More ways a program and a package of it meet, with the package in std's unit: as in a whole check
//! (units_packages.rs has what the unit is and serves).

use std::path::Path;

mod no_window;
mod test_dir;
mod units_packages_ways;

use units_packages_ways::*;

/// A package that writes to a record, which an object of the program refuses.
#[test]
fn an_object_that_refuses_a_package_s_write_does_by_units_too() {
    let why = Some("it has records that refuse a write");
    check_programs("records", &[("rec", why)]);
}

/// A package's call whose argument may be `undefined` takes the default of the method that runs. The
/// call holds the package's own, so a program that gives another has its packages checked with it.
#[test]
fn a_package_s_argument_that_may_be_undefined_takes_the_override_s_default() {
    let programs = [
        ("other", Some("it gives a method of one another default")),
        ("same", EXTENDS),
        // Refused whole: the package calls the method that is overridden.
        ("generic", EXTENDS),
    ];
    check_programs("maybe", &programs);
}

/// A package's function reads a field on both sides of a call through an interface, which the
/// program's method changes it in: the function doesn't promise that its parameter stays as it is,
/// and an optimized build reads the field again.
#[test]
fn a_method_through_a_package_s_interface_may_change_its_object() {
    check_programs("meter", &[("main", IMPLEMENTS)]);
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/units_packages_programs/meter");
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let app = std::fs::read_to_string(from.join("main.velt")).unwrap();
    write(dir, "a", "n", &app);
    std::fs::copy(from.join("lib.velt"), dir.join("lib/src/lib.velt")).unwrap();
    for how in [How::Whole, ALL] {
        let ran = run_as(dir, how, &["run", "--release", "main.velt"]);
        assert_eq!(ran.out, "0,2,4 4 4,7,10;10 10\n", "{}", ran.said);
    }
}

/// A field whose type is found from its initializer, in a class of a package.
#[test]
fn a_package_s_field_without_a_written_type_has_the_one_it_is_given() {
    let why = Some("one of them has fields without a written type");
    check_programs("fields", &[("read", why), ("given", why)]);
}

/// A package's generic functions write what they are given as JSON: a `toJSON` or a getter of the
/// program's that throws is caught where the function is called, as in Node, with the package's bodies
/// from the unit. The functions were checked before there was such a type, so each says it asked.
#[test]
fn what_a_program_s_objects_throw_as_json_leaves_a_package_s_function() {
    let names = ["classes", "getters", "quiet", "uncaught"];
    check_programs("json", &names.map(|n| (n, None)));
}

/// Object types that a package and the program both have, where the program's objects have more
/// properties: none is lost, and what is refused whole is refused by units.
#[test]
fn objects_of_a_type_a_package_has_too_keep_their_properties() {
    let programs = [
        ("any", VIEWS),
        ("generic", Some("it leaves out a spread's field")),
        ("refused", Some("it has errors")),
        ("extended", Some("it has errors")),
        ("listed", Some("it extends a package's object type")),
    ];
    check_programs("shapes", &programs);
}

/// A program that has an object type's values copied to a package's type is refused for a write to that
/// field in the package, in a function nobody calls too.
#[test]
fn a_package_s_uncalled_function_counts_as_a_whole_check_counts_it() {
    let programs = [
        ("called", Some("it has errors")),
        ("uncalled", Some("it has errors")),
    ];
    check_programs("copies", &programs);
}

/// A package's top-level statements run once, before the program's, and not at all for a program that
/// takes only its types.
#[test]
fn a_package_s_top_level_statements_run_once() {
    check_programs("starts", &[("once", None), ("types", None)]);
}

/// A record cast to an object type that a package's functions take: a view of it, or an object built
/// from its entries.
#[test]
fn a_record_cast_to_a_package_s_type_is_what_it_is_whole() {
    let programs = [
        ("built", Some("it builds an object of a record's entries")),
        ("viewed", VIEWS),
    ];
    check_programs("entries", &programs);
}

/// Keys an object has that its type lacks: given by the package, whose unit keeps which objects it
/// gives one, and given by the program to objects whose values the package lists.
#[test]
fn keys_a_type_lacks_are_there_for_a_package_and_from_one() {
    check_programs("keys", &[("marked", None)]);
    check_programs("values", &[("plain", None), ("more", None)]);
}

/// A package calls a static member through the `constructor` of an `any`.
#[test]
fn a_package_reaches_the_static_members_of_a_value_s_class() {
    let why = Some("it reaches a class's static members through an `any`");
    check_programs("statics", &[("reached", why)]);
}

/// The program and the package only compare the class of a value; another package gives it away, and is
/// checked with the program then.
#[test]
fn a_package_that_only_compares_the_class_of_a_value_stays_in_the_unit() {
    check_programs("statics_compared", &[("compared", None)]);
    refuse_programs("statics_given", &["given"]);
}

/// A package's generic function casts parsed data to the list, or the record of lists, that the program
/// calls it for: only the program's call says that it is one (#8169).
#[test]
fn a_package_s_generic_loader_gives_the_program_its_rows() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/units_packages_programs/loads");
    for (program, prints) in [("rows", "4,5\n"), ("groups", "6\n")] {
        let dir = test_dir::TestDir::new();
        let dir = dir.path();
        let app = std::fs::read_to_string(from.join(format!("{program}.velt"))).unwrap();
        write(dir, "a", "n", &app);
        std::fs::copy(from.join("lib.velt"), dir.join("lib/src/lib.velt")).unwrap();
        for how in [How::Whole, ALL, How::Over] {
            let ran = run_as(dir, how, &["run", "main.velt"]);
            assert_eq!(ran.out, prints, "{program}: {}", ran.said);
        }
    }
}

/// Small programs with a package each, by what was wrong of it by units once.
#[test]
fn programs_that_differed_by_units_do_what_they_do_whole() {
    for (folder, why) in [
        ("e3", CONVERTS),
        ("r10", STORES),
        ("r11", STORES),
        ("r12", STORES),
        ("r13", STORES),
        ("r8", STORES),
        ("r9", STORES),
        ("s2", PROXIES),
        ("s4", EXTENDS),
        ("t1", EXTENDS),
        ("t10", PROXIES),
        ("t11", IMPLEMENTS),
        ("t12", None),
        ("t2", EXTENDS),
        ("t3", EXTENDS),
        ("t4", EXTENDS),
        ("t5", EXTENDS),
        ("t6", EXTENDS),
        ("t7", EXTENDS),
        ("t8", EXTENDS),
        ("t9", PROXIES),
    ] {
        check_programs(&format!("review/{folder}"), &[("main", why)]);
    }
}

/// Fields without a written type whose types are a package's, of the unit, and the program's own:
/// both are found again by name in the next round.
#[test]
fn an_inferred_field_has_a_type_of_a_package_or_of_the_program() {
    let app = APP.replace("import { ", "import { Box, Shape, ").replace(
        "// Never called",
        r#"function boxed(n: number): Box {
  const b = new Box();
  b.n = n;
  return b;
}
function square(side: number): Square {
  return new Square(side);
}
function shapes(): Shape[] {
  return [square(3)];
}
class Side {
  constructor(public n: number) {}
  area(): number {
    return this.n * this.n;
  }
}
function side(n: number): Side {
  return new Side(n);
}
class Table {
  box = boxed(4);
  own = side(5);
  all = shapes();
}
const t = new Table();
console.log(t.box.n, t.own.area(), total(t.all));

// Never called"#,
    );
    let dir = test_dir::TestDir::new();
    write(dir.path(), "a", "n + 1", &app);
    for loaded in [false, true] {
        let ran = same(dir.path(), ALL);
        assert!(ran.ok && (ran.loaded > 0) == loaded, "{}", ran.said);
        assert_eq!(ran.out, "4 25 16\na2 2 13\n");
    }
}

/// A package's functions write, add and serialize objects of its class, of which the program has
/// subclasses that change how: what their bodies found of the package alone is asked again.
const BASE: &str = r#"export class D {
  constructor(public n: number) {}
}
export function concat(d: D): string {
  return "" + d;
}
export function shown(d: D): string {
  return `${d}`;
}
export function all<T>(ds: T[]): string {
  return `${ds}`;
}
export function read(d: D): string {
  try {
    return "read " + d.n;
  } catch (e) {
    return "caught " + String(e);
  }
}
export function json(ds: D[]): string {
  try {
    return JSON.stringify(ds);
  } catch (e) {
    return "caught " + String(e);
  }
}
"#;

/// Programs over [`BASE`], what they print, as Node does, and why their packages are checked with
/// them.
const SUBCLASSES: [(&str, &str, Option<&str>); 4] = [
    (
        "class E extends D {\n  valueOf(): number {\n    return this.n;\n  }\n}\n\
         console.log(concat(new E(4)), concat(new D(1)));\n",
        "4 [object Object]\n",
        EXTENDS,
    ),
    (
        "class E extends D {\n  [Symbol.toPrimitive](hint: string): string {\n    return hint + this.n;\n  }\n}\n\
         console.log(concat(new E(4)), shown(new E(5)), all<D>([new E(6)]));\n",
        "default4 string5 string6\n",
        EXTENDS,
    ),
    (
        "class E extends D {\n  toJSON(): number {\n    if (this.n > 1) {\n      throw new RangeError(\"n\");\n    }\n    return 7;\n  }\n}\n\
         console.log(json([new E(1)]), json([new E(2)]));\n",
        "[7] caught RangeError: n\n",
        EXTENDS,
    ),
    (
        "const p = new Proxy(new D(1), {\n  get(t: any, k: any): any {\n    throw new RangeError(\"g\");\n  },\n}) as D;\n\
         console.log(read(p), read(new D(2)));\n",
        "caught RangeError: g read 2\n",
        PROXIES,
    ),
];

#[test]
fn a_package_s_bodies_know_the_methods_the_program_s_subclasses_declare() {
    let mut wrong = String::new();
    for (app, prints, why) in SUBCLASSES {
        let dir = test_dir::TestDir::new();
        let app = format!("import {{ all, concat, D, json, read, shown }} from \"lib\";\n{app}");
        write(dir.path(), "a", "n", &app);
        std::fs::write(dir.path().join("lib/src/lib.velt"), BASE).unwrap();
        for how in [How::Whole, ALL] {
            let ran = run(dir.path(), how);
            let why = why.filter(|_| !matches!(how, How::Whole));
            if ran.out != prints
                || ran.said.contains("whole-program")
                || left_out(&ran) != Vec::from_iter(why)
            {
                wrong += &format!("{app}\n{}\n{}\n", ran.out, ran.said);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A package's functions change the arrays and objects they are given, or keep them: whether one may be
/// frozen is for the program that gives it to say.
const ARRAYS: &str = r#"export function pushed(xs: number[]): string {
  try {
    xs.push(3);
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function set(xs: number[]): string {
  try {
    xs[0] = 9;
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function sorted(xs: number[]): string {
  try {
    xs.sort((a, b) => b - a);
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function added<T>(xs: T[], x: T): string {
  try {
    xs.push(x);
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export class Kept {
  constructor(public xs: number[]) {}
  add(): string {
    try {
      this.xs.push(4);
    } catch (e) {
      return "caught " + (e instanceof TypeError);
    }
    return "done";
  }
}
export interface Row {
  n: number;
}
export function put(o: Row, k: string): string {
  const c: any = o;
  try {
    c[k] = 7;
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function kept(o: Row): string {
  const c = o;
  const all: Row[] = [];
  try {
    all.push(c);
    const first = all[0];
    first.n = 8;
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function held(o: { xs: number[] }): string {
  try {
    o.xs.push(5);
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
"#;

#[test]
fn a_package_s_bodies_test_what_the_program_freezes() {
    let dir = test_dir::TestDir::new();
    let uses = "console.log(pushed(xs), xs.length);\nconsole.log(set(xs), xs[0]);\n\
                console.log(sorted(xs), xs[0]);\nconsole.log(added(xs, 4), xs.length);\n\
                console.log(new Kept(xs).add(), xs.length);\nconsole.log(held({ xs }), xs.length);\n\
                console.log(put(row, \"n\"), row.n);\nconsole.log(kept(row), row.n);\n";
    let app = |freeze: &str| {
        format!("import {{ added, held, Kept, kept, pushed, put, set, sorted }} from \"lib\";\nconst xs: number[] = [1, 2];\nconst row = {{ n: 1 }};\n{freeze}{uses}")
    };
    write(dir.path(), "a", "n", &app(""));
    std::fs::write(dir.path().join("lib/src/lib.velt"), ARRAYS).unwrap();
    // The unit is made for a program that freezes nothing.
    let free = same(dir.path(), ALL);
    assert!(left_out(&free).is_empty(), "{}", free.said);
    assert_eq!(
        free.out,
        "done 3\ndone 9\ndone 9\ndone 4\ndone 5\ndone 6\ndone 7\ndone 8\n"
    );
    std::fs::write(
        dir.path().join("app/main.velt"),
        app("Object.freeze(xs);\nObject.freeze(row);\n"),
    )
    .unwrap();
    let frozen = same(dir.path(), ALL);
    let caught = "caught true 2\ncaught true 1\ncaught true 1\ncaught true 2\ncaught true 2\ncaught true 2\n\
                  caught true 1\ncaught true 1\n";
    assert_eq!(frozen.out, caught, "{}", frozen.said);
    // Its packages' bodies are the program's own, over std's unit.
    assert_eq!(left_out(&frozen), ["it freezes a type"], "{}", frozen.said);
}

/// An error the program's own code causes in a package's body, which more than one pass asks for
/// again, is told once.
#[test]
fn an_error_in_a_package_s_body_is_told_once() {
    let dir = test_dir::TestDir::new();
    let app = "import { put } from \"lib\";\nconst row = { n: 1 };\nObject.freeze(row);\n\
               console.log(put(row), row.n);\n";
    write(dir.path(), "a", "n", app);
    let lib = "export interface Row {\n  n: number;\n}\nexport function put(o: Row): string {\n  \
               const all: Row[] = [];\n  try {\n    all.push(o);\n    all[0].n = 8;\n  } catch (e) {\n    \
               return \"caught\";\n  }\n  return \"done\";\n}\n";
    std::fs::write(dir.path().join("lib/src/lib.velt"), lib).unwrap();
    let ran = same(dir.path(), ALL);
    assert!(!ran.ok, "{}", ran.said);
    assert_eq!(ran.err.matches("error:").count(), 1, "{}", ran.said);
}

/// A function of a package that the program doesn't reach is checked all the same, so what it calls
/// as a method counts (`units::has_code`): here a `run` no code reached calls, for which a list of
/// functions is refused where the class's own `run` may be one: a key that isn't written reads a member of
/// an `any` that holds a `Counter`. Without that read the list is none of the class's (#8408).
#[test]
fn what_an_unreached_function_of_a_package_calls_counts() {
    let app = r#"import { named } from "lib";

class Counter {
  count = 0;
  run(): number {
    this.count += 1;
    return this.count;
  }
}
type Job = { name: string; run: () => number };
const jobs: Job[] = [];
function add(name: string, run: () => number): void {
  jobs.push({ name, run });
}
add(named(), () => 7);
const key: "run" | "name" = "run";
for (const job of jobs) {
  console.log(typeof job[key]);
}
console.log(new Counter().run());
"#;

    let calls = "export interface Runs { run(): number }\n\
                 export function started(r: Runs): number { return r.run(); }\n";
    let read = "const held: any = new Counter();\nconst part: string = \"count\";\nconsole.log(held[part]);\n";
    let keyed = format!("{app}{read}");
    for (app, helper, refused) in [
        (&*keyed, "", false),
        (&keyed, calls, true),
        (app, calls, false),
    ] {
        let dir = test_dir::TestDir::new();
        let helper = format!("export function helper(n: number): number {{ return n; }}\n{helper}");
        write(dir.path(), "lib", "n", app);
        std::fs::write(dir.path().join("lib/src/helper.velt"), helper).unwrap();
        let ran = same(dir.path(), ALL);
        assert_eq!(ran.ok, !refused, "{}{}", ran.out, ran.err);
        let why = "a method named `run` may use `this`";
        assert_eq!(ran.err.contains(why), refused, "{}", ran.err);
    }
}

/// A package's constant that no code reads is made all the same, and what its value needs generated is known
/// only once the program's module state is. The next round is given that code, and has to take it: it was asked
/// for anew until the check gave up. Each run is the first of its directory, as a check that went well leaves
/// the code for the next one.
#[test]
fn the_json_code_of_a_package_s_constant_that_nobody_reads_is_taken() {
    let lib = |constant: &str| {
        format!(
            r#"export interface Shown {{
  show(): string;
}}

// A method that runs through an interface and needs generated code has the whole program looked through for it.
export class Held<T> implements Shown {{
  constructor(readonly value: T) {{}}
  show(): string {{
    return JSON.stringify(this.value);
  }}
}}

{constant}
"#
        )
    };
    let app = r#"import { Held, Shown } from "lib";

const all: Shown[] = [new Held<string>("a"), new Held<number[]>([1, 2])];
console.log(all.map((s) => s.show()).join(" "));
"#;
    let written = r#"function written(text: string): string {
  return JSON.stringify(JSON.parseValue(text), null, 2);
}
const first: string = written("[1]");"#;
    let read = r#"type Row = { a: number | string };
function rows(): Row[] {
  return JSON.parse<Row[]>('[{"a":"b"}]');
}
const first: Row[] = rows();"#;
    // A field that may be absent: the objects read carry the order of their keys.
    let kept_order = r#"type Row = { a: number | string; b?: boolean | null };
function keys(): number {
  const row: any = JSON.parse<Row>('{"b":true,"a":1}');
  return Reflect.ownKeys(row).length;
}
const first: number = keys();"#;
    for constant in [written, read, kept_order] {
        for how in [
            How::Whole,
            How::Units {
                packages: "off",
                make: true,
            },
            ALL,
        ] {
            let dir = test_dir::TestDir::new();
            write(dir.path(), "lib", "n", app);
            std::fs::write(dir.path().join("lib/src/lib.velt"), lib(constant)).unwrap();
            let ran = run(dir.path(), how);
            assert_eq!(
                (ran.out.as_str(), ran.ok),
                ("\"a\" [1,2]\n", true),
                "{}{}",
                ran.err,
                ran.said
            );
        }
    }
}

/// What a package converts an `any` to is for the program's objects too: asserted, or as the
/// parameter of a function the program calls through `any`.
#[test]
fn a_package_converts_the_program_s_objects() {
    let programs = ["asserted", "called", "generic"].map(|n| (n, IMPLEMENTS));
    check_programs("anys", &programs);
}

/// What a package's bodies note and only the program decides: a write through its interface that a
/// class of the program has no setter for, a change of an array the program converts, and an
/// assertion taking a union's member that the program alone makes.
#[test]
fn what_a_package_leaves_open_is_settled_with_the_program() {
    let errors = Some("it has errors");
    let programs = [
        ("adapted", errors),
        ("getter", errors),
        ("literal", errors),
        ("member", None),
        ("part", errors),
    ];
    check_programs("settled", &programs);
}

/// A package calls an interface that the program implements: what the method does decides whether an
/// element may be borrowed over the call and what a lock is held around. And the program changes a
/// constant that another one of the package read.
#[test]
fn what_a_program_puts_behind_a_package_s_interface_counts() {
    let programs = [
        ("borrow", IMPLEMENTS),
        ("constant", Some("it keeps or changes a constant of one")),
        ("locked", Some("it has errors")),
    ];
    check_programs("open", &programs);
}

/// A package's function types without `throws`, in a program whose check takes a second round: that round
/// has no error-set variables, and the lowering met those of the unit's types, as an error (#943).
#[test]
fn a_package_s_function_types_are_solved_in_every_round() {
    let programs = [
        ("functions", None),
        ("promises", None),
        // More than the package's check knew them to throw.
        ("throwing", STORES),
        ("throwing_through", STORES),
    ];
    check_programs("handlers", &programs);
}

/// A whole check has checked every function of a package, whether or not the program calls it: what
/// one the program doesn't reach calls and casts counts with the package in the unit too.
#[test]
fn what_an_unreached_function_of_a_package_does_counts() {
    let programs = [("called", Some("it has errors")), ("cast", VIEWS)];
    check_programs("unreached", &programs);
}

/// A program that loads `velt/ops` makes the operators of all types throw what those of one do: so
/// do a package's functions that use one, checked before the program.
#[test]
fn what_a_package_s_operators_throw_is_the_program_s_to_say() {
    let programs = [
        ("caught", None),
        ("never", Some("it has errors")),
        ("own", None),
    ];
    check_programs("operators", &programs);
}

/// A package takes a lock and makes text or JSON of the program's object while it holds it, or reads
/// or writes a member through an `any`: what that runs may not use module state, which only the
/// program's check can tell.
#[test]
fn what_a_package_runs_under_a_lock_uses_no_module_state_of_the_program() {
    let errors = Some("it has errors");
    let programs = [
        ("getter", errors),
        ("json", errors),
        ("literal", errors),
        ("own", None),
        ("part", errors),
        ("read", errors),
        ("setter", errors),
        ("text", errors),
        ("write", errors),
    ];
    check_programs("locks", &programs);
}

/// Servers and other programs give a package functions, or nothing it calls: the rules that send a
/// program's packages out of the unit leave these in.
#[test]
fn programs_as_people_write_them_keep_their_packages_in_the_unit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    for program in [
        "http_hello.velt",
        "todo_api.velt",
        "apps/chat/demo.velt",
        "apps/hono-ssr/demo.velt",
        "apps/notes-cli/demo.velt",
        "apps/redis-clone/demo.velt",
        "apps/shop-api/demo.velt",
        "apps/ssr-blog/demo.velt",
        "apps/todo-api/src/main.velt",
    ] {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("check")
            .arg(root.join(program))
            .current_dir(&root)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_PACKAGES", "all")
            .env("VELT_UNITS_DISK", dir.join("units"))
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_UNITS_SAY", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{program}: {said}");
        let left_out = said.contains("are checked with the program");
        assert!(
            !left_out && said.contains("std's unit"),
            "{program}: {said}"
        );
    }
}

/// Subclasses of a package's classes: the package's code calls the program's methods, setters and
/// defaults, what they throw leaves it, and what they change of its arguments it sees changed.
#[test]
fn a_package_s_code_calls_what_a_program_s_subclasses_override() {
    let names = ["defaults", "generic", "throws", "writes"];
    check_programs("classes", &names.map(|n| (n, EXTENDS)));
}

/// A package that copies an object whose type hides keys: which copies the program shows is looked for
/// in all bodies at once, so its bodies are checked with the program's.
#[test]
fn a_package_s_copy_of_an_object_keeps_its_hidden_keys() {
    let why = Some("one of them copies an object whose type hides keys");
    check_programs("hides", &[("main", why)]);
}

/// Which functions get to the workers is followed through the program and its packages together: a unit with a
/// package in it took a function for one that stays (`installs/changes`).
#[test]
fn what_is_installed_on_the_workers_is_followed_through_packages() {
    let installs = Some("it installs functions on the workers");
    // (A program that is refused is checked with its packages for that.)
    check_programs("installs", &[("reads", installs), ("changes", installs)]);
    refuse_programs("installs_own", &["main"]);
}
