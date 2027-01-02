//! Saves under `velt dev` of a program whose top-level variables await and are read by functions (#1450): `main`
//! evaluates them, so an edited one restarts the program, and each keeps its own place when one is added
//! before others or taken out again.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::Dev;

const PROGRAM: &str = r#"async function load(n: number): Promise<number> {
  await yieldNow();
  return n;
}
const n = await load(2);
const t = n * 2;
const names = await Promise.all([load(1), load(n)]);
let shown = "";
function show(): void {
  const now = `shows ${n} ${t} ${names.join()}`;
  if (now !== shown) {
    shown = now;
    console.log(now);
  }
}
setInterval(() => show(), 5);
"#;

#[test]
fn saves_of_variables_that_await() {
    let dir = test_dir::TestDir::new();
    let write = |text: &str| std::fs::write(dir.path().join("main.velt"), text).unwrap();
    write(PROGRAM);
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[]);
    let start = dev.mark();
    let wait = |mark, line: &str| {
        (dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{line}: {e}"));
    };
    wait(start, "shows 2 4 1,2");
    let mut text = PROGRAM.to_string();
    for (from, to, shows) in [
        // A constant made from one: swapped in, with the awaited value there is.
        ("n * 2", "n * 10", "shows 2 20 1,2"),
        ("load(2)", "load(5)", "shows 5 50 1,5"),
        // One more, between others.
        (
            "const t = n",
            "const z = await load(70);\nconst t = z + n",
            "shows 5 120 1,5",
        ),
        (
            "const z = await load(70);\nconst t = z + n",
            "const t = n",
            "shows 5 50 1,5",
        ),
    ] {
        assert!(text.contains(from), "{from}");
        text = text.replacen(from, to, 1);
        let mark = dev.mark();
        write(&text);
        wait(mark, shows);
    }
}
