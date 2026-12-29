use super::*;

#[test]
fn missing_input_is_an_error_not_a_panic() {
    let mut sess = Session::new();
    let opts = BuildOptions {
        input: PathBuf::from("no/such/file.velt"),
        ..Default::default()
    };
    match build(&mut sess, &opts) {
        Err(BuildError::Failed(m)) => assert!(m.contains("cannot read"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn stops_after_first_failing_stage() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bad.velt");
    std::fs::write(&file, "function main( {").unwrap();
    let mut sess = Session::new();
    let r = compile_to_vir(
        &mut sess,
        &BuildOptions {
            input: file,
            ..Default::default()
        },
    );
    assert!(matches!(r, Err(BuildError::Diagnostics)));
    assert!(sess.has_errors());
    assert_eq!(
        sess.timings.len(),
        1,
        "only the parse stage should have run"
    );
    assert!(sess.render_diagnostics().contains("bad.velt:"));
}

#[test]
fn root_source_replaces_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let opts = BuildOptions {
        input: dir.path().join("virtual.velt"),
        root_source: Some("function main( {".into()),
        ..Default::default()
    };
    let mut sess = Session::new();
    assert!(matches!(
        compile_to_vir(&mut sess, &opts),
        Err(BuildError::Diagnostics)
    ));
    assert!(sess.render_diagnostics().contains("virtual.velt:"));
}

/// The compiler's memory is bounded by the stage it is in only when each stage's input is freed
/// once the stage is done: the HIR before the VIR is verified and optimized, the VIR before the
/// objects are written and linked.
#[test]
fn each_stage_frees_its_input_when_done() {
    let dir = tempfile::tempdir().unwrap();
    let opts = BuildOptions {
        input: dir.path().join("main.velt"),
        root_source: Some("function main() {\n  console.log(\"hi\");\n}\n".into()),
        output: Some(dir.path().join("main.o")),
        emit: Emit::Obj,
        ..Default::default()
    };
    let mut sess = Session::new();
    let built = build(&mut sess, &opts);
    assert!(matches!(built, Ok(Artifact::Object(_))), "{built:?}");
    let events = sess.lifetimes.events();
    let at = |e: &str| {
        let i = events.iter().position(|x| *x == e);
        i.unwrap_or_else(|| panic!("no `{e}` in {events:?}"))
    };
    assert!(at("hir freed") < at("verify"), "{events:?}");
    assert!(at("vir freed") < at("write"), "{events:?}");
    assert!(at("optimize") < at("vir freed"), "{events:?}");
    assert!(sess.memory.is_empty(), "read only for `--timings`");
}

/// The driver verifies the VIR after lowering, and each function between its passes and Cranelift
/// (`one_go`), so the path it compiles through (which frees the code) must not verify it again.
#[test]
fn codegen_does_not_verify_what_the_driver_verified() {
    let dir = tempfile::tempdir().unwrap();
    let opts = BuildOptions {
        input: dir.path().join("main.velt"),
        root_source: Some(
            "function main() {
  console.log(\"hi\");
}
"
            .into(),
        ),
        output: Some(dir.path().join("main.o")),
        emit: Emit::Obj,
        ..Default::default()
    };
    let mut sess = Session::new();
    sess.show_details = true;
    let built = build(&mut sess, &opts);
    assert!(matches!(built, Ok(Artifact::Object(_))), "{built:?}");
    let stages = sess.timings.iter().filter(|(n, _)| *n == "verify").count();
    assert_eq!(stages, 1, "{:?}", sess.timings);
    let steps: Vec<_> = sess.details.iter().filter(|d| d.1 == "verify").collect();
    assert!(matches!(steps[..], [("compile", ..)]), "{steps:?}");
    let codegen = sess.memory.iter().any(|(s, _)| *s == "codegen");
    assert!(codegen, "{:?}", sess.memory);
}

/// `-v` counts the std lines that were loaded and the others, and says nothing of them when none
/// were.
#[test]
fn timings_count_the_std_lines_loaded() {
    let mut sess = Session::new();
    assert!(!sess.render_timings().contains("std lines"));
    let file = sess.sm.add("std/a.velt", "one\ntwo\nthree\n");
    sess.sm.add("main.velt", "main\n");
    sess.std_files = vec![file];
    let text = sess.render_timings();
    assert!(text.contains("velt: 3 std lines loaded\n"), "{text}");
    assert!(text.contains("velt: 1 other lines loaded\n"), "{text}");
}

/// Each line shows its own reading when a stage is recorded more than once, and a stage recorded
/// without one (`jit`) does not shift the rest.
#[test]
fn timings_show_each_recording_of_a_stage_its_own_memory() {
    let mb = |n: usize| memory::Reading {
        rss: n << 20,
        peak: n << 20,
        cpu: None,
    };
    let mut sess = Session::new();
    for stage in ["generate", "jit", "generate", "link"] {
        sess.timings.push((stage, Duration::ZERO));
    }
    sess.memory = vec![("generate", mb(1)), ("generate", mb(2)), ("link", mb(3))];
    let text = sess.render_timings();
    let ends: Vec<_> = text
        .lines()
        .map(|l| l.split("ms").nth(1).unwrap())
        .collect();
    let want = [
        "  (rss 1 MB, peak 1 MB)",
        "",
        "  (rss 2 MB, peak 2 MB)",
        "  (rss 3 MB, peak 3 MB)",
        "",
    ];
    assert_eq!(ends, want, "{text}");
}

/// A reload of `velt dev` counts from its own start: not the CPU time and the checks of the
/// versions the process built before it.
#[test]
fn timings_of_a_reload_leave_out_what_came_before() {
    let mut sess = Session::new();
    sess.before = memory::Before {
        cpu: Duration::from_millis(1000),
        rounds: velt_sema::check_rounds(),
    };
    sess.std_files = vec![sess.sm.add("std/a.velt", "one\n")];
    sess.timings.push(("sema", Duration::ZERO));
    let end = memory::Reading {
        rss: 1 << 20,
        peak: 1 << 20,
        cpu: Some(Duration::from_millis(1025)),
    };
    sess.memory = vec![("sema", end)];
    let text = sess.render_timings();
    assert_eq!(
        text.matches("cpu 25 ms").count(),
        2,
        "sema and the total: {text}"
    );
}

/// A stage's CPU time is what the process used from the end of the stage before to its own end;
/// the total's, all it used.
#[test]
fn timings_show_each_stage_its_cpu_time() {
    let at = |cpu_ms: u64| memory::Reading {
        rss: 1 << 20,
        peak: 1 << 20,
        cpu: Some(Duration::from_millis(cpu_ms)),
    };
    let mut sess = Session::new();
    for stage in ["parse", "sema", "codegen"] {
        sess.timings.push((stage, Duration::ZERO));
    }
    sess.memory = vec![("parse", at(10)), ("sema", at(25)), ("codegen", at(85))];
    let text = sess.render_timings();
    let ends: Vec<_> = text
        .lines()
        .map(|l| l.split("ms").skip(1).collect::<Vec<_>>().join("ms"))
        .collect();
    let want = [
        "  (cpu 10 ms, rss 1 MB, peak 1 MB)",
        "  (cpu 15 ms, rss 1 MB, peak 1 MB)",
        "  (cpu 60 ms, rss 1 MB, peak 1 MB)",
        "  (cpu 85 ms)",
    ];
    assert_eq!(ends, want, "{text}");
}

/// `--timings` names the clang that compiled the LLVM backend's units, under the codegen line, and
/// says nothing of one when no clang ran.
#[test]
fn timings_name_the_clang_that_compiled() {
    let mut sess = Session::new();
    sess.timings.push(("codegen", Duration::ZERO));
    assert!(!sess.render_timings().contains("compiled by"));
    sess.clang = Some("zig 0.17.1 clang version 22.1.8".into());
    let text = sess.render_timings();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("velt: codegen"), "{text}");
    assert_eq!(
        lines[1], "velt:   compiled by zig 0.17.1 clang version 22.1.8",
        "{text}"
    );
}

/// A std module the type checker demands loads on its thread, which the build's recording is not
/// on: it is recorded all the same, with the size and time it was read at, so the stamp neither
/// hashes it when written nor each time it is checked.
#[test]
fn a_module_the_check_demands_is_recorded_with_its_size_and_time() {
    let dir = tempfile::tempdir().unwrap();
    let opts = BuildOptions {
        input: dir.path().join("main.velt"),
        root_source: Some(
            "function main() {\n  console.log(\"abcabc\".indexOf(\"ca\"));\n}\n".into(),
        ),
        ..Default::default()
    };
    let mut sess = Session::new();
    let (program, seen) = compile_for_jit_noted(&mut sess, &opts);
    assert!(program.is_ok(), "{}", sess.render_diagnostics());
    let read = (seen.read.iter())
        .find(|(p, _)| std::path::Path::new(p).ends_with("lang/string/search.velt"))
        .map(|(_, r)| r);
    let read = read.unwrap_or_else(|| panic!("not recorded: {:?}", seen.read.keys()));
    assert!(read.stat.is_some(), "{read:?}");
}

/// A std file whose text is read on its first use (a stub's, `all_std::add_stubs`) and whose read
/// fails (std edited during the build) is an error at that file, once, when a diagnostic points
/// into it or lowering read it; one never read is no error.
#[test]
fn a_failed_deferred_read_is_an_error() {
    use velt_common::{Diagnostic, Span};
    let mut sess = Session::new();
    let main = sess.sm.add("main.velt", "function main() {}\n");
    let failing = || -> velt_common::DeferredRead { Box::new(|| Err("it changed".to_string())) };
    let shown = sess.sm.add_deferred("std/a.velt", failing());
    let unshown = sess.sm.add_deferred("std/b.velt", failing());
    let fine = sess
        .sm
        .add_deferred("std/c.velt", Box::new(|| Ok("x\ny\n".to_string())));
    sess.diagnostics.push(
        Diagnostic::warning("w", Span::new(main, 0, 1)).with_label(Span::new(shown, 2, 3), "here"),
    );
    sess.diagnostics
        .push(Diagnostic::warning("v", Span::new(fine, 2, 3)));
    assert!(all_std::settled(&mut sess).is_err());
    assert!(all_std::settled(&mut sess).is_err());
    let errors: Vec<String> = (sess.diagnostics.iter())
        .filter(|d| d.is_error())
        .map(|d| d.render(&sess.sm))
        .collect();
    assert_eq!(errors, ["std/a.velt:1:1: error: it changed"]);
    assert!(sess.sm.get(unshown).is_unread());
    assert!(sess
        .render_diagnostics()
        .contains("std/c.velt:2:1: warning: v"));
}

/// What the last version left is gone before the next one is lowered, but stays for the save after one
/// that has an error.
#[test]
fn the_last_version_goes_once_the_next_is_checked() {
    let built = |source: &str| {
        let opts = BuildOptions {
            input: "main.velt".into(),
            root_source: Some(source.into()),
            ..Default::default()
        };
        let mut sess = Session::new();
        sess.retired = Some(Retired::default());
        let built = compile_for_jit(&mut sess, &opts).is_ok();
        let events = sess.lifetimes.events();
        let at = |what: &str| events.iter().position(|e| *e == what);
        (
            built,
            sess.retired.is_some(),
            at("last version freed") < at("lower"),
            at("lower"),
        )
    };
    let (ok, stays, first, lowered) = built("console.log(1);\n");
    assert!(ok && !stays && first && lowered.is_some());
    let (ok, stays, ..) = built("const n: number = \"a\";\nconsole.log(n);\n");
    assert!(!ok && stays);
}
