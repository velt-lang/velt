//! The WebAssembly targets: VIR's 8-byte pointer slots around 4-byte wasm32 pointers.

use super::*;
use crate::{emit_object, CodegenOptions};

#[test]
fn pointer_slots_stay_eight_bytes_on_wasm32() {
    let ir = emit_ir(&vtable_sample(), "wasm32-wasip1").unwrap();
    for needle in [
        "target triple = \"wasm32-wasip1\"",
        // Every relocated slot: the 32-bit address, then four zero bytes.
        "<{ [8 x i8], ptr, [4 x i8], ptr, [4 x i8], ptr, [4 x i8], [8 x i8] }>",
        "ptr @\"helper\", [4 x i8] zeroinitializer",
        // A `Ptr` local is an i64 slot: stores zero-extend, loads truncate.
        "alloca i64, align 8",
        "ptrtoint ptr %",
        "inttoptr i64 %",
        "attributes #0 = { nounwind }",
    ] {
        assert!(ir.contains(needle), "missing `{needle}` in\n{ir}");
    }
    assert!(!ir.contains("alloca ptr"), "no pointer-sized slots:\n{ir}");
    let native = emit_ir(&vtable_sample(), "x86_64-unknown-linux-gnu").unwrap();
    assert!(native.contains("alloca ptr") && !native.contains("zeroinitializer"));
}

/// A program that uses vectors asks for WebAssembly's SIMD instructions in every function (a
/// vector is passed differently with and without them); other programs, and other targets,
/// do not.
#[test]
fn programs_with_vectors_ask_for_simd128() {
    let with_vectors = || {
        let mut pb = ProgramBuilder::new();
        let add = pb.ext("velt_simd_u8x16_add", &[V128, V128], V128, false);
        let mut helper = FuncBuilder::internal("plain", &[], I32);
        let b = helper.block();
        helper.ret(b, int(1, I32));
        pb.add(helper.finish());
        let mut fb = FuncBuilder::export("velt_main", &[], I32);
        let b = fb.block();
        let (x, sum) = (fb.local(V128), fb.local(V128));
        fb.assign(b, x, Rvalue::Use(int(0, V128)));
        let args = vec![copy_local(x), copy_local(x)];
        let b = fb.call(b, Callee::Extern(add), args, Some(sum));
        fb.ret(b, int(0, I32));
        pb.add(fb.finish());
        pb.finish()
    };
    let feature = "\"target-features\"=\"+simd128\"";
    let ir = emit_ir(&with_vectors(), "wasm32-wasip1").unwrap();
    let defined = ir.lines().filter(|l| l.starts_with("define")).count();
    let asking = ir.lines().filter(|l| l.contains(feature)).count();
    assert_eq!((defined, asking), (3, 3), "{ir}");
    assert!(!emit_ir(&sample(), "wasm32-wasip1")
        .unwrap()
        .contains(feature));
    let native = emit_ir(&with_vectors(), "aarch64-apple-darwin").unwrap();
    assert!(!native.contains(feature), "{native}");
}

#[test]
fn wasm_objects_when_llc_is_available() {
    if crate::find_wasm_tools().is_none() {
        eprintln!("note: opt/llc not available; skipping wasm object emission");
        return;
    }
    for (target, optimize) in [("wasm32-wasip1", false), ("wasm32-unknown-unknown", true)] {
        let opts = CodegenOptions {
            target: target.into(),
            optimize,
            cpu: None,
            library: false,
        };
        let obj = emit_object(&sample(), &opts).unwrap();
        assert_eq!(&obj[..4], b"\0asm", "{target}");
    }
}

