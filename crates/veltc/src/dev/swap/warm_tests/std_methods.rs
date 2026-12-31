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

/// A function of std's is compiled for whatever it may be passed: a `reduce` from another start than all before
/// it lowers the edited functions alone, put in and taken out.
#[test]
fn a_save_that_passes_std_another_number_lowers_the_edited_functions_alone() {
    let program = |start: &str| {
        format!(
            "function total(xs: number[]): number {{ return xs.reduce((a, b) => a + b, 0); }}
function other(xs: number[]): number {{ return xs.reduce((a, b) => a + b, {start}); }}
function main(): void {{ console.log(total([1.5, 2]), other([2.5, 3])); }}
"
        )
    };
    let mut d = Differential::start(&[("main.velt", &program("0"))]).expect("the program builds");
    for start in ["1", "0", "-1", "xs.length / 3", "0"] {
        let out = d.reload(&[("main.velt", &program(start))]);
        assert!(matches!(out, Reload::Warm), "{start}: {out:?}");
        assert_eq!(d.whole, None, "{start}: lowered whole");
        let std: Vec<_> = (d.again.iter().filter(|f| f.starts_with("_V3std"))).collect();
        assert!(std.is_empty(), "{start}: {std:?}");
    }
}
