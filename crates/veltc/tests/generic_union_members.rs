//! The tags and names of generic union members at an instance's type arguments.

mod no_window;
mod test_dir;

/// An adapter makes `T | U` at the two concrete arguments only during lowering. Whether std
/// already spelled that union (as when loaded up front) must not choose the tag of a string.
#[test]
fn an_unused_union_does_not_change_the_tags_of_an_instance() {
    let dir = test_dir::TestDir::new();
    let tags = |value: &str, ty: &str, other: &str, alias: &str| {
        let src = format!(
            r#"interface Box<T> {{ or<U>(u: U): T | U; }}
function box<T>(x: T): Box<T> {{
  return {{ or(u) {{ return x ?? u; }} }};
}}
const b: Box<any> = box({value}) as Box<{ty}>;
console.log(b.or({other}));
{alias}
"#
        );
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "--emit=vir", "main.velt"])
            .current_dir(dir.path())
            .env("VELT_UNITS", "off")
            .env("VELT_BUILD_CACHE", "off")
            .env_remove("VELT_EAGER_STD")
            .env_remove("VELT_CHECK_ALL_STD")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let vir = String::from_utf8(out.stdout).unwrap();
        vir.lines()
            .filter(|l| l.starts_with("agg#"))
            .filter_map(|l| l.split_once(' ')?.1.split_once(" size=").map(|p| p.0))
            .filter(|name| name.starts_with("string | f64::") || name.starts_with("f64 | string::"))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let want = ["string | f64::string", "string | f64::f64"];
    let alias = "type Alias = number | string;";
    assert_eq!(tags("3", "number", "\"z\"", alias), want);
    assert_eq!(tags("3", "number", "\"z\"", ""), want);
    assert_eq!(tags("\"z\"", "string", "3", ""), want);
}

/// A recursive union like a syntax tree (#5554). Spelling each of its members in full
/// inside another took 40 s and gave 4.4 GB of VIR for eight members, and ten didn't end.
fn program(n: usize) -> String {
    let member = |i| format!("  | {{ t: \"k{i}\"; v: T; kids: E<T>[]; more: E<T>[] }}\n");
    let members: String = (0..n).map(member).collect();
    format!(
        "type E<T> =\n{members};\n\
         const e: E<number> = {{ t: \"k0\", v: 1, kids: [{{ t: \"k1\", v: 2, kids: [], more: [] }}], more: [] }};\n\
         console.log(e.kids[0]!.v, JSON.stringify(e.kids));\n"
    )
}

/// What `velt <args> main.velt` prints for `n` members.
fn velt(args: &[&str], n: usize) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), program(n)).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .arg("main.velt")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "velt {args:?}:\n{said}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn each_member_is_named_once_in_another() {
    // Counted before the larger union is built, which would not end.
    let size = velt(&["build", "--emit=vir"], 7).len();
    assert!(size < 20_000_000, "{size} bytes of VIR for 7 members");
    velt(&["check"], 40);
    let shown = velt(&["run"], 40);
    assert_eq!(
        shown,
        "2 [{\"t\":\"k1\",\"v\":2,\"kids\":[],\"more\":[]}]\n"
    );
}
