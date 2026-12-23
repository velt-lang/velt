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

#[test]
fn a_generator_function_held_as_any_runs_with_std_up_front() {
    for eager in [false, true] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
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
        assert_eq!(stdout, "1\ncaught\n", "eager: {eager}\n{stderr}");
    }
}
