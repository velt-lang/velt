//! What the reflection slot of the `any` tables answers (lower/any_reflect_asked.rs): what the program
//! asks of some `any`, for every type held as one. (JSON of an `any`, which asks all, loads more of std
//! than these tests do: veltc tests/reflect_answers.rs.)

/// A program with a `Proxy`, whose reads of keys an object lacks ask what kind it is, and `code`. Which
/// answers of the slot for `Row` are lowered (names, values), is std's JSON of a proxy, and what it prints.
fn answers(code: &str) -> (Vec<&'static str>, String) {
    let src = format!(
        "class Row {{ name: string = \"r\"; size: number = 2; }}
const row: any = new Row();
const p = new Proxy({{ n: 1 }}, {{
  get(t: any, k: string | symbol, r: any): any {{ return Reflect.get(t, k, r); }},
}});
console.log(p.n, typeof row);
{code}
"
    );
    let p = super::std_src::check_src(&src);
    let v = super::lower_ok(&p);
    let slot = (v.funcs.iter().find(|f| f.symbol == "_Ganyreflect_3Row")).unwrap_or_else(|| {
        let names: Vec<_> = (v.funcs.iter().map(|f| f.symbol.as_str()))
            .filter(|s| s.contains("reflect") || s.contains("Row"))
            .collect();
        panic!("no reflection slot of `Row`: {names:?}")
    });
    let op = |n: i128| {
        slot.blocks.iter().any(|b| match &b.term {
            crate::vir::Terminator::Switch { cases, .. } => cases.iter().any(|c| c.0 == n),
            _ => false,
        })
    };
    let mut found = vec![];
    for (name, n) in [("kind", 0), ("names", 2), ("values", 3), ("toJSON", 4)] {
        if op(n) {
            found.push(name);
        }
    }
    if v.funcs.iter().any(|f| f.symbol.contains("proxyJson")) {
        found.push("a proxy's JSON");
    }
    (found, super::run(&p).stdout)
}

#[test]
fn only_what_is_asked_is_answered() {
    let (found, out) = answers("console.log(`${row}`);");
    assert_eq!(out, "1 object\n[object Object]\n");
    assert_eq!(found, ["kind"]);
}

/// The keys of a record view are names alone; asked of one type, they are there for all.
#[test]
fn the_names_are_answered_for_every_type_when_asked_of_one() {
    let (found, out) = answers(
        "const other: any = { a: 1, b: 2 };
const view = other as Record<string, any>;
for (const k in view) { console.log(k); }
delete view[\"c\"];",
    );
    assert_eq!(out, "1 object\na\nb\n");
    assert_eq!(found, ["kind", "names"]);
}
