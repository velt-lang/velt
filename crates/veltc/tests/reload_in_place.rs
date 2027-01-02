//! A save under `velt dev` that runs a module-level initializer again while the program goes on: the
//! initializer sees every function of the new version, also where the program's threads reach the
//! version while its functions are still being put in place, one after the other. The pause between them
//! (`VELT_DEV_SWAP_PAUSE`) lets many ticks fall there.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::Dev;
use test_dir::TestDir;

const PAUSE: (&str, &str) = ("VELT_DEV_SWAP_PAUSE", "20");

/// Tasks on every worker read `d`, and call `twice`, which `d`'s initializer calls too.
const MAIN: &str = "
import { d, twice } from \"./values\";
async function reads(): Promise<void> {
  let sum = 0;
  while (true) {
    await sleep(1);
    sum += d.n + twice();
  }
}
async function main() {
  for (let i = 0; i < 6; i++) {
    spawn(reads());
  }
  let shown = \"\";
  let ticks = 0;
  while (true) {
    ticks++;
    const now = `shows ${d.n}`;
    if (now !== shown) {
      shown = now;
      console.log(now + (ticks > 1 ? \" kept\" : \" started\"));
    }
    await sleep(3);
  }
}
";

/// `d` is `n * n`, and one more where the version adds a function.
fn values(n: usize, adds: bool) -> String {
    let (added, call) = match adds {
        true => (
            "function added(): number { return N - N + 1; }\n",
            " + added()",
        ),
        false => ("", ""),
    };
    format!(
        "const N = {n};
class K {{ size(): number {{ return N; }} }}
const base = {{ n: N, k: new K() }};
export function twice(): number {{ return base.n * base.k.size(); }}
{added}export const d = {{ n: twice(){call} }};
"
    )
}

fn saves(env: &[(&str, &str)]) {
    let dir = TestDir::new();
    let file = dir.path().join("values.velt");
    std::fs::write(&file, values(2, false)).expect("written");
    std::fs::write(dir.path().join("main.velt"), MAIN).expect("written");
    let dev = Dev::start_with_env(dir.path(), &["-v"], env);
    let start = dev.mark();
    dev.wait_stdout(start, "shows 4 started").expect("starts");
    for (n, adds) in [(3, false), (5, true), (6, true), (7, false)] {
        let mark = dev.mark();
        std::fs::write(&file, values(n, adds)).expect("written");
        let want = format!("shows {} kept", n * n + usize::from(adds));
        dev.wait_stdout(mark, &want)
            .unwrap_or_else(|e| panic!("{n}, adds {adds}: {e}"));
    }
}

#[test]
fn from_a_kept_check() {
    saves(&[PAUSE]);
}

/// Every save is built whole.
#[test]
fn from_a_whole_build() {
    saves(&[PAUSE, ("VELT_DEV_WARM", "off")]);
}
