//! Programs with an object type of a shape that std has too: `{ value: any }` is what an iterator
//! gives and what a program calls its signal. By units both are one definition, and what the program
//! does with its objects must count for it: that one may have a key more than its type, is viewed,
//! frozen, written through an `any`, held by a task. Each program is one fact, one shape and one way
//! to declare the type, as what one of them does hides what another forgets.

/// A field: its name, its type, and two values.
type Field = (&'static str, &'static str, &'static str, &'static str);

/// Shapes std has, and one it hasn't.
const SHAPES: [(&str, &[Field]); 5] = [
    ("value_any", &[("value", "any", "1", "2")]),
    ("value_number", &[("value", "number", "1", "2")]),
    (
        "done_value",
        &[
            ("value", "any", "1", "2"),
            ("done", "boolean", "false", "true"),
        ],
    ),
    (
        "key_value",
        &[
            ("value", "any", "1", "2"),
            ("key", "string", "\"k\"", "\"l\""),
        ],
    ),
    ("own", &[("zebra", "any", "1", "2")]),
];

const DECLARED: [&str; 4] = ["generic", "alias", "interface", "class"];

/// What a program does with `a`, an object of the type `T` that has the key `extra` too, of the
/// same object as `big`; `N` is the type's first field, `W` another value of it.
const FACTS: [(&str, &str); 17] = [
    ("in", r#"console.log("extra" in a, "N" in a, "none" in a);"#),
    ("keys", "console.log(Object.keys(a).join(), Object.entries(a).length); for (const k in a) console.log(k);"),
    ("json", "const box: { p: T } = { p: a }; console.log(JSON.stringify(a), JSON.stringify(box), JSON.stringify([a]));"),
    ("spread", "const s = { ...a }; console.log(JSON.stringify(s), JSON.stringify({ ...a, more: 1 }));"),
    ("rest", "const { N, ...rest } = a; console.log(JSON.stringify(rest), N);"),
    ("assign", r#"console.log(JSON.stringify(Object.assign({}, a)), "extra" in a);"#),
    ("member", "const box: { p: T } = { p: a }; console.log((a as any).extra, (box.p as any).extra);"),
    ("write", "a.N = W; console.log(JSON.stringify(big)); (a as any).extra = 8; console.log(big.extra, JSON.stringify(a));"),
    ("write_any", "big.N = W; console.log(a.N, JSON.stringify(a)); big.extra = 9; console.log((a as any).extra);"),
    ("freeze", "Object.freeze(a); try { a.N = W; console.log(\"written\"); } catch (e) { console.log(e instanceof TypeError); } console.log(a.N, Object.isFrozen(a));"),
    ("delete", r#"delete big.extra; console.log("extra" in a, JSON.stringify(a));"#),
    ("proxy", "const p = new Proxy<T>(a, { get(t: any, k: any): any { return k === \"N\" ? W : t[k]; } }); console.log(p.N, a.N, JSON.stringify(p));"),
    ("print", "console.log(a); console.log([a]);"),
    ("equal", "const held: { p: T } = { p: a }; const m = new Map<string, T>([[\"k\", a]]); console.log(held.p === a, (held.p as any) === big, m.get(\"k\") === a, [a].indexOf(a));"),
    ("task", "const got = await (async () => { await sleep(1); return a; })(); console.log(JSON.stringify(got), (got as any).extra);"),
    ("generic", "function show<Q extends T>(q: Q): string { return JSON.stringify(q) + Object.keys(q).length; } console.log(show(a), show(big as T));"),
    ("union", "const u: T | string = big; const o: T | null = big as T | null; console.log(typeof u === \"string\" ? u : JSON.stringify(u), JSON.stringify(o), \"extra\" in o!);"),
];

/// The programs, by name: all, or with `few` one for each fact and way to declare a type.
pub fn programs(few: bool) -> Vec<(String, String)> {
    let mut out = vec![];
    for (f, (fact, code)) in FACTS.iter().enumerate() {
        for (d, declared) in DECLARED.iter().enumerate() {
            for (s, (shape, fields)) in SHAPES.iter().enumerate() {
                // Every shape has its turn; a generic is how it went wrong.
                if few && ((f + d) % SHAPES.len() != s || d != f % 2) {
                    continue;
                }
                let name = format!("{fact}_{declared}_{shape}");
                out.push((name, program(fields, declared, code)));
            }
        }
    }
    out
}

fn program(fields: &[Field], declared: &str, code: &str) -> String {
    let (first, first_type, value, other) = fields[0];
    let types = |from: usize| -> String {
        let rest = fields[from..].iter();
        rest.map(|(n, t, ..)| format!(" {n}: {t};")).collect()
    };
    let values = |first_is: &str| -> String {
        let rest = fields[1..].iter().map(|(n, _, v, _)| format!(", {n}: {v}"));
        format!("{first}: {first_is}{}", rest.collect::<String>())
    };
    let all = values(value);
    let (declaration, ty) = match declared {
        "generic" => {
            // An instance made through a cast, as a library's signal is.
            let decl = format!(
                "type P<G> = {{ {first}: G;{} }};\n\
                 function make<G>(g: G): P<G> {{ return {{ {} }} as unknown as P<G>; }}\n\
                 const made = make<{first_type}>({value}) as any;\nmade.{first} = {other};\n\
                 console.log(JSON.stringify(made));\n",
                types(1),
                values("g")
            );
            (decl, format!("P<{first_type}>"))
        }
        "alias" => (format!("type A = {{{} }};\n", types(0)), "A".to_string()),
        "interface" => (format!("interface A {{{} }}\n", types(0)), "A".to_string()),
        _ => {
            let own = fields
                .iter()
                .map(|(n, t, v, _)| format!(" {n}: {t} = {v};"));
            let own: String = own.collect();
            (
                format!(
                    "class C {{{own} extra = 7; }}\ntype A = {{{} }};\n",
                    types(0)
                ),
                "A".to_string(),
            )
        }
    };
    let big = match declared {
        "class" => "new C()".to_string(),
        _ => format!("{{ {all}, extra: 7 }}"),
    };
    let word = |text: &str, from: &str, to: &str| {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(from) {
            let ident = |c: char| c.is_alphanumeric() || c == '_';
            let before = rest[..at].chars().next_back().is_some_and(ident);
            let after = rest[at + from.len()..].chars().next().is_some_and(ident);
            out.push_str(&rest[..at]);
            out.push_str(if before || after { from } else { to });
            rest = &rest[at + from.len()..];
        }
        out + rest
    };
    let code = word(&word(&word(code, "T", &ty), "N", first), "W", other);
    format!("{declaration}const big: any = {big};\nconst a = big as {ty};\n{code}\n")
}