/// Without `llc` and `opt`, the pinned zig's clang compiles the same objects (#2587): `VELT_ZIG`
/// names it (.github/actions/zig).
#[test]
fn wasm_objects_through_zig() {
    let Some(zig) = std::env::var_os("VELT_ZIG").filter(|z| !z.is_empty()) else {
        eprintln!("note: VELT_ZIG not set; skipping wasm objects through zig");
        return;
    };
    for (target, level) in [("wasm32-wasip1", "-O0"), ("wasm32-unknown-unknown", "-O3")] {
        let ir = emit_ir(&sample(), target).unwrap();
        let target = crate::target::normalize(target).unwrap();
        let obj = crate::llc::compile_with_zig(zig.as_ref(), &ir, &target, level).unwrap();
        assert_eq!(&obj[..4], b"\0asm", "{}", target.triple);
    }
}

/// A host function is declared as the WebAssembly import it is, and the unit defining
/// `velt_main` lists it in the custom section the JS glue reads.
#[test]
fn host_functions_are_imports_listed_in_the_manifest() {
    let mut pb = ProgramBuilder::new();
    let now = pb.ext("velt_host.app.now", &[Ptr], F64, false);
    let mut p = {
        let mut fb = FuncBuilder::export("velt_main", &[], I32);
        let b = fb.block();
        let x = fb.local(F64);
        let b = fb.call(b, Callee::Extern(now), vec![int(0, Ptr)], Some(x));
        fb.ret(b, int(0, I32));
        pb.add(fb.finish());
        pb.finish()
    };
    p.externs[now.0 as usize].host = Some(HostImport {
        module: "app".into(),
        name: "now".into(),
        params: vec![HostValue::Str],
        ret: HostValue::F64,
        is_async: false,
    });
    let ir = emit_ir(&p, "wasm32-unknown-unknown").unwrap();
    for needle in [
        "\"wasm-import-module\"=\"app\" \"wasm-import-name\"=\"now\"",
        "!wasm.custom_sections = !{!2000000000}",
        "!2000000000 = !{!\"velt.host\", !\"app\\09now\\09str\\09f64\\0A\"}",
    ] {
        assert!(ir.contains(needle), "missing `{needle}` in\n{ir}");
    }
    assert!(!emit_ir(&sample(), "wasm32-unknown-unknown")
        .unwrap()
        .contains("custom_sections"));
}

