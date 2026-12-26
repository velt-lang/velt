//! The functions C calls (`vir::Function::stops_unwind`, `@export("c_name")`): their calls are
//! `invoke`s whose landing pad aborts, under a personality that runs cleanups for the target's
//! panics, and their small integer parameters carry no extension attribute.

use super::*;

/// `velt_main`, an internal `body(i8, u16, bool) -> i16` and the export `ex_widen` calling it.
fn sample() -> Program {
    let mut pb = ProgramBuilder::new();
    let body = {
        let mut fb = FuncBuilder::internal("body", &[I8, U16, Bool], I16);
        let b = fb.block();
        let r = fb.local(I16);
        fb.assign(b, r, Rvalue::Cast(copy_local(fb.param(0)), I16));
        fb.ret(b, copy_local(r));
        pb.add(fb.finish())
    };
    let mut fb = FuncBuilder::export("ex_widen", &[I8, U16, Bool], I16);
    let b = fb.block();
    let r = fb.local(I16);
    let args = (0..3).map(|i| copy_local(fb.param(i))).collect();
    let b = fb.call(b, Callee::Func(body), args, Some(r));
    fb.ret(b, copy_local(r));
    let mut export = fb.finish();
    export.stops_unwind = true;
    pb.add(export);
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

fn define<'a>(ir: &'a str, name: &str) -> &'a str {
    let at = ir
        .find(&format!("@\"{name}\"("))
        .or_else(|| ir.find(&format!("@{name}(")))
        .unwrap_or_else(|| panic!("no `{name}` in\n{ir}"));
    let start = ir[..at].rfind("\ndefine").map_or(0, |i| i + 1);
    let end = ir[start..]
        .find("\n}\n")
        .map_or(ir.len(), |i| start + i + 3);
    &ir[start..end]
}

#[test]
fn an_export_s_calls_abort_when_a_panic_unwinds_into_them() {
    for (triple, personality, pad) in [
        (
            "x86_64-unknown-linux-gnu",
            "@velt_eh_stop_unwind",
            "landingpad { ptr, i32 } cleanup",
        ),
        (
            "aarch64-unknown-linux-gnu",
            "@velt_eh_stop_unwind",
            "landingpad { ptr, i32 } cleanup",
        ),
        (
            "aarch64-apple-darwin",
            "@__gcc_personality_v0",
            "landingpad { ptr, i32 } cleanup",
        ),
        // The module defines its own on Linux: the musl kit has no libgcc, and glibc's would bring
        // the unwinder into every program (#5514).
        (
            "x86_64-unknown-linux-musl",
            "@velt_eh_stop_unwind",
            "landingpad { ptr, i32 } cleanup",
        ),
        (
            "aarch64-unknown-linux-musl",
            "@velt_eh_stop_unwind",
            "landingpad { ptr, i32 } cleanup",
        ),
        (
            "x86_64-pc-windows-msvc",
            "@__C_specific_handler",
            "cleanuppad within none []",
        ),
    ] {
        let ir = emit_ir(&sample(), triple).unwrap();
        let f = define(&ir, "ex_widen");
        let first = f.lines().next().unwrap();
        assert!(
            first.contains(&format!("personality ptr {personality}")),
            "{triple}:\n{f}"
        );
        // An `invoke`, never a call LLVM could turn into a jump to `body`.
        assert!(f.contains("invoke signext i16 @"), "{triple}:\n{f}");
        assert!(f.contains("unwind label %velt.abort"), "{triple}:\n{f}");
        assert!(!f.contains(" call signext i16 @"), "{triple}:\n{f}");
        assert!(
            f.contains(pad) && f.contains("call void @abort()"),
            "{triple}:\n{f}"
        );
        let has = match triple.contains("linux") {
            true => format!("define linkonce_odr hidden i32 {personality}("),
            false => format!("declare i32 {personality}(...)"),
        };
        assert!(ir.contains(&has), "{triple}:\n{ir}");
        assert!(
            ir.contains("declare void @abort() noreturn nounwind"),
            "{triple}"
        );
        // The landing pad needs unwind information.
        assert!(ir.contains("attributes #10 = { uwtable"), "{triple}:\n{ir}");
        // Other functions are as before.
        let main = define(&ir, "velt_main");
        assert!(!main.contains("personality"), "{triple}:\n{main}");
    }
}

