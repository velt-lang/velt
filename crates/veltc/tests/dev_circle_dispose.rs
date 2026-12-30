//! Whether dropping an object may run code of the program is asked of the whole program at once (velt_vir
//! `glue/drop_code.rs`) and kept with its type for the cycle collector: a save in `velt dev` that gives a
//! class in a circle a `[Symbol.dispose]`, or takes it away, has the new answer.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};

/// Makes circles, collects them and prints how many said they were dropped; `more` is in the class.
fn program(version: &str, more: &str) -> String {
    format!(
        "import {{ cycles }} from \"velt/mem\";
let dropped = 0;
class Tree {{
  up: Tree | null = null;
  on: (() => void)[] = [];
  {more}
}}
function grow(): void {{
  const t = new Tree();
  const u = new Tree();
  t.up = u;
  u.up = t;
  t.on.push(() => {{ u.up = null; }});
}}
async function main(): Promise<void> {{
  while (true) {{
    dropped = 0;
    for (let i = 0; i < 10; i++) grow();
    cycles.collect();
    console.log(`{version} ${{dropped}}`);
    await sleep(20);
  }}
}}
"
    )
}

#[test]
fn a_class_in_a_circle_gains_and_loses_its_dispose() {
    let dir = test_dir::TestDir::new();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, program("without", "")).unwrap();
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEV_VERIFY", "1")]);
    let printed = |mark, line| {
        dev.wait_stdout(mark, line)
            .unwrap_or_else(|e| panic!("{e}"))
    };
    printed(Mark::default(), "without 0");
    let dispose = "[Symbol.dispose](): void { dropped++; }";
    for (version, more, line) in [
        ("gained", dispose, "gained 20"),
        ("lost", "", "lost 0"),
        ("again", dispose, "again 20"),
    ] {
        let mark = dev.mark();
        let beside = main.with_extension("tmp");
        std::fs::write(&beside, program(version, more)).unwrap();
        std::fs::rename(&beside, &main).unwrap();
        printed(mark, line);
    }
}
