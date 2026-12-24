//! A `for...of` over a Map in a release build: the walk's step is inlined into the loop, and the
//! work only a renumbered map needs (finding the place again, a segment's offset) stays a call of
//! one shared function. A copy of it in every loop was 2,000 lines of LLVM IR per loop.

mod no_window;
mod test_dir;

/// The release VIR of the program `src`.
fn release_vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "--emit", "vir", "main.velt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_map_walks_rare_work_stays_a_call() {
    let vir = release_vir(
        "class P {\n\
           v: number;\n\
           constructor(v: number) { this.v = v; }\n\
         }\n\
         function sumOne(m: Map<string, P>, d: number): number {\n\
           let t = 0;\n\
           for (const p of m.values()) { t += p.v; }\n\
           return d > 0 ? t + sumOne(m, d - 1) : t;\n\
         }\n\
         function sumTwo(m: Map<string, P>, d: number): number {\n\
           let t = 1;\n\
           for (const p of m.values()) { t *= p.v; }\n\
           return d > 0 ? t + sumTwo(m, d - 1) : t;\n\
         }\n\
         function main() {\n\
           const m = new Map<string, P>();\n\
           for (const a of process.argv) { m.set(a, new P(a.length)); }\n\
           m.delete(\"x\");\n\
           console.log(sumOne(m, process.argv.length), sumTwo(m, process.argv.length));\n\
         }\n",
    );
    for name in ["6sumOne(", "6sumTwo("] {
        let walk = (vir.split("\nfn#").skip(1))
            .find(|f| f.lines().next().is_some_and(|l| l.contains(name)))
            .unwrap_or_else(|| panic!("no `{name}` in\n{vir}"));
        for rare in ["mapPositionOfSeq", "mapSegmentAt"] {
            let calls = (walk.lines())
                .filter(|l| l.contains("call fn#") && l.contains(rare))
                .count();
            assert_eq!(calls, 1, "calls of {rare} in\n{walk}");
        }
    }
}
