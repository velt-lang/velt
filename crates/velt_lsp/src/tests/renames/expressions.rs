use super::{gives, renamed};

#[test]
fn the_function_name_is_not_the_property_or_the_outer_variable() {
    let src = "const square = 3;
const ops = { square: function /* square */ square(n: number) { return n * n; } };
console.log(square, ops.square(4));";
    gives(
        src,
        &["square(n"],
        "area",
        &src.replace("square(n", "area(n"),
    );
    gives(
        src,
        &["square =", "square,"],
        "side",
        &src.replace("square =", "side =")
            .replace("square,", "side,"),
    );
}

#[test]
fn a_returned_function_and_an_async_one() {
    let src = "function make() { return function tracking(n: number) { return n; }; }
const later = async function named() { return make()(2); };
console.log(await later());";
    for name in ["tracking", "named"] {
        gives(src, &[name], "inner", &src.replace(name, "inner"));
    }
}

#[test]
fn the_two_names_of_a_class_expression() {
    let src = "const Named = class /* Named */ Named { value = 2; };
console.log(new Named().value);";
    gives(
        src,
        &["Named =", "Named {", "Named()"],
        "Box",
        "const Box = class /* Named */ Box { value = 2; };
console.log(new Box().value);",
    );
}

#[test]
fn a_class_expression_inside_a_function() {
    let src = "function f() { const Local = class Local { n = 1; }; return new Local().n; }
console.log(f());";
    gives(
        src,
        &["Local =", "Local {", "Local()"],
        "Box",
        &src.replace("Local", "Box"),
    );
}

#[test]
fn a_function_name_cannot_capture_a_value_from_outside() {
    let src = "const limit = 3; const f = function inner(n: number = limit) { return n; }; console.log(f());";
    for (old, new) in [("inner", "limit"), ("limit =", "inner")] {
        assert!(renamed(&[("capture.velt", src)], old, new).is_err());
    }
}
