//! Small structs kept in registers, one per field (`function/fields.rs`, #6182): the values that
//! cross a call as the `V128` of a struct's bytes, for fields of every type; structs written in
//! part, or in only some of the blocks; one whose address leaves the function, which stays in
//! memory; and that a struct in registers has no stack slot.

use cranelift_jit::{JITBuilder, JITModule};
use velt_vir::vir::{
    AggId, AggLayout, BinOp, Local, Operand, Place, Program, Proj, Rvalue, Stmt, Terminator, Ty,
};

use super::frames::frame_size;
use super::{
    copy_local, copy_place, finish_main, int, main_fb, place, FuncBuilder, ProgramBuilder,
};
use crate::{emit_object, CodegenOptions};

fn layout(name: &str, size: u32, align: u32, fields: &[(Ty, u32)]) -> AggLayout {
    AggLayout {
        name: name.into(),
        size,
        align,
        fields: fields.to_vec(),
    }
}

/// The slot a small struct is returned through (velt_vir `lower/ret_abi.rs`).
fn slot_agg(pb: &mut ProgramBuilder) -> AggId {
    pb.agg(layout("v128 slot", 16, 8, &[(Ty::V128, 0)]))
}

fn deref(p: Local, ty: Ty, field: Option<u32>) -> Place {
    let mut proj = vec![Proj::Deref(ty)];
    proj.extend(field.map(Proj::Field));
    place(p, proj)
}

fn read(p: Place) -> Rvalue {
    Rvalue::Use(copy_place(p))
}

/// Structs with fields of every type a lane can have, with and without padding.
fn shapes() -> Vec<AggLayout> {
    use Ty::*;
    vec![
        layout("bytes", 4, 1, &[(U8, 0), (I8, 1), (Bool, 2), (U8, 3)]),
        layout("halves", 8, 2, &[(U16, 0), (I16, 2), (U16, 4), (I16, 6)]),
        layout("words", 12, 4, &[(I32, 0), (U32, 4), (I32, 8)]),
        layout("longs", 16, 8, &[(I64, 0), (U64, 8)]),
        layout("floats", 12, 4, &[(F32, 0), (F32, 4), (F32, 8)]),
        layout("doubles", 16, 8, &[(F64, 0), (F64, 8)]),
        layout("mixed", 16, 8, &[(I32, 0), (F32, 4), (F64, 8)]),
        layout("padded", 16, 8, &[(Bool, 0), (F64, 8)]),
        layout("tail", 8, 4, &[(F32, 0), (U8, 4)]),
    ]
}

/// Per shape, `f(from, to) -> u64`: the 16 bytes at `from` as a call's result, the struct in them
/// read, copied and built again with its first field written last, and its `V128` stored at `to`.
fn round_trips() -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let slot = slot_agg(&mut pb);
    for shape in shapes() {
        let types: Vec<Ty> = shape.fields.iter().map(|f| f.0).collect();
        let name = format!("trip_{}", shape.name);
        let s = Ty::Agg(pb.agg(shape));
        let Ty::Agg(id) = s else { unreachable!() };
        let mut fb = FuncBuilder::internal(&name, &[Ty::Ptr, Ty::Ptr], Ty::U64);
        let (from, to) = (fb.param(0), fb.param(1));
        let b = fb.block();
        let (arrived, a) = (fb.local(Ty::V128), fb.local(Ty::Agg(slot)));
        let (p, q) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr));
        fb.assign(b, arrived, read(deref(from, Ty::V128, None)));
        fb.assign(b, p, Rvalue::AddrOf(place(a, vec![])));
        fb.assign(b, q, Rvalue::Use(copy_local(p)));
        let whole = deref(q, Ty::V128, None);
        fb.push(b, Stmt::Assign(whole, Rvalue::Use(copy_local(arrived))));
        let (x, y) = (fb.local(s), fb.local(s));
        fb.assign(b, x, read(deref(q, s, None)));
        let fields = (0..types.len() as u32).map(|i| copy_place(place(x, vec![Proj::Field(i)])));
        fb.assign(b, y, Rvalue::Aggregate(id, fields.collect()));
        // Out through the address of the slot viewed as the struct.
        let (r, out) = (fb.local(Ty::Agg(slot)), fb.local(Ty::Ptr));
        fb.assign(b, out, Rvalue::AddrOf(place(r, vec![Proj::Cast(id)])));
        fb.push(b, Stmt::Assign(deref(out, s, None), read(place(y, vec![]))));
        let first = read(place(x, vec![Proj::Field(0)]));
        fb.push(b, Stmt::Assign(deref(out, s, Some(0)), first));
        let back = read(deref(out, Ty::V128, None));
        fb.push(b, Stmt::Assign(deref(to, Ty::V128, None), back));
        fb.term(b, Terminator::Return(int(0, Ty::U64)));
        pb.add(fb.finish());
    }
    pb.p
}

