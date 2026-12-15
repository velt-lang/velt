//! std's object conversions and looks in a check by units (`VELT_UNITS=2`, velt_sema
//! `object_copies`, #2943): std's check of them keeps them (`units::Summaries::copies`) and the
//! app's check checks them again with the program's writes and looks, as a whole-program check
//! does. std's generic code numbers its dynamic conversions among std's own (`Seen::Dynamic`), so
//! the app's check numbers its own after them; and what std's stage found of the program's own
//! code (whether it makes proxies, none) is asked again by the app's.

mod no_window;
mod test_dir;

/// `velt check` of `src`, by units when `units` is set: whether it passed, and its error lines.
fn check(src: &str, units: bool) -> (bool, Vec<String>) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    match units {
        true => cmd.env("VELT_UNITS", "2"),
        false => cmd.env_remove("VELT_UNITS"),
    };
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).replace('\\', "/");
    assert!(!said.contains("panicked"), "units={units}:\n{said}");
    let errors = (said.lines())
        .filter(|l| l.contains("error"))
        .map(str::to_string)
        .collect();
    (out.status.success(), errors)
}

/// Checked by units as by a whole-program check: whether it passes and its errors.
fn same_both_ways(src: &str, valid: bool) {
    let whole = check(src, false);
    let units = check(src, true);
    assert_eq!(whole.0, valid, "whole-program:\n{src}\n{:?}", whole.1);
    assert_eq!(whole, units, "{src}");
}

/// A record written with a `string | symbol` key instantiates std's record code, whose message
/// text (`keyText`) converts a key of the record's key type to `any`: a look std's check numbered
/// among std's dynamic conversions. A write through `any` then asks whether a dynamic conversion
/// may hold the copy `p` made, which read past the app's own list by units and panicked.
const KEYED: &str = "interface Point { x: number; y: number }\n\nfunction main() {\n  const r: Record<string, number> = {};\n  const k: string | symbol = Math.random() < 2 ? \"a\" : Symbol(\"s\");\n  r[k] = 1;\n  const n = { x: 1, y: 2, name: \"a\" };\n  const p: Point = n;\n  console.log(n.x, p.x);\n  const o: any = { x: 0 };\n  o.x = 5;\n  console.log(o.x, r[\"a\"]);\n}\n";

#[test]
fn std_s_dynamic_looks_keep_their_numbers_in_the_app_s_check() {
    same_both_ways(KEYED, true);
    // The copy converted to `any` and written through it: refused, as by a whole-program check.
    let written = KEYED.replace("const o: any = { x: 0 };", "const o: any = p;");
    same_both_ways(&written, false);
}

/// An object literal with a getter where a fields-only interface is expected is a view of it in
/// a program that makes proxies (`FnCx::accessor_literal_as`), and so is one cast to such an
/// interface. std's stage answered "no proxies" for std's code; by units the app's check took
/// that answer and refused both literals.
const ACCESSORS: &str = "interface Box { value: number }\n\ninterface Computed { readonly value: number }\n\nfunction wrap(n: number): Box {\n  let v = n;\n  return {\n    get value() {\n      return v;\n    },\n  };\n}\n\nfunction computed(read: () => number): Computed {\n  const obj = {\n    get value(): number {\n      return read();\n    },\n  };\n  return obj as Computed;\n}\n\nfunction main() {\n  const p = new Proxy({ a: 1 }, {});\n  console.log(p.a, wrap(3).value, computed(() => 2).value);\n}\n";

#[test]
fn whether_the_program_makes_proxies_is_asked_of_the_program() {
    same_both_ways(ACCESSORS, true);
}

/// `velt check` of the golden `path` from its own directory, by units or not: its status and its
/// output.
fn check_golden(path: &str, units: bool) -> (bool, String) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(path);
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.arg("check")
        .arg(file.file_name().unwrap())
        .current_dir(file.parent().unwrap())
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    match units {
        true => cmd.env("VELT_UNITS", "2"),
        false => cmd.env_remove("VELT_UNITS"),
    };
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).replace('\\', "/");
    assert!(!said.contains("panicked"), "units={units}:\n{said}");
    let said: Vec<&str> = (said.lines())
        .filter(|l| !l.starts_with("velt-units:"))
        .collect();
    (out.status.success(), said.join("\n"))
}

/// std's check records the conversions and writes of every std body, the app's check those of
/// the std code the program reaches, as a whole-program check does: a copy in a std body the
/// program doesn't reach (`CustomEvent`'s options) was refused for the program's write through
/// `any`, and a record write in one (`cookie.velt`, `Float32Array`) was named as the write a
/// program's record copy would miss, instead of the program's own.
#[test]
fn std_s_copies_and_writes_in_code_the_program_does_not_reach_are_not_the_program_s() {
    for path in [
        "lang/errors/generic_key_constraint.velt",
        "lang/errors/record_widen_fresh.velt",
        "lang/errors/record_widen_spread_write.velt",
        // A record write in std's JSON walk, which `JSON.stringify` reaches through the code its
        // generator writes, not through a call the walk sees: it stays.
        "lang/errors/index_signature_member_copies.velt",
    ] {
        let whole = check_golden(path, false);
        assert!(!whole.0, "{path}: an error golden");
        assert_eq!(whole, check_golden(path, true), "{path}");
    }
}

/// Whether a check looks at values (velt_sema `json`: generic code's looks, carried to its
/// callers' type arguments) is whether the program makes an object copy or freezes an object.
/// By units, std's copy in a body no program reaches (`CustomEvent`'s options) turned the looks
/// on for every program: a getter literal cast to `Box<T>` was then carried to `T = void`, and
/// the check reported `Box<void>` as having a `void` field (#4888).
#[test]
fn std_s_copies_the_program_does_not_reach_do_not_turn_looks_on() {
    let path = "lang/literal_view_record_fill.velt";
    let whole = check_golden(path, false);
    assert!(whole.0, "{path}: {}", whole.1);
    assert_eq!(whole, check_golden(path, true), "{path}");
}
