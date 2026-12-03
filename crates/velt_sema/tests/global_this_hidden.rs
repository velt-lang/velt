//! `globalThis.<name>` of each of Node's globals where a local of that name hides it (#1605):
//! each read either works as it does without the local, or is the error saying it isn't
//! supported yet. No message shows the rewrite's internal name.

mod common;

use std::collections::BTreeMap;

use common::programs::load_src;

/// The ways a global is read, one per line: a value, a call, `typeof`, a member.
const FORMS: [&str; 4] = [
    "const v = globalThis.G; return 0;",
    "globalThis.G(); return 0;",
    "const t = typeof globalThis.G; return t.length;",
    "const m = globalThis.G.name; return 0;",
];

/// Members of the globals read through `globalThis`, each in every way a program uses one: a
/// static method called, a static value, a static method held as a value, and a well-known
/// symbol as a computed key (`@` is `globalThis.<global>`). Where one compiles without the
/// local, it compiles with it (the members are the global's own, which no local hides).
const MEMBERS: [(&str, &str); 55] = [
    ("Symbol", "const s = @.iterator;"),
    ("Symbol", "const s = @.asyncIterator;"),
    ("Symbol", "const s = @.toPrimitive;"),
    ("Symbol", "const s = @.for(\"k\");"),
    ("Symbol", "const s = @.keyFor(@.for(\"k\"));"),
    ("Symbol", "const s = @(\"d\");"),
    (
        "Symbol",
        "const a = [1, 2]; const r = a[@.iterator]().next(); const v = r.done;",
    ),
    (
        "Symbol",
        "const m = new Map<string, number>(); const it = m[@.iterator]();",
    ),
    ("Symbol", "const s = \"ab\"; const it = s[@.iterator]();"),
    ("Number", "const s = @.MAX_SAFE_INTEGER;"),
    ("Number", "const s = @.EPSILON;"),
    ("Number", "const s = @.NaN;"),
    ("Number", "const s = @.POSITIVE_INFINITY;"),
    ("Number", "const s = @.isInteger(1);"),
    ("Number", "const s = @.isFinite(1);"),
    ("Number", "const s = @.isNaN(1);"),
    ("Number", "const s = @.isSafeInteger(1);"),
    ("Number", "const s = @.parseFloat(\"1\");"),
    ("Number", "const s = @.parseInt(\"1\");"),
    ("Number", "const s = @(\"1\");"),
    ("Object", "const s = @.keys({ a: 1 });"),
    ("Object", "const s = @.values({ a: 1 });"),
    ("Object", "const s = @.entries({ a: 1 });"),
    ("Object", "const s = @.fromEntries([[\"a\", 1]]);"),
    ("Object", "const s = @.is(1, 1);"),
    (
        "Object",
        "const o = { k: 1 }; const s = @.hasOwn(o, \"k\");",
    ),
    ("Object", "const o = { k: 1 }; const s = @.isFrozen(o);"),
    ("Object", "const s = @.freeze({ q: 1 });"),
    (
        "Object",
        "const s = @.getPrototypeOf(new P0()) === P0.prototype;",
    ),
    ("Object", "const s = @.assign({ a: 1 }, { a: 2 });"),
    ("Math", "const s = @.PI;"),
    ("Math", "const s = @.floor(1.5);"),
    ("Math", "const s = @.max(1, 2, 3);"),
    ("Math", "const s = @.trunc(7 / 2);"),
    ("Math", "const s = @.imul(3, 4);"),
    ("Math", "const f = @.abs; const s = f(-1);"),
    ("JSON", "const s = @.stringify(1);"),
    ("JSON", "const s = @.stringify({ a: 1 }, null, 2);"),
    ("JSON", "const s: number = @.parse(\"1\");"),
    ("String", "const s = @.fromCharCode(65);"),
    ("String", "const s = @(1);"),
    ("Date", "const s = @.now();"),
    ("Array", "const s = @.isArray([]);"),
    ("Array", "const s = @.from([1]);"),
    (
        "Array",
        "const s = Object.getPrototypeOf([1]) === @.prototype;",
    ),
    ("Array", "const s = @.isArray.call(null, [1]);"),
    ("Math", "const s = @.max.apply(null, [1, 2]);"),
    (
        "Object",
        "const s = @.prototype.hasOwnProperty.call({ a: 1 }, \"a\");",
    ),
    ("Promise", "const s = @.resolve(1);"),
    (
        "Promise",
        "const s = @.reject(new Error(\"e\")).catch(() => 0);",
    ),
    ("Promise", "const s = @.all([@.resolve(1)]);"),
    ("Promise", "const s = @.withResolvers<number>();"),
    (
        "Promise",
        "const s = Object.getPrototypeOf(@.resolve(1)) === @.prototype;",
    ),
    ("String", "const s = @.fromCharCode.apply(null, [65, 66]);"),
    ("Reflect", "const s = @.ownKeys({ a: 1 });"),
];

