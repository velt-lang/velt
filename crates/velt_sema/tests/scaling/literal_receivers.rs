//! Object literals nested in each other's getters and methods, in a program that passes another
//! object as `this`: each member that uses `this` is checked a second time for it
//! (`literal_receiver.rs`), but not the literals inside that second check, which made each level
//! check the ones below it twice as often (10 levels took 81 s).

use super::common::programs::load_src;
use super::{check_work, counted_work, serial, slopes_within};

/// `depth` literals, each given by the `member` of the one around it.
fn nested(depth: usize, member: &str) -> String {
    let inner = (1..depth).fold("{ n: 0 }".to_string(), |inner, i| {
        format!("{{ n: {i}, {member} {{ const k = this.n; return {inner}; }} }}")
    });
    format!("const o = {inner};\nconst r: any = {{ n: 5 }};\nconsole.log(o.n, Reflect.get(r, \"n\", o));\n")
}

#[test]
fn members_of_nested_literals_grow_polynomially() {
    let sizes = [2, 4, 8];
    let _serial = serial();
    for member in ["get next()", "next()"] {
        let checks: Vec<u64> = (sizes.iter())
            .map(|&n| {
                let [c] = counted_work(&load_src(&nested(n, member)), &|| {
                    [check_work().closure_checks]
                });
                eprintln!("{member}, depth {n:>2}: {c} arrows checked");
                c
            })
            .collect();
        if let Err(e) = slopes_within(&sizes, &checks, 6.0) {
            panic!("{member}: {e}");
        }
    }
}
