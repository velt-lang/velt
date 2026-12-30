//! How often a program is loaded at its first check, build and start of `velt dev`: a check from std's unit
//! on disk and a whole one read std another way, and which of the two it is to be is guessed before the load
//! (`driver::units_pay`). None parses a file of the program twice.

mod no_window;
mod test_dir;
mod unit_turn;

use std::path::Path;

/// Enough of std for the unit, with a word in its root file that says so.
const USES: &str = "async function f() {\n  await fetch(\"\");\n}\n\
                    console.log(JSON.stringify([step(1)]), \"a-b\".replace(/-/g, \"+\"), typeof f);\n";

/// `velt` in `dir` over its build cache `cache`: what it said.
fn velt(dir: &Path, cache: &str, args: &[&str]) -> String {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_CACHE", dir.join(cache))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_CACHE_WARM", "off")
        .env("VELT_UNITS_SAY", "1")
        // Without std's prebuilt objects each program has the runtime's functions too.
        .env("VELT_UNITS_FEW_FOR_BUILD", "600:610")
        .env("VELT_SHARE", dir.join("share"))
        .env("VELT_CLANG", dir.join("no-clang"));
    for v in ["VELT_UNITS", "VELT_UNITS_DISK", "VELT_UNITS_MAKE", "CI"] {
        cmd.env_remove(v);
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{args:?}: {said}");
    said
}

/// A module of `lines` lines whose `step` calls `next`'s, if there is one.
fn module(lines: usize, next: Option<&str>) -> String {
    let import = next.map_or(String::new(), |n| {
        format!("import {{ step as next }} from \"./{n}\";\n")
    });
    let of = if next.is_some() { "next(n)" } else { "n" };
    let body = format!("export function step(n: number): number {{\n  return {of} + 1;\n}}\n");
    format!(
        "{import}{body}{}",
        "// a line of the program\n".repeat(lines)
    )
}

/// The programs: their names, the files each has beside its root file, with how many lines.
const PROGRAMS: [(&str, &[usize]); 3] = [
    ("small", &[1, 1]),
    // Over the 40,000 bytes from which on a first check is whole: by one import, and by the last of several.
    ("large", &[4000, 1]),
    ("grows", &[600, 600, 600, 600, 1]),
];

fn write(dir: &Path, name: &str, more: &str, files: &[usize]) -> String {
    for (i, &lines) in files.iter().enumerate() {
        let next = (i + 1 < files.len()).then(|| format!("{name}{}", i + 1));
        let text = module(lines, next.as_deref());
        std::fs::write(dir.join(format!("{name}{i}.velt")), text).unwrap();
    }
    let main = format!("{name}{more}.velt");
    let text = format!("import {{ step }} from \"./{name}0\";\n{USES}// {more}\n");
    std::fs::write(dir.join(&main), text).unwrap();
    main
}

const AGAIN: &str = "loaded again";

#[test]
fn a_first_check_or_start_parses_no_file_twice() {
    let _turn = unit_turn::turn();
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("share/warm")).unwrap();
    std::fs::write(dir.join("share/warm/hi.velt"), "console.log(1);\n").unwrap();
    velt(dir, "warm", &["cache", "warm"]);
    for cache in ["warm", "empty"] {
        for (name, files) in PROGRAMS {
            for command in ["check", "build", "dev"] {
                let main = write(dir, name, &format!("_{command}_{cache}"), files);
                let args = match command {
                    "check" => vec!["check", &main],
                    "build" => vec!["build", &main, "-o", "out"],
                    _ => vec!["dev", "--host", &main],
                };
                let said = velt(dir, cache, &args);
                let at = format!("{command} of {name}, {cache} cache: {said}");
                let twice = said.lines().filter(|l| l.contains(AGAIN)).count();
                // One that is found to be large on the way is loaded whole then.
                let large = name != "small" && cache == "warm" && command != "dev";
                assert_eq!(twice, usize::from(large), "{at}");
                let none = "loaded again, 0 files of the program parsed again";
                assert_eq!(said.contains(none), large, "{at}");
            }
        }
    }
    // One that std's unit can't serve for what its code does, which the check alone finds.
    let main = write(dir, "small", "_shapes", &[1, 1]);
    let text = std::fs::read_to_string(dir.join(&main)).unwrap();
    let shapes = "import type { Cookie } from \"velt/net/http\";\n\
                  declare module \"velt/net/http\" {\n  interface Cookie { mine?: number; }\n}\n\
                  const c = { name: \"a\", value: \"b\", mine: 1 } as Cookie;\nconsole.log(c.mine);\n";
    std::fs::write(dir.join(&main), format!("{text}{shapes}")).unwrap();
    let said = velt(dir, "warm", &["check", &main]);
    assert!(said.contains("can't serve this check"), "{said}");
    assert!(
        said.contains("loaded again, 0 files of the program parsed again"),
        "{said}"
    );
}
