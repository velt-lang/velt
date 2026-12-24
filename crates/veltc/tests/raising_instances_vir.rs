//! A `TypeError` of Velt's own checks (a member of `null` through `any`) leaves a function to the
//! `catch` of a caller (#5594) through a second instance of the function, `<symbol>_T`. Only a
//! function that may raise one, called where a `catch` takes it, has one, and the instance every
//! other call uses keeps its signature: such calls must cost what they did.

mod no_window;
mod test_dir;

const SRC: &str = "function read(z: any): number { return z.q; }
function mid(z: any): number { return read(z) + 1; }
function own(z: any): number { if (z === 3) throw new RangeError('three'); return read(z); }
function never(n: number): number { return n * 2; }
function caught(z: any): number { try { return mid(z) + never(2); } catch { return 0; } }
console.log(CAUGHT, mid({ q: 2 }), own({ q: 3 }), never(4));
";

/// The functions of the program `src` (not std's) as VIR names them, with their signatures.
fn functions(src: &str) -> Vec<String> {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let mut fns: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_prefix("fn#")?.split_once(' '))
        .filter_map(|(_, f)| f.strip_prefix("internal "))
        .filter(|f| !f.starts_with("_V3std"))
        .filter(|f| {
            ["read", "mid", "own", "never", "caught"]
                .iter()
                .any(|n| f.contains(&format!("{}{n}", n.len())))
        })
        .map(|f| f.trim_end_matches(" {").to_string())
        .collect();
    fns.sort();
    fns
}

#[test]
fn only_calls_a_catch_takes_a_type_error_of_have_a_second_instance() {
    let plain = [
        "_V3mid(ptr) -> f64",
        "_V3own(ptr, ptr) -> unit",
        "_V4read(ptr) -> f64",
        "_V5never(f64) -> f64",
    ];
    assert_eq!(functions(&SRC.replace("CAUGHT", "0")), plain);
    let mut all = plain.to_vec();
    all.extend([
        "_V3mid_T(ptr, ptr) -> unit",
        "_V4read_T(ptr, ptr) -> unit",
        "_V6caught(ptr) -> f64",
    ]);
    all.sort_unstable();
    assert_eq!(functions(&SRC.replace("CAUGHT", "caught({ q: 1 })")), all);
}
