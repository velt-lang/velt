//! The `debug-runtime` condition of std's map ([`super::conditional`]): a build that links a
//! debug runtime selects std's variant for it.

use super::conditional_tests::{std_with_imports, STD_IMPORTS};
use super::tests::{load, messages, paths, Tree};
use super::*;

/// A build that links a debug runtime has std's own `debug-runtime` condition: std's map selects
/// its variant (a package's map may not name it: `vpm::imports` tests).
#[test]
fn a_debug_runtime_selects_stds_debug_variant() {
    let t = Tree::new();
    let std = std_with_imports(
        &t,
        &STD_IMPORTS.replace("{ js:", "{ \"debug-runtime\": \"./x/t/js.velt\", js:"),
    );
    let root = t.write(
        "main.velt",
        "import { t } from \"velt/x\";\nfunction main() { t(); }\n",
    );
    for (debug_runtime, variant) in [(false, "std/x/t/native"), (true, "std/x/t/js")] {
        let o = LoadOptions {
            std_root: Some(std.clone()),
            target: Some("x86_64-unknown-linux-gnu".into()),
            debug_runtime,
            check_variants: true,
            ..Default::default()
        };
        let (l, d, _) = load(&root, o);
        assert!(d.is_empty(), "{:?}", messages(&d));
        assert!(paths(&l).contains(&variant), "{:?}", paths(&l));
    }
}
