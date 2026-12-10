//! Std's own `#name` imports left out of the variants' comparison (`LoadOptions::skip_std_variants`).

use super::{check, graph, io_package, map, std_with_imports, IO, STD_IMPORTS};
use crate::tests::{load, messages, Tree};
use crate::*;

/// A check by units loads every std file, so it would compare every one of std's own `#name`
/// imports; it leaves them out (`skip_std_variants`: `velt check --std` compares them, which a
/// program can't change), and a package's own `#name` is compared still.
#[test]
fn std_s_own_variants_can_be_left_out_of_the_comparison() {
    let t = Tree::new();
    let std = std_with_imports(&t, STD_IMPORTS);
    t.write(
        "std/x/t/js.velt",
        "export function t(): i64 { return 2; }\nexport function extra() {}\n",
    );
    let root = io_package(&t);
    t.write(
        "app/src/io/js.velt",
        "export function name(): string { return \"js\"; }\nexport function more() {}\n",
    );
    t.write(
        "app/src/main.velt",
        "import { name } from \"#io\";\nimport { t } from \"velt/x\";\nfunction main() { t(); }\n",
    );
    let g = graph(&t, map(&[("#io", IO)]));
    let compare = |skip_std_variants: bool| {
        let (_, d, _) = load(
            &root,
            LoadOptions {
                std_root: Some(std.clone()),
                skip_std_variants,
                ..check(&g)
            },
        );
        messages(&d)
    };
    let std_s = "`#t`: `extra` is exported by `./x/t/js.velt` but not by `./x/t/native.velt`";
    let all = compare(false);
    assert!(all.iter().any(|m| m == std_s), "{all:?}");
    assert!(all.iter().any(|m| m.contains("`more`")), "{all:?}");
    let program_s = compare(true);
    assert!(
        !program_s.iter().any(|m| m.contains("`#t`")),
        "{program_s:?}"
    );
    assert!(
        program_s.iter().any(|m| m.contains("`more`")),
        "{program_s:?}"
    );
}
