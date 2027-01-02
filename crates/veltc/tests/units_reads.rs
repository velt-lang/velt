//! How many entries of std's unit on disk (`VELT_UNITS_DISK`, velt_sema `units::disk`) single passes of a
//! build read: each decodes one, and a pass that asks something of every definition of std's has all of
//! them decoded, for a program that has a few hundred (#7066). The sums are in units_disk.rs.

mod no_window;
mod test_dir;

use std::path::Path;

/// `await` on a file: the executor, and most of what std has of functions, constants and closures.
const READS_A_FILE: &str = "import { readFile } from \"velt/fs\";\n\
                            const text = await readFile(\"main.velt\");\n\
                            console.log(text.length);\n";

/// A program whose closures may be reached through what it stores them in.
const KEEPS_CLOSURES: &str =
    "class Holder {\n  fns: (() => string)[] = [(): string => \"hi\"];\n  \
    get first(): () => string {\n    return this.fns[0];\n  }\n  \
    call(): string {\n    return this.first();\n  }\n}\n\
    console.log(new Holder().call());\n";

fn velt(dir: &Path, args: &[&str], trace: Option<&str>) -> String {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env_remove("VELT_UNITS_DECODE_TRACE");
    if let Some(t) = trace {
        cmd.env("VELT_UNITS_DECODE_TRACE", t);
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    said
}

/// How many entries were decoded because a function read them first that has one of `names` in the line, as
/// `VELT_UNITS_DECODE_TRACE` lists them.
fn read_first_by(said: &str, names: &[&str]) -> usize {
    (said.lines())
        .filter(|l| names.iter().any(|n| l.contains(n)))
        .filter_map(|l| l.strip_prefix("velt-decode:"))
        .filter_map(|l| l.split_whitespace().next()?.parse::<usize>().ok())
        .sum()
}

/// Which closures a callee may keep is asked of the functions with code, not of the stubs of std's others;
/// which of std's constants are stored, and which module a hook is in, is in the unit's summary. Before, the
/// three decoded 1,400, 500 and 400 entries; the 230 left of the last are functions the program loads.
#[test]
fn passes_over_every_definition_leave_std_s_unread() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("main.velt"), READS_A_FILE).unwrap();
    velt(dir, &["check", "main.velt"], None);
    let build = ["build", "main.velt", "--emit", "vir"];
    let said = velt(dir, &build, Some("sites"));
    assert!(said.contains("velt-decode: total "), "{said}");
    // Windows has no names of functions without debug info, which CI builds without; how much is read
    // doesn't depend on the system.
    if cfg!(windows) {
        return;
    }
    // Without names in the list, every limit below would hold.
    assert!(read_first_by(&said, &["::"]) > 1000, "{said}");
    for (pass, most) in [
        (&["kept_closures"][..], 100),
        (&["module_state::order"], 100),
        // The file, and the module it is.
        (&["live_roots::", "live::roots::"], 300),
    ] {
        let read = read_first_by(&said, pass);
        assert!(
            read <= most,
            "{pass:?} read {read} entries of std's unit: {said}"
        );
    }
}

/// What a program puts in its containers is looked for in its own functions and types: reading each of
/// std's to see that it is std's decoded 39,000 entries, and was half of the check of this program.
#[test]
fn the_containers_of_closures_are_looked_for_without_reading_std() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("main.velt"), KEEPS_CLOSURES).unwrap();
    velt(dir, &["check", "main.velt"], None);
    let said = velt(dir, &["build", "main.velt", "--emit", "vir"], Some("sites"));
    assert!(said.contains("velt-decode: total "), "{said}");
    if cfg!(windows) {
        return;
    }
    assert!(read_first_by(&said, &["::"]) > 1000, "{said}");
    // Std's constants, which may hold closures, are still read: 5,200.
    let read = read_first_by(&said, &["containers::Containers"]);
    assert!(read <= 7000, "{read} entries: {said}");
}
