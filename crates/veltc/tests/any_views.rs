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