/// `velt_main` returning `velt_wasm_memory_size()`'s pages.
fn memory_size_program() -> Program {
    use velt_vir::wasm::WasmCall;
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let pages = fb.local(U32);
    let call = WasmCall::MemorySize;
    let (params, ret) = call.signature();
    let ext = pb.ext(call.symbol(), params, ret, false);
    let b = fb.block();
    let b = fb.call(b, Callee::Extern(ext), vec![], Some(pages));
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

/// `velt_wasm_memory_size` is `memory.size` of memory 0 on both WebAssembly targets, with
/// nothing declared or called for the extern, and refused for a native target, where the
/// instruction doesn't exist.
#[test]
fn memory_size_is_the_instruction_on_wasm_only() {
    for target in ["wasm32-wasip1", "wasm32-unknown-unknown"] {
        let ir = emit_ir(&memory_size_program(), target).unwrap();
        assert!(
            ir.contains("call i32 @llvm.wasm.memory.size.i32(i32 0)")
                && ir.contains("declare i32 @llvm.wasm.memory.size.i32(i32)"),
            "{target}:\n{ir}"
        );
        assert!(!ir.contains("velt_wasm_memory_size"), "{target}:\n{ir}");
    }
    let err = emit_ir(&memory_size_program(), "x86_64-unknown-linux-gnu").unwrap_err();
    assert!(
        format!("{err:#}").contains("is a WebAssembly instruction"),
        "{err:#}"
    );
}

/// Each instruction of a program of several threads is LLVM's intrinsic for it, its arguments in
/// place, and the module it is in names LLVM's own triple.
#[test]
fn the_instructions_of_threads_are_the_intrinsics() {
    use velt_vir::wasm::WasmCall;
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let mut b = fb.block();
    for (call, args) in [
        (WasmCall::MemoryGrow, vec![int(3, U32)]),
        (
            WasmCall::AtomicWait32,
            vec![int(64, U32), int(5, U32), int(-1, I64)],
        ),
        (WasmCall::AtomicNotify, vec![int(64, U32), int(1, U32)]),
    ] {
        let (params, ret) = call.signature();
        let out = fb.local(ret);
        let ext = pb.ext(call.symbol(), params, ret, false);
        b = fb.call(b, Callee::Extern(ext), args, Some(out));
    }
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    let ir = emit_ir(&pb.finish(), "wasm32-unknown-unknown-threads").unwrap();
    for want in [
        "call i32 @\"velt.memory.grow\"(i32 3)",
        "call i32 @llvm.wasm.memory.grow.i32(i32 0, i32 %pages)",
        "@llvm.wasm.memory.atomic.wait32(ptr ",
        ", i32 5, i64 -1)",
        "@llvm.wasm.memory.atomic.notify(ptr ",
        "target triple = \"wasm32-unknown-unknown\"",
    ] {
        assert!(ir.contains(want), "{want}:\n{ir}");
    }
}

/// In a program of several threads each atomic operation that can bring an address from another
/// thread is followed by a look at the memory's size, and each growth tells the others the size
/// (docs/internals/design/wasm-threads.md "Growth"). A program of one thread has neither.
#[test]
fn a_thread_looks_at_the_memorys_size_after_it_may_have_got_an_address() {
    use velt_vir::atomic::{AtomicCall, Order, Rmw};
    use velt_vir::wasm::WasmCall;
    let rmw = |op, order| AtomicCall::Rmw {
        op,
        bits: 64,
        order,
    };
    let looks = |calls: &[AtomicCall], target: &str| {
        let mut pb = ProgramBuilder::new();
        let mut fb = FuncBuilder::export("velt_main", &[], I32);
        let mut b = fb.block();
        for call in calls {
            let (params, ret) = call.signature();
            let ext = pb.ext(&call.symbol(), &params, ret, false);
            let args = params.iter().map(|&ty| match ty {
                Ptr => int(64, Ptr),
                ty => int(1, ty),
            });
            let out = (ret != Unit).then(|| fb.local(ret));
            b = fb.call(b, Callee::Extern(ext), args.collect(), out);
        }
        let (params, ret) = WasmCall::MemoryGrow.signature();
        let ext = pb.ext(WasmCall::MemoryGrow.symbol(), params, ret, false);
        let at = fb.local(ret);
        b = fb.call(b, Callee::Extern(ext), vec![int(3, U32)], Some(at));
        fb.ret(b, int(0, I32));
        pb.add(fb.finish());
        let ir = emit_ir(&pb.finish(), target).unwrap();
        let count = |text: &str| ir.lines().filter(|l| l.trim_start().contains(text)).count();
        (
            count("call void @\"velt.memory.look\"()"),
            count("call i32 @\"velt.memory.grow\"(i32 3)"),
        )
    };
    let load = |order| AtomicCall::Load { bits: 64, order };
    let receiving = [
        load(Order::Relaxed),
        load(Order::Acquire),
        rmw(Rmw::Xchg, Order::Relaxed),
        rmw(Rmw::Sub, Order::AcqRel),
        // The old word may be an address with a tag, whatever the order.
        rmw(Rmw::Add, Order::Relaxed),
        rmw(Rmw::Or, Order::Release),
        AtomicCall::Fence(Order::Acquire),
    ];
    let others = [
        AtomicCall::Fence(Order::Release),
        AtomicCall::Store {
            bits: 64,
            order: Order::Release,
        },
    ];
    let threads = "wasm32-unknown-unknown-threads";
    assert_eq!(looks(&receiving, threads), (receiving.len(), 1));
    assert_eq!(looks(&others, threads), (0, 1));
    assert_eq!(looks(&receiving, "wasm32-unknown-unknown"), (0, 0));
}
