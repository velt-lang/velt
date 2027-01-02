//! Views (#1485, velt_vir `lower/any_view.rs`): an `any` holding an object of another type,
//! converted to an object type, becomes a view of it in a program with typed proxies, and in one
//! that could tell a copy from the object: that writes it, compares it, or runs its code.
//! Another program keeps the checked conversion and gets no view code at all, also none of the
//! runtime's table that gives an object one view.

mod no_window;
mod test_dir;

/// The VIR of `src`, compiled as `main.velt`.
fn vir_of(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Does a call in `vir` reach a function whose name contains `name`?
fn calls(vir: &str, name: &str) -> bool {
    vir.lines()
        .any(|l| !l.starts_with("fn#") && l.contains("call fn#") && l.contains(name))
}

/// A program that compares the object with what the conversion gave (velt_sema
/// `view_generic_casts.rs`, #5908).
const CONVERSION: &str = "
type Item = { name: string; price: number };

class Product {
  name = \"pen\";
  price = 2;
  stock = 10;
}

function price(a: any): number {
  const item: Item = a;
  const back: any = item;
  return back === a ? item.price : 0;
}

console.log(price(new Product()));
";

#[test]
fn a_program_with_proxies_makes_views() {
    let src = format!("const tracked = new Proxy({{ hits: 0 }}, {{}});\n{CONVERSION}");
    let vir = vir_of(&src);
    assert!(calls(&vir, "proxyView"), "no call of `Proxy[PROXY_VIEW]`");
    assert!(
        calls(&vir, "proxyIsView"),
        "no view test where a typed proxy goes into an `any`"
    );
    assert!(
        calls(&vir, velt_common::std_hook_name!(view_get))
            && calls(&vir, velt_common::std_hook_name!(view_put)),
        "no lookup in the table of views where a view is made"
    );
    assert!(
        calls(&vir, velt_common::std_hook_name!(view_remove)),
        "no removal from the table of views where a proxy is dropped"
    );
}

/// The same conversion of a plain object, which is only read.
const READ: &str = "
type Item = { name: string; price: number };

function price(a: any): number {
  const item: Item = a;
  return item.price;
}

console.log(price({ name: \"pen\", price: 2, stock: 10 }));
";

#[test]
fn a_program_that_could_tell_a_copy_makes_views() {
    let vir = vir_of(CONVERSION);
    assert!(
        calls(&vir, "proxyView") && calls(&vir, velt_common::std_hook_name!(view_get)),
        "no view of an object that is compared"
    );
}

#[test]
fn a_program_that_only_reads_has_no_views() {
    let vir = vir_of(READ);
    assert!(!calls(&vir, "proxyView"), "a view of an object only read");
    assert!(
        !calls(&vir, "proxyIsView"),
        "a view test in a program without views"
    );
    assert!(
        !calls(&vir, velt_common::std_hook_name!(view_get))
            && !calls(&vir, velt_common::std_hook_name!(view_remove)),
        "the table of views in a program without views"
    );
}

/// A program whose `JSON.stringify` meets a `Map` held as `any`.
const WRITES_JSON: &str = "
type Named = { name?: string };
const map: any = new Map<string, number>([[\"k\", 1]]);
console.log(JSON.stringify(map));
";

/// Only a program that adds a field to an object of a class of std's has the code that lists it (#8079). Where
/// `JSON.stringify` looked for one by itself, every program that writes JSON had the member slots of
/// each type's `any` table.
#[test]
fn only_a_program_that_adds_a_field_to_a_map_looks_for_one() {
    let without = vir_of(WRITES_JSON);
    for name in ["writeAdded", "_Ganyget_", "_Ganykeys_"] {
        assert!(
            !without.contains(name),
            "`{name}` in a program that adds no field"
        );
    }
    let with = vir_of(&format!("{WRITES_JSON}(map as Named).name = \"map\";\n"));
    assert!(
        calls(&with, "writeAdded"),
        "`JSON.stringify` doesn't look for the field"
    );
}

/// A write by a number through an `any` may be to a field of any object, and `items` has a type with one. A
/// record has every key anyway: its object gets no room for fields added to it, as a class of std's may.
#[test]
fn a_record_has_no_room_for_added_fields() {
    let program = |rest: &str| {
        vir_of(&format!(
            "const row: Record<string, i32> = {{ p: 1 }};\nconst held: any = row;\nclass Empty {{}}\nconst empty: any = new Empty();\nempty.list[0] = Math.round(2.5);\n{rest}"
        ))
    };
    let record = |vir: &str| {
        let line = vir.lines().find(|l| l.contains(" Record object size="));
        let line = line.expect("the record's object");
        line.split_once(" Record").unwrap().1.to_owned()
    };
    let alone = record(&program(""));
    let beside = "class Items {\n  items: { n: i32 }[] = [];\n}\nconst items: any = new Items();\n";
    assert_eq!(record(&program(beside)), alone);
}
