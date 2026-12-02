//! The runtime's `free` and `realloc` keep no copy of the block they are given (#4337): their
//! pointer is `nocapture`, so a block freed inside a loop does not escape there, and LLVM keeps
//! what it read from the block in registers across the loop's stores through other pointers.

use super::builder::*;
use std::process::Command;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

/// `f(n)`: `n` times, an object (`obj`, the shape of a `Map` header) holding a pointer to a
/// counter it owns (`data`), an inner loop adding to the counter through the pointer it reads
/// from `obj` at each turn, then the counter added to the sum and both blocks freed.
fn freed_in_a_loop() -> Program {
    let mut pb = ProgramBuilder::new();
    let alloc = pb.ext("velt_rt_alloc", &[U64, U64], Ptr, false);
    let free = pb.ext("velt_rt_free", &[Ptr, U64, U64], Unit, false);
    // Declared for the declaration test; `f` doesn't call it.
    pb.ext("velt_rt_realloc", &[Ptr, U64, U64, U64], Ptr, false);
    let mut fb = FuncBuilder::export("f", &[I64], I64);
    let n = fb.param(0);
    let (j, s, i, c) = (fb.local(I64), fb.local(I64), fb.local(I64), fb.local(Bool));
    let (obj, data, d, t) = (fb.local(Ptr), fb.local(Ptr), fb.local(Ptr), fb.local(I64));
    let size = || vec![int(8, U64), int(8, U64)];
    let entry = fb.block();
    let (head, body, done) = (fb.block(), fb.block(), fb.block());
    fb.assign(entry, j, Rvalue::Use(int(0, I64)));
    fb.assign(entry, s, Rvalue::Use(int(0, I64)));
    fb.goto(entry, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(j), copy_local(n)));
    fb.branch(head, c, body, done);
    let b = fb.call(body, Callee::Extern(alloc), size(), Some(obj));
    let b = fb.call(b, Callee::Extern(alloc), size(), Some(data));
    fb.push(b, Stmt::Assign(deref(data, I64), Rvalue::Use(int(0, I64))));
    fb.push(
        b,
        Stmt::Assign(deref(obj, Ptr), Rvalue::Use(copy_local(data))),
    );
    fb.assign(b, i, Rvalue::Use(int(0, I64)));
    let (ihead, ibody, iexit) = (fb.block(), fb.block(), fb.block());
    fb.goto(b, ihead);
    fb.assign(ihead, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(ihead, c, ibody, iexit);
    // `*(*obj) += i`: the read of `obj`'s field is what must leave the loop.
    fb.assign(ibody, d, Rvalue::Use(copy_place(deref(obj, Ptr))));
    fb.assign(ibody, t, Rvalue::Use(copy_place(deref(d, I64))));
    fb.assign(ibody, t, bin(BinOp::Add, copy_local(t), copy_local(i)));
    fb.push(
        ibody,
        Stmt::Assign(deref(d, I64), Rvalue::Use(copy_local(t))),
    );
    fb.assign(ibody, i, bin(BinOp::Add, copy_local(i), int(1, I64)));
    fb.goto(ibody, ihead);
    fb.assign(iexit, t, Rvalue::Use(copy_place(deref(data, I64))));
    fb.assign(iexit, s, bin(BinOp::Add, copy_local(s), copy_local(t)));
    let freed = |p| vec![copy_local(p), int(8, U64), int(8, U64)];
    let b = fb.call(iexit, Callee::Extern(free), freed(data), None);
    let b = fb.call(b, Callee::Extern(free), freed(obj), None);
    fb.assign(b, j, bin(BinOp::Add, copy_local(j), int(1, I64)));
    fb.goto(b, head);
    fb.ret(done, copy_local(s));
    pb.add(fb.finish());
    let mut main = FuncBuilder::export("velt_main", &[], I32);
    let b = main.block();
    main.ret(b, int(0, I32));
    pb.add(main.finish());
    pb.finish()
}

#[test]
fn the_freed_block_is_declared_nocapture() {
    let ir = crate::emit_ir(&freed_in_a_loop(), "x86_64-unknown-linux-gnu").expect("emit_ir");
    for decl in [
        "declare void @\"velt_rt_free\"(ptr noundef allocptr nocapture, i64 noundef, i64 noundef)",
        "declare noalias noundef ptr @\"velt_rt_realloc\"(ptr noundef allocptr nocapture,",
    ] {
        assert!(ir.contains(decl), "missing `{decl}` in\n{ir}");
    }
}

/// After clang's optimizer, `f` reads `obj`'s field nowhere: the store into `obj` is forwarded
/// to the reads in the inner loop. With the freed block captured, the free of the previous turn
/// reaches the inner loop through the outer one, the counter's store may then write `obj`, and
/// the field is read again at each turn of the inner loop.
#[test]
fn a_block_freed_in_an_outer_loop_keeps_its_fields_in_registers() {
    let Some(clang) = crate::find_clang() else {
        eprintln!("note: clang not available; skipping");
        return;
    };
    let ir = crate::emit_ir(&freed_in_a_loop(), "x86_64-unknown-linux-gnu").expect("emit_ir");
    let dir = std::env::temp_dir().join(format!("velt_free_nocapture_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let ll = dir.join("f.ll");
    std::fs::write(&ll, ir).expect("write .ll");
    let out = Command::new(&clang)
        .args(["-O2", "-S", "-emit-llvm", "-w", "-x", "ir"])
        .args(["--target=x86_64-unknown-linux-gnu", "-o", "-"])
        .arg(&ll)
        .output()
        .expect("run clang");
    let _ = std::fs::remove_dir_all(&dir);
    let err = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() && err.contains("unable to create target") {
        eprintln!("note: this clang has no x86-64; skipping");
        return;
    }
    assert!(out.status.success(), "clang failed:\n{err}");
    let optimized = String::from_utf8_lossy(&out.stdout);
    let start = optimized.find("@f(").expect("f in the optimized IR");
    let end = start + optimized[start..].find("\n}\n").expect("end of f");
    let f = &optimized[start..end];
    let reads: Vec<&str> = f.lines().filter(|l| l.contains(" = load ptr")).collect();
    assert!(reads.is_empty(), "{reads:#?}\n{f}");
}
