//! A generator function written through `any` into a member returning a `Generator` of another
//! error type calls std's `anyGenerator` (std/lang/hooks/any_generator_view.velt, velt_sema
//! `body/expr/dynamic_generator.rs`), a module sema demands during the check. With std up front
//! (`VELT_EAGER_STD=1`) the check could not demand it, the error of that was dropped with the try
//! that converts the function, and the program stopped with a `TypeError` instead (#5593).

mod no_window;
mod test_dir;

const PROGRAM: &str = "type Holder = { each: () => Generator<number> };
const h: Holder = { each: function* () {} };
const a: any = h;
a.each = function* (): Generator<number> { yield 1; throw new Error(\"each\"); };
try { for (const v of h.each()) { console.log(v); } } catch (e) { console.log(\"caught\"); }
";

/// A cast of a generator from `any` (#5864), through the same module, and one of a generator that
/// throws nothing to another element type, through any_generator_plain.velt.
const CASTS: [(&str, &str); 2] = [
    (
        "function* g(): Generator<number> { yield 1; throw new Error(\"x\"); }
const a: any = g();
try { for (const v of a as Generator<number>) { console.log(v); } } catch (e) { console.log(\"caught\"); }
",
        "1\ncaught\n",
    ),
    (
        "function* g(): Generator<number> { yield 1; }
const a: any = g();
for (const v of a as Generator<number | string>) { console.log(v); }
",
        "1\n",
    ),
];

#[test]
fn a_generator_function_held_as_any_runs_with_std_up_front() {
    runs(PROGRAM, "1\ncaught\n");
}

#[test]
fn a_generator_cast_from_any_runs_with_std_up_front() {
    for (program, out) in CASTS {
        runs(program, out);
    }
}

/// `program` prints `expected` with std on demand and up front.
fn runs(program: &str, expected: &str) {
    for eager in [false, true] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), program).unwrap();
        let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
        c.args(["run", "main.velt"])
            .current_dir(dir.path())
            .env("NO_COLOR", "1")
            .env("VELT_BUILD_CACHE", "off");
        match eager {
            true => c.env("VELT_EAGER_STD", "1"),
            false => c.env_remove("VELT_EAGER_STD"),
        };
        let out = c.output().unwrap();
        let (stdout, stderr) = (
            String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
            String::from_utf8_lossy(&out.stderr),
        );
        assert_eq!(stdout, expected, "eager: {eager}\n{stderr}");
    }
}

/// The goldens that write generator functions through `any`: with std up front they had 14,000 to
/// 42,000 lines of VIR less. The identity test (`eager_std_identity`) compares one golden in
/// eight outside the nightly gate, and none of these is among them.
#[test]
fn programs_writing_generators_through_any_are_the_same_with_std_up_front() {
    let lang = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let home = test_dir::TestDir::new();
    for name in ["async_generator", "generator", "sync_generator"] {
        let file = format!("any_write_fn_{name}.velt");
        let vir = |eager: bool| {
            let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
            c.args(["build", &file, "--emit", "vir"])
                .current_dir(&lang)
                .env("VELT_HOME", home.path())
                .env("VELT_BUILD_CACHE", "off")
                .env("VELT_BUILD_STAMP", "off");
            match eager {
                true => c.env("VELT_EAGER_STD", "1"),
                false => c.env_remove("VELT_EAGER_STD"),
            };
            let out = c.output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{file}, eager: {eager}\n{stderr}");
            out.stdout
        };
        let (demanded, eager) = (vir(false), vir(true));
        let lines = |v: &[u8]| v.iter().filter(|&&b| b == b'\n').count();
        assert!(
            demanded == eager,
            "{file}: {} lines of VIR with std on demand, {} up front",
            lines(&demanded),
            lines(&eager)
        );
    }
}