/// Run `check` with the code of each function of `program`, for the host's CPU and for the
/// baseline one, optimized and not.
fn compiled(program: &Program, check: impl Fn(&str, *const u8)) {
    let host = crate::host_triple();
    for (triple, optimize) in [
        ("", false),
        ("", true),
        (&host[..], false),
        (&host[..], true),
    ] {
        let isa = crate::isa::make_isa(triple, None, optimize, true).expect("ISA");
        let mut jb = JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names());
        for (name, p) in super::jit::stub_symbols() {
            jb.symbol(name, p);
        }
        let mut module = JITModule::new(jb);
        let naming = crate::module::Naming::Program;
        let built = crate::module::build_module(&mut module, &*isa, program, &naming).unwrap();
        module.finalize_definitions().expect("finalize");
        for (f, id) in program.funcs.iter().zip(&built.funcs) {
            let code = module.get_finalized_function(id.expect("defined"));
            check(&f.symbol, code);
        }
        unsafe { module.free_memory() };
    }
}

#[test]
fn fields_of_every_type_cross_a_call_in_one_vector() {
    let shapes = shapes();
    compiled(&round_trips(), |name, code| {
        let f: extern "C" fn(*const u8, *mut u8) -> u64 = unsafe { std::mem::transmute(code) };
        let shape = (shapes.iter().find(|s| name.ends_with(&s.name))).expect("its shape");
        let mut from: [u8; 16] = std::array::from_fn(|i| 0x31 + 7 * i as u8);
        for &(ty, at) in &shape.fields {
            if ty == Ty::Bool {
                from[at as usize] = 1;
            }
        }
        let mut to = [0u8; 16];
        f(from.as_ptr(), to.as_mut_ptr());
        for &(ty, at) in &shape.fields {
            let bytes = at as usize..(at + ty.scalar_size().unwrap()) as usize;
            assert_eq!(to[bytes.clone()], from[bytes], "{name}: the {ty:?} at {at}");
        }
    });
}

/// `name(from, to) -> u64`: the 16 bytes at `from` in a slot, stored at `to` as its `V128`, with a
/// pointer to the slot as a struct of its first bytes only: beside its address as `other`, or, with
/// none, as the first field of a larger struct.
fn seen_in_part(pb: &mut ProgramBuilder, name: &str, other: Option<AggLayout>) {
    let slot = slot_agg(pb);
    let small = pb.agg(layout("small", 4, 4, &[(Ty::F32, 0)]));
    let mut fb = FuncBuilder::internal(name, &[Ty::Ptr, Ty::Ptr], Ty::U64);
    let (from, to) = (fb.param(0), fb.param(1));
    let b = fb.block();
    let s = fb.local(Ty::Agg(slot));
    let (p, q) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr));
    let whole = || place(s, vec![Proj::Field(0)]);
    let bytes = read(deref(from, Ty::V128, None));
    fb.push(b, Stmt::Assign(whole(), bytes));
    let start = match other {
        Some(other) => {
            let other = pb.agg(other);
            fb.assign(b, q, Rvalue::AddrOf(place(s, vec![Proj::Cast(other)])));
            vec![]
        }
        None => {
            let outer = pb.agg(layout("outer", 16, 4, &[(Ty::Agg(small), 0)]));
            vec![Proj::Cast(outer), Proj::Field(0)]
        }
    };
    fb.assign(b, p, Rvalue::AddrOf(place(s, start)));
    let first = fb.local(Ty::F32);
    fb.assign(b, first, read(deref(p, Ty::Agg(small), Some(0))));
    fb.push(b, Stmt::Assign(deref(to, Ty::V128, None), read(whole())));
    fb.term(b, Terminator::Return(int(0, Ty::U64)));
    pb.add(fb.finish());
}

