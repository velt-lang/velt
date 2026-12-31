//! What the calls of a function pass it (velt_opt `numrep/params.rs`): nothing is said of a package's functions, so
//! a line that passes one another number lowers the edited functions alone. Of the program's own it is.

use super::differential::{Differential, Reload};

const APP: &str = "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"app\",
  version: \"0.1.0\",
  dependencies: { \"ui-kit\": { path: \"../kit\" } },
};
";
const KIT: &str = "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"ui-kit\", version: \"0.1.0\" };
";
const LIB: &str = "export { fr } from \"./tracks\";
export function repeat(times: number, of: string): string {
  let all = \"\";
  for (let i = 0; i < times; i++) { all += of; }
  return all;
}
";
const TRACKS: &str = "export function fr(parts: number): string { return `${parts * 2}fr`; }\n";

/// A program of two functions that both call `steps`, `repeat` and `fr`, one of them with `line`.
fn main(from: &str, line: &str) -> String {
    format!(
        "{from}
function same(): string {{ return repeat(2, fr(1)) + steps(5); }}
function edited(): string {{ return {line}; }}
function main(): void {{ console.log(same(), edited()); }}
"
    )
}

const OWN: &str = "function steps(n: number): number { let s = 0; for (let i = 0; i < n; i++) { s += i; } return s; }";

/// Saves `line` after `repeat(2, fr(1)) + steps(5)`, and it again. (Each version is compared with the cold one.)
fn whole_after(files: &[(&str, &str)], from: &str, line: &str) -> Option<String> {
    let first = main(from, "repeat(2, fr(1)) + steps(5)");
    let mut all = vec![("app/main.velt", first.as_str())];
    all.extend(files);
    let mut d = Differential::start_at(&all, "app/main.velt").expect("the program builds");
    let out = d.reload(&[("app/main.velt", &main(from, line))]);
    assert!(matches!(out, Reload::Warm), "{line}: {out:?}");
    let whole = d.whole.clone();
    let out = d.reload(&[("app/main.velt", &first)]);
    assert!(matches!(out, Reload::Warm), "{line}, taken out: {out:?}");
    assert_eq!(d.whole, None, "{line}, taken out");
    whole
}

const PARAMETER: &str = "is known to hold";

#[test]
fn a_line_that_passes_a_package_another_number_lowers_the_edited_function_alone() {
    let files = [
        ("app/package.velt", APP),
        ("kit/package.velt", KIT),
        ("kit/src/lib.velt", LIB),
        ("kit/src/tracks.velt", TRACKS),
    ];
    let from = format!("import {{ fr, repeat }} from \"ui-kit\";\n{OWN}");
    for line in [
        "repeat(2, fr(1.5)) + steps(5)",
        "repeat(same().length, fr(1)) + steps(5)",
        "repeat(-1, fr(-1)) + steps(7)",
    ] {
        assert_eq!(whole_after(&files, &from, line), None, "{line}");
    }
    // One of its own functions is optimized for what it is passed.
    let whole = whole_after(&files, &from, "repeat(2, fr(1)) + steps(2.5)");
    assert!(whole.is_some_and(|why| why.contains(PARAMETER)));
}

/// A package that others depend on is the program's own where it is what is built, and so are the files of a
/// program that is no package, also those outside its folder. (A folder called as the package is: its modules'
/// names start as a library's.)
#[test]
fn what_is_built_is_no_library() {
    let package = KIT.replace("ui-kit", "app");
    let own = "import { fr, repeat } from \"./app/lib\";";
    let beside = "import { fr, repeat } from \"../kit/src/lib\";";
    let user = APP
        .replace("name: \"app\"", "name: \"user\"")
        .replace("ui-kit", "app");
    let user = user.replace("../kit", "../app");
    let as_package = [
        ("app/package.velt", package.as_str()),
        ("app/app/lib.velt", LIB),
        ("app/app/tracks.velt", TRACKS),
        ("user/package.velt", &user),
    ];
    let without = [("kit/src/lib.velt", LIB), ("kit/src/tracks.velt", TRACKS)];
    for (files, from) in [(&as_package[..], own), (&without, beside)] {
        let from = format!("{from}\n{OWN}");
        let whole = whole_after(files, &from, "repeat(2, fr(1.5)) + steps(5)");
        assert!(whole.is_some_and(|why| why.contains(PARAMETER)), "{from}");
    }
}
