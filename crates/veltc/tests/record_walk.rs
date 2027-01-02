//! What a lock holds is walked after each `with`, `write` and `read` for functions put into it that
//! another thread may not call (velt_vir glue/many.rs). A `Record` has a field for the accessors
//! `Object.defineProperty` defines, which hold functions: it says something of a program that defines a
//! property in any way, and only of that (`Cx::held_part_types`). In any other, a store of records is
//! not walked: that took half of a request to one of 5,000 products.

mod no_window;
mod test_dir;

/// Is the `Store` walked in the program with `also` in it, which keeps products with attributes?
fn walked(lock: &str, files: &[(&str, &str)], also: &str) -> bool {
    let (read, write) = match lock {
        "Mutex" => ("with", "with"),
        _ => ("read", "write"),
    };
    let main = format!(
        "type Product = {{ name: string; attributes: Record<string, string> }};
class Store {{ products: Product[] = []; }}
const store = shared(new {lock}<Store>(new Store()));
store.{write}((s) => {{
  const attributes: Record<string, string> = {{}};
  attributes[\"wood\"] = \"oak\";
  s.products.push({{ name: \"chair\", attributes }});
}});
{also}
console.log(store.{read}((s) => JSON.stringify(s.products[0])));
"
    );
    let mut all = vec![("main.velt", main.as_str())];
    all.extend(files);
    walks_store(&all)
}

/// Is the class `Store` of the program in `files` walked?
fn walks_store(files: &[(&str, &str)]) -> bool {
    let dir = test_dir::TestDir::new();
    for (name, text) in files {
        let at = dir.path().join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.args(["build", "--emit=vir", "main.velt"])
        .current_dir(dir.path());
    let out = velt.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{}: {said}", files[0].1);
    (String::from_utf8_lossy(&out.stdout).lines()).any(|l| l.contains("_Gmanycheck_5Store"))
}

#[test]
fn a_store_of_records_is_not_walked() {
    for lock in ["Mutex", "RwLock"] {
        assert!(!walked(lock, &[], ""), "{lock}");
    }
}

#[test]
fn a_store_of_records_is_walked_where_a_property_is_defined() {
    let own = "const own: Record<string, string> = {};";
    for also in [
        "Object.defineProperty(own, \"k\", { get: () => \"g\" });",
        "Object.defineProperty(own, \"k\", { value: \"v\", writable: true, enumerable: false, configurable: true });",
        "Object.defineProperty(own, Symbol(\"k\"), { get: () => \"g\" });",
        "const d = (k: string) => Object.defineProperty(own, k, { set: (v: string) => { console.log(v); } }); d(\"k\");",
    ] {
        assert!(walked("RwLock", &[], &format!("{own} {also}")), "{also}");
    }
}

#[test]
fn a_property_a_package_defines_counts() {
    let files = [
        ("package.velt", "import type { Package } from \"velt/package\"; export const pkg: Package = { name: \"app\", version: \"1.0.0\", dependencies: { hide: { path: \"./hide\" } } };"),
        ("hide/package.velt", "import type { Package } from \"velt/package\"; export const pkg: Package = { name: \"hide\", version: \"1.0.0\" };"),
        ("hide/src/lib.velt", "export function hide(r: Record<string, string>) { Object.defineProperty(r, \"k\", { get: () => \"g\" }); }"),
    ];
    let also = "import { hide } from \"hide\"; const own: Record<string, string> = {}; hide(own);";
    assert!(walked("RwLock", &files, also));
}

#[test]
fn a_class_of_the_program_named_record_is_its_own() {
    // One with functions in a field of the same name is walked for them.
    for lock in ["Mutex", "RwLock"] {
        for (field, walks) in [("", false), ("accessors: (() => V)[] = [];", true)] {
            let (read, write) = if lock == "Mutex" {
                ("with", "with")
            } else {
                ("read", "write")
            };
            let src = format!(
                "class Record<K, V> {{ entries: V[] = []; {field} }}
class Store {{ r: Record<string, string> = new Record<string, string>(); }}
const store = shared(new {lock}<Store>(new Store()));
store.{write}((s) => {{ s.r.entries.push(\"a\"); }});
console.log(store.{read}((s) => s.r.entries.length));
"
            );
            assert_eq!(
                walks_store(&[("main.velt", &src)]),
                walks,
                "{lock}, {field}"
            );
        }
    }
}
