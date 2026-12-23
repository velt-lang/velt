//! Types that refer to each other, as those of a syntax tree do, are each looked at once by
//! lowering and by the generator of `JSON.stringify` (#5597). Both followed every path through
//! them before: 22 types took seconds and 1.4 GB, 40 didn't end. Counted in the VIR's text (which
//! names every type in the symbols of its glue), not in time. That `JSON.stringify` and
//! `JSON.parse` of 80 types compile at all is their generators' test: one that runs longer than
//! 30 s is an error (#5617).

mod no_window;
mod test_dir;

/// `n` unions of two interfaces, each referring to two of the unions, and a value of the first.
fn program(n: usize, main: &str) -> String {
    let mut src = String::new();
    for i in 0..n {
        let (a, b) = ((i + 1) % n, (i * 7 + 3) % n);
        src += &format!(
            "interface I{i} {{ t: {i}; to: C{a} | null; g: C{b} | null }}\ninterface E{i} {{ end: C{i} | null }}\ntype C{i} = I{i} | E{i};\n"
        );
    }
    src + "const c: C0 = { t: 0, to: { end: null }, g: null };\n" + main + "\n"
}

/// What `velt <args> main.velt` prints for `src`.
fn velt(args: &[&str], src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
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

/// Four times the types is at most `16 * 1.5` times the text: every type has glue, whose symbol
/// names the types it reaches.
fn grows_slowly(main: &str) {
    let sizes = [20, 40, 80].map(|n| velt(&["build", "--emit=vir"], &program(n, main)).len());
    println!("bytes of VIR for 20, 40 and 80 types: {sizes:?}");
    assert!(sizes[2] < 24 * sizes[0], "{sizes:?}");
    assert!(sizes[2] < 40_000_000, "{sizes:?}");
}

#[test]
fn lowering_names_each_type_once() {
    grows_slowly("console.log(\"t\" in c);");
}

#[test]
fn stringify_looks_at_each_type_once() {
    grows_slowly("console.log(JSON.stringify(c));");
}

#[test]
fn eighty_types_check_and_run() {
    let src = program(80, "console.log(JSON.stringify(c), \"t\" in c);");
    velt(&["check"], &src);
    let shown = velt(&["run"], &src);
    assert_eq!(shown, "{\"t\":0,\"to\":{\"end\":null},\"g\":null} true\n");
}

/// Every type is told from the others in a document: the interfaces have a discriminant.
#[test]
fn eighty_types_are_parsed() {
    let mut src = String::new();
    for i in 0..80 {
        let (a, b) = ((i + 1) % 80, (i * 7 + 3) % 80);
        src += &format!(
            "interface I{i} {{ t: \"i{i}\"; to: C{a} | null; g: C{b} | null }}\ninterface E{i} {{ t: \"e{i}\"; end: C{i} | null }}\ntype C{i} = I{i} | E{i};\n"
        );
    }
    src += "const text = '{\"t\":\"i0\",\"to\":{\"t\":\"e1\",\"end\":null},\"g\":null}';\n";
    src += "const c = JSON.parse(text) as C0;\nconsole.log(c.t === \"i0\" && c.to !== null ? c.to.t : \"?\", JSON.stringify(c) === text);\n";
    assert_eq!(velt(&["run"], &src), "e1 true\n");
}
