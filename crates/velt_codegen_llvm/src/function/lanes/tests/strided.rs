//! Fields of several statements: which are strided runs.

use super::*;

/// `out = a + (b - a) * k` on `n` fields, each field's three statements together, the way
/// velt_opt leaves a struct literal whose fields are longer expressions. With `cross`, every
/// field multiplies by the first field's sum instead of `k`: the first field reads it before it
/// is written, the others after, so the multiplications can't all run before the sums.
fn lerp(fb: &mut FuncBuilder, b: BlockId, agg: AggId, n: usize, cross: bool) {
    let fields: Vec<(Local, Local, Local)> = (0..n)
        .map(|_| (fb.local(F64), fb.local(F64), fb.local(F64)))
        .collect();
    let factor = match cross {
        true => fields[0].2,
        false => Local(3),
    };
    if cross {
        fb.assign(b, factor, Rvalue::Use(float(1.0, F64)));
    }
    let mut outs = Vec::new();
    for (k, &(d, m, s)) in fields.iter().enumerate() {
        let k = k as u32;
        let rv = bin(
            BinOp::Sub,
            copy_place(at(1, agg, k)),
            copy_place(at(0, agg, k)),
        );
        fb.assign(b, d, rv);
        fb.assign(b, m, bin(BinOp::Mul, copy_local(d), copy_local(factor)));
        fb.assign(
            b,
            s,
            bin(BinOp::Add, copy_place(at(0, agg, k)), copy_local(m)),
        );
        outs.push(s);
    }
    let ops = outs.iter().map(|&t| copy_local(t)).collect();
    fb.push(b, Stmt::Assign(whole(2, agg), Rvalue::Aggregate(agg, ops)));
}

#[test]
fn fields_of_several_statements_are_strided_runs() {
    let p = program(|fb, b, a| lerp(fb, b, a.quad, 4, false));
    let (on, _) = ir(&p);
    for needle in [
        "fsub <2 x double>",
        "fmul <2 x double>",
        "fadd <2 x double>",
    ] {
        assert!(on.contains(needle), "missing `{needle}` in\n{on}");
    }
    // Statement j of every field, in order: the subtraction, then the product, then the sum.
    let (sub, mul, add) = (on.find("fsub <"), on.find("fmul <"), on.find("fadd <"));
    assert!(sub < mul && mul < add, "{on}");
}

/// A struct of three `f64` is not strided (`strided::even`): each vector operation would leave a
/// lane alone.
#[test]
fn fields_of_an_odd_number_of_lanes_are_not_strided() {
    let p = program(|fb, b, a| lerp(fb, b, a.vec3, 3, false));
    let (on, _) = ir(&p);
    for op in ["fsub <", "fmul <", "fadd <"] {
        assert!(!on.contains(op), "{on}");
    }
}

/// Fields of two statements, `m = x.k * t; s = m + y.k`, with the second read and `t` given per
/// field; stored as a struct.
fn two_statements(
    mut first: impl FnMut(&mut FuncBuilder, BlockId, Aggs, usize, &[Local]) -> Rvalue,
    memory: bool,
    taken: bool,
) -> String {
    let p = program(|fb, b, a| {
        let ms: Vec<Local> = (0..4).map(|_| fb.local(F64)).collect();
        let sums: Vec<Local> = (0..4).map(|_| fb.local(F64)).collect();
        if taken {
            let q = fb.local(Ptr);
            fb.assign(b, q, Rvalue::AddrOf(Place::local(sums[0])));
        }
        for k in 0..4 {
            let rv = first(fb, b, a, k, &sums);
            fb.assign(b, ms[k], rv);
            let own = at(2, a.quad, k as u32);
            let add = bin(
                BinOp::Add,
                copy_local(ms[k]),
                match memory {
                    true => copy_local(Local(3)),
                    false => copy_place(at(1, a.quad, k as u32)),
                },
            );
            match memory {
                true => fb.push(b, Stmt::Assign(own, add)),
                false => fb.assign(b, sums[k], add),
            }
        }
        if !memory {
            let ops = sums.iter().map(|&t| copy_local(t)).collect();
            fb.push(
                b,
                Stmt::Assign(whole(2, a.quad), Rvalue::Aggregate(a.quad, ops)),
            );
        }
    });
    ir(&p).0
}

/// `x.k * k` of a field, through param 0.
fn scaled(a: Aggs, k: usize) -> Rvalue {
    bin(
        BinOp::Mul,
        copy_place(at(0, a.quad, k as u32)),
        copy_local(Local(3)),
    )
}