/// AAPCS64 outside Darwin leaves the upper bits of a small integer argument unspecified, and
/// clang's callers there don't extend it: an export extends its parameters itself. Its result
/// keeps its attribute (the caller reads it as C's type).
#[test]
fn an_export_s_small_integer_parameters_have_no_extension_attribute() {
    for triple in [
        "aarch64-unknown-linux-gnu",
        "x86_64-unknown-linux-gnu",
        "aarch64-apple-darwin",
    ] {
        let ir = emit_ir(&sample(), triple).unwrap();
        let first = define(&ir, "ex_widen").lines().next().unwrap();
        assert!(
            first.contains("define dso_local signext i16 @")
                && first.contains("(i8 %p0, i16 %p1, i8 %p2)"),
            "{triple}: {first}"
        );
        // Velt's own functions keep them: Velt callers extend.
        let body = define(&ir, "body").lines().next().unwrap();
        assert!(
            body.contains("(i8 signext %p0, i16 zeroext %p1, i8 zeroext %p2)"),
            "{triple}: {body}"
        );
    }
}

/// A library a macOS program loads finds the program's exports in it, which the link would drop
/// otherwise: `@llvm.used` names them, not a function C gets the address of (a callback, one of
/// std's own exports) nor any other, and on no other target.
#[test]
fn a_macos_program_keeps_its_exports_to_c() {
    let mut program = sample();
    let mut by_address = program.funcs[1].clone();
    by_address.symbol = "std_sched_worker".into();
    program.funcs.push(by_address);
    program.funcs[1].called_by_name = true;
    for triple in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        let ir = emit_ir(&program, triple).unwrap();
        let used = "@llvm.used = appending global [1 x ptr] [ptr @\"ex_widen\"], section \"llvm.metadata\"";
        assert!(ir.contains(used), "{triple}:\n{ir}");
    }
    for triple in ["aarch64-unknown-linux-gnu", "x86_64-pc-windows-msvc"] {
        let ir = emit_ir(&program, triple).unwrap();
        assert!(!ir.contains("@llvm.used"), "{triple}:\n{ir}");
    }
}

/// `g`, and `name` calling it with an unwind edge to a cleanup pad ending in `velt_eh_resume`
/// (vir.rs invariant 14), as inlining into an export of a program that catches leaves it.
fn with_cleanup_pad(name: &str, stops_unwind: bool) -> Program {
    let mut pb = ProgramBuilder::new();
    let resume = pb.ext(velt_vir::eh::RESUME, &[], Unit, true);
    let mut fb = FuncBuilder::internal("g", &[], Unit);
    let b = fb.block();
    fb.ret(b, Operand::Const(Const::Unit, Unit));
    let g = pb.add(fb.finish());
    let mut fb = FuncBuilder::export(name, &[], Unit);
    let (entry, done, pad, dead) = (fb.block(), fb.block(), fb.block(), fb.block());
    let call = |callee, next, unwind| Terminator::Call {
        callee,
        args: vec![],
        dest: None,
        next,
        unwind,
    };
    fb.term(entry, call(Callee::Func(g), done, Some(pad)));
    fb.ret(done, Operand::Const(Const::Unit, Unit));
    fb.term(pad, call(Callee::Extern(resume), dead, None));
    fb.term(dead, Terminator::Unreachable);
    let mut f = fb.finish();
    f.stops_unwind = stops_unwind;
    pb.add(f);
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

/// A function has one personality: an export keeps only its abort pad (that pad's personality), as
/// its cleanups could only run before the `abort`; any other function lands at its cleanup pad
/// with Velt's personality and resumes.
#[test]
fn an_export_s_unwind_edges_go_to_its_abort_pad() {
    for (triple, personality) in [
        ("x86_64-unknown-linux-gnu", "@velt_eh_stop_unwind"),
        ("aarch64-apple-darwin", "@__gcc_personality_v0"),
    ] {
        let ir = emit_ir(&with_cleanup_pad("ex_pads", true), triple).unwrap();
        let f = define(&ir, "ex_pads");
        let first = f.lines().next().unwrap();
        assert!(
            first.contains(&format!("personality ptr {personality}")),
            "{triple}:\n{f}"
        );
        assert!(f.contains("unwind label %velt.abort"), "{triple}:\n{f}");
        assert!(
            !f.contains("%lp") && !f.contains("resume "),
            "{triple}:\n{f}"
        );
        assert!(!f.contains("%velt.exn"), "{triple}:\n{f}");

        let ir = emit_ir(&with_cleanup_pad("pads", false), triple).unwrap();
        let f = define(&ir, "pads");
        let first = f.lines().next().unwrap();
        assert!(
            first.contains("personality ptr @velt_eh_personality"),
            "{triple}:\n{f}"
        );
        assert!(f.contains("unwind label %lp"), "{triple}:\n{f}");
        assert!(f.contains("resume "), "{triple}:\n{f}");
        assert!(!f.contains("%velt.abort"), "{triple}:\n{f}");
    }
}
