//! What one more list type costs a program with an `any` (std/lang/hooks/array_view.velt). An `any` that
//! is written through may give any array to a field typed `T[]`, which is a view of it then, so the view's
//! functions are made for every element type an `any` can reach, whether a program ever makes one or not.
//! A generated user interface has a hundred such types: what is made for each of them has to stay small.

mod no_window;
mod test_dir;

/// The optimized VIR of a program that holds an object with `n` lists, each of its own object type, in an
/// `any`, and writes one number through it.
fn vir_of(n: usize) -> String {
    let each = |f: &dyn Fn(usize) -> String| (0..n).map(f).collect::<Vec<_>>();
    let types = each(&|i| format!("interface L{i} {{ q{i}: number; w: string; n: number[] }}\n"));
    let fields = each(&|i| format!("l{i}: L{i}[]"));
    let values = each(&|i| format!("l{i}: [{{ q{i}: n, w: \"l\", n: [1] }}]"));
    let src = format!(
        "{}interface R {{ id: number; {} }}
const mk = (n: number): R => ({{ id: n, {} }});
const p = new Proxy({{ c: 1 }} as any, {{}});
const v: any = mk(1);
v.id = 2;
console.log(p.c, v.id);
",
        types.concat(),
        fields.join("; "),
        values.join(", "),
    );
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir", "--release"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Lines of VIR for each further list type: 13,000 when every access that may shorten the mirror was made
/// again for each place that called it (`truncate` takes its caller's place), 10,000 since.
#[test]
fn a_list_type_an_any_reaches_costs_a_bounded_amount() {
    let (few, more) = (vir_of(2), vir_of(6));
    let lines = |vir: &str| vir.lines().filter(|l| l.starts_with("    ")).count();
    let each = (lines(&more) - lines(&few)) / 4;
    assert!(each < 11_000, "{each} lines of VIR for a list type");

    // One of each of the view's functions for an element type, not one for each caller of it.
    let named =
        |l: &&str| l.starts_with("fn#") && l.contains("mirrorReaches_T") && l.contains("q3");
    assert_eq!(
        more.lines().filter(named).count(),
        1,
        "`mirrorReaches` of `L3`"
    );
}
