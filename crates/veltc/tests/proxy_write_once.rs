//! A write of a field through a proxy, where the `set` trap may throw, is a call of one function per type
//! of the value: written out at each write it was the largest part of a program's code whose `Map`s may be
//! proxies (#7066).

mod no_window;
mod test_dir;

const SRC: &str = include_str!("../../../tests/golden/lang/proxy_write_error_handed_on.velt");

#[test]
fn a_function_that_writes_through_a_proxy_runs_no_trap_itself() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let vir = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let mut writes = 0;
    for f in vir.split("\nfn#").skip(1) {
        let head = f.split('(').next().unwrap_or_default();
        let name = head.split(' ').next_back().unwrap_or_default();
        if !["_V4fill", "_V5plain"].contains(&name) {
            continue;
        }
        let body = f.split("\n}").next().unwrap_or_default();
        writes += body.matches(" _Gproxysettry_").count();
        assert!(
            !body.contains("proxySet"),
            "`{name}` runs the trap:\n{body}"
        );
        assert!(
            !body.contains("uncaughtReport("),
            "`{name}` writes a report:\n{body}"
        );
    }
    assert_eq!(writes, 5, "the writes of `fill` and `plain`");
}
