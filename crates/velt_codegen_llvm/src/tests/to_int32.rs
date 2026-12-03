//! ToInt32's cold path stays out of the loops that convert (#4195): arm64's early if-conversion
//! turns a branch into selects whatever its weights say, so with the path inline every turn of
//! `bench/module_let.velt`'s loop computed it (21 instructions instead of 12).

use std::io::Write;
use std::process::{Command, Stdio};

use velt_vir::math::MathOp;

/// A loop summing the low bit of `ToInt32` of a double that grows each turn.
const LOOP: &str = "define i32 @convert_loop(double %a, i32 %n) {
entry:
  br label %l
l:
  %i = phi i32 [ 0, %entry ], [ %i1, %l ]
  %x = phi double [ %a, %entry ], [ %x1, %l ]
  %s = phi i32 [ 0, %entry ], [ %s1, %l ]
  %x1 = fadd double %x, 1.5
  %c = call i32 @velt.to_int32(double %x1)
  %b = and i32 %c, 1
  %s1 = add i32 %s, %b
  %i1 = add i32 %i, 1
  %d = icmp eq i32 %i1, %n
  br i1 %d, label %e, label %l
e:
  ret i32 %s1
}";

/// The arm64 assembly of `convert_loop` alone, as `clang -O3` makes it.
fn loop_assembly(clang: &std::path::Path) -> String {
    let (_, defs) = crate::runtime::inline_helper(MathOp::ToInt32).unwrap();
    let module = format!("{}\n{LOOP}\n", defs.join("\n"));
    let mut child = Command::new(clang)
        .args([
            "-S",
            "-O3",
            "-x",
            "ir",
            "-Wno-override-module",
            "-",
            "-o",
            "-",
        ])
        .arg("--target=aarch64-unknown-linux-gnu")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("clang runs");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(module.as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let asm = String::from_utf8_lossy(&out.stdout);
    let start = asm.find("convert_loop:").expect("the loop's label");
    let end = asm[start..]
        .find(".Lfunc_end")
        .map_or(asm.len(), |e| start + e);
    asm[start..end].to_string()
}

#[test]
fn the_cold_path_of_to_int32_stays_out_of_the_loop() {
    let Some(clang) = crate::find_clang() else {
        eprintln!("note: clang not available; skipping ToInt32's cold path");
        return;
    };
    let asm = loop_assembly(&clang);
    // The cold path's bit arithmetic: its shifts by the exponent and its selects.
    for computed in ["csel", "cneg", "lsl\tw"] {
        let line = asm.lines().find(|l| l.trim_start().starts_with(computed));
        assert!(line.is_none(), "`{computed}` in the loop:\n{asm}");
    }
    assert!(
        asm.contains("velt.to_int32.slow"),
        "a call of the cold path:\n{asm}"
    );
}
