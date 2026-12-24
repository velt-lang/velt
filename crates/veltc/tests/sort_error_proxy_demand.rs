//! A sort's comparator that throws, in a program where a `Proxy` may stand for an object, is
//! checked again as one that may throw (velt_sema `proxy_trap_adapt.rs`, #5909). The check
//! before loaded the executor for the adapter it made, which stayed: a program without a promise or
//! a timer had 1,029 functions more with std loaded on demand than with std up front.

mod no_window;
mod test_dir;

#[test]
fn a_sort_that_throws_beside_a_proxy_is_the_same_with_std_up_front() {
    let lang = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let home = test_dir::TestDir::new();
    let vir = |eager: bool| {
        let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
        c.args(["build", "any_call_caught_sort_proxy.velt", "--emit", "vir"])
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
        assert!(out.status.success(), "eager: {eager}\n{stderr}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let (demanded, eager) = (vir(false), vir(true));
    assert!(
        demanded == eager,
        "{} lines of VIR with std on demand, {} up front",
        demanded.lines().count(),
        eager.lines().count()
    );
}
