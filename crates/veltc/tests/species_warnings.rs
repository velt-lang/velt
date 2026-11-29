//! The warning a class extending a built-in class gets where the copies built-in methods make of
//! its objects are of the built-in class (#3817, velt_sema `body/expr/species.rs`): it names the
//! real reason, and a class that can't be a receiver's class (abstract), or whose constructor
//! is only restricted by its access modifier, gets none. A golden's `.stderr` can only say what
//! is there, so these say what isn't.

mod no_window;
mod test_dir;

/// `velt check`'s stderr for the program `src`, which must check.
fn check(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{stderr}");
    stderr
}

/// The warnings of `stderr` that name the class `c`.
fn warnings_of<'a>(stderr: &'a str, c: &str) -> Vec<&'a str> {
    let named = format!("`{c}`");
    (stderr.lines())
        .filter(|l| l.contains("warning:") && l.contains(&named))
        .collect()
}

/// Every copy a typed array of the class `c` makes: `slice`, `map`, `filter`, `subarray`.
fn copies(c: &str, make: &str) -> String {
    format!(
        "const x = {make};\nconsole.log(x.slice(1).length, x.map((v) => v).length, x.filter((v) => v > 0).length, x.subarray(1).length);\nconsole.log(\"{c}\");\n"
    )
}

#[test]
fn an_abstract_class_between_gets_no_warning() {
    let src = format!(
        "abstract class Shape extends Int32Array {{\n  abstract sides(): number;\n}}\nclass Square extends Shape {{\n  sides(): number {{\n    return 4;\n  }}\n}}\n{}",
        copies("Square", "new Square(3)")
    );
    let stderr = check(&src);
    assert!(warnings_of(&stderr, "Shape").is_empty(), "{stderr}");
    assert!(warnings_of(&stderr, "Square").is_empty(), "{stderr}");
}

#[test]
fn a_protected_or_private_constructor_gets_no_warning() {
    let src = format!(
        "class Guarded extends Int32Array {{\n  protected constructor(a: number | ArrayBuffer, o?: number, n?: number) {{\n    if (typeof a === \"number\") {{\n      super(a);\n    }} else {{\n      super(a, o, n);\n    }}\n  }}\n  static make(n: number): Guarded {{\n    return new Guarded(n);\n  }}\n}}\nclass Hidden extends Float64Array {{\n  private constructor(n: number) {{\n    super(n);\n  }}\n  static make(n: number): Hidden {{\n    return new Hidden(n);\n  }}\n}}\n{}console.log(Hidden.make(2).slice(1).length);\n",
        copies("Guarded", "Guarded.make(3)")
    );
    let stderr = check(&src);
    assert!(warnings_of(&stderr, "Guarded").is_empty(), "{stderr}");
    assert!(warnings_of(&stderr, "Hidden").is_empty(), "{stderr}");
}

#[test]
fn a_generic_class_is_told_it_is_generic() {
    let src = format!(
        "class Gen<T> extends Int32Array {{\n  label: T | null = null;\n}}\n{}",
        copies("Gen", "new Gen<string>(3)")
    );
    let stderr = check(&src);
    let w = warnings_of(&stderr, "Gen");
    assert_eq!(w.len(), 1, "{stderr}");
    assert!(w[0].contains("`Gen` is generic"), "{stderr}");
    assert!(!w[0].contains("can't take"), "{stderr}");
}

#[test]
fn a_constructor_that_cant_take_the_arguments_is_told_so() {
    let src = format!(
        "class Named extends Int32Array {{\n  constructor(name: string) {{\n    super(name.length);\n  }}\n}}\n{}",
        copies("Named", "new Named(\"abc\")")
    );
    let stderr = check(&src);
    let w = warnings_of(&stderr, "Named");
    assert_eq!(
        w.len(),
        2,
        "`(f64)` and `(ArrayBuffer, f64, f64)`: {stderr}"
    );
    assert!(w.iter().all(|l| l.contains("can't take")), "{stderr}");
}