#[test]
fn a_slot_seen_as_more_than_one_struct_keeps_every_byte() {
    let (mut pb, _) = ProgramBuilder::new();
    let two = layout("two floats", 8, 4, &[(Ty::F32, 0), (Ty::F32, 4)]);
    let bytes: Vec<_> = (0..5).map(|i| (Ty::U8, i)).collect();
    seen_in_part(&mut pb, "as_two", Some(two));
    seen_in_part(&mut pb, "as_five", Some(layout("five", 5, 1, &bytes)));
    seen_in_part(&mut pb, "first_field", None);
    compiled(&pb.p, |name, code| {
        let f: extern "C" fn(*const u8, *mut u8) -> u64 = unsafe { std::mem::transmute(code) };
        let from: [u8; 16] = std::array::from_fn(|i| 0x11 + i as u8);
        let mut to = [0u8; 16];
        f(from.as_ptr(), to.as_mut_ptr());
        assert_eq!(to, from, "{name}");
    });
}

/// How `loops` writes a field of its struct.
#[derive(Clone, Copy, PartialEq)]
enum Through {
    /// By its name: the struct can be in registers.
    Name,
    /// Through its address, read back from memory.
    Stored,
    /// Through its address, in a pointer assigned twice.
    Twice,
}

/// `f(n) -> u64`: `s = { 1, 2, 3, 4 }`; `n` times `s = { ...s, 0: s.1, 1: s.0 + s.3 }`, and
/// `s.2 = i` `through` its name or address where `i` is odd; `s` as decimal digits.
fn loops(pb: &mut ProgramBuilder, name: &str, through: Through) {
    let fields = [(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16), (Ty::U64, 24)];
    let agg = pb.agg(layout("four", 32, 8, &fields));
    let mut fb = FuncBuilder::internal(name, &[Ty::U64], Ty::U64);
    let n = fb.param(0);
    let (start, head, body, odd, next, end) = (
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
    );
    let (s, i, c) = (
        fb.local(Ty::Agg(agg)),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
    );
    let field = |k| place(s, vec![Proj::Field(k)]);
    let (p, held, at_held) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr), fb.local(Ty::Ptr));
    if through != Through::Name {
        fb.assign(start, p, Rvalue::AddrOf(place(s, vec![])));
    }
    match through {
        Through::Name => {}
        Through::Twice => fb.assign(start, p, Rvalue::AddrOf(place(s, vec![]))),
        Through::Stored => {
            fb.assign(start, at_held, Rvalue::AddrOf(place(held, vec![])));
            let to = deref(at_held, Ty::Ptr, None);
            fb.push(start, Stmt::Assign(to, Rvalue::Use(copy_local(p))));
        }
    }
    let digits = [1, 2, 3, 4].map(|d| int(d, Ty::U64)).to_vec();
    fb.assign(start, s, Rvalue::Aggregate(agg, digits));
    fb.assign(start, i, Rvalue::Use(int(0, Ty::U64)));
    fb.term(start, Terminator::Goto(head));
    fb.assign(
        head,
        c,
        Rvalue::Binary(BinOp::Lt, copy_local(i), copy_local(n)),
    );
    let branch = |cond, then, els| Terminator::Branch {
        cond: copy_local(cond),
        then,
        els,
    };
    fb.term(head, branch(c, body, end));
    let sum = fb.local(Ty::U64);
    let ends = Rvalue::Binary(BinOp::Add, copy_place(field(0)), copy_place(field(3)));
    fb.assign(body, sum, ends);
    // Reads the struct it writes.
    let swapped = vec![
        copy_place(field(1)),
        copy_local(sum),
        copy_place(field(2)),
        copy_place(field(3)),
    ];
    fb.assign(body, s, Rvalue::Aggregate(agg, swapped));
    let bit = fb.local(Ty::U64);
    fb.assign(
        body,
        bit,
        Rvalue::Binary(BinOp::BitAnd, copy_local(i), int(1, Ty::U64)),
    );
    let is_odd = fb.local(Ty::Bool);
    fb.assign(
        body,
        is_odd,
        Rvalue::Binary(BinOp::Eq, copy_local(bit), int(1, Ty::U64)),
    );
    fb.term(body, branch(is_odd, odd, next));
    let third = match through {
        Through::Name => field(2),
        Through::Twice => deref(p, Ty::Agg(agg), Some(2)),
        Through::Stored => {
            let back = fb.local(Ty::Ptr);
            fb.assign(odd, back, read(deref(at_held, Ty::Ptr, None)));
            deref(back, Ty::Agg(agg), Some(2))
        }
    };
    fb.push(odd, Stmt::Assign(third, Rvalue::Use(copy_local(i))));
    fb.term(odd, Terminator::Goto(next));
    fb.assign(
        next,
        i,
        Rvalue::Binary(BinOp::Add, copy_local(i), int(1, Ty::U64)),
    );
    fb.term(next, Terminator::Goto(head));
    let out = fb.local(Ty::U64);
    fb.assign(end, out, Rvalue::Use(int(0, Ty::U64)));
    for k in 0..4 {
        fb.assign(
            end,
            out,
            Rvalue::Binary(BinOp::Mul, copy_local(out), int(100, Ty::U64)),
        );
        fb.assign(
            end,
            out,
            Rvalue::Binary(BinOp::Add, copy_local(out), copy_place(field(k))),
        );
    }
    fb.term(end, Terminator::Return(copy_local(out)));
    pb.add(fb.finish());
}

