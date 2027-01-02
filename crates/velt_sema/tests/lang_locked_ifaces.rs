//! A lock's callback that calls through an interface runs what its values may be, and nothing where the
//! program has no value of it (`ownership::locked::dispatch::never_runs`, #8397). An interface is not
//! without one because no class of the program names it: an object literal, an object that comes out of an
//! `any` and the interface's own default method count too.

mod common;

use common::programs::{err_src, ok_src};

/// `run` takes a `Keeps` and calls its `keep` with the locked value.
fn program(declared: &str, main: &str) -> String {
    format!(
        "interface Keeps {{ keep(o: Item): void }}
class Item {{ n = 1; }}
async function later(o: Item): Promise<void> {{ await null; o.n += 1; }}
const m = new Mutex<Item>(new Item());
function run(k: Keeps): void {{ m.with((v) => {{ k.keep(v); }}); }}
{declared}
function main(): void {{ {main} }}
main();
"
    )
}

const KEEP: &str = "keep(o: Item): void { later(o).catch(() => {}); }";

#[test]
fn a_value_of_the_interface_made_any_way_starts_its_promise() {
    for (declared, main) in [
        (
            format!("class Keeper implements Keeps {{ {KEEP} }}"),
            "run(new Keeper());".to_string(),
        ),
        (String::new(), format!("run({{ {KEEP} }});")),
        (
            String::new(),
            format!("const a: any = {{ {KEEP} }}; run(a as Keeps);"),
        ),
        (
            format!("class Keeper {{ {KEEP} }}"),
            "const a: any = new Keeper(); run(a as Keeps);".to_string(),
        ),
        (
            format!("interface More extends Keeps {{ more: number }} class Keeper implements More {{ more = 1; {KEEP} }}"),
            "const k: More = new Keeper(); run(k);".to_string(),
        ),
    ] {
        let e = err_src(&program(&declared, &main));
        assert!(
            e.contains("starts a promise with the locked value"),
            "{declared}\n{main}: {e}"
        );
    }
    // The interface's own default method, and a call of a type parameter's.
    let default = program("class Keeper implements Keeps {}", "run(new Keeper());")
        .replace("{ keep(o: Item): void }", &format!("{{ {KEEP} }}"));
    let param = program(
        &format!("class Keeper implements Keeps {{ {KEEP} }}"),
        "run(new Keeper());",
    )
    .replace("run(k: Keeps)", "run<K extends Keeps>(k: K)");
    for src in [default, param] {
        let e = err_src(&src);
        assert!(
            e.contains("starts a promise with the locked value"),
            "{src}: {e}"
        );
    }
}

/// Nothing implements `Keeps`; a class that has such a method and isn't one says nothing of it.
#[test]
fn an_interface_without_a_value_runs_nothing() {
    ok_src(&program(
        &format!("class Keeper {{ {KEEP} }}"),
        "const k = new Keeper(); k.keep(new Item()); console.log(typeof run);",
    ));
}
