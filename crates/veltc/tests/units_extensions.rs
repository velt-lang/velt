//! The `extend` blocks of std's own inside (std/collections/btree/inline_key.velt's `inlineQuad` of a
//! string) in a check by std's unit on disk, which has those of all of std: a program that doesn't load
//! their module has none of their methods, and may have its own of the same name, as in a check that
//! loads std on demand.

mod no_window;
mod test_dir;

use std::path::Path;
use std::process::Output;

const OWN: &str = "extend string {\n  inlineQuad(): number {\n    return this.length;\n  }\n}\n";

/// `velt run main.velt` in `dir`, which has std's unit on disk (`units`) or checks whole.
fn run(dir: &Path, units: bool) -> Output {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "main.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off");
    match units {
        true => cmd
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", dir.join("units"))
            .env("VELT_UNITS_MAKE", "1"),
        false => cmd.env("VELT_UNITS", "off"),
    };
    cmd.output().unwrap()
}

#[test]
fn a_block_inside_std_is_no_rival_of_a_program_s() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let program = format!("{OWN}console.log(\"abc\".inlineQuad());\n");
    std::fs::write(dir.join("main.velt"), program).unwrap();
    // The first by the unit makes it, the second has it from the disk.
    for units in [false, true, true] {
        let out = run(dir, units);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "by the unit: {units}\n{said}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n");
    }
    // A program that loads the block's module has two to choose from, either way.
    let program = format!(
        "import {{ BTreeMap }} from \"velt/collections\";\n{OWN}const m = new BTreeMap<string, number>();\n\
         m.set(\"abc\", 1);\nconsole.log(\"abc\".inlineQuad(), m.size);\n"
    );
    std::fs::write(dir.join("main.velt"), program).unwrap();
    for units in [false, true] {
        let out = run(dir, units);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(
            said.contains("ambiguous extension method `inlineQuad` on `string`"),
            "by the unit: {units}\n{said}"
        );
    }
    // And one that loads it not, and has no method of its own, has none.
    let refused = "error: no method named `inlineQuad` found for type `string`";
    std::fs::write(
        dir.join("main.velt"),
        "console.log(\"abc\".inlineQuad(0));\n",
    )
    .unwrap();
    for units in [false, true] {
        let out = run(dir, units);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(refused), "by the unit: {units}\n{said}");
    }
    // What a program's own code has loaded by using it stays.
    std::fs::write(
        dir.join("main.velt"),
        "console.log((1.256).toFixed(2), Math.cbrt(27), \"a\".localeCompare(\"b\"));\n",
    )
    .unwrap();
    for units in [false, true] {
        let out = run(dir, units);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "by the unit: {units}\n{said}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "1.26 3 -1\n");
    }
}
