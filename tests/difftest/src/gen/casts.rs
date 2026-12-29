//! Programs that write to an object through two names (`--casts`): the `any` it was made as, and the
//! typed name a conversion of that `any` gave. In JavaScript both are one object. Velt shares it where the
//! type can stand for the object and stops with a `TypeError` where it can't; a write that one of the two
//! doesn't see is a bug (`Config::may_stop`).
//!
//! A seed picks a kind of value, the place the conversion stands in and one to four writes, each
//! through either name; both are printed after each. A program has one to four such parts.

use super::rng::Rng;

const N: &str = "{ n: number }";

/// A type, the value made as an `any`, and the writes to a `V` of the type.
struct Kind(&'static str, &'static str, &'static [&'static str]);

/// (`@` in a type is [`N`], and `#` in a write a number no write before had: one that is lost shows.)
const KINDS: &[Kind] = &[
    Kind("@", "{ n: 1 }", &["V.n = #;"]),
    Kind(
        "{ n?: number; m?: number }",
        "{ n: 1 }",
        &["V.n = #;", "V.m = #;", "delete V.n;", "V.n = undefined;"],
    ),
    Kind(
        "{ k: \"a\"; n: number } | { k: \"b\"; s: string }",
        "{ k: \"a\", n: 1 }",
        &["if (V.k === \"a\") { V.n = #; }"],
    ),
    Kind("@ | null", "{ n: 1 }", &["if (V !== null) { V.n = #; }"]),
    Kind(
        "@ | undefined",
        "{ n: 1 }",
        &["if (V !== undefined) { V.n = #; }"],
    ),
    // An option in an option.
    Kind("@ | undefined | null", "{ n: 1 }", &["V!.n = #;"]),
    Kind(
        "{ n?: number; m?: number } | undefined | null",
        "{ n: 1 }",
        &["V!.n = #;", "V!.m = #;", "delete V!.n;"],
    ),
    Kind(
        "@ | string",
        "{ n: 1 }",
        &["if (typeof V !== \"string\") { V.n = #; }"],
    ),
    Kind("[number, string]", "[1, \"a\"]", &["V[0] = #;"]),
    Kind(
        "[@, string]",
        "[{ n: 1 }, \"a\"]",
        &["V[0].n = #;", "V[0] = { n: # };"],
    ),
    Kind("number[]", "[1, 2]", &["V[0] = #;", "V.push(#);"]),
    Kind("i64[]", "[1, 2]", &["V[0] = #;", "V.push(#);"]),
    Kind(
        "@[]",
        "[{ n: 1 }]",
        &["V[0].n = #;", "V[0] = { n: # };", "V.push({ n: # });"],
    ),
    Kind(
        "(@ | null)[]",
        "[{ n: 1 }, null]",
        &["V[0]!.n = #;", "V[1] = { n: # };"],
    ),
    Kind(
        "[number, string][]",
        "[[1, \"a\"]]",
        &["V[0][0] = #;", "V.push([#, \"b\"]);"],
    ),
    Kind(
        "number[] | string",
        "[1, 2]",
        &["if (typeof V !== \"string\") { V[0] = #; }"],
    ),
    Kind(
        "Map<string, number>",
        "new Map([[\"a\", 1]])",
        &["V.set(\"a\", #);"],
    ),
    Kind(
        "Map<string, @>",
        "new Map([[\"a\", { n: 1 }]])",
        &["V.get(\"a\")!.n = #;", "V.set(\"a\", { n: # });"],
    ),
    Kind("Set<number>", "new Set([1])", &["V.add(#);"]),
    Kind(
        "Record<string, number>",
        "{ a: 1 }",
        &["V[\"a\"] = #;", "V[\"b\"] = #;"],
    ),
    Kind(
        "Record<string, @>",
        "{ a: { n: 1 } }",
        &["V[\"a\"].n = #;", "V[\"a\"] = { n: # };"],
    ),
    Kind("C", "new C()", &["V.n = #;"]),
    Kind(
        "{ u: number | string }",
        "{ u: 1 }",
        &["V.u = \"x#\";", "V.u = #;"],
    ),
    Kind(
        "{ o: @ }",
        "{ o: { n: 1 } }",
        &["V.o.n = #;", "V.o = { n: # };"],
    ),
    Kind(
        "{ o?: @ }",
        "{ o: { n: 1 } }",
        &["V.o!.n = #;", "V.o = { n: # };"],
    ),
    Kind(
        "{ o?: @ | null }",
        "{ o: { n: 1 } }",
        &["V.o!.n = #;", "V.o = { n: # };"],
    ),
    Kind(
        "{ o: @ | string }",
        "{ o: { n: 1 } }",
        &[
            "if (typeof V.o !== \"string\") { V.o.n = #; }",
            "V.o = \"x#\";",
        ],
    ),
    Kind(
        "{ t: [number, string] }",
        "{ t: [1, \"a\"] }",
        &["V.t[0] = #;"],
    ),
    Kind(
        "{ x: number[] }",
        "{ x: [1] }",
        &["V.x[0] = #;", "V.x.push(#);", "V.x = [#];"],
    ),
];

