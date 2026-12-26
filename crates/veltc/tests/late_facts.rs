//! What a check learns only once its bodies are checked is asked for in one round (velt_sema
//! `rounds/late_facts.rs`). The program comes out as if each had got a round of its own
//! (`VELT_LATE_ALONE=1`), and with fewer rounds.

mod no_window;
mod test_dir;

/// The source of a golden that needs one such round alone.
macro_rules! golden {
    ($name:literal) => {
        include_str!(concat!("../../../tests/golden/lang/", $name, ".velt"))
    };
}

/// The VIR of a program that imports `a` and `b`, and the rounds its check took.
fn built(a: &str, b: &str, alone: bool) -> (String, usize) {
    let dir = test_dir::TestDir::new();
    let write = |name: &str, src: &str| std::fs::write(dir.path().join(name), src).unwrap();
    for (name, src) in [("a", a), ("b", b)] {
        let run = match src.contains("\nfunction main(") {
            true => "main();",
            false => "",
        };
        let module = format!("{src}\n{run}\nexport const {name} = 1;\n");
        write(&format!("{name}.velt"), &module);
    }
    let main = "import { a } from \"./a\";\nimport { b } from \"./b\";\nconsole.log(a + b);\n";
    write("main.velt", main);
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_UNITS")
        .env_remove("VELT_LATE_ALONE");
    if alone {
        cmd.env("VELT_LATE_ALONE", "1");
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    // Each round's line, not the summary's (which ends in `x<count>`).
    let summary = |l: &str| (l.trim_end().rsplit(' ').next()).is_some_and(|w| w.starts_with('x'));
    let rounds = (said.lines()).filter(|l| l.contains("round: ") && !summary(l));
    let rounds = rounds.count();
    (String::from_utf8_lossy(&out.stdout).into_owned(), rounds)
}

fn same_in_fewer_rounds(a: &str, b: &str) {
    let (together, few) = built(a, b, false);
    let (alone, many) = built(a, b, true);
    assert!(few < many, "{few} rounds together, {many} alone");
    let other = together.lines().zip(alone.lines()).find(|(x, y)| x != y);
    assert!(
        together == alone,
        "another program: {:?}",
        other.unwrap_or_default()
    );
}

#[test]
fn frozen_types_and_a_stopped_fill() {
    // The object is frozen in a type of its own: the fill is known to stop without that round.
    let frozen = "type Lit = { n: number; k: number };
const l: Lit = Object.freeze({ n: 1, k: 2 });
try { l.n = 4; } catch (e) { console.log(\"frozen\"); }
console.log(l.n);
";
    same_in_fewer_rounds(golden!("any_fill_stops_alone"), frozen);
}

#[test]
fn frozen_types_and_record_views() {
    same_in_fewer_rounds(
        golden!("object_freeze_union_member"),
        golden!("method_result_converts"),
    );
}

#[test]
fn frozen_types_and_record_refusals() {
    same_in_fewer_rounds(
        golden!("frozen_view_other_fields"),
        golden!("cast_literal_read"),
    );
}

#[test]
fn deleted_properties_and_record_refusals() {
    same_in_fewer_rounds(
        golden!("proxy_delete_falsish"),
        golden!("record_default_method_any"),
    );
}

#[test]
fn deleted_properties_and_std_code() {
    same_in_fewer_rounds(
        golden!("object_view_refused_absent_delete"),
        golden!("iface_any_args_from_dynamic"),
    );
}

#[test]
fn views_and_record_refusals() {
    same_in_fewer_rounds(
        golden!("cast_literal_read"),
        golden!("proxy_entries_view_free"),
    );
}
