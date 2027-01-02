//! A save in `velt dev` after a first check that found views of objects at its very end.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};

/// `shown` asks about the fields of a `Product`, or of a class no view is made of.
fn program(asked: &str) -> String {
    format!(
        "class Plain {{ id = 1; }}
class Product {{ name = \"pen\"; price = 2; }}
interface Noted {{ name: string; note?: string }}
const tracked: any = new Proxy({{ name: \"proxy\" }}, {{}});
const p: any = new Product();
function seen(): string {{ const n = p as Noted; n.note = \"seen\"; return `${{n.note}}`; }}
function shown(q: Product): string {{ const r = new Plain(); return \"note\" in {asked} ? \"yes\" : \"no\"; }}
async function main(): Promise<void> {{
  let last = \"\";
  while (true) {{
    const now = `${{seen()}} ${{shown(p as Product)}} ${{tracked.name}}`;
    if (now !== last) console.log(now);
    last = now;
    await sleep(1);
  }}
}}
"
    )
}

/// The first check finds the class a view adds a field to once nobody can ask any more, as
/// `VELT_VIEWS_ROUND=2` has it do, and makes no other round. An edited body that is the first to ask is
/// told of it (the check of a save asserts that the class is known there).
#[test]
fn an_edited_body_knows_a_class_the_first_check_found_at_its_end() {
    let dir = test_dir::TestDir::new();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, program("r")).unwrap();
    let env = [("VELT_VIEWS_ROUND", "2"), ("VELT_DEV_VERIFY", "1")];
    let dev = Dev::start_with_env(dir.path(), &["-v"], &env);
    let printed = |mark, line| {
        dev.wait_stdout(mark, line)
            .unwrap_or_else(|e| panic!("{e}"))
    };
    printed(Mark::default(), "seen no proxy");
    let mark = dev.mark();
    let beside = main.with_extension("tmp");
    std::fs::write(&beside, program("q")).unwrap();
    std::fs::rename(&beside, &main).unwrap();
    printed(mark, "seen yes proxy");
    dev.wait_stderr_any(mark, &["velt dev: hot-swapped", "velt dev: restarted"])
        .unwrap_or_else(|e| panic!("{e}"));
    let said = dev.stderr_since(mark).join("\n");
    for bad in [
        "front end failed",
        "the cold front end",
        "is not the cold one",
    ] {
        assert!(!said.contains(bad), "{bad}:\n{said}");
    }
}