/// The program: a function per global and form, whose parameter is named after the global
/// (`hide`) or not. Each function's line, and whether it is a member row (`MEMBERS`).
fn program(hide: bool) -> (String, Vec<bool>) {
    // A class for `getPrototypeOf`.
    let mut s = String::from("class P0 { x: number = 1; }\n");
    let mut member = vec![false];
    for (g, name) in velt_sema::node_global_names().enumerate() {
        if name == "globalThis" {
            continue;
        }
        let param = if hide { name } else { "unused" };
        let members = (MEMBERS.iter())
            .filter(|(of, _)| *of == name)
            .map(|(_, m)| {
                (
                    format!(
                        "{} return 0;",
                        m.replace('@', &format!("globalThis.{name}"))
                    ),
                    true,
                )
            });
        let forms = (FORMS.iter())
            .map(|f| (f.replace('G', name), false))
            .chain(members);
        for (k, (body, is_member)) in forms.enumerate() {
            s.push_str(&format!(
                "function f{g}_{k}({param}: number): number {{ {body} }}\n"
            ));
            member.push(is_member);
        }
    }
    (s, member)
}

/// The error messages of `src`, by line.
fn errors(src: &str) -> BTreeMap<usize, Vec<String>> {
    let l = load_src(src);
    let (_, d) = l.check();
    let mut out: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for r in l.render(&d).lines() {
        // `file:line:col: error: message`
        let mut parts = r.splitn(4, ':');
        let (_, line, _, rest) = (parts.next(), parts.next(), parts.next(), parts.next());
        let (Some(line), Some(rest)) = (line.and_then(|l| l.parse().ok()), rest) else {
            continue;
        };
        if let Some(msg) = rest.trim().strip_prefix("error: ") {
            out.entry(line).or_default().push(msg.to_string());
        }
    }
    out
}

#[test]
fn a_hidden_global_reads_the_global_or_is_not_supported_yet() {
    let base = errors(&program(false).0);
    let (src, member) = program(true);
    let hidden = errors(&src);
    let lines: Vec<&str> = src.lines().collect();
    let mut wrong = vec![];
    for (line, msgs) in &hidden {
        let text = lines.get(line - 1).copied().unwrap_or_default();
        let is_member = member.get(line - 1).copied().unwrap_or(false);
        for m in msgs {
            let leaks = m.contains("globalThis:");
            let unsupported = m.contains("where a local named") && m.contains("not supported yet");
            // A read that fails without the local too may fail the same way with it.
            let as_without = base.get(line).is_some_and(|b| b.contains(m));
            // A member of the global works with the local as it does without it.
            let allowed = as_without || (unsupported && !is_member);
            if leaks || !allowed {
                wrong.push(format!("{text}\n    {m}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The member rows that fail even without the local: each is a gap of its own, not of
/// `globalThis`. Kept short, so a row that stops working is seen.
#[test]
fn the_member_rows_work_without_the_local() {
    let (src, member) = program(false);
    let base = errors(&src);
    let lines: Vec<&str> = src.lines().collect();
    let failing: Vec<String> = (base.iter())
        .filter(|(line, _)| member.get(*line - 1).copied().unwrap_or(false))
        .map(|(line, msgs)| format!("{}\n    {}", lines[line - 1], msgs.join("; ")))
        .collect();
    assert!(failing.is_empty(), "{}", failing.join("\n"));
}
