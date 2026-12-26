//! What a round of a check reads again (#7066): the passes that ask what the program converts to and
//! from `any` read each body once until it is written, and a freezable type is compared with the
//! object types of its fields' names, not with all of them.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work, counted_work, serial};

/// `n` functions that take values out of an `any`, generic ones among them, whose instantiations
/// the passes follow.
fn conversions(n: usize) -> String {
    let one = |i: usize| {
        format!(
            "interface P{i} {{ p{i}: number; run{i}?: () => number }}\n\
             function read{i}<T>(x: any, y: T): T {{ const v = x as {{ at: T }}; return v.at ?? y; }}\n\
             function part{i}(x: any): number {{ const p = x as P{i}; return p.p{i}; }}\n"
        )
    };
    let calls = |i: usize| {
        format!("sum += read{i}<number>({{ at: {i} }}, 1) + part{i}({{ p{i}: {i} }});\n")
    };
    let all: String = (0..n).map(one).collect();
    let used: String = (0..n).map(calls).collect();
    format!("{all}let sum = 0;\n{used}console.log(sum);\n")
}

#[test]
fn a_body_is_read_once_until_it_is_written() {
    let scans = || [check_work().body_scans];
    let _serial = serial();
    let (few, many) = (50, 150);
    let work = |n| counted_work(&load_src(&conversions(n)), &scans)[0];
    let per_function = (work(many) - work(few)) as f64 / (2 * (many - few)) as f64;
    eprintln!("a function's body is read {per_function:.2} times");
    // Not at all would pass as well.
    assert!(per_function >= 1.0, "no body is read");
    assert!(
        per_function <= READS,
        "a function's body is read {per_function:.2} times"
    );
}

/// How often a body of [`conversions`] is read, 14 when this was written: once more where a pass wrote
/// it between two questions, in each round. 18 where nothing is kept.
const READS: f64 = 16.0;

/// `n` object types with fields of their own, all seen as `any` in a program that makes a proxy and
/// freezes `n` values: each may be any of them.
fn frozen(n: usize) -> String {
    let one = |i: usize| {
        format!(
            "interface F{i} {{ id: number; f{i}: number }}\n\
             const f{i}: F{i} = {{ id: {i}, f{i}: 0 }};\n\
             show(f{i});\nObject.freeze(f{i});\nseen += Object.isFrozen(f{i}) ? 1 : 0;\n"
        )
    };
    let all: String = (0..n).map(one).collect();
    format!(
        "function show(x: any): void {{ x.id = 2; }}\nlet seen = 0;\n\
         const p = new Proxy({{ id: 1 }}, {{ get: (t, k) => Reflect.get(t, k) }});\nshow(p);\n\
         {all}console.log(seen);\n"
    )
}

#[test]
fn frozen_types_are_not_compared_with_every_type() {
    let pairs = || [check_work().frozen_pairs];
    let load = |n| load_src(&frozen(n));
    assert_linear_counted(&[20, 60], load, ["pairs"], pairs, 1.5);
}

/// Two types of `n` levels, each holding the next one twice, with a function at the bottom: written
/// alike but for a field of the first level. A copy to one is compared with a write to the other.
fn spelled_twice(n: usize) -> String {
    let spelled = |p: &str, last: &str| {
        let level = |i: usize| match (i, i + 1 == n) {
            (_, true) => format!("type {p}{i} = {{ run: (x: number) => number }};\n"),
            (0, _) => format!("type {p}0 = {{ a: {p}1; b: {p}1; z: {last} }};\n"),
            _ => format!("type {p}{i} = {{ a: {p}{0}; b: {p}{0} }};\n", i + 1),
        };
        (0..n).map(level).collect::<String>()
    };
    format!(
        "{}{}function put(x: A0 & {{ extra: number }}): number {{ const y: A0 = x; return y.z; }}\n\
         function write(x: B0, y: B1): void {{ x.a = y; }}\n\
         console.log(typeof put, typeof write);\n",
        spelled("A", "number"),
        spelled("B", "string")
    )
}

/// What is written alike in the two is one type (a function type throws the one error type wherever
/// it is written), so only the first level is compared, however many are below it.
#[test]
fn types_spelled_twice_are_compared_at_their_difference() {
    let pairs = || [check_work().alike_pairs];
    let _serial = serial();
    let work = |n| counted_work(&load_src(&spelled_twice(n)), &pairs)[0];
    let (few, many) = (work(6), work(14));
    assert!(few > 0, "no part is compared");
    assert_eq!(few, many, "pairs compared for 6 levels and for 14");
}

/// A generic function that converts `n` object types of its own to `any`, called with ten types, in a
/// program that stores a function held as `any` as a type and widens that.
fn boxed_in_generic(n: usize) -> String {
    let held: String = (0..n)
        .map(|i| {
            format!(
                "  const h{i}: any = {{ v{i}: x, n{i}: {i} }};\n  sum += h{i} === null ? 1 : 0;\n"
            )
        })
        .collect();
    let calls: String = (0..10)
        .map(|i| format!("sum += hold({{ c{i}: {i} }});\n"))
        .collect();
    format!(
        "function hold<T>(x: T): number {{\n  let sum = 0;\n{held}  return sum;\n}}\n\
         const a: any = () => 9;\nconst f = a as () => number;\n\
         const g: (x: number) => number = f;\nlet sum = g(5);\n{calls}console.log(sum);\n"
    )
}

