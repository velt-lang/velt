//! An array, a map or a set that a call only walks is lent to it without a count (walk_args.rs), and a
//! value a closure captured is walked without one (lent_read.rs `kept_by_env`).

use super::lower_src;

/// The counts that `Store.at` takes inline: what adds 1 to a word in memory.
fn counts(src: &str) -> usize {
    let text = lower_src(src).to_string();
    let defined = |l: &&str| l.starts_with("fn#") && l.contains("_V5StoreM2at(");
    let from = text.lines().skip_while(|l| !defined(l));
    let body: Vec<&str> = from.take_while(|l| *l != "}").collect();
    assert!(!body.is_empty(), "no method in:\n{text}");
    let adds = body
        .iter()
        .filter(|l| l.contains("= add (*") && l.ends_with("as u64), 1_u64"));
    adds.count()
}

/// Lists that two holders have, so that they are counted; `BODY` is the function asked about.
const SRC: &str = "class Row { constructor(public id: number, public name: string) {} }\n\
    class Store {\n  rows: Row[] = [];\n  seen = new Set<Row>();\n  at(id: number, name: string): number {\n    BODY\n  }\n}\n\
    const stores: Store[] = [];\nconst lists: Row[][] = [];\n\
    const tests: ((r: Row, i: i64) => boolean)[] = [(r, i) => { stores[0].rows = []; return i > 9; }];\n\
    function main() {\n  const s = new Store();\n  stores.push(s);\n  lists.push(s.rows);\n  \
    s.rows.push(new Row(1, \"a\"));\n  s.seen.add(s.rows[0]);\n  lists[0].pop();\n  \
    console.log(s.at(1, \"a\"), stores.length);\n}\n";

fn of(body: &str) -> usize {
    counts(&SRC.replace("BODY", body))
}

#[test]
fn a_call_that_only_walks_takes_no_count() {
    for body in [
        "return this.rows.findIndex((r) => r.id === id);",
        "return this.rows.findIndex((r) => r.name !== name && r.id > 2);",
        "return this.rows.some((r) => r.id === id) ? 1 : 0;",
        "const r = stores[0].rows[0]; return this.rows.indexOf(r);",
        "let n = 0; for (const r of this.seen) { n += r.id; } return n;",
    ] {
        // The row itself, which the variable keeps.
        let one = body.contains("indexOf") as usize;
        assert!(of(body) <= one, "{body}: {}", of(body));
    }
}

#[test]
fn a_callback_that_may_change_the_list_makes_it_counted() {
    for body in [
        "return this.rows.findIndex((r) => { stores[0].rows = []; return r.id === id; });",
        "return this.rows.findIndex((r) => lists[0].pop() === r);",
        "return this.rows.findIndex((r) => { console.log(r.id); return false; });",
    ] {
        assert!(of(body) >= 1, "{body}");
    }
}

#[test]
fn a_callback_in_a_variable_makes_it_counted() {
    let n = of("const t = tests[0]; return this.rows.findIndex(t);");
    // The function the variable holds is one.
    assert!(n >= 2, "{n}");
}
