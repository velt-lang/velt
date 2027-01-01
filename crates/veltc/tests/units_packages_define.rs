//! The packages of a program checked in a unit kept on disk (`units_packages.rs`), where a package
//! has a `define` of its own: the unit holds the package as it was read, so a program that lays
//! other values over the package's gets a unit of its own, and each prints what a whole build of
//! it prints, in either order over one cache.

mod no_window;
mod test_dir;
mod units_packages_ways;

use std::path::Path;

use units_packages_ways::*;

/// The package's manifest with `define`, and the program's with its own or none.
fn manifests(dir: &Path, lib: &str, app: Option<&str>) {
    let manifest = |rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
    };
    let define = |name: &str| format!("define: {{ __NAME__: '\"{name}\"' }}");
    let put = |path: &str, text: String| std::fs::write(dir.join(path), text).unwrap();
    put(
        "lib/package.velt",
        manifest(&format!("name: \"lib\", {}", define(lib))),
    );
    let own = app.map(|a| format!("{}, ", define(a))).unwrap_or_default();
    let rest = format!("name: \"app\", {own}dependencies: {{ lib: {{ path: \"../lib\" }} }}");
    put("app/package.velt", manifest(&rest));
}

#[test]
fn a_package_s_own_define_and_the_program_s_over_it_have_units_of_their_own() {
    for first_own in [true, false] {
        let dir = test_dir::TestDir::new();
        let dir = dir.path();
        write(dir, "a", "n + 1", APP);
        let order = if first_own {
            [None, Some("app")]
        } else {
            [Some("app"), None]
        };
        let want = |app: Option<&str>| format!("{}2 2 13\n", app.unwrap_or("lib"));
        // Each made, then each again from what is there: nothing of one serves the other.
        for round in 0..2 {
            for app in order {
                manifests(dir, "lib", app);
                let ran = same(dir, ALL);
                assert_eq!(ran.out, want(app), "round {round}: {}", ran.said);
                assert_eq!(ran.loaded, round, "round {round}: {}", ran.said);
            }
        }
        let made = units(dir).len();
        // The package's own value changes: the program that leaves it alone sees it, the other
        // keeps its own.
        manifests(dir, "other", None);
        let ran = same(dir, ALL);
        assert_eq!(ran.out, "other2 2 13\n", "{}", ran.said);
        manifests(dir, "other", Some("app"));
        let ran = same(dir, ALL);
        assert_eq!(ran.out, "app2 2 13\n", "{}", ran.said);
        assert!(units(dir).len() > made, "no unit for the package read anew");
    }
}
