//! Lane slots on hand-built VIR in the shape velt_opt leaves struct math in: which runs become
//! vector operations, and which must stay lane by lane.

use crate::tests::builder::*;
use velt_vir::math::MathOp;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

use crate::emit_ir_lanes;

mod dot;
mod strided;

const TRIPLE: &str = "aarch64-unknown-linux-gnu";

/// A program with a `Vec3` (three `f64`), a four-`f64` struct and an eight-`f64` struct, the
/// function `f` that `body` builds (params `ptr, ptr, ptr, f64`), and `velt_main`.
fn program(body: impl FnOnce(&mut FuncBuilder, BlockId, Aggs)) -> Program {
    program_of(&[Ptr, Ptr, Ptr, F64], body)
}

/// The same with the params `params`.
fn program_of(params: &[Ty], body: impl FnOnce(&mut FuncBuilder, BlockId, Aggs)) -> Program {
    let mut pb = ProgramBuilder::new();
    pb.ext("velt_math_sqrt", &[F64], F64, false);
    let aggs = Aggs {
        vec3: pb.agg("Vec3", 24, 8, &[(F64, 0), (F64, 8), (F64, 16)]),
        quad: pb.agg("Quad", 32, 8, &[(F64, 0), (F64, 8), (F64, 16), (F64, 24)]),
        lanes8: pb.agg(
            "F64x8",
            64,
            8,
            &(0..8).map(|i| (F64, i * 8)).collect::<Vec<_>>(),
        ),
        ptr_box: pb.agg("PtrBox", 24, 8, &[(Ptr, 0), (F64, 8), (F64, 16)]),
        gaps: pb.agg("Gaps", 40, 8, &[(F64, 0), (F64, 16), (F64, 32)]),
        pointers: pb.agg("Pointers", 24, 8, &[(Ptr, 0), (Ptr, 8), (Ptr, 16)]),
    };
    let mut fb = FuncBuilder::internal("f", params, Unit);
    let b = fb.block();
    body(&mut fb, b, aggs);
    fb.ret(b, Operand::Const(Const::Unit, Unit));
    pb.add(fb.finish());
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

#[derive(Clone, Copy)]
struct Aggs {
    vec3: AggId,
    quad: AggId,
    lanes8: AggId,
    ptr_box: AggId,
    /// Three `f64` with eight bytes between them.
    gaps: AggId,
    pointers: AggId,
}

/// Field `k` of the `agg` that param `p` points at.
fn at(p: u32, agg: AggId, k: u32) -> Place {
    Place {
        local: Local(p),
        proj: [Proj::Deref(Agg(agg)), Proj::Field(k)].into(),
    }
}

/// The whole `agg` param `p` points at.
fn whole(p: u32, agg: AggId) -> Place {
    Place {
        local: Local(p),
        proj: [Proj::Deref(Agg(agg))].into(),
    }
}

/// `f`'s IR with the lanes on and off.
fn ir(p: &Program) -> (String, String) {
    ir_for(p, TRIPLE, None)
}

/// `f`'s IR for `triple` and `cpu` with the lanes on and off.
fn ir_for(p: &Program, triple: &str, cpu: Option<&str>) -> (String, String) {
    let f = |lanes| {
        let all = emit_ir_lanes(p, triple, cpu, lanes).expect("emit_ir");
        let start = all.find("@\"f\"(").expect("f");
        let end = start + all[start..].find("\n}\n").expect("end of f");
        all[start..end].to_string()
    };
    (f(true), f(false))
}

/// `out = a.op(b)` field by field, as an inlined `Vec3` method: `n` temporaries, then a struct
/// literal stored through `out`.
fn lanewise(fb: &mut FuncBuilder, b: BlockId, agg: AggId, n: u32, op: BinOp) {
    let ts: Vec<Local> = (0..n).map(|_| fb.local(F64)).collect();
    for (k, &t) in ts.iter().enumerate() {
        let k = k as u32;
        fb.assign(
            b,
            t,
            bin(op, copy_place(at(0, agg, k)), copy_place(at(1, agg, k))),
        );
    }
    let ops = ts.iter().map(|&t| copy_local(t)).collect();
    fb.push(b, Stmt::Assign(whole(2, agg), Rvalue::Aggregate(agg, ops)));
}

#[test]
fn vec3_add_is_one_vector_add() {
    let p = program(|fb, b, a| lanewise(fb, b, a.vec3, 3, BinOp::Add));
    let (on, off) = ir(&p);
    // A `Vec3` is a `<2 x double>` and a `double`, in registers and in memory.
    for needle in [
        "fadd <2 x double>",
        "load <2 x double>",
        "store <2 x double>",
        "%s0 = alloca [3 x double]",
    ] {
        assert!(on.contains(needle), "missing `{needle}` in\n{on}");
    }
    assert_eq!(on.matches("fadd double").count(), 1, "{on}");
    assert!(
        !on.contains("<3 x double>") && !on.contains("<4 x double>"),
        "{on}"
    );
    assert!(!off.contains(" x double>"), "{off}");
    assert_eq!(off.matches("fadd double").count(), 3, "{off}");
}

/// Eight lanes are vector registers' worth of chunks: four `<2 x double>` on arm64 and x86-64
/// without AVX, two `<4 x double>` with AVX, never one `<8 x double>` that LLVM would move as
/// a group of registers.
#[test]
fn eight_lanes_are_register_wide_chunks() {
    let p = program(|fb, b, a| lanewise(fb, b, a.lanes8, 8, BinOp::Mul));
    let x86 = "x86_64-unknown-linux-gnu";
    for (triple, cpu, k, n) in [
        (TRIPLE, None, 2, 4),
        (x86, Some("x86-64-v2"), 2, 4),
        (x86, Some("x86-64-v3"), 4, 2),
    ] {
        let (on, off) = ir_for(&p, triple, cpu);
        let mul = format!("fmul <{k} x double>");
        assert_eq!(on.matches(&mul).count(), n, "{triple} {cpu:?}: {mul}\n{on}");
        for op in ["load", "store"] {
            let chunk = format!("{op} <{k} x double>");
            assert!(on.contains(&chunk), "{triple} {cpu:?}: {chunk}\n{on}");
        }
        assert!(!on.contains("<8 x double>"), "{on}");
        assert_eq!(off.matches("fmul double").count(), 8, "{off}");
    }
}

/// `p.k + 1 = p.k * 2` for k = 0, 1, 2, the reads a whole `Vec3` at `p` and the writes the
/// same memory as a four-field struct: each lane reads what the one before wrote (an
/// `a[i] = a[i - 1]` shift), so done at once it would read the old values.
#[test]
fn a_lane_reading_what_another_wrote_stays_scalar() {
    let p = program(|fb, b, a| {
        for k in 0..3 {
            let src = copy_place(at(0, a.vec3, k));
            let rv = bin(BinOp::Mul, src, float(2.0, F64));
            fb.push(b, Stmt::Assign(at(0, a.quad, k + 1), rv));
        }
    });
    let (on, _) = ir(&p);
    assert!(!on.contains(" x double>"), "{on}");
}

/// `p.k = q.k + 1` through two pointers, which may point at one struct: not vectorized, even
/// though each lane only reads its own field.
#[test]
fn two_pointers_that_may_alias_stay_scalar() {
    let p = program(|fb, b, a| {
        for k in 0..3 {
            let rv = bin(BinOp::Add, copy_place(at(1, a.vec3, k)), float(1.0, F64));
            fb.push(b, Stmt::Assign(at(0, a.vec3, k), rv));
        }
    });
    let (on, _) = ir(&p);
    assert!(!on.contains(" x double>"), "{on}");
}

/// `p.k = p.k + 1` through one pointer: each lane reads only the field it writes, so all
/// lanes at once is the same.
#[test]
fn a_lane_updating_its_own_field_is_vectorized() {
    let p = program(|fb, b, a| {
        for k in 0..3 {
            let rv = bin(BinOp::Add, copy_place(at(0, a.vec3, k)), float(1.0, F64));
            fb.push(b, Stmt::Assign(at(0, a.vec3, k), rv));
        }
    });
    let (on, _) = ir(&p);
    assert!(on.contains("fadd <2 x double>"), "{on}");
    assert_eq!(on.matches("fadd double").count(), 1, "{on}");
}

/// Memory behind a pointer keeps its vector accesses (`emit`): only a local's own memory, which
/// LLVM replaces by registers, is read and written lane by lane. Through a pointer a chunk is
/// one load and one store, which the struct math benchmarks rely on (nbody, vecmath).
#[test]
fn memory_behind_a_pointer_is_read_and_written_in_chunks() {
    let p = program(|fb, b, a| {
        for k in 0..3 {
            let rv = bin(BinOp::Add, copy_place(at(0, a.vec3, k)), float(1.0, F64));
            fb.push(b, Stmt::Assign(at(0, a.vec3, k), rv));
        }
    });
    let (on, _) = ir(&p);
    // The pointer param is loaded from its local (`%l0`), then the chunk from what it holds.
    let lines: Vec<&str> = on.lines().map(str::trim).collect();
    let through_pointer = |op: &str| {
        lines.windows(2).any(|w| {
            let Some(ptr) = w[0].strip_suffix(" = load ptr, ptr %l0, align 8") else {
                return false;
            };
            match op {
                "load" => w[1].ends_with(&format!("= load <2 x double>, ptr {ptr}, align 8")),
                _ => {
                    w[1].starts_with("store <2 x double> ") && w[1].contains(&format!("ptr {ptr},"))
                }
            }
        })
    };
    assert!(
        through_pointer("load"),
        "no chunk loaded through the pointer:\n{on}"
    );
    assert!(
        through_pointer("store"),
        "no chunk stored through the pointer:\n{on}"
    );
    assert!(
        !on.contains("insertelement") && !on.contains("extractelement"),
        "{on}"
    );
}

/// `t1 = t0 + …` inside one run: lane 1 reads lane 0's result.
#[test]
fn a_lane_reading_another_lanes_local_stays_scalar() {
    let p = program(|fb, b, a| {
        let ts: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
        fb.assign(
            b,
            ts[0],
            bin(BinOp::Add, copy_place(at(0, a.vec3, 0)), float(1.0, F64)),
        );
        fb.assign(
            b,
            ts[1],
            bin(BinOp::Add, copy_local(ts[0]), float(1.0, F64)),
        );
        fb.assign(
            b,
            ts[2],
            bin(BinOp::Add, copy_place(at(0, a.vec3, 2)), float(1.0, F64)),
        );
        let ops = ts.iter().map(|&t| copy_local(t)).collect();
        fb.push(
            b,
            Stmt::Assign(whole(2, a.vec3), Rvalue::Aggregate(a.vec3, ops)),
        );
    });
    let (on, _) = ir(&p);
    assert!(!on.contains("fadd <"), "{on}");
}

/// `q` received by copy: its lanes from memory, through a struct and an optional-like wrapper
/// local that a zero fill also writes, as `channel.tryReceive() ?? …` leaves them (#4213).
/// `read` then uses the wrapper.
fn received(read: impl FnOnce(&mut FuncBuilder, BlockId, Aggs, Local)) -> (String, String) {
    let p = program(|fb, b, a| {
        let wrapper = fb.local(Agg(a.lanes8));
        let t: Vec<Local> = (0..8).map(|_| fb.local(F64)).collect();
        for (k, &tk) in t.iter().enumerate() {
            fb.assign(b, tk, Rvalue::Use(copy_place(at(0, a.lanes8, k as u32))));
        }
        let ops = t.iter().map(|&tk| copy_local(tk)).collect();
        let st = fb.local(Agg(a.lanes8));
        fb.assign(b, st, Rvalue::Aggregate(a.lanes8, ops));
        fb.assign(b, wrapper, Rvalue::Use(copy_local(st)));
        let zeros = (0..8).map(|_| float(0.0, F64)).collect();
        let fill = fb.local(Agg(a.lanes8));
        fb.assign(b, fill, Rvalue::Aggregate(a.lanes8, zeros));
        fb.assign(b, wrapper, Rvalue::Use(copy_local(fill)));
        read(fb, b, a, wrapper);
    });
    ir(&p)
}

/// One field of the received struct is read: its copies stay scalar, which lets LLVM delete the
/// seven others, where vector stores left a vector phi.
#[test]
fn copies_of_a_struct_read_by_one_field_stay_scalar() {
    let (on, _) = received(|fb, b, _, w| {
        let out = Place {
            local: Local(2),
            proj: [Proj::Deref(F64)].into(),
        };
        let last = Place {
            local: w,
            proj: [Proj::Field(7)].into(),
        };
        fb.push(b, Stmt::Assign(out, Rvalue::Use(copy_place(last))));
    });
    assert!(!on.contains(" x double>"), "{on}");
}

/// The same struct copied whole into memory: every lane is used, so its copies are vectors.
#[test]
fn copies_of_a_struct_copied_whole_are_vectors() {
    let (on, _) = received(|fb, b, a, w| {
        let out = whole(2, a.lanes8);
        fb.push(b, Stmt::Assign(out, Rvalue::Use(copy_local(w))));
    });
    assert!(on.contains("load <2 x double>"), "{on}");
    assert!(on.contains("store <2 x double>"), "{on}");
}

/// A splat (`v.scale(k)`), `Math.sqrt` per lane and a negation, and a slot as a param.
#[test]
fn splats_square_roots_and_negations() {
    let p = program(|fb, b, a| {
        let s: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
        let r: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
        let n: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
        for (k, &sk) in s.iter().enumerate() {
            let field = copy_place(at(0, a.vec3, k as u32));
            fb.assign(b, sk, bin(BinOp::Mul, field, copy_local(Local(3))));
        }
        for (&rk, &sk) in r.iter().zip(&s) {
            let rv = Rvalue::Intrinsic(Intrinsic::Math(MathOp::Sqrt), vec![copy_local(sk)]);
            fb.assign(b, rk, rv);
        }
        for (&nk, &rk) in n.iter().zip(&r) {
            fb.assign(b, nk, Rvalue::Unary(UnOp::Neg, copy_local(rk)));
        }
        let ops = n.iter().map(|&t| copy_local(t)).collect();
        fb.push(
            b,
            Stmt::Assign(whole(2, a.vec3), Rvalue::Aggregate(a.vec3, ops)),
        );
    });
    let (on, _) = ir(&p);
    for needle in [
        "shufflevector <2 x double> %t",
        "zeroinitializer",
        "call <2 x double> @llvm.sqrt.v2f64(<2 x double>",
        "call double @llvm.sqrt.f64(double",
        "fneg <2 x double>",
    ] {
        assert!(on.contains(needle), "missing `{needle}` in\n{on}");
    }
}

/// A local whose address is taken stays in its own alloca, and so does the run it is in.
#[test]
fn locals_whose_address_is_taken_stay_scalar() {
    let p = program(|fb, b, a| {
        let ts: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
        for (k, &t) in ts.iter().enumerate() {
            let k = k as u32;
            let rv = bin(
                BinOp::Add,
                copy_place(at(0, a.vec3, k)),
                copy_place(at(1, a.vec3, k)),
            );
            fb.assign(b, t, rv);
        }
        let ptr = fb.local(Ptr);
        fb.assign(b, ptr, Rvalue::AddrOf(Place::local(ts[1])));
    });
    let (on, _) = ir(&p);
    assert!(!on.contains("%s0 = alloca"), "{on}");
}

/// `t_k = (col k) * k` for three operands, with the results in a struct literal, so only `col`
/// decides whether they are one vector multiply.
fn three_products(fb: &mut FuncBuilder, b: BlockId, a: Aggs, col: [Place; 3]) {
    let ts: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
    for (&t, p) in ts.iter().zip(col) {
        fb.assign(b, t, bin(BinOp::Mul, copy_place(p), copy_local(Local(3))));
    }
    let ops = ts.iter().map(|&t| copy_local(t)).collect();
    fb.push(
        b,
        Stmt::Assign(whole(2, a.vec3), Rvalue::Aggregate(a.vec3, ops)),
    );
}

/// Fields 0, 1, 2 of one struct are a vector; with the middle one from another object, from
/// another struct of the same object, or at the wrong distance they are not.
#[test]
fn fields_of_several_places_are_not_one_vector() {
    let mul = |col: &dyn Fn(Aggs) -> [Place; 3]| {
        let p = program(|fb, b, a| three_products(fb, b, a, col(a)));
        ir(&p).0.contains("fmul <2 x double>")
    };
    assert!(mul(&|a| [0, 1, 2].map(|k| at(0, a.vec3, k))));
    assert!(!mul(&|a| [
        at(0, a.vec3, 0),
        at(1, a.vec3, 1),
        at(0, a.vec3, 2)
    ]));
    // Field `k` of the `Vec3` the pointer in field `box_` of `Pointers` points at.
    let boxed = |a: Aggs, box_: u32, k: u32| Place {
        local: Local(0),
        proj: [
            Proj::Deref(Agg(a.pointers)),
            Proj::Field(box_),
            Proj::Deref(Agg(a.vec3)),
            Proj::Field(k),
        ]
        .into(),
    };
    assert!(mul(&|a| [0, 1, 2].map(|k| boxed(a, 1, k))));
    assert!(!mul(&|a| [boxed(a, 1, 0), boxed(a, 2, 1), boxed(a, 1, 2)]));
    assert!(!mul(&|a| [0, 1, 2].map(|k| at(0, a.gaps, k))));
}

/// A struct literal of a vector, stored in a struct with gaps: not one store.
#[test]
fn a_struct_with_gaps_is_stored_field_by_field() {
    let p = program(|fb, b, a| {
        let ts: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
        for (k, &t) in ts.iter().enumerate() {
            let field = copy_place(at(0, a.vec3, k as u32));
            fb.assign(b, t, bin(BinOp::Add, field, copy_local(Local(3))));
        }
        let ops = ts.iter().map(|&t| copy_local(t)).collect();
        fb.push(
            b,
            Stmt::Assign(whole(2, a.gaps), Rvalue::Aggregate(a.gaps, ops)),
        );
    });
    let (on, _) = ir(&p);
    assert!(on.contains("fadd <2 x double>"), "{on}");
    // The slot's; not the struct's.
    assert_eq!(on.matches("store <2 x double>").count(), 1, "{on}");
}

/// Four products of `f64` params, `t_k = p[col[k]] * p[other[k]]`.
fn param_products(col: [u32; 4], other: [u32; 4]) -> Program {
    program_of(&[F64, F64, F64, F64, F64, F64, F64, F64], |fb, b, _| {
        for k in 0..4 {
            let t = fb.local(F64);
            let (x, y) = (copy_local(Local(col[k])), copy_local(Local(other[k])));
            fb.assign(b, t, bin(BinOp::Mul, x, y));
        }
    })
}

/// Params that are the lanes of an operand are in its slot: each is stored into its lane.
#[test]
fn params_in_a_slot_are_stored_into_their_lanes() {
    let (on, _) = ir(&param_products([0, 1, 2, 3], [4, 5, 6, 7]));
    assert!(on.contains("fmul <2 x double>"), "{on}");
    for k in 0..8 {
        let store = format!("store double %p{k},");
        assert!(on.contains(&store), "missing `{store}` in\n{on}");
        assert!(!on.contains(&format!("ptr %l{k},")), "{on}");
    }
}

/// A lane written alone makes LLVM promote its vector the slow way when that comes before any
/// store of the whole: poison is stored in front (`first`).
#[test]
fn params_in_a_slot_are_stored_after_poison() {
    let (on, off) = ir(&param_products([0, 1, 2, 3], [4, 5, 6, 7]));
    let poison = "store <2 x double> poison, ptr %s";
    // The operands' slots, two chunks each; not the products', which are written whole.
    assert_eq!(on.matches(" poison, ptr %").count(), 4, "{on}");
    assert!(on.find(poison) < on.find("store double %p0,"), "{on}");
    assert!(!off.contains("poison"), "{off}");
}

#[test]
fn a_slot_written_by_vectors_needs_no_poison() {
    let p = program(|fb, b, a| lanewise(fb, b, a.vec3, 3, BinOp::Add));
    let (on, _) = ir(&p);
    assert!(on.contains("store <2 x double>"), "{on}");
    assert!(!on.contains("poison, ptr"), "{on}");
}

/// `x` is a local struct whose first field is written by itself, then all of them, and which is
/// added to another struct twice; with `taken`, its address is taken.
fn added_twice(taken: bool) -> String {
    let p = program(|fb, b, a| {
        let x = fb.local(Agg(a.vec3));
        let field = |k| Place {
            local: x,
            proj: [Proj::Field(k)].into(),
        };
        if taken {
            let q = fb.local(Ptr);
            fb.assign(b, q, Rvalue::AddrOf(Place::local(x)));
        }
        let zero = Rvalue::Use(float(0.0, F64));
        fb.push(b, Stmt::Assign(field(0), zero));
        for k in 0..3 {
            let copy = Rvalue::Use(copy_place(at(0, a.vec3, k)));
            fb.push(b, Stmt::Assign(field(k), copy));
        }
        for _ in 0..2 {
            let ts: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
            for (k, &t) in ts.iter().enumerate() {
                let k = k as u32;
                let y = copy_place(at(1, a.vec3, k));
                fb.assign(b, t, bin(BinOp::Add, copy_place(field(k)), y));
            }
            let ops = ts.iter().map(|&t| copy_local(t)).collect();
            fb.push(
                b,
                Stmt::Assign(whole(2, a.vec3), Rvalue::Aggregate(a.vec3, ops)),
            );
        }
    });
    ir(&p).0
}

/// A struct local's own memory is read lane by lane (`emit`): a chunk loaded where a call
/// LLVM inlines stored lanes makes its scalar replacement quadratic in the block. No poison is
/// stored in front either: that is for slots (`first`).
#[test]
fn a_struct_locals_fields_are_read_one_by_one() {
    for taken in [false, true] {
        let on = added_twice(taken);
        assert_eq!(on.matches("fadd <2 x double>").count(), 2, "{on}");
        assert!(!on.contains("poison, ptr %"), "{on}");
        assert!(!on.contains("load <2 x double>, ptr %l"), "{on}");
        assert!(
            on.contains("insertelement <2 x double> poison, double"),
            "{on}"
        );
    }
}

/// A struct literal into a struct local's own memory: a store per lane, taken from the vector.
#[test]
fn a_struct_local_is_written_one_lane_at_a_time() {
    let p = program(|fb, b, a| {
        let x = fb.local(Agg(a.vec3));
        let ts: Vec<Local> = (0..3).map(|_| fb.local(F64)).collect();
        for (k, &t) in ts.iter().enumerate() {
            let k = k as u32;
            let sum = bin(
                BinOp::Add,
                copy_place(at(0, a.vec3, k)),
                copy_place(at(1, a.vec3, k)),
            );
            fb.assign(b, t, sum);
        }
        let ops = ts.iter().map(|&t| copy_local(t)).collect();
        fb.push(
            b,
            Stmt::Assign(Place::local(x), Rvalue::Aggregate(a.vec3, ops)),
        );
        for k in 0..3 {
            let field = Place {
                local: x,
                proj: [Proj::Field(k)].into(),
            };
            fb.push(
                b,
                Stmt::Assign(at(2, a.vec3, k), Rvalue::Use(copy_place(field))),
            );
        }
    });
    let (on, _) = ir(&p);
    assert!(on.contains("fadd <2 x double>"), "{on}");
    let vector_store = |l: &str| l.contains("store <2 x double>") && l.contains("ptr %l");
    assert!(!on.lines().any(vector_store), "{on}");
    assert!(on.contains("extractelement <2 x double>"), "{on}");
}

/// One local in two lanes of an operand (and not in all): it has one lane of a slot only.
#[test]
fn a_local_in_two_lanes_is_not_a_vector() {
    let (on, _) = ir(&param_products([0, 0, 1, 2], [4, 5, 6, 7]));
    assert!(!on.contains("fmul <"), "{on}");
}

/// The same locals in two orders, in one operation.
#[test]
fn one_operation_on_the_same_locals_in_two_orders_stays_scalar() {
    let (on, _) = ir(&param_products([0, 1, 2, 3], [1, 0, 2, 3]));
    assert!(!on.contains("fmul <"), "{on}");
}

/// The lanes of a slot in another order than the slot's: the first operation makes the slot.
#[test]
fn a_slots_lanes_in_another_order_are_not_a_vector() {
    let p = program_of(&[F64; 8], |fb, b, _| {
        for (op, order) in [(BinOp::Mul, [0, 1, 2, 3]), (BinOp::Sub, [1, 0, 2, 3])] {
            for (k, l) in order.into_iter().enumerate() {
                let t = fb.local(F64);
                let (x, y) = (copy_local(Local(l)), copy_local(Local(4 + k as u32)));
                fb.assign(b, t, bin(op, x, y));
            }
        }
    });
    let (on, _) = ir(&p);
    assert!(on.contains("fmul <2 x double>"), "{on}");
    assert!(!on.contains("fsub <"), "{on}");
}

/// The lanes write fields 0 to 2 of `p` and read fields 3 to 5 through `q`, which may point into
/// `p`'s object three fields before it (`q = p - 24`): not by their offsets alone.
#[test]
fn another_pointer_at_other_offsets_may_alias() {
    let p = program(|fb, b, a| {
        for k in 0..3 {
            let rv = bin(
                BinOp::Add,
                copy_place(at(1, a.lanes8, 3 + k)),
                float(1.0, F64),
            );
            fb.push(b, Stmt::Assign(at(0, a.vec3, k), rv));
        }
    });
    let (on, _) = ir(&p);
    assert!(!on.contains(" x double>"), "{on}");
}

/// The lanes write a local whose address is taken, and read the next field through its address.
#[test]
fn a_taken_local_read_through_its_address_may_alias() {
    let p = program(|fb, b, a| {
        let (v, q) = (fb.local(Agg(a.vec3)), fb.local(Ptr));
        let zeros = (0..3).map(|_| float(0.0, F64)).collect();
        fb.assign(b, v, Rvalue::Aggregate(a.vec3, zeros));
        fb.assign(b, q, Rvalue::AddrOf(Place::local(v)));
        for k in 0..3 {
            let dest = Place {
                local: v,
                proj: [Proj::Field(k)].into(),
            };
            let rv = bin(
                BinOp::Add,
                copy_place(at(q.0, a.quad, k + 1)),
                float(1.0, F64),
            );
            fb.push(b, Stmt::Assign(dest, rv));
        }
    });
    let (on, _) = ir(&p);
    assert!(!on.contains("fadd <"), "{on}");
}

/// WebAssembly functions have no vector instructions unless the program uses SIMD: no slots.
#[test]
fn webassembly_has_no_lanes() {
    let p = program(|fb, b, a| lanewise(fb, b, a.vec3, 3, BinOp::Add));
    let ir = crate::emit_ir(&p, "wasm32-wasip1").expect("emit_ir");
    assert!(!ir.contains("x double>"), "{ir}");
}

/// Lane `k` writes field `k` of a local viewed as a `Vec3`, and reads field `k` of the `Vec3`
/// that the pointer in the local's first eight bytes points at. Lane 0 overwrites that pointer
/// before lanes 1 and 2 read through it: done at once, they would read through the old one.
#[test]
fn a_lane_writing_a_pointer_other_lanes_read_through_stays_scalar() {
    let p = program(|fb, b, a| {
        let boxed = fb.local(Agg(a.ptr_box));
        let fields = vec![copy_local(Local(1)), float(0.0, F64), float(0.0, F64)];
        fb.assign(b, boxed, Rvalue::Aggregate(a.ptr_box, fields));
        for k in 0..3 {
            let through = Place {
                local: boxed,
                proj: [Proj::Field(0), Proj::Deref(Agg(a.vec3)), Proj::Field(k)].into(),
            };
            let rv = bin(
                BinOp::Add,
                copy_place(at(0, a.vec3, k)),
                copy_place(through),
            );
            let dest = Place {
                local: boxed,
                proj: [Proj::Cast(a.vec3), Proj::Field(k)].into(),
            };
            fb.push(b, Stmt::Assign(dest, rv));
        }
    });
    let (on, _) = ir(&p);
    assert!(!on.contains("fadd <"), "{on}");
}
