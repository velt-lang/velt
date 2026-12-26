//! std's object conversions and looks in a check by units (`VELT_UNITS=2`, velt_sema
//! `object_copies`, #2943): std's check of them keeps them (`units::Summaries::copies`) and the
//! app's check checks them again with the program's writes and looks, as a whole-program check
//! does. std's generic code numbers its dynamic conversions among std's own (`Seen::Dynamic`), so
//! the app's check numbers its own after them; and what std's stage found of the program's own
//! code (whether it makes proxies, none) is asked again by the app's.

mod no_window;
mod test_dir;

/// `velt check` of `src`, by units in the mode `VELT_UNITS` gives or not (`None`): whether it
/// passed, and its error lines.
fn check(src: &str, units: Option<&str>) -> (bool, Vec<String>) {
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
        Some(mode) => cmd.env("VELT_UNITS", mode),
        None => cmd.env("VELT_UNITS", "off"),
    };
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).replace('\\', "/");
    assert!(!said.contains("panicked"), "units={units:?}:\n{said}");
    let errors = (said.lines())
        .filter(|l| l.contains("error"))
        .map(str::to_string)
        .collect();
    (out.status.success(), errors)
}

/// Checked by units as by a whole-program check: whether it passes and its errors.
fn same_both_ways(src: &str, valid: bool) {
    let whole = check(src, None);
    let units = check(src, Some("2"));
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

/// `velt check` of the golden `path` from its own directory, by units in the mode `VELT_UNITS`
/// gives or not (`None`): its status and its output.
fn check_golden(path: &str, units: Option<&str>) -> (bool, String) {
    golden("check", path, units)
}

/// `velt <command>` of the golden `path`, as [`check_golden`].
fn golden(command: &str, path: &str, units: Option<&str>) -> (bool, String) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(path);
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.arg(command)
        .arg(file.file_name().unwrap())
        .current_dir(file.parent().unwrap())
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    match units {
        Some(mode) => cmd.env("VELT_UNITS", mode),
        None => cmd.env("VELT_UNITS", "off"),
    };
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).replace('\\', "/");
    assert!(!said.contains("panicked"), "units={units:?}:\n{said}");
    let said: Vec<&str> = (said.lines())
        .filter(|l| !l.starts_with("velt-units:"))
        .collect();
    (out.status.success(), said.join("\n"))
}

/// std's check records the conversions and writes of every std body, the app's check those of
/// the std code the program reaches, as a whole-program check does: a copy in a std body the
/// program doesn't reach (`CustomEvent`'s options) was refused for the program's write through
/// `any`, and a record write in one (`cookie.velt`, `Float32Array`) was named as the write a
/// program's record copy would miss, instead of the program's own. In one context too, where
/// std's bodies are checked with the program's (#5340).
#[test]
fn std_s_copies_and_writes_in_code_the_program_does_not_reach_are_not_the_program_s() {
    for path in [
        "lang/errors/generic_key_constraint.velt",
        "lang/errors/record_widen_copy_write.velt",
        "lang/errors/record_rest_moved_copy_kept.velt",
        // A record write in std's JSON walk, which `JSON.stringify` reaches through the code its
        // generator writes, not through a call the walk sees: it stays.
        "lang/errors/index_signature_member_copies.velt",
    ] {
        let whole = check_golden(path, None);
        assert!(!whole.0, "{path}: an error golden");
        assert_eq!(whole, check_golden(path, Some("2")), "{path}");
        assert_eq!(
            whole,
            check_golden(path, Some("1")),
            "{path}, in one context"
        );
    }
}

/// The error types of function types written without `throws` move one closure per check, up to
/// the check limit; in one context the program's definitions follow std's, whose count may change
/// from one check to the next, and the sets named the program's classes by the `DefId`s of the
/// check before: each move cost a check, and the limit was reported two closures early (#5340).
#[test]
fn the_throws_rounds_reach_as_far_in_one_context() {
    let path = "lang/errors/throws_fn_type_limit.velt";
    let whole = check_golden(path, None);
    assert!(!whole.0, "{path}: an error golden");
    assert_eq!(
        whole,
        check_golden(path, Some("1")),
        "{path}, in one context"
    );
    assert_eq!(whole, check_golden(path, Some("2")), "{path}");
}

/// A closure that rethrows what `g` throws, stored into `f1`'s parameter: a second check with
/// the sets of the first, in one context with the program's definitions at other `DefId`s. The
/// signatures read the sets before they named the definitions again, so `f1`'s type threw
/// nothing, while the sets found had what the closure throws: the closure was refused in place
/// of another check (#5340).
const RETHROWN: &str = "THROWN\n\nfunction f0(g: () => number): number {\n  return f1(() => {\n    try {\n      return g() + 1;\n    } catch (e) {\n      const x = e;\n      throw x;\n    }\n  });\n}\n\nfunction f1(g: () => number): number {\n  return g();\n}\n\ntry {\n  console.log(\n    f0(() => {\n      throw VALUE;\n    }),\n  );\n} catch (e) {\n  console.log(\"caught\");\n}\n";

#[test]
fn a_signature_reads_the_sets_with_the_definitions_of_its_own_check() {
    for (thrown, value) in [
        ("class End extends Error {}", "new End(\"e\")"),
        (
            "class End<T> extends Error {\n  constructor(readonly v: T) {\n    super(\"e\");\n  }\n}",
            "new End<number>(1)",
        ),
    ] {
        let src = RETHROWN.replace("THROWN", thrown).replace("VALUE", value);
        let whole = check(&src, None);
        assert!(whole.0, "whole-program:\n{src}\n{:?}", whole.1);
        assert_eq!(whole, check(&src, Some("1")), "in one context:\n{src}");
        assert_eq!(whole, check(&src, Some("2")), "{src}");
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
    let whole = check_golden(path, None);
    assert!(whole.0, "{path}: {}", whole.1);
    assert_eq!(whole, check_golden(path, Some("2")), "{path}");
    // In one context the lists hold std's copies and the program's (#5340).
    assert_eq!(
        whole,
        check_golden(path, Some("1")),
        "{path}, in one context"
    );
}

/// By units, what live code prints is asked before the check that names a type whose fields never
/// end: the walk over what a printed value holds stops at such a type, as the others do, and the
/// program gets the error a whole-program check gives. In a build: a check alone doesn't ask.
#[test]
fn a_type_whose_fields_never_end_is_named_by_units_too() {
    for path in [
        "lang/errors/growing_type_argument_in_static.velt",
        "lang/errors/growing_type_made_in_static.velt",
        "lang/errors/growing_type_written.velt",
    ] {
        let whole = golden("build", path, None);
        assert!(!whole.0, "{path}: an error golden");
        assert_eq!(whole, golden("build", path, Some("2")), "{path}");
    }
}
