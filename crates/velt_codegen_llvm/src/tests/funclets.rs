//! Cleanup pads on Windows x64 (function/funclets.rs): each pad is a `cleanuppad` funclet whose
//! calls name it and which leaves by one `cleanupret` destination, also where VIR shares a pad's
//! blocks between pads that leave for different places.

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

use super::*;

const WINDOWS: &str = "x86_64-pc-windows-msvc";

/// `velt_main`, an internal `g()` and `pads(c: bool)`, whose two calls of `g` unwind to pads that
/// share a link `l` (another call of `g`, itself with an unwind edge, as velt_opt's inlining leaves
/// a pad's code). The first pad also jumps straight to the resume when `c` is false, so it leaves
/// for two places; the second only to `l`. A third call's pad loops back to its first block.
fn shared_pads() -> Program {
    let mut pb = ProgramBuilder::new();
    let resume = pb.ext(velt_vir::eh::RESUME, &[], Unit, true);
    let mut fb = FuncBuilder::internal("g", &[], Unit);
    let b = fb.block();
    fb.ret(b, Operand::Const(Const::Unit, Unit));
    let g = pb.add(fb.finish());
    let mut fb = FuncBuilder::internal("pads", &[Bool], Unit);
    let c = fb.param(0);
    let [entry, second, third, done, p1, p2, p3, p3_body, l, end, dead] =
        [(); 11].map(|_| fb.block());
    let call = |next, unwind| Terminator::Call {
        callee: Callee::Func(g),
        args: vec![],
        dest: None,
        next,
        unwind,
    };
    fb.term(entry, call(second, Some(p1)));
    fb.term(second, call(third, Some(p2)));
    fb.term(third, call(done, Some(p3)));
    fb.ret(done, Operand::Const(Const::Unit, Unit));
    fb.branch(p1, c, l, end);
    fb.goto(p2, l);
    fb.term(l, call(end, Some(p1)));
    fb.branch(p3, c, p3_body, end);
    fb.term(p3_body, call(p3, None));
    let resume_call = Terminator::Call {
        callee: Callee::Extern(resume),
        args: vec![],
        dest: None,
        next: dead,
        unwind: None,
    };
    fb.term(end, resume_call);
    fb.term(dead, Terminator::Unreachable);
    pb.add(fb.finish());
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

fn define<'a>(ir: &'a str, name: &str) -> &'a str {
    let at = (ir
        .find(&format!("@\"{name}\"("))
        .or_else(|| ir.find(&format!("@{name}("))))
    .unwrap_or_else(|| panic!("no `{name}` in\n{ir}"));
    let start = ir[..at].rfind("\ndefine").map_or(0, |i| i + 1);
    let end = ir[start..]
        .find("\n}\n")
        .map_or(ir.len(), |i| start + i + 3);
    &ir[start..end]
}

/// Per label, the lines of its block.
fn blocks(f: &str) -> Vec<(&str, Vec<&str>)> {
    let mut out: Vec<(&str, Vec<&str>)> = vec![];
    for line in f.lines().skip(1) {
        match line.strip_suffix(':') {
            Some(label) if !line.starts_with(' ') => out.push((label, vec![])),
            _ => {
                if let Some((_, lines)) = out.last_mut() {
                    lines.push(line);
                }
            }
        }
    }
    out
}

