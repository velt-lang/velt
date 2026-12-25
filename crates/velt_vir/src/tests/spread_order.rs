//! What the key order of a spread's result costs (lower/spread_word.rs): nothing for a type whose
//! keys the program never lists (velt_sema `key_order_seen`), and no loop over all keys of each
//! source for one it lists.

use super::*;

/// The blocks of `merged`, a spread of two `Style`s, in a program that ends with `rest`.
fn blocks(rest: &str) -> usize {
    let src = format!(
        "type Style = {{ fill?: string; pad?: number; font?: string }};\n\
         const base: Style = {{ pad: 4, font: \"sans\" }};\n\
         function merged(s: Style): Style {{ return {{ ...base, ...s }}; }}\n\
         const m = merged({{ font: \"mono\", fill: \"red\" }});\n{rest}\n"
    );
    user_fn(&lower_src(&src), "merged").blocks.len()
}

#[test]
fn only_a_type_whose_keys_are_listed_pays_for_their_order() {
    let quiet = blocks("console.log(m.pad ?? 0);");
    for rest in [
        "console.log(Object.keys(m).join());",
        "console.log(m);",
        "const a: any = m;\nconsole.log(a.pad);",
        "console.log({ ...m, id: 1 });",
        "throw m as any;",
    ] {
        let listed = blocks(rest);
        assert!(listed > quiet, "{rest}: {listed} blocks, {quiet} unlisted");
        // The keys the second source adds are found in one loop.
        assert!(
            listed <= quiet + 12,
            "{rest}: {listed} blocks, {quiet} unlisted"
        );
    }
}
