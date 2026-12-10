//! When a settling value crosses (`ownership::local_async::settles`, #379): a `transfer` moves
//! its value to the promise's home task, which std does only off that task, so its value crosses
//! once the function holding it may run elsewhere. Written as std code, which may call
//! `transfer`: each function below would stay on its task by its direct callers alone, and gets
//! off it another way.

mod common;

/// `src` checked as std code; the rendered diagnostics.
fn std_diagnostics(src: &str) -> String {
    let mut l = common::programs::load_src(src);
    let root = l.root;
    l.modules[root].is_std = true;
    let (_, d) = l.check();
    l.render(&d)
}

const HEAD: &str = "import { transfer } from \"velt/lang/intrinsics\";
type F = () => Promise<void>;
let KEPT: F[] = [];
// Settles with a closure that changes what it captured.
async function settle(): Promise<void> {
  let m = 0;
  KEPT.push(transfer<F>(async () => {
    m += 1;
  }));
}
";

/// A function a `spawn` calls runs on the new task, though the closure calling it stays here.
#[test]
fn a_transfer_in_a_spawned_function_crosses() {
    let d = std_diagnostics(&format!(
        "{HEAD}
         async function main() {{
           const run = async (): Promise<void> => {{
             await spawn(settle());
           }};
           await run();
         }}"
    ));
    assert!(d.contains("modifies captured `m`"), "{d}");
}

/// A function used as a value may be called from anywhere a function value gets, though its one
/// direct caller stays on its task.
#[test]
fn a_transfer_in_a_function_used_as_a_value_crosses() {
    let d = std_diagnostics(&format!(
        "{HEAD}
         async function main() {{
           const run = async (): Promise<void> => {{
             await settle();
             const s: () => Promise<void> = settle;
             await s();
           }};
           await run();
         }}"
    ));
    assert!(d.contains("modifies captured `m`"), "{d}");
}

/// A function no body calls (here the program's `main`) is called from outside what the graph
/// sees.
#[test]
fn a_transfer_in_a_function_nothing_calls_crosses() {
    let d = std_diagnostics(
        "import { transfer } from \"velt/lang/intrinsics\";
         type F = () => Promise<void>;
         let KEPT: F[] = [];
         async function main() {
           let m = 0;
           KEPT.push(transfer<F>(async () => {
             m += 1;
           }));
         }",
    );
    assert!(d.contains("modifies captured `m`"), "{d}");
}

/// A function only a closure that stays on its task calls, directly, stays there too: its
/// `transfer` never runs, and the closure it settles with keeps sharing its captures.
#[test]
fn a_transfer_only_a_local_closure_reaches_stays() {
    let d = std_diagnostics(&format!(
        "{HEAD}
         async function main() {{
           const run = async (): Promise<void> => {{
             await settle();
           }};
           await run();
         }}"
    ));
    assert!(!d.contains("error"), "{d}");
}
