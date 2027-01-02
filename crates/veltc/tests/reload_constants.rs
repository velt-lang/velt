//! Chains of edits of module-level initializers in one running `velt dev`: after each, the program
//! shows what a fresh run of the edited sources shows, whether an initializer reads another value
//! itself, in a function it calls, or through a function kept in one, and what was counted since the
//! start is still there.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::Dev;
use test_dir::TestDir;

/// How many module-level values the program has, and how many edits a chain makes.
const VALUES: usize = 14;
const EDITS: usize = 12;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// One value: how its initializer uses an earlier one (`of`), and its number, which edits change.
struct Value {
    kind: usize,
    of: usize,
    n: usize,
}

/// The module of `values`: `v<i>.n` is each one's number.
fn module(values: &[Value]) -> String {
    let mut out = String::from(
        "type V = { n: number; f: () => number };
interface W { w(): number; }
class Other implements W { w(): number { return 0; } }
",
    );
    for (i, Value { kind, of, n }) in values.iter().enumerate() {
        out += &match kind {
            0 => format!("export const v{i}: V = {{ n: {n}, f: () => 0 }};\n"),
            1 => format!("export const v{i}: V = {{ n: v{of}.n + {n}, f: () => 1 }};\n"),
            2 => format!(
                "function g{i}(): number {{ return v{of}.n * 2; }}\nexport const v{i}: V = {{ n: g{i}() + {n}, f: () => 2 }};\n"
            ),
            // Reads it only when called: by another initializer (4), or by `main`.
            3 => format!("export const v{i}: V = {{ n: {n}, f: () => v{of}.n + 3 }};\n"),
            4 => format!("export const v{i}: V = {{ n: v{of}.f() + {n}, f: () => 4 }};\n"),
            // Through a function, or an object of an interface, that a helper made, and through a list
            // another initializer filled.
            5 => format!(
                "function make{i}(): () => number {{ return () => v{of}.n * 2; }}\nconst made{i} = make{i}();\nexport const v{i}: V = {{ n: made{i}() + {n}, f: made{i} }};\n"
            ),
            6 => format!(
                "class C{i} implements W {{ w(): number {{ return v{of}.n * 3; }} }}\nfunction pick{i}(n: number): W {{ return n > 0 ? new C{i}() : new Other(); }}\nconst w{i} = pick{i}(1);\nexport const v{i}: V = {{ n: w{i}.w() + {n}, f: () => 6 }};\n"
            ),
            7 => format!(
                "const list{i}: (() => number)[] = [];\nfunction fill{i}(): number {{ list{i}.push(() => v{of}.n * 2); return 1; }}\nconst filled{i} = {{ n: fill{i}() }};\nexport const v{i}: V = {{ n: list{i}[0]() + filled{i}.n + {n}, f: () => 7 }};\n"
            ),
            _ => format!(
                "export const v{i}: V = {{ n: [1, 2].map((x) => x * v{of}.n).reduce((a, b) => a + b, {n}), f: () => 8 }};\n"
            ),
        };
    }
    out
}

