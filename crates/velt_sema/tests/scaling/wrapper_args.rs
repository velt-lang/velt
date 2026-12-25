//! Calls that may give back a wrapper as the type of an argument, nested in each other's arguments
//! in a module's constant: each checks its arguments again once the wrapper's errors are known
//! (`body::expr::wrapped_args`), which was 2^n checks for n levels.

use super::common::programs::{load_src_at, Loaded};
use super::{check_work, counted_work, serial};

const LIB: &str = "export const boom: any = { f: (): void => { throw new TypeError(\"t\"); } };
function kept<T>(v: T): T {
  const f: any = v;
  return ((...a: any[]) => f(...a)) as T;
}
export function slot<T>(x: unknown, make: () => T): () => T { return () => kept(make()); }
export function box<T>(o: { fn: T; other: unknown }): () => T { return () => kept(o.fn); }
export function lift<T>(x: T): () => T { return () => kept(x); }
export function two<A, B>(a: A, b: B): (k: number) => A | B {
  const x = kept(a);
  const y = kept(b);
  return (k) => (k > 0 ? x : y);
}
";

/// `open` and `close` around each other `n` times, in a constant of an imported module.
fn nested(n: usize, (open, close): (&str, &str)) -> Loaded {
    let dir = std::env::temp_dir().join(format!("velt-wrapper-args-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.velt"), LIB).unwrap();
    let uses = format!(
        "import {{ slot, box, lift, two, boom }} from \"./lib\";
const made = {}() => \"x\"{};
export function use(): string {{ boom.f(); return typeof made; }}
",
        open.repeat(n),
        close.repeat(n)
    );
    std::fs::write(dir.join("uses.velt"), uses).unwrap();
    let main = "import { use } from \"./uses\";\ntry { console.log(use()); } catch (e) { console.log(String(e)); }\n";
    let loaded = load_src_at(&dir.join("main.velt"), main);
    let _ = std::fs::remove_dir_all(&dir);
    loaded
}

#[test]
fn nested_calls_with_wrappers_remember_their_type_arguments() {
    let _serial = serial();
    for shape in [
        ("slot(", ", () => () => \"s\")"),
        ("box({ fn: () => \"b\", other: ", " })"),
        ("lift(", ")"),
        ("two(", ", () => \"t\")"),
    ] {
        let arrows = |n: usize| {
            let [c] = counted_work(&nested(n, shape), &|| [check_work().closure_checks]);
            c
        };
        let base = arrows(1);
        let (small, large) = (arrows(8) - base, arrows(16) - base);
        eprintln!(
            "{}: {small} arrows checked for 8 levels, {large} for 16",
            shape.0
        );
        // Each level may be checked once more per level around it.
        assert!(
            large <= small.max(1) * 5,
            "`{}`: {small} arrows checked for 8 levels, {large} for 16",
            shape.0
        );
    }
}
