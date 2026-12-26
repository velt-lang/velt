//! A program built in turn whole, over std's unit, and with its packages in it (velt_sema `units`,
//! #7066) is checked once each time: the code its last build of the same kind generated is offered
//! to it (veltc `generate/cache.rs`), not another kind's, which it would find stale and check the
//! program again without. And with a mistake in it, once too.

mod no_window;
mod test_dir;

use std::path::Path;

const LIB: &str = r#"export class Item {
  constructor(public id: number, public tags: string[]) {}
}
export function shown(items: Item[]): string {
  return JSON.stringify(items);
}
"#;

const APP: &str = r#"import { Item, shown } from "lib";

class Order {
  constructor(public items: Item[], public note: string) {}
}
const items = [new Item(1, ["a"])];
console.log(shown(items), JSON.stringify(new Order(items, "n")));
"#;

/// The ways, by `VELT_UNITS` and `VELT_UNITS_PACKAGES`.
const WAYS: [(&str, &str); 3] = [("off", "0"), ("2", "0"), ("2", "all")];

/// `velt check` of the program in `dir`: what it says, and how many checks it made.
fn check(dir: &Path, (units, packages): (&str, &str)) -> (String, usize) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.join("app"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS", units)
        .env("VELT_UNITS_PACKAGES", packages)
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_SEMA_TIMINGS", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    let checks = said.lines().filter(|l| *l == "velt-sema: totals").count();
    let own = |l: &&str| !l.starts_with("velt-sema") && !l.starts_with("velt-units");
    (
        said.lines().filter(own).collect::<Vec<_>>().join("\n"),
        checks,
    )
}

#[test]
fn a_program_checked_in_turn_by_several_ways_is_checked_once_each_time() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let put = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
    };
    put("lib/package.velt", &manifest("name: \"lib\""));
    put("lib/src/lib.velt", LIB);
    put(
        "app/package.velt",
        &manifest("name: \"app\", dependencies: { lib: { path: \"../lib\" } }"),
    );
    put("app/main.velt", APP);
    // Each way makes its unit and its generated code.
    for way in WAYS.iter().chain(&WAYS) {
        assert_eq!(check(dir, *way).0, "", "{way:?}");
    }
    for way in WAYS.iter().chain(&WAYS) {
        assert_eq!(check(dir, *way), (String::new(), 1), "{way:?}");
    }
    put(
        "app/main.velt",
        &format!("{APP}const n: number = \"text\";\nconsole.log(n, nothing);\n"),
    );
    let whole = check(dir, WAYS[0]);
    assert!(whole.0.contains("mismatched types") && whole.0.contains("nothing"));
    for way in WAYS {
        assert_eq!(check(dir, way), (whole.0.clone(), 1), "{way:?}");
    }
}
