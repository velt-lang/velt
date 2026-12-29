//! Array views (#1485, velt_vir `lower/array_view.rs`): an array of another element type
//! converted to an array type is a view of that array. Only the array types such a conversion
//! targets carry the view code; a program without one has none of it, and the other array
//! types of a program with one are unchanged.

mod no_window;
mod test_dir;

/// The VIR of `src`, compiled as `main.velt`.
fn vir_of(src: &str) -> String {
    vir_for(src, &[])
}

/// The VIR of `src`, compiled as `main.velt` with `args` (a `--target`).
fn vir_for(src: &str, args: &[&str]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .args(args)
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

/// The number of calls in `vir` of functions whose name contains `name`.
fn calls(vir: &str, name: &str) -> usize {
    vir.lines()
        .filter(|l| !l.starts_with("fn#") && l.contains("call fn#") && l.contains(name))
        .count()
}

const PLAIN: &str = "
const xs: number[] = [1, 2, 3];
let n = 0;
for (const x of xs) {
  n += x;
}
console.log(n, xs.length);
";

#[test]
fn a_conversion_to_an_array_type_makes_views() {
    let src = format!("const kids: any = [\"a\", 1];\nconst v = kids as (string | number)[];\nconsole.log(v.length);\n{PLAIN}");
    let vir = vir_of(&src);
    assert!(
        calls(&vir, velt_common::std_hook_name!(array_view_new)) > 0,
        "no call of `arrayViewNew`"
    );
    assert!(
        calls(&vir, velt_common::std_hook_name!(array_view_sync)) > 0,
        "no sync of a view"
    );
}

#[test]
fn a_program_without_one_has_no_view_code() {
    let vir = vir_of(PLAIN);
    assert_eq!(calls(&vir, "arrayView"), 0, "view code without a view");
}

#[test]
fn other_array_types_are_unchanged() {
    // `number[]` is no view type, so its loop and `length` sync nothing: the only syncs are
    // those of the view type's own accesses (in `main` and the prelude's view functions).
    let with = vir_of(&format!(
        "const kids: any = [\"a\"];\nconst v = kids as string[];\nconsole.log(v.length);\n{PLAIN}"
    ));
    let alone =
        vir_of("const kids: any = [\"a\"];\nconst v = kids as string[];\nconsole.log(v.length);\n");
    assert_eq!(
        calls(&with, velt_common::std_hook_name!(array_view_sync)),
        calls(&alone, velt_common::std_hook_name!(array_view_sync))
    );
}

#[test]
fn a_loop_runs_its_original_for_a_view_through_a_cold_call() {
    // The loop of `sum` is versioned for the box of `xs` (a parameter the loop does not
    // change): the test before it calls std's `viewCold` on the way into the original
    // (for a view), once, and the copy for a plain array calls nothing.
    let vir = vir_of(COLD_LOOP);
    let sum: Vec<&str> = vir
        .split("\nfn#")
        .filter(|f| f.lines().next().is_some_and(|l| l.contains("sum(")))
        .collect();
    assert_eq!(sum.len(), 1, "no single `sum` in the VIR:\n{vir}");
    let cold = sum[0]
        .lines()
        .filter(|l| l.contains("call fn#") && l.contains(velt_common::std_hook_name!(view_cold)))
        .count();
    assert_eq!(cold, 1, "{}", sum[0]);
}

/// The program of [`a_loop_runs_its_original_for_a_view_through_a_cold_call`].
const COLD_LOOP: &str = "function sum(xs: string[]): number {
  let n = 0;
  for (let i = 0; i < xs.length; i++) {
    n += xs[i].length;
  }
  return n;
}
const kids: any = [\"a\", \"bc\"];
console.log(sum(kids as string[]), sum([\"x\"]));
";

#[test]
fn the_cold_call_survives_the_optimizer() {
    // `viewCold` is an internal function of the program whose only effect is a compare-and-swap
    // on a word nothing else uses: an optimizer that found it empty (a plain store to that word
    // goes) would delete it and every call of it, and the loop's original would no longer be
    // the rare one. The `--release` object still defines it, so a call of it is left.
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), COLD_LOOP).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args([
            "build",
            "main.velt",
            "--release",
            "--emit",
            "obj",
            "-o",
            "main.o",
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let obj = std::fs::read(dir.path().join("main.o")).unwrap();
    let name = velt_common::std_hook_name!(view_cold).as_bytes();
    assert!(
        obj.windows(name.len()).any(|w| w == name),
        "the `--release` object has no `{}`",
        velt_common::std_hook_name!(view_cold)
    );
}

#[test]
fn a_loop_copy_reads_past_the_length_of_a_row_its_test_found_plain_as_a_plain_array() {
    // In the copy of the loop of `total`, `rows[k][i]` reads the row whose header the loop's
    // test `i < rows[k].length` found plain, with nothing in between that may write memory: past
    // its length is the plain array's out-of-bounds error, so the copy goes on in its own access
    // past the length (which takes the header's address, as a view's would its mirror's)
    // instead of in the original's. The function has two of them, the original's and the copy's.
    let vir = vir_of(
        "function total(rows: string[][]): number {
  let n = 0;
  for (let k = 0; k < rows.length; k++) {
    for (let i = 0; i < rows[k].length; i++) {
      n += rows[k][i].length;
    }
  }
  return n;
}
const kids: any = [1, \"bc\"];
console.log(total([kids as string[], [\"x\"]]), total([[\"y\", \"zz\"]]));
",
    );
    let total: Vec<&str> = vir
        .split(
            "
fn#",
        )
        .filter(|f| f.lines().next().is_some_and(|l| l.contains("total(")))
        .collect();
    assert_eq!(
        total.len(),
        1,
        "no single `total` in the VIR:
{vir}"
    );
    let past = total[0].lines().filter(|l| l.contains("= &(*(*")).count();
    assert_eq!(past, 2, "{}", total[0]);
}

/// Is `rhs` a copy of a whole array header held in a box (`(*_3 as agg#5)`)?
fn whole_header_copy(rhs: &str) -> bool {
    rhs.starts_with("(*_") && rhs.ends_with(')') && rhs.contains(" as agg#")
}

#[test]
fn a_runtime_function_gets_an_array_of_a_view_type_in_place() {
    // #1831: `u8[]` is a view type here, so its arrays are boxed. `fill` of 16 bytes or more
    // stores to the array with `velt_simd_u8x16_store` (std/lang/bytes/copy.velt `fillBytes`),
    // which writes the array it is given (its parameter is not `readonly`): the extern gets the
    // box's own header, not a copy of it in a temporary (whose writes would be lost), and the
    // view's mirror is written back after the call. (It once was the runtime's builder push of a
    // `u8[]`'s bytes, and before that a TCP stream's `readInto`; std builds text and reads
    // streams without the runtime now.)
    const EXTERN: &str = "velt_simd_u8x16_store(";
    let vir = vir_of(
        "const ns: any = [1];\nconst bs = ns as u8[];\nfunction main() {\n  const buf: u8[] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18];\n  buf.fill(7);\n  console.log(bs.length, buf[17]);\n}\n",
    );
    let fns: Vec<&str> = vir
        .split("\nfn#")
        .filter(|f| {
            f.lines()
                .any(|l| l.contains("call extern#") && l.contains(EXTERN))
        })
        .collect();
    assert_eq!(
        fns.len(),
        1,
        "no single caller of `{EXTERN}` in the VIR:\n{vir}"
    );
    let exec: Vec<&str> = fns[0].lines().collect();
    let call = exec
        .iter()
        .position(|l| l.contains("call extern#") && l.contains(EXTERN))
        .unwrap();
    // Its second argument is the array (`(v, to, at)`).
    let arg = exec[call]
        .split_once(EXTERN)
        .and_then(|(_, a)| a.split(',').nth(1))
        .map(str::trim)
        .unwrap_or_else(|| panic!("cannot read the array argument of {}", exec[call]));
    let def = |local: &str| -> Vec<&str> {
        let lhs = format!("{local} = ");
        (exec.iter())
            .filter_map(|l| l.trim().strip_prefix(lhs.as_str()))
            .collect()
    };
    for rhs in def(arg) {
        if let Some(tmp) = rhs.strip_prefix('&') {
            assert!(
                !def(tmp).into_iter().any(whole_header_copy),
                "the target argument `{arg}` is a copy of the header:\n{}",
                exec.join("\n")
            );
        }
    }
    // The write-back, through the glue every access of the type shares, which calls std's.
    let flush = |l: &&&str| l.contains("call fn#") && l.contains("_Gviewflush_");
    let called = exec[call..].iter().find(flush).unwrap_or_else(|| {
        let text = exec.join("\n");
        panic!("no write-back of a view after the call:\n{text}")
    });
    let glue = called.split_once("_Gviewflush_").unwrap().1;
    let glue = format!("_Gviewflush_{}(", glue.split('(').next().unwrap());
    let body = (vir.split("\nfn#")).find(|f| f.lines().next().is_some_and(|l| l.contains(&glue)));
    let body = body.unwrap_or_else(|| panic!("no `{glue}` in the VIR"));
    assert_eq!(calls(body, "arrayViewFlush_T"), 1, "{body}");
}

#[test]
fn a_standard_library_class_has_no_any_glue_for_its_private_methods() {
    // #1831: a `RegExp` method called through `any` builds the class's call glue, which once
    // had a case for the private `matchAt(s, offsets: i64[], at)` too, converting an argument to
    // `i64[]` (so making it a view type for the whole program). No program can name it.
    let vir = vir_of("const a: any = /b/;\nconsole.log(a.test(\"abc\"));\n");
    let views = vir
        .lines()
        .filter(|l| l.starts_with("fn#") && l.contains("arrayView") && l.contains("_T3i64"))
        .count();
    assert_eq!(views, 0, "`i64[]` is a view type");
}
