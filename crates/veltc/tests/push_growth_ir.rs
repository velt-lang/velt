//! What a loop that pushes keeps per element: its counter and the array's length and capacity.
//! The sizes the buffer grows by come from the capacity. Told on that path that the length equals
//! the capacity, LLVM computed them from the length, and the loop kept two or three more counters
//! up to date for every element, for a call that runs a few times.

mod optimized_ir;
mod test_dir;

const PROGRAM: &str = r#"
function main() {
  const xs: i64[] = [];
  for (let i = 0; i < 3000000; i++) {
    xs.push(i);
  }
  let sum = 0;
  for (const x of xs) {
    sum = (sum + x) % 1000003;
  }
  console.log(sum);
}
"#;

#[test]
fn a_push_grows_by_its_capacity() {
    let Some(clang) = velt_codegen_llvm::find_clang() else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let input = dir.path().join("main.velt");
    std::fs::write(&input, PROGRAM).unwrap();
    let mut checked = 0;
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let ir = optimized_ir::release_ir(&input, target);
        let Some(ir) = optimized_ir::optimized(&clang, ir, target) else {
            continue;
        };
        let start = ir.find("@velt_main(").expect("velt_main");
        let main = &ir[start..start + ir[start..].find("\n}").expect("its end")];
        // `call ptr @velt.heap.realloc(ptr %data, i64 %old, i64 %new)`, where the buffer isn't
        // the empty array's (a first round peeled off the loop has constants).
        let sizes: Vec<&str> = (main.lines())
            .filter(|l| l.contains("@velt.heap.realloc(ptr ") && !l.contains("(ptr null"))
            .filter_map(|l| {
                let args = &l[l.find("@velt.heap.realloc(")?..];
                optimized_ir::values(args).get(1).copied()
            })
            .collect();
        assert!(!sizes.is_empty(), "{target}: no growth in\n{main}");
        for size in sizes {
            let def = format!("%{size} = shl ");
            let line = (main.lines()).find(|l| l.trim_start().starts_with(&def));
            let line = line.unwrap_or_else(|| panic!("{target}: %{size} in\n{main}"));
            let of = optimized_ir::values(line)[1];
            // The value of the length or the counter: what an element adds one to.
            let counted = main
                .lines()
                .any(|l| l.contains(" = add ") && l.contains(&format!("%{of}, 1")));
            assert!(!counted, "{target}: %{size} is the length's:\n{main}");
        }
        checked += 1;
    }
    assert!(checked > 0 || cfg!(not(target_arch = "x86_64")));
}
