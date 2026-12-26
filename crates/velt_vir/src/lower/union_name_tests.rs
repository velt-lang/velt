//! What a union's layout is called (`Cx::tagged_names`): a function's fingerprint has it in it.

use crate::fingerprint::{Canon, Fingerprint, Mode};
use crate::LowerOptions;

const GENERIC: &str = r#"
class First {
  constructor(public n: number) {}
}
class Second {
  constructor(public n: number) {}
}
function pick<T>(x: T | First): number {
  return x instanceof First ? x.n : -1;
}
function give<T>(v: T): number {
  return pick<T>(v);
}
console.log(new First(1).n, give<Second>(new Second(5)));
"#;

/// The fingerprints of `pick<Second>` and `give<Second>` in program `src`.
fn prints(src: &str, mode: Mode) -> Vec<(String, Fingerprint)> {
    let (p, sm) = crate::tests::std_src::check_src_map(src, None);
    let opts = LowerOptions {
        source_map: Some(&sm),
        ..Default::default()
    };
    let (program, ..) = crate::lower::lower_program_kept(&p, &opts, false, true);
    let canon = Canon::new(&program, mode);
    let mut out: Vec<(String, Fingerprint)> = (program.funcs.iter())
        .filter(|f| f.symbol.contains("pick_T") || f.symbol.contains("give_T"))
        .map(|f| (f.symbol.clone(), canon.function(f)))
        .collect();
    out.sort();
    assert_eq!(out.len(), 2, "{out:?}");
    out
}

#[test]
fn an_unrelated_union_of_the_same_members_changes_no_fingerprint() {
    // (Of the program's own classes, as std has unions of its own. Its members are in the same order
    // as the generic one's; where they are not, the tags differ too: #7689.)
    let unrelated = [
        "function other(id: First | Second): string { return typeof id; }\nconsole.log(other(new First(1)));",
        "type Id = Second | First;\nfunction other(id: Id): string { return typeof id; }\nconsole.log(other(new First(1)));",
    ];
    for mode in [Mode::Link, Mode::HotReload] {
        let alone = prints(GENERIC, mode);
        for more in unrelated {
            assert_eq!(alone, prints(&format!("{GENERIC}{more}\n"), mode), "{more}");
        }
    }
}
