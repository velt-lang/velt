//! Saves that put a use of a method of std's in, and take it out again: the functions it calls come to
//! the program and leave it, which says nothing about the other functions.

use super::{Differential, Reload};

/// A program of two files whose `label` gives `text`.
fn program(text: &str) -> String {
    format!(
        "import {{ Row, title }} from \"./rows\";
function label(r: Row): string {{ return {text}; }}
function main(): void {{
  for (const r of [new Row(\"a\", 1), new Row(\"b\", 2)]) {{ console.log(label(r), title(r)); }}
}}
"
    )
}

/// A class whose constructor writes a field once others may see the object: such late writes are a part
/// of what is known of the program's writes to fields (velt_vir `ctor_writes.rs`).
const ROWS: &str = "export const all: Row[] = [];
export class Row {
  name: string;
  constructor(name: string, public count: number) {
    this.name = \"\";
    all.push(this);
    this.name = name;
  }
}
export function title(r: Row): string { return `${r.name} of ${all.length}: ${r.count}`; }
";

/// Out, in, out and in again: each save lowers the functions of the edited file alone, and is a cold
/// build's program (`Differential::reload`). Each lowered every function of the program, as what was
/// known of the writes to fields was compared without its late ones.
#[test]
fn a_save_with_another_method_of_std_lowers_the_edited_file_alone() {
    for method in [
        "r.name.toUpperCase()",
        "r.name.trimEnd()",
        "r.name.padStart(4)",
    ] {
        let first = program(method);
        let mut d = Differential::start(&[("main.velt", &first), ("rows.velt", ROWS)])
            .expect("the program builds");
        for text in ["r.name", method, "r.name", method] {
            let out = d.reload(&[("main.velt", &program(text))]);
            assert!(matches!(out, Reload::Warm), "{method}, {text}: {out:?}");
            assert_eq!(d.whole, None, "{method}, {text}: lowered whole");
            let own = |f: &String| f.contains("label") || f.contains("main");
            assert!(d.again.iter().all(own), "{method}, {text}: {:?}", d.again);
        }
    }
}

/// The first use of a method in code that runs: the check knows it of a function nobody calls, whose code isn't
/// lowered. So its functions are new, and one that is inlined into its callers has none but the edited code. Each
/// such save lowered every function of the program.
#[test]
fn a_save_with_the_first_use_of_a_std_method_lowers_no_other_code() {
    for method in [
        "r.name.trimEnd()",
        "r.name.trimStart() + r.name.trim()",
        "r.name.padStart(4)",
        "`${r.name.at(-1)}`",
        "`${r.name.includes(\"a\")}`",
        "`${Math.hypot(r.count, 2)}`",
        // Twice in the edited code.
        "r.name.trimEnd() + `${r.count} `.trimEnd()",
    ] {
        let rows = format!("{ROWS}export function unused(r: Row): string {{ return {method}; }}\n");
        let first = program("r.name");
        let mut d = Differential::start(&[("main.velt", &first), ("rows.velt", &rows)])
            .expect("the program builds");
        for text in [method, "r.name", method] {
            let out = d.reload(&[("main.velt", &program(text))]);
            assert!(matches!(out, Reload::Warm), "{method}, {text}: {out:?}");
            // (`at` may change what `label` tells its callers, which is another reason.)
            let interface = |why: &str| why.contains("the interface of label");
            assert!(
                d.whole.as_deref().is_none_or(interface),
                "{method}, {text}: {:?}",
                d.whole
            );
            if d.whole.is_some() {
                continue;
            }
            let others = |f: &&String| f.contains("title") || f.contains("Row");
            assert_eq!(d.again.iter().find(others), None, "{method}, {text}");
        }
    }
}

/// The same method where another module of the running program has it already: no function is new.
#[test]
fn a_std_method_another_module_uses_already_comes_to_an_edit() {
    let rows = ROWS.replace("${r.name} of", "${r.name.trimEnd()} of");
    assert_ne!(rows, ROWS);
    let mut d = Differential::start(&[("main.velt", &program("r.name")), ("rows.velt", &rows)])
        .expect("the program builds");
    for text in ["r.name.trimEnd()", "r.name", "r.name.trimEnd().trimEnd()"] {
        let out = d.reload(&[("main.velt", &program(text))]);
        assert!(matches!(out, Reload::Warm), "{text}: {out:?}");
        assert_eq!(d.whole, None, "{text}: lowered whole");
    }
}
