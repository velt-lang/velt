//! A class where an interface is expected (`interface S extends Error`, `implements A`):
//! TypeScript takes the class as the interface of its instances, Velt refuses it with a message
//! that says so and what works instead (#6342).

mod common;

use common::programs::err_src;

/// The refusal of the class `name` in `src`, with its note.
fn refused_as_class(src: &str, name: &str) {
    let r = err_src(src);
    assert!(
        r.contains(&format!(
            "`{name}` is not an interface but a class: a class used as an interface is not supported yet (#6342)"
        )),
        "{r}"
    );
    assert!(
        r.contains("with a method, which the classes then `implements`"),
        "{r}"
    );
}

#[test]
fn an_interface_extending_a_class_is_refused_as_such() {
    refused_as_class(
        "class A { x: number = 1; }
         interface B extends A { y: number }
         function main() {}",
        "A",
    );
    // A built-in class: `@sigx/server`'s error shape.
    refused_as_class(
        "interface Shape extends Error { status: number }
         function main() {}",
        "Error",
    );
    refused_as_class(
        "class A<T> { constructor(public x: T) {} }
         interface B extends A<string> { y: number }
         function main() {}",
        "A<string>",
    );
}

#[test]
fn a_class_implementing_a_class_is_refused_as_such() {
    refused_as_class(
        "class A { f(): number { return 1; } }
         class C implements A { f(): number { return 2; } }
         function main() {}",
        "A",
    );
}

#[test]
fn a_type_that_is_no_class_keeps_the_plain_refusal() {
    let r = err_src(
        "type U = string | number;
         interface B extends U { y: number }
         function main() {}",
    );
    assert!(r.contains("is not an interface"), "{r}");
    assert!(!r.contains("but a class"), "{r}");
}