fn main_file() -> String {
    let names: Vec<String> = (0..VALUES).map(|i| format!("v{i}")).collect();
    let shown: Vec<String> = (names.iter())
        .map(|v| format!("${{{v}.n}}/${{{v}.f()}}"))
        .collect();
    format!(
        "import {{ {} }} from \"./values\";
let ticks = 0;
let shown = \"\";
function main() {{
  const show = () => {{
    ticks++;
    const now = `{}`;
    if (now !== shown) {{
      shown = now;
      console.log(\"shows \" + now);
      console.log(ticks > 1 ? \"kept\" : \"started\");
    }}
  }};
  show();
  if (process.argv.length < 3) {{
    setInterval(show, 5);
  }}
}}
",
        names.join(", "),
        shown.join(" ")
    )
}

/// What a fresh run of the program in `dir` shows.
fn fresh(dir: &std::path::Path) -> String {
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.args(["run", "main.velt", "--", "once"])
        .current_dir(dir);
    let out = velt.output().expect("velt runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = text.lines().find(|l| l.starts_with("shows "));
    line.unwrap_or_else(|| panic!("{text}{}", String::from_utf8_lossy(&out.stderr)))
        .to_string()
}

fn chain(seed: u64) {
    let mut rng = Rng(seed);
    let mut values: Vec<Value> = (0..VALUES)
        .map(|i| Value {
            kind: if i == 0 { 0 } else { rng.below(9) },
            of: rng.below(i.max(1)),
            n: i + 1,
        })
        .collect();
    let dir = TestDir::new();
    let file = dir.path().join("values.velt");
    std::fs::write(&file, module(&values)).expect("written");
    std::fs::write(dir.path().join("main.velt"), main_file()).expect("written");
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[]);
    let start = dev.mark();
    dev.wait_stdout(start, &fresh(dir.path()))
        .expect("the first version");
    for edit in 0..EDITS {
        let at = rng.below(VALUES);
        values[at].n += 100;
        let mark = dev.mark();
        std::fs::write(&file, module(&values)).expect("written");
        let want = fresh(dir.path());
        let ctx = format!("seed {seed}, edit {edit} (v{at}):\n{}", module(&values));
        let seen = (dev.wait_stdout(mark, &want)).and_then(|()| dev.wait_stdout(mark, "kept"));
        seen.unwrap_or_else(|e| panic!("{ctx}{e}"));
    }
}

#[test]
fn edited_initializers_give_what_a_fresh_run_gives() {
    chain(0x9e37_79b9_7f4a_7c15);
}

#[test]
fn edited_initializers_give_what_a_fresh_run_gives_in_another_order() {
    chain(0x1234_5678_9abc_def1);
}

/// Two files saved at once, each with a `K.size`: the one whose text stays the same, changed only by
/// the constant in it, isn't the other, and what an initializer made with it is made again.
#[test]
fn an_edited_function_is_not_one_of_the_same_name_elsewhere() {
    two_of_a_name(&[]);
}

/// The program runs on while a version's functions are put in place one after the other: an initializer
/// that calls one runs only once the last is there. With the pause between them many ticks fall there.
#[test]
fn an_initializer_waits_for_the_functions_it_calls() {
    two_of_a_name(&[("VELT_DEV_SWAP_PAUSE", "40")]);
}

fn two_of_a_name(env: &[(&str, &str)]) {
    let values = |n: usize| {
        format!(
            "import {{ K as O }} from \"./lib/b\";
const N = {n};
class K {{ size(): number {{ return N * 2; }} }}
const k = new K();
export const d = {{ n: k.size(), o: new O().size() }};
"
        )
    };
    let b = |n: usize| format!("export class K {{ size(): number {{ return {n}; }} }}\n");
    let main = "import { d } from \"./values\";
let ticks = 0;
let shown = \"\";
function main() {
  setInterval(() => {
    ticks++;
    const now = `shows ${d.n}`;
    if (now !== shown) {
      shown = now;
      console.log(now + (ticks > 1 ? \" kept\" : \" started\"));
    }
  }, 5);
}
";
    let dir = TestDir::new();
    let write = |name: &str, text: &str| {
        std::fs::write(dir.path().join(name), text).expect("written");
    };
    std::fs::create_dir(dir.path().join("lib")).expect("a directory");
    write("values.velt", &values(5));
    write("lib/b.velt", &b(1));
    write("main.velt", main);
    let dev = Dev::start_with_env(dir.path(), &["-v"], env);
    let start = dev.mark();
    dev.wait_stdout(start, "shows 10 started").expect("starts");
    for n in [8, 9, 11] {
        let mark = dev.mark();
        write("lib/b.velt", &b(n));
        write("values.velt", &values(n));
        dev.wait_stdout(mark, &format!("shows {} kept", n * 2))
            .unwrap_or_else(|e| panic!("{n}: {e}"));
    }
}

/// Twelve more chains, one after the other.
#[test]
#[ignore = "long: four minutes in a debug build"]
fn many_chains_of_edited_initializers_give_what_a_fresh_run_gives() {
    for seed in 1..=12u64 {
        chain(seed.wrapping_mul(0x5851_f42d_4c95_7f2d));
    }
}
