//! Dot products: which statements are one vector multiply, and the order of the sums.

use super::*;

/// `x * x + y * y + z * z`: one vector multiply, then the sums in the source's order.
#[test]
fn a_dot_product_multiplies_once() {
    let p = program(|fb, b, a| {
        let t: Vec<Local> = (0..5).map(|_| fb.local(F64)).collect();
        let sq = |k| {
            bin(
                BinOp::Mul,
                copy_place(at(0, a.vec3, k)),
                copy_place(at(1, a.vec3, k)),
            )
        };
        fb.assign(b, t[0], sq(0));
        fb.assign(b, t[1], sq(1));
        fb.assign(b, t[2], bin(BinOp::Add, copy_local(t[0]), copy_local(t[1])));
        fb.assign(b, t[3], sq(2));
        fb.assign(b, t[4], bin(BinOp::Add, copy_local(t[2]), copy_local(t[3])));
        let out = Place {
            local: Local(2),
            proj: [Proj::Deref(F64)].into(),
        };
        fb.push(b, Stmt::Assign(out, Rvalue::Use(copy_local(t[4]))));
    });
    let (on, _) = ir(&p);
    assert!(on.contains("fmul <2 x double>"), "{on}");
    assert_eq!(on.matches("fmul double").count(), 1, "{on}");
    assert_eq!(on.matches("extractelement <2 x double>").count(), 2, "{on}");
    // ((p0 + p1) + p2): the first add takes lanes 0 and 1, the second its sum and the lone lane.
    let value = |line: &str| line.trim().split(" = ").next().unwrap().to_string();
    let find = |needle: &str| {
        let line = on.lines().find(|l| l.contains(needle));
        value(line.unwrap_or_else(|| panic!("missing `{needle}` in\n{on}")))
    };
    let lane = |k: u32| {
        let needle = format!(", i64 {k}");
        let line = (on.lines()).find(|l| l.contains("extractelement") && l.ends_with(&needle));
        value(line.unwrap_or_else(|| panic!("no lane {k} in\n{on}")))
    };
    let (p0, p1) = (lane(0), lane(1));
    let (p2, s1) = (
        find("= fmul double"),
        find(&format!("fadd double {p0}, {p1}")),
    );
    find(&format!("fadd double {s1}, {p2}"));
    // x86-64: the same with AVX; scalar without it, where taking the lanes out copies registers.
    let x86 = "x86_64-unknown-linux-gnu";
    let (avx, _) = ir_for(&p, x86, Some("x86-64-v3"));
    assert!(avx.contains("fmul <2 x double>"), "{avx}");
    let (sse, off) = ir_for(&p, x86, None);
    assert_eq!(sse.matches("fmul double").count(), 3, "{sse}");
    assert_eq!(sse, off);
}

/// The five statements of `x·y` (`t0 = x0 * y0; t1 = x1 * y1; s1 = t0 + t1; t2 = …; s2 = …`,
/// `x` three locals, `y` the `Vec3` behind param 1), after `change` was made to them.
fn changed_dot(change: impl FnOnce(&mut FuncBuilder, BlockId, &mut [(Local, Rvalue)])) -> String {
    let p = program(|fb, b, a| {
        let x: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
        for (k, &xk) in x.iter().enumerate() {
            fb.assign(
                b,
                xk,
                bin(BinOp::Add, copy_local(Local(3)), float(k as f64, F64)),
            );
        }
        let t: Vec<Local> = (0..5).map(|_| fb.local(F64)).collect();
        let mul = |k: usize| {
            let y = copy_place(at(1, a.vec3, k as u32));
            bin(BinOp::Mul, copy_local(x[k]), y)
        };
        let add = |l: Local, r: Local| bin(BinOp::Add, copy_local(l), copy_local(r));
        let mut stmts = [
            (t[0], mul(0)),
            (t[1], mul(1)),
            (t[2], add(t[0], t[1])),
            (t[3], mul(2)),
            (t[4], add(t[2], t[3])),
        ];
        change(fb, b, &mut stmts);
        for (d, rv) in stmts {
            fb.assign(b, d, rv);
        }
        let out = Place {
            local: Local(2),
            proj: [Proj::Deref(F64)].into(),
        };
        fb.push(b, Stmt::Assign(out, Rvalue::Use(copy_local(t[4]))));
    });
    ir(&p).0
}

/// The operands of `t`'s statement, the left one replaced.
fn with_left(rv: &Rvalue, l: Operand) -> Rvalue {
    match rv {
        Rvalue::Binary(op, _, r) => Rvalue::Binary(*op, l, r.clone()),
        _ => panic!("not a binary operation"),
    }
}

/// The unchanged statements are one vector multiply; each change below makes it wrong.
#[test]
fn only_a_dot_product_is_one_vector_multiply() {
    let on = changed_dot(|_, _, _| {});
    assert!(on.contains("fmul <2 x double>"), "{on}");
    let scalar = |on: String| assert!(!on.contains("fmul <"), "{on}");
    // A product reads another product.
    scalar(changed_dot(|_, _, s| {
        s[1].1 = with_left(&s[1].1, copy_local(s[0].0));
    }));
    // A product reads the sum before it, as `d + d * k` after `d = …` does.
    scalar(changed_dot(|_, _, s| {
        s[3].1 = with_left(&s[3].1, copy_local(s[2].0));
    }));
    // Two products in one local, added to itself.
    scalar(changed_dot(|_, _, s| {
        s[1].0 = s[0].0;
        s[2].1 = bin(BinOp::Add, copy_local(s[0].0), copy_local(s[0].0));
    }));
    // A sum in the local of a product.
    scalar(changed_dot(|_, _, s| {
        s[2].0 = s[0].0;
        s[4].1 = bin(BinOp::Add, copy_local(s[0].0), copy_local(s[3].0));
    }));
    // A product whose address is taken, read through it.
    scalar(changed_dot(|fb, b, s| {
        let q = fb.local(Ptr);
        fb.assign(b, q, Rvalue::AddrOf(Place::local(s[0].0)));
    }));
}

/// The sums must be the products' in order: `((t0 + t1) + t2)`, nothing else.
#[test]
fn only_the_sums_of_the_products_in_order_are_a_dot_product() {
    let scalar = |on: String| assert!(!on.contains("fmul <"), "{on}");
    let other = || copy_local(Local(3));
    // Something else than the previous sum, or than the product.
    scalar(changed_dot(|_, _, s| s[2].1 = with_left(&s[2].1, other())));
    scalar(changed_dot(|_, _, s| s[4].1 = with_left(&s[4].1, other())));
    scalar(changed_dot(|_, _, s| {
        s[4].1 = with_left(&s[4].1, copy_local(s[0].0));
    }));
    scalar(changed_dot(|_, _, s| {
        s[2].1 = bin(BinOp::Add, copy_local(s[0].0), other());
    }));
    // Anything plus the previous sum, which is no product.
    scalar(changed_dot(|_, _, s| {
        s[4].1 = bin(BinOp::Add, other(), copy_local(s[2].0));
    }));
    // The operands the other way around.
    scalar(changed_dot(|_, _, s| {
        s[2].1 = bin(BinOp::Add, copy_local(s[1].0), copy_local(s[0].0));
    }));
}