#[test]
fn pads_on_windows_are_funclets_with_one_way_out() {
    let ir = emit_ir(&shared_pads(), WINDOWS).unwrap();
    let f = define(&ir, "pads");
    let first = f.lines().next().unwrap();
    assert!(
        first.contains("personality ptr @__C_specific_handler"),
        "{f}"
    );
    assert!(
        ir.contains("declare i32 @__C_specific_handler(...)"),
        "{ir}"
    );
    assert!(!f.contains("landingpad") && !f.contains("resume "), "{f}");
    assert!(!f.contains("%velt.exn"), "{f}");
    // The function's own calls unwind to the pads' entries.
    for pad in [4, 5, 6] {
        assert!(f.contains(&format!("unwind label %cp{pad}\n")), "{f}");
    }
    let mut ways_out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (label, lines) in blocks(f) {
        // Each funclet's blocks call with its token, and nothing in them is an `invoke`.
        let funclet = label.split_once(".f").map(|(_, e)| format!("%velt.cp{e}"));
        if let Some(cp) = label.strip_prefix("cp") {
            assert_eq!(
                lines[0].trim(),
                format!("%velt.cp{cp} = cleanuppad within none []"),
                "{f}"
            );
        }
        for line in &lines {
            if line.contains(" call ") || line.trim_start().starts_with("call ") {
                match &funclet {
                    Some(token) => assert!(
                        line.contains(&format!("[ \"funclet\"(token {token}) ]")),
                        "{label}: {line}\n{f}"
                    ),
                    None => assert!(!line.contains("funclet"), "{label}: {line}\n{f}"),
                }
            }
            if funclet.is_some() {
                assert!(!line.contains("invoke "), "{label}: {line}\n{f}");
            }
            if let Some(rest) = line.trim().strip_prefix("cleanupret from ") {
                let (token, unwind) = rest.split_once(" unwind ").unwrap();
                ways_out
                    .entry(token.to_string())
                    .or_default()
                    .push(unwind.to_string());
            }
        }
    }
    // One `cleanupret` each: the first pad (two ways out) has its own copy of the shared link
    // and returns to the caller; the second chains to the shared link's funclet, which returns
    // to the caller; the third loops in its own blocks and returns to the caller.
    let to_l = "label %cp8".to_string();
    let caller = "to caller".to_string();
    let expected: BTreeMap<String, Vec<String>> = [
        ("%velt.cp4", &caller),
        ("%velt.cp5", &to_l),
        ("%velt.cp6", &caller),
        ("%velt.cp8", &caller),
    ]
    .into_iter()
    .map(|(t, u)| (t.to_string(), vec![u.clone()]))
    .collect();
    assert_eq!(ways_out, expected, "{f}");
    assert!(
        f.contains("\nbb8.f4:\n") && f.contains("\nbb8.f8:\n"),
        "{f}"
    );
    assert!(f.contains("br label %bb6.f6"), "{f}");
    if let Some(clang) = crate::find_clang() {
        for opt in ["-O0", "-O2"] {
            compiles(&clang, &ir, opt);
        }
    } else {
        eprintln!("note: clang not available; the funclets' IR is not verified");
    }
}

/// clang compiles `ir` for Windows x64 (its verifier and WinEHPrepare accept the funclets).
fn compiles(clang: &std::path::Path, ir: &str, opt: &str) {
    let out = std::env::temp_dir().join(format!("velt-funclets-{}{opt}.o", std::process::id()));
    let mut child = Command::new(clang)
        .args(["-c", opt, "-x", "ir", "-", "-o"])
        .arg(&out)
        .arg(format!("--target={WINDOWS}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("clang runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(ir.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    let _ = std::fs::remove_file(&out);
    assert!(
        result.status.success(),
        "clang {opt}:\n{}\n{ir}",
        String::from_utf8_lossy(&result.stderr)
    );
}

/// Other targets keep their landing pads, and a program without unwind edges has no funclets.
#[test]
fn pads_elsewhere_are_landing_pads() {
    for triple in ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] {
        let ir = emit_ir(&shared_pads(), triple).unwrap();
        let f = define(&ir, "pads");
        assert!(
            f.contains("landingpad { ptr, i32 } cleanup"),
            "{triple}:\n{f}"
        );
        assert!(
            !f.contains("cleanuppad") && !f.contains("funclet"),
            "{triple}:\n{f}"
        );
    }
    let ir = emit_ir(&shared_pads(), WINDOWS).unwrap();
    let main = define(&ir, "velt_main");
    assert!(!main.contains("personality"), "{main}");
}