/// What a generic body holds as `any` is asked for its functions and its type parameters: each
/// type was made anew for each call before.
#[test]
fn types_held_in_a_generic_body_are_not_made_at_each_call() {
    let steps = || [check_work().boxed_types];
    let _serial = serial();
    let work = |n| counted_work(&load_src(&boxed_in_generic(n)), &steps)[0];
    let (few, many) = (work(10), work(60));
    eprintln!("types looked into: {few} for 10, {many} for 60");
    assert!(few > 0, "no type is looked into");
    assert!(many < 2 * few, "{few} types for 10 held, {many} for 60");
}

/// `n` functions that each make an object an interface with methods and call them, in a `try`.
fn implementations(n: usize) -> String {
    let one = |i: usize| {
        format!(
            "function run{i}(k: number): number {{\n  const s: Shape = {{ area: () => k, scale: (f) => f * k }};\n  \
             try {{ return s.area() + s.scale({i}); }} catch (e) {{ return 0; }}\n}}\n"
        )
    };
    let all: String = (0..n).map(one).collect();
    let calls: String = (0..n).map(|i| format!("sum += run{i}({i});\n")).collect();
    format!(
        "interface Shape {{ area(): number; scale(f: number): number }}\n{all}\
         let sum = 0;\n{calls}console.log(sum);\n"
    )
}

/// What a call through an interface throws is asked for in each body, and each makes another
/// implementation: the groups of the whole program were built again for every one.
#[test]
fn an_implementation_joins_the_dispatch_groups_there_are() {
    let builds = || [check_work().group_builds];
    let _serial = serial();
    let work = |n| counted_work(&load_src(&implementations(n)), &builds)[0];
    let (few, many) = (work(10), work(60));
    eprintln!("groups built: {few} for 10 implementations, {many} for 60");
    assert!(few > 0, "no groups are built");
    assert!(
        many <= few + 5,
        "{few} for 10 implementations, {many} for 60"
    );
}

/// `n` closures kept in a list that all call into the same `n` functions, which call each other,
/// in a program that puts a function in `shared(...)`.
fn closures_into_one_graph(n: usize) -> String {
    let functions: String = (0..n)
        .map(|i| {
            let next = |k: usize| match k < n {
                true => format!("walk{k}(s, d + 1)"),
                false => "d".to_string(),
            };
            format!(
                "function walk{i}(s: State, d: number): number {{\n  if (d > 9) return s.names.length;\n  \
                 return {} + {} + walk{}(s, d + 3);\n}}\n",
                next(2 * i + 1),
                next(2 * i + 2),
                i / 3
            )
        })
        .collect();
    let closures: String = (0..n)
        .map(|i| format!("  list.push((k: number) => walk{}(s, k) + {i});\n", i % 5))
        .collect();
    format!(
        "interface State {{ names: string[]; seen: Map<string, number> }}\n{functions}\
         function main() {{\n  const s: State = {{ names: [\"a\"], seen: new Map() }};\n  \
         const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];\n\
         {closures}  let sum = run(1);\n  for (const k of list) sum += k(8);\n  console.log(sum);\n}}\n"
    )
}

/// Which closures change what they captured was found by a walk of all each of them reaches: 2.4 s
/// a round in a large application.
#[test]
fn what_closures_call_is_walked_once() {
    let walks = || [check_work().change_walks];
    let load = |n| load_src(&closures_into_one_graph(n));
    assert_linear_counted(&[20, 80], load, ["walks"], walks, 1.5);
    let _serial = serial();
    assert!(
        counted_work(&load(20), &walks)[0] >= 20,
        "no function is walked"
    );
}

/// `n` calls of `toString`, on numbers and on values held as `any` (`anys`), in a program that proxies
/// an object, for which std's own code that calls it is checked too.
fn texts(n: usize, anys: bool) -> String {
    let ty = if anys { "any" } else { "number" };
    let one = |i: usize| format!("function text{i}(x: {ty}) {{ return x.toString(); }}\n");
    let all: String = (0..n).map(one).collect();
    let used: String = (0..n).map(|i| format!("text{i}({i});\n")).collect();
    format!(
        "{all}const p: any = new Proxy({{ a: 1 }} as any, {{}});\nconsole.log(String(p.a), \"a\" in p);\n\
         {used}"
    )
}

/// Whether the program has a `[Symbol.toStringTag]` was looked for in all of it at every call of a
/// `toString`, also of a number's and in std's code, which don't ask: a fifth of a check by units.
#[test]
fn a_string_tag_is_looked_for_once_a_round() {
    let walks = || [check_work().tag_walks];
    let _serial = serial();
    let work = |n, anys| counted_work(&load_src(&texts(n, anys)), &walks)[0];
    assert_eq!(work(20, false), 0, "nothing calls `toString` of an `any`");
    let (few, many) = (work(5, true), work(80, true));
    assert!(few > 0, "a call on an `any` doesn't ask");
    assert_eq!(few, many, "walks for 5 calls and for 80");
}
