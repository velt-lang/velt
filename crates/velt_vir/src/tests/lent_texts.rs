//! A text read into a variable that is only read takes no share while what it was read from keeps
//! it (lent_text.rs).

use super::{lower_src, user_fn};
use crate::vir::{Callee, Program, Terminator};

/// `BODY` runs while `name` and `note` live.
const SRC: &str = "type Row = { name: string; note?: string };\n\n\
    const all: Row[] = [];\n\n\
    function drain() {\n  all.pop();\n}\n\n\
    function each(rows: Row[]): i64 {\n  let n: i64 = 0;\n  for (const row of rows) {\n    \
    const name = row.name;\n    const note = row.note ?? \"none\";\n    BODY\n    \
    n += (name.length + note.length) as i64;\n  }\n  return n;\n}\n\n\
    function first(rows: Row[]): i64 {\n  const name = rows[0].name;\n  \
    const { note = \"none\" } = rows[0];\n  BODY\n  return (name.length + note.length) as i64;\n}\n\n\
    function main() {\n  all.push({ name: String(12) + \" long enough for the heap\" });\n  \
    console.log(each(all), first(all));\n}\n";

/// The values `f` shares by a call: the texts it reads, and the row itself in an array others reach,
/// unless rows are counted objects (their count is inline).
fn shares(p: &Program, f: &str) -> usize {
    let f = user_fn(p, f);
    let calls = f.blocks.iter().filter(|b| match &b.term {
        Terminator::Call {
            callee: Callee::Func(id),
            ..
        } => {
            let s = &p.funcs[id.0 as usize].symbol;
            s.contains("strClone") || s.starts_with("_Gshare")
        }
        _ => false,
    });
    calls.count()
}

#[test]
fn a_text_that_stays_is_read_without_a_share() {
    let v = lower_src(&SRC.replace("BODY", ""));
    for f in ["each", "first"] {
        // The row's.
        assert_eq!(shares(&v, f), 1, "{f}:\n{v}");
    }
}

#[test]
fn a_text_the_scope_may_free_is_shared() {
    for frees in ["rows[0].name = \"\"; rows[0].note = \"\";", "drain();"] {
        let v = lower_src(&SRC.replace("BODY", frees));
        for f in ["each", "first"] {
            assert!(shares(&v, f) >= 2, "{f}, {frees}:\n{v}");
        }
    }
}

#[test]
fn a_text_is_shared_where_a_new_may_collect_and_run_a_dispose() {
    let rings = "class Plain {\n  me: Plain | null = null;\n}\n\n\
        class Ring {\n  me: Ring | null = null;\n  DISPOSE\n}\n\n\
        function ring() {\n  const r = new Ring();\n  r.me = r;\n}\n\n";
    let body = "const p = new Plain();\n  p.me = p;";
    let program = |dispose: &str| {
        let main = SRC
            .replace("BODY", body)
            .replace("  console.log(each", "  ring();\n  console.log(each");
        lower_src(&(rings.replace("DISPOSE", dispose) + &main))
    };
    let writes = program("[Symbol.dispose]() {\n    drain();\n  }");
    let nothing = program("n: i64 = 0;");
    for f in ["each", "first"] {
        assert!(shares(&writes, f) >= 2, "{f}:\n{writes}");
        assert_eq!(shares(&nothing, f), 1, "{f}:\n{nothing}");
    }
}