#[test]
fn a_struct_assigned_in_a_loop_and_in_part_keeps_its_fields() {
    let (mut pb, _) = ProgramBuilder::new();
    loops(&mut pb, "by_name", Through::Name);
    loops(&mut pb, "stored", Through::Stored);
    loops(&mut pb, "twice", Through::Twice);
    compiled(&pb.p, |name, code| {
        let f: extern "C" fn(u64) -> u64 = unsafe { std::mem::transmute(code) };
        for n in 0..7 {
            let mut s = [1, 2, 3, 4];
            for i in 0..n {
                s = [s[1], s[0] + s[3], if i % 2 == 1 { i } else { s[2] }, s[3]];
            }
            let digits = s.iter().fold(0, |out, d| out * 100 + d);
            assert_eq!(f(n), digits, "{name}({n})");
        }
    });
}

/// `f(whole) -> u64`: `if (whole) s = { 5, 7 }; else s.0 = 9; return s.0`, with `s.1` read after
/// the branches too, where it may not have been assigned.
#[test]
fn a_field_one_branch_leaves_out_is_read_after_the_branches() {
    let (mut pb, _) = ProgramBuilder::new();
    let agg = pb.agg(layout("two", 16, 8, &[(Ty::U64, 0), (Ty::U64, 8)]));
    let mut fb = FuncBuilder::internal("f", &[Ty::Bool], Ty::U64);
    let (start, whole, part, end) = (fb.block(), fb.block(), fb.block(), fb.block());
    let s = fb.local(Ty::Agg(agg));
    let field = |k| place(s, vec![Proj::Field(k)]);
    let branch = Terminator::Branch {
        cond: copy_local(fb.param(0)),
        then: whole,
        els: part,
    };
    fb.term(start, branch);
    let both = vec![int(5, Ty::U64), int(7, Ty::U64)];
    fb.assign(whole, s, Rvalue::Aggregate(agg, both));
    fb.term(whole, Terminator::Goto(end));
    fb.push(part, Stmt::Assign(field(0), Rvalue::Use(int(9, Ty::U64))));
    fb.term(part, Terminator::Goto(end));
    let (second, none, out) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::U64));
    fb.assign(end, second, read(field(1)));
    let zero = Rvalue::Binary(BinOp::BitAnd, copy_local(second), int(0, Ty::U64));
    fb.assign(end, none, zero);
    let sum = Rvalue::Binary(BinOp::Add, copy_place(field(0)), copy_local(none));
    fb.assign(end, out, sum);
    fb.term(end, Terminator::Return(copy_local(out)));
    pb.add(fb.finish());
    compiled(&pb.p, |_, code| {
        let f: extern "C" fn(bool) -> u64 = unsafe { std::mem::transmute(code) };
        assert_eq!((f(true), f(false)), (5, 9));
    });
}

