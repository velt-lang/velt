//! `RwLock.read` of a value that holds a `Record`: readers run at once, as of any other plain data
//! (velt_vir `boxing/locks.rs`). Not where the program defines accessors, which hold functions, nor
//! where the records can link to each other.

mod no_window;
mod test_dir;

/// A store of products with attributes, `also` beside it, written and read; the attributes made by `made`.
fn program(made: &str, also: &str) -> String {
    format!(
        "type Product = {{ name: string; attributes: Record<string, string> }};
class Store {{ products: Product[] = []; }}
const store = shared(new RwLock<Store>(new Store()));
store.write((s) => {{ {made} s.products.push({{ name: \"chair\", attributes }}); }});
{also}
console.log(store.read((s) => JSON.stringify(s.products[0])));
"
    )
}

const EMPTY: &str =
    "const attributes: Record<string, string> = {}; attributes[\"wood\"] = \"oak\";";
const LITERAL: &str = "const attributes: Record<string, string> = { wood: \"oak\" };";

/// The program's VIR.
fn lowered(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.args(["build", "--emit=vir", "main.velt"])
        .current_dir(dir.path());
    let out = velt.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Does a `read` in the compiled program let other readers in?
fn at_once(src: &str) -> bool {
    (lowered(src).lines()).any(|l| l.contains(" = call ") && l.contains("N6rwRead("))
}

#[test]
fn readers_of_a_record_run_at_once() {
    assert!(at_once(&program(EMPTY, "")));
}

#[test]
fn readers_wait_where_the_program_defines_an_accessor() {
    let own = "const own: Record<string, string> = {};
Object.defineProperty(own, \"k\", { get: () => \"computed\" });
console.log(own[\"k\"]);";
    assert!(!at_once(&program(EMPTY, own)));
}

#[test]
fn a_literal_makes_a_plain_record_where_a_store_may_hold_it() {
    // A read of a whole record made by a literal turns it into a plain one: two readers would both.
    let src = program(LITERAL, "");
    assert!(at_once(&src));
    let literals = |src: &str| {
        let vir = lowered(src);
        let new = (vir.split("\nfn#"))
            .find(|f| {
                f.contains("recordShapedNew")
                    && f.lines()
                        .next()
                        .is_some_and(|l| l.contains("recordShapedNew"))
            })
            .expect("the function that makes a literal's record")
            .to_string();
        new.contains("recordUnshape")
    };
    assert!(literals(&src));
    // Readers of a `Mutex` take turns: nothing changes for its records, nor for those of a program
    // without a store.
    assert!(!literals(
        &src.replace("RwLock", "Mutex")
            .replace("store.write(", "store.with(")
            .replace("store.read(", "store.with(")
    ));
}

#[test]
fn records_that_can_link_to_each_other_are_read_alone() {
    let src = "class Node { links: Record<string, Node> = {}; }
class Graph { nodes: Record<string, Node> = {}; }
const graph = shared(new RwLock<Graph>(new Graph()));
graph.write((g) => { g.nodes[\"a\"] = new Node(); });
console.log(graph.read((g) => Object.keys(g.nodes).length));
";
    assert!(!at_once(src));
}

#[test]
fn a_class_of_the_program_named_record_is_its_own() {
    let src = |field: &str| {
        format!(
            "class Record<K, V> {{ entries: V[] = []; {field} }}
class Store {{ r: Record<string, string> = new Record<string, string>(); }}
const store = shared(new RwLock<Store>(new Store()));
store.write((s) => {{ s.r.entries.push(\"a\"); }});
console.log(store.read((s) => s.r.entries.length));
"
        )
    };
    assert!(at_once(&src("")));
    // What its functions captured they may change.
    assert!(!at_once(&src("accessors: (() => V)[] = [];")));
}

#[test]
fn a_reader_looks_a_key_up_as_any_code_does() {
    let vir = lowered(&program(
        EMPTY,
        "console.log(store.read((s) => s.products[0].attributes[\"wood\"]));",
    ));
    // The names the optimizer and the LLVM backend know, with no version for readers beside them.
    for name in ["9strEquals", "7strHash"] {
        assert!(vir.contains(&format!("{name}(")), "{name}");
        assert!(!vir.contains(&format!("{name}_")), "{name}");
    }
}
