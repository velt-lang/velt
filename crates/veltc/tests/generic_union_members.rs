//! A generic recursive union whose members hold it, as the nodes of a generic syntax tree do
//! (#5554): each member is named once inside another. Written out there, 8 members took 40 s and
//! gave 4.4 GB of VIR, and 10 didn't end.

mod no_window;
mod test_dir;

/// A union of `n` such members and a value of it.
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