/// `scale(x, y, z, k) -> V128` as a debug build lowers a function of a `Vec3` of `f32`s: the
/// parameter written to a struct through its address, the result built and copied to its slot.
fn scale() -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let slot = slot_agg(&mut pb);
    let vec3 = pb.agg(layout(
        "Vec3",
        12,
        4,
        &[(Ty::F32, 0), (Ty::F32, 4), (Ty::F32, 8)],
    ));
    let s = Ty::Agg(vec3);
    let mut fb = FuncBuilder::new(
        "scale",
        &[Ty::F32; 4],
        Ty::V128,
        velt_vir::vir::Linkage::Export,
    );
    let b = fb.block();
    let (param, p, result) = (fb.local(s), fb.local(Ty::Ptr), fb.local(s));
    let (r, out, bytes) = (
        fb.local(Ty::Agg(slot)),
        fb.local(Ty::Ptr),
        fb.local(Ty::V128),
    );
    fb.assign(b, out, Rvalue::AddrOf(place(r, vec![Proj::Cast(vec3)])));
    fb.assign(b, p, Rvalue::AddrOf(place(param, vec![])));
    let mut products: Vec<Operand> = vec![];
    for i in 0..3 {
        let x = Rvalue::Use(copy_local(fb.param(i)));
        fb.push(b, Stmt::Assign(deref(p, s, Some(i)), x));
        let product = fb.local(Ty::F32);
        let x = copy_place(deref(p, s, Some(i)));
        fb.assign(
            b,
            product,
            Rvalue::Binary(BinOp::Mul, x, copy_local(fb.param(3))),
        );
        products.push(copy_local(product));
    }
    fb.assign(b, result, Rvalue::Aggregate(vec3, products));
    fb.push(
        b,
        Stmt::Assign(deref(out, s, None), read(place(result, vec![]))),
    );
    fb.assign(b, bytes, read(deref(out, Ty::V128, None)));
    fb.term(b, Terminator::Return(copy_local(bytes)));
    pb.add(fb.finish());
    let (main, b) = main_fb();
    pb.add(finish_main(main, b, 0));
    pb.p
}

#[test]
fn a_struct_in_registers_has_no_stack_slot() {
    let program = scale();
    for optimize in [false, true] {
        let object = |target: &str| {
            let opts = CodegenOptions {
                target: target.into(),
                optimize,
                cpu: None,
                library: false,
            };
            emit_object(&program, &opts).unwrap()
        };
        let frame = frame_size(&object("x86_64-unknown-linux-gnu"), "scale");
        assert_eq!(frame, 0, "a frame of {frame} bytes (optimize: {optimize})");
        object("aarch64-unknown-linux-gnu");
    }
}