/// The second statements write memory, which the next field's first statement may read (`x` may
/// be the struct they write), or a local a pointer may reach: every field in turn.
#[test]
fn fields_that_write_memory_are_not_strided() {
    let on = two_statements(|_, _, a, k, _| scaled(a, k), false, false);
    assert!(on.contains("fmul <2 x double>"), "{on}");
    let on = two_statements(|_, _, a, k, _| scaled(a, k), true, false);
    assert!(!on.contains("fmul <"), "{on}");
    let on = two_statements(|_, _, a, k, _| scaled(a, k), false, true);
    assert!(!on.contains("fmul <"), "{on}");
}

/// The second statement of every field adds the first field's product: field 0's own, another
/// field's for the others, so only the group rule refuses it.
#[test]
fn fields_adding_field_0s_product_are_not_strided() {
    let p = program(|fb, b, a| {
        let ms: Vec<Local> = (0..4).map(|_| fb.local(F64)).collect();
        let sums: Vec<Local> = (0..4).map(|_| fb.local(F64)).collect();
        for k in 0..4 {
            fb.assign(b, ms[k], scaled(a, k));
            let y = copy_place(at(1, a.quad, k as u32));
            fb.assign(b, sums[k], bin(BinOp::Add, y, copy_local(ms[0])));
        }
        let ops = sums.iter().map(|&t| copy_local(t)).collect();
        fb.push(
            b,
            Stmt::Assign(whole(2, a.quad), Rvalue::Aggregate(a.quad, ops)),
        );
    });
    let (on, _) = ir(&p);
    assert!(!on.contains("fmul <"), "{on}");
}

/// Field 0 multiplies by a param, the others by field 0's sum: its own order is right, but
/// the sum would be read before it is written.
#[test]
fn a_field_multiplying_by_field_0s_sum_is_not_strided() {
    let on = two_statements(
        |_, _, a, k, sums| {
            let by = match k {
                0 => Local(3),
                _ => sums[0],
            };
            bin(
                BinOp::Mul,
                copy_place(at(0, a.quad, k as u32)),
                copy_local(by),
            )
        },
        false,
        false,
    );
    assert!(!on.contains("fmul <"), "{on}");
}

#[test]
fn a_field_reading_another_fields_result_is_not_strided() {
    let p = program(|fb, b, a| lerp(fb, b, a.quad, 4, true));
    let (on, _) = ir(&p);
    assert!(!on.contains("fsub <"), "{on}");
}

/// `t_k = p_k * k; u_k = *q + x.k` with params `p_0..p_3`, `k`, and `x`, and `q` pointing at
/// `t_3`: every sum after the first must see the `t_3` from before the groups, so the products
/// can't all come first.
#[test]
fn fields_a_pointer_reads_another_field_of_are_not_strided() {
    for taken in [false, true] {
        let p = program_of(&[F64, F64, F64, F64, F64, Ptr, Ptr], |fb, b, a| {
            let ts: Vec<Local> = (0..4).map(|_| fb.local(F64)).collect();
            let us: Vec<Local> = (0..4).map(|_| fb.local(F64)).collect();
            let q = fb.local(Ptr);
            fb.assign(b, ts[3], Rvalue::Use(float(1.0, F64)));
            match taken {
                true => fb.assign(b, q, Rvalue::AddrOf(Place::local(ts[3]))),
                false => fb.assign(b, q, Rvalue::Use(copy_local(Local(6)))),
            }
            for k in 0..4 {
                let product = bin(
                    BinOp::Mul,
                    copy_local(Local(k as u32)),
                    copy_local(Local(4)),
                );
                fb.assign(b, ts[k], product);
                let x = copy_place(at(5, a.quad, k as u32));
                fb.assign(b, us[k], bin(BinOp::Add, copy_place(deref(q, F64)), x));
            }
        });
        let (on, _) = ir(&p);
        assert_eq!(on.contains("fmul <"), !taken, "{on}");
    }
}

/// `m_k = s_k * k; s_k = m_k + x.k` of values from before: each field's own two statements keep
/// their order, so the product reads the value from before in either.
#[test]
fn fields_updating_their_own_value_are_strided() {
    let p = program_of(&[F64, F64, F64, F64, F64, Ptr], |fb, b, a| {
        let ms: Vec<Local> = (0..4).map(|_| fb.local(F64)).collect();
        for (k, &m) in ms.iter().enumerate() {
            let s = Local(k as u32);
            fb.assign(b, m, bin(BinOp::Mul, copy_local(s), copy_local(Local(4))));
            let x = copy_place(at(5, a.quad, k as u32));
            fb.assign(b, s, bin(BinOp::Add, copy_local(m), x));
        }
    });
    let (on, _) = ir(&p);
    let (mul, add) = (on.find("fmul <"), on.find("fadd <"));
    assert!(mul.is_some() && mul < add, "{on}");
}