/// What declares the place, and the statements that give `v`, the conversion of `s`.
const PLACES: &[(&str, &str)] = &[
    ("", "const v = s as T;"),
    ("", "const v: T = s;"),
    ("", "const h: any = { f: s };\nconst v = (h as { f: T }).f;"),
    (
        "class H { f: T; constructor(x: any) { this.f = x as T; } }\n",
        "const v = new H(s).f;",
    ),
    (
        "function cast<X>(x: any): X { return x as X; }\n",
        "const v = cast<T>(s);",
    ),
    (
        "",
        "const f: any = (): any => s;\nconst v = (f as () => T)();",
    ),
    ("", "const h: any = [s];\nconst v = (h as T[])[0];"),
    (
        "",
        "const h: any = [s, 1];\nconst v = (h as [T, number])[0];",
    ),
    (
        "",
        "const h: any = { k: s };\nconst v = (h as Record<string, T>)[\"k\"]!;",
    ),
    (
        "function given(x: T): T { return x; }\n",
        "const v = given(s);",
    ),
    (
        "",
        "const rest = (...xs: T[]): T => xs[0]!;\nconst v = rest(...([s] as any));",
    ),
    (
        "class H { static p: T | null = null; }\n",
        "H.p = s;\nconst v = H.p!;",
    ),
    (
        "class H { #p: T | null = null; set p(x: any) { this.#p = x; } get q(): T { return this.#p!; } }\n",
        "const h = new H();\nh.p = s;\nconst v = h.q;",
    ),
    (
        "",
        "const h: any = { f: s };\nconst { f: v } = h as { f: T };",
    ),
    ("", "const h: any = {};\nconst v: T = h.no ?? s;"),
];

/// What a program may also do to an object of its own, last: a write or a delete whose key is known only
/// at run time may be of any object's field, which decides about the others' types.
const BESIDE: &[&str] = &[
    "const q: any = { n: 1 }; const k = [\"n\"][0]!; q[k] = 2; console.log(show(q));",
    "const q: any = { n: 1 }; const k = [\"t\"][0]!; q[k] = 2; console.log(show(q));",
    "const q: any = { n: 1, z: 2 }; const k = [\"z\"][0]!; delete q[k]; console.log(show(q));",
    "const q: any = { n: 1, z: 2 }; delete q.n; console.log(show(q));",
];

/// Both names, as the text of what each holds.
const SHOW: &str = "const show = (x: any): string => x instanceof Map ? JSON.stringify([...x]) : x instanceof Set ? JSON.stringify([...x]) : JSON.stringify(x);\n";

pub fn program(seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let (mut decls, mut body) = (String::new(), String::new());
    let (mut classes, mut written) = (false, 9);
    // What one part does to the types decides how another's objects are made.
    for i in 0..rng.range(1, 4) {
        let Kind(ty, value, writes) = rng.pick(KINDS);
        let (declares, gives) = rng.pick(PLACES);
        let named = |text: &str| {
            let ends = |c: char| !c.is_alphanumeric();
            let mut out = String::new();
            let mut rest = text;
            while let Some(at) = rest.find(['T', 'H']) {
                let (before, name) = rest.split_at(at);
                let whole = before.chars().next_back().is_none_or(ends)
                    && name[1..].chars().next().is_none_or(ends);
                out += before;
                out += &name[..1];
                out += &if whole { i.to_string() } else { String::new() };
                rest = &name[1..];
            }
            (out + rest)
                .replace("cast<", &format!("cast{i}<"))
                .replace("given(", &format!("given{i}("))
        };
        classes |= value.contains("new C(");
        decls += &format!("type T{i} = {};\n{}", ty.replace('@', N), named(declares));
        body += &format!("  {{\n    const s: any = {value};\n");
        for line in named(gives).lines() {
            body += &format!("    {line}\n");
        }
        body += "    console.log(show(s), show(v));\n";
        for _ in 0..rng.range(1, 4) {
            let write = rng.pick(writes);
            // (`!` is for the typed name alone.)
            let write = match rng.chance(50) {
                true => write.replace('V', "v"),
                false => write.replace("!.", ".").replace('V', "s"),
            };
            written += 1;
            let write = write.replace('#', &written.to_string());
            body += &format!("    {write}\n    console.log(show(s), show(v));\n");
        }
        body += "  }\n";
    }
    if rng.chance(40) {
        body += &format!("  {{\n    {}\n  }}\n", rng.pick(BESIDE));
    }
    let class = if classes { "class C { n = 1; }\n" } else { "" };
    format!(
        "// Generated by difftest --casts (seed {seed}).\n{SHOW}{class}{decls}function main(): void {{\n{body}}}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_and_place_is_reached() {
        let programs: Vec<String> = (0..4000).map(program).collect();
        for Kind(ty, ..) in KINDS {
            let ty = format!("= {};\n", ty.replace('@', N));
            assert!(programs.iter().any(|p| p.contains(&ty)), "{ty}");
        }
        for (declares, _) in PLACES.iter().filter(|p| !p.0.is_empty()) {
            let start = &declares[..7];
            assert!(programs.iter().any(|p| p.contains(start)), "{start}");
        }
        for beside in BESIDE {
            assert!(programs.iter().any(|p| p.contains(beside)), "{beside}");
        }
        assert!(!programs
            .iter()
            .any(|p| p.contains(['@']) || p.contains("= #")));
    }
}
