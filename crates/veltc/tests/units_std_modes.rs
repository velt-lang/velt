//! By units, a std function that changes what it is given because the program's code does takes it
//! as it would in a whole-program check (velt_sema `ownership/std_callers.rs`): `JSON.stringify`
//! of a value whose `toJSON` changes its `this`. std's unit has it only read its value.

mod no_window;
mod test_dir;

/// What every program here starts with: objects with a text of their own, and code that takes the
/// memory of one given back.
const PARTS: &str = r#"
function long(a: string): string { return a + "-".repeat(40); }
function reuse(): number { return long("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class Part { text: string = long("a"); }
class Inner {
  part: Part = new Part();
  toJSON(): string { this.part = new Part(); reuse(); return "a"; }
}
class Outer { inner: Inner = new Inner(); }
"#;

/// `velt <command> main.velt` of `src`, by units (`units`) or whole.
fn velt(units: bool, command: &str, src: &str) -> (String, String) {
    velt_args(units, &[command, "main.velt"], src)
}

/// `velt <args>` of `src`, by units (`units`) or whole: what it printed, and its errors.
fn velt_args(units: bool, args: &[&str], src: &str) -> (String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), format!("{PARTS}{src}")).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir.path())
        .env("VELT_DEBUG_ALLOC", "1");
    match units {
        // std's unit is made for the check, not looked for on a disk that may lack it, where
        // the check would be of the whole program.
        true => cmd.env("VELT_UNITS", "2").env_remove("VELT_UNITS_DISK"),
        false => cmd.env_remove("VELT_UNITS"),
    };
    let out = cmd.output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    (text(out.stdout), text(out.stderr))
}

/// What the lowered code of `src` says of the parameters of the function with `name` in its symbol.
fn params(units: bool, src: &str, name: &str) -> Vec<String> {
    let (vir, err) = velt_args(units, &["build", "main.velt", "--emit", "vir"], src);
    let f = (vir.split("\nfn#"))
        .find(|f| f.lines().next().is_some_and(|l| l.contains(name)))
        .unwrap_or_else(|| panic!("no {name}, by units {units}: {err}"));
    (f.lines()
        .filter(|l| l.contains("param "))
        .map(str::to_string))
    .collect()
}

/// A part read before the call that replaces it stays the program's: through a generic function
/// of the program's, given the object itself, with `space`, and in what `JSON.parse` reads.
#[test]
fn a_part_a_to_json_replaces_outlives_the_text() {
    for call in [
        "text(o)",
        "JSON.stringify(o)",
        "JSON.stringify(o.inner)",
        "JSON.stringify(o, null, 2)",
        "JSON.parse(JSON.stringify(o)) as { inner: string }",
        "Response.json(o)",
    ] {
        let src = format!(
            "function text<T>(q: T): string {{ return JSON.stringify(q); }}\n\
             function read(o: Outer): number {{\n  const part = o.inner.part;\n  const made = {call};\n  \
             reuse();\n  return part.text.length;\n}}\n\
             console.log(read(new Outer()));\n"
        );
        for units in [false, true] {
            let (out, err) = velt(units, "run", &src);
            assert_eq!(out, "41\n", "{call}, by units {units}: {err}");
        }
    }
}

/// The same where std's callers are methods that read a stream: the text of a `Response` and of a
/// `Request`, in an async function.
#[test]
fn a_part_a_to_json_replaces_outlives_a_body_made_of_it() {
    let src = "async function main() {\n  const o = new Outer();\n  const first = o.inner.part;\n  \
               const answer = await Response.json(o).text();\n  const second = o.inner.part;\n  \
               const post = new Request(\"http://a.b/\", { method: \"POST\", body: JSON.stringify(o) });\n  \
               const sent = await post.text();\n  reuse();\n  \
               console.log(first.text.length, second.text.length, answer, sent);\n}\nmain();\n";
    for units in [false, true] {
        let (out, err) = velt(units, "run", src);
        let want = "41 41 {\"inner\":\"a\"} {\"inner\":\"a\"}\n";
        assert_eq!(out, want, "by units {units}: {err}");
    }
}

/// The methods of `Set` with a set-like object of the program's whose `has` and `keys` change it take
/// it as one they change: by units they promised to leave it alone.
#[test]
fn a_set_s_methods_change_a_set_like_object_that_counts_its_calls() {
    let src = r#"
class Counts implements ReadonlySetLike<number> {
  calls = 0;
  readonly size: usize = 2;
  has(v: number): boolean { this.calls++; return v === 1; }
  keys(): Iterator<number> { this.calls += 10; return [1, 5][Symbol.iterator](); }
}
const c = new Counts();
console.log(new Set([1, 2]).intersection(c).size, new Set([1, 2]).union(c).size, c.calls);
"#;
    let (out, err) = velt(true, "run", src);
    assert_eq!(out, "1 3 12\n", "{err}");
    for method in ["SetM12intersection", "SetM5union"] {
        // The set-like one, after `this`.
        let other = |units| params(units, src, method).swap_remove(1);
        assert!(other(false).contains("// other"), "{method}");
        assert_eq!(other(false), other(true), "{method}");
    }
}

/// A part given to a function beside the object whose text replaces it is refused, by units with
/// the message of a whole-program check.
#[test]
fn a_part_beside_an_object_whose_text_replaces_it_is_refused() {
    let src = "function read(part: Part, o: Outer): number {\n  JSON.stringify(o);\n  \
               return part.text.length;\n}\n\
               const outer = new Outer();\nconsole.log(read(outer.inner.part, outer));\n";
    let (_, whole) = velt(false, "check", src);
    let (_, units) = velt(true, "check", src);
    assert!(whole.contains("may modify `outer`"), "{whole}");
    assert_eq!(whole, units);
}

/// The functions of std that hand a value on to what the program's `toJSON` changes are compiled as
/// in a whole-program build: `JSON.stringify` too takes its value as one it changes.
#[test]
fn std_s_function_is_compiled_as_in_a_whole_program_build() {
    let src = "console.log(JSON.stringify(new Outer()));\n";
    let whole = params(false, src, "JSONM9stringify");
    assert!(!whole.is_empty());
    assert_eq!(whole, params(true, src, "JSONM9stringify"));
}

/// A `toJSON` that changes nothing leaves `JSON.stringify` a reader: the same program is accepted.
#[test]
fn a_part_beside_an_object_whose_text_only_reads_is_accepted() {
    let src =
        "class Still { part: Part = new Part(); toJSON(): string { return this.part.text; } }\n\
               function read(part: Part, o: Still): number {\n  JSON.stringify(o);\n  \
               return part.text.length;\n}\n\
               const still = new Still();\nconsole.log(read(still.part, still));\n";
    for units in [false, true] {
        let (_, err) = velt(units, "check", src);
        assert!(!err.contains("error"), "by units {units}: {err}");
    }
}
