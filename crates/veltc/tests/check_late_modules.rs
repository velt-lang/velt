//! A class of a std module that a check loads once the methods of every class had been asked for has
//! its constructor live with it (velt_sema `body/lazy_std/live_methods.rs`). Found by the passes
//! after the bodies instead, it had `velt check` start over with it, the whole program a second time.

mod no_window;
mod test_dir;

/// What `%j` prints loads the hooks that keep an object's keys, whose class the function made of an `any`
/// has live; and the implementation the last cast makes has the passes ask for the methods again.
const PROGRAM: &str = r#"class Point {
  constructor(readonly x: number, readonly y: number) {}
}
interface Named {
  name(): string;
}
console.log("%s", new URL("https://example.com/a?b=1"));
console.log("%j", { a: 1, b: [true, null, "x"] });
console.log("%j", new Point(3, 4));
const f: any = (x: number) => "n" + x;
const g = f as (x: any) => unknown;
console.log(g(1));
const plain: any = { name: () => "p", x: 1 };
console.log((plain as Named).name());
"#;

#[test]
fn a_class_of_a_module_loaded_late_starts_no_round() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.path())
        .env(
            "VELT_STD",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../std"),
        )
        .env("VELT_CACHE_WARM", "off")
        .env("VELT_BUILD_CACHE", dir.path().join("cache"))
        .env("VELT_UNITS", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    // The program's rounds, and those of what of std is checked by itself before it: none is a second.
    let mut rounds = (said.lines()).filter_map(|l| l.split_once(" starts: ").map(|(_, why)| why));
    assert_eq!(rounds.next(), Some("first"), "{said}");
    assert_eq!(rounds.find(|why| *why != "first"), None, "{said}");
}
