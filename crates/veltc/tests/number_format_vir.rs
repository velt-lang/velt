//! Numbers as text in std's Velt code (#1982): `tests/golden/std/number_format.velt` checks that
//! the output stays Node's; this checks the release build's shape: the program's conversions take
//! std's float printing, not the fallback hook, and the float path is one function marked
//! `@noInline` (#1884) that every `${x}` calls instead of a copy at each site. (The runtime has
//! no number formatter left to call, #2197, #2196.)

use std::path::Path;

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

const LINUX: &str = "x86_64-unknown-linux-gnu";
const WINDOWS: &str = "x86_64-pc-windows-msvc";

/// The release VIR of a golden program.
fn release_vir(golden: &str) -> String {
    release_vir_for(golden, None)
}

/// [`release_vir`] for `target` (`None`: the host).
fn release_vir_for(golden: &str, target: Option<&str>) -> String {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(golden);
    let opts = BuildOptions {
        input,
        release: true,
        emit: Emit::Vir,
        target: target.map(str::to_string),
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

#[test]
fn numbers_print_without_the_runtime_and_floats_through_one_function() {
    let vir = release_vir("std/number_format.velt");
    // The bodies of the functions that may run often: cold functions are left as they are.
    // (The runtime prints no integer for a template or `String()` at all: its integer
    // formatters were deleted, #2197.)
    let mut hot = vec![];
    let mut keep = false;
    for line in vir.lines() {
        if line.starts_with("fn#") {
            keep = !line.contains(" cold");
        } else if keep {
            hot.push(line);
        }
    }
    // Not `numberPush`: `StringBuilder.appendNumber` and the JSON writer (the golden's builder
    // and JSON section, inlined into `main`) reach std's float printing by role
    // (`number_shortest`), since it isn't loaded for them. Templates and `String()` take it
    // inline: the float formatter is checked below.
    let fallback = "N10numberText";
    assert!(
        !hot.iter().any(|l| l.contains(fallback)),
        "a call of `numberText`\n{vir}"
    );
    let float_fns: Vec<&str> = vir
        .lines()
        .filter(|l| l.starts_with("fn#") && (l.contains("N7f64Text") || l.contains("N7pushF64")))
        .collect();
    assert!(!float_fns.is_empty(), "no float formatter\n{vir}");
    for header in float_fns {
        assert!(header.contains(" noinline"), "inlinable: {header}");
    }
}

#[test]
fn a_builder_param_that_is_appended_to_is_not_readonly() {
    // `pushF64(buf, x)` appends to `buf` through `strbufPushAsciiWords`, whose `buf` is
    // `Mut<string>`: the parameter is written, so it must not be `readonly` (LLVM would let the
    // caller keep the builder's length from before the call) or `frozen`.
    let vir = release_vir("std/number_format.velt");
    let mut lines = vir.lines();
    let mut seen = 0;
    while let Some(line) = lines.next() {
        if line.starts_with("fn#") && line.contains("N7pushF64(") {
            let param = lines.next().unwrap_or_default();
            assert!(param.contains("// buf"), "{line}\n{param}");
            assert!(
                !param.contains("readonly") && !param.contains("frozen"),
                "{line}\n{param}"
            );
            seen += 1;
        }
    }
    assert!(seen > 0, "no pushF64\n{vir}");
}

#[test]
fn a_float_no_syntax_marks_takes_std_printer() {
    // `tests/golden/lang/float_text_miss.velt`: its floats reach `${x}` and `String(x)` in a module
    // whose syntax marks none of them as floats. Sema sees their types and demands std's float
    // printer during the check (velt/lang/hooks/number_float, #2161 step 3), so the conversions
    // call it, and no template or `String()` of the program goes to the fallback hook.
    let vir = release_vir("lang/float_text_miss.velt");
    let header = |l: &&str| l.starts_with("fn#");
    assert!(
        vir.lines()
            .filter(header)
            .any(|l| l.contains("N7f64Text") || l.contains("N7pushF64")),
        "std's float printer is not compiled in\n{vir}"
    );
    assert!(
        !vir.lines()
            .any(|l| !l.starts_with("fn#") && l.contains("N10numberText")),
        "a call of the fallback hook\n{vir}"
    );
}

#[test]
fn std_printer_is_left_out_of_a_program_that_converts_no_float() {
    // An integer in a template demands the integer hooks, not the float ones: no float printer in
    // the program, whichever way it is loaded.
    let vir = release_vir("m1/hello.velt");
    assert!(
        !vir.lines()
            .any(|l| l.starts_with("fn#") && (l.contains("N7f64Text") || l.contains("N7pushF64"))),
        "{vir}"
    );
}

#[test]
fn a_short_append_stores_the_tag_word_whole() {
    // A short template (`${x},${y}`) is built inline, its tag in byte 23. The next append reads the
    // whole word the tag is in, so the append before it must have stored that word whole: a CPU
    // makes a read wait for a narrower store of a part of it.
    // The programs differ by system (their stdout's modules do), so each is looked at everywhere.
    for target in [LINUX, WINDOWS] {
        let vir = release_vir_for("std/number_format.velt", Some(target));
        let body = |name: &str| -> Option<Vec<&str>> {
            let mut lines = vir.lines();
            lines.find(|l| l.starts_with("fn#") && l.contains(name))?;
            Some(lines.take_while(|l| !l.starts_with('}')).collect())
        };
        // `pushByte`: one byte store into a heap buffer, one into the inline text, none of the tag.
        // Where its hook is all that calls it (Windows), it is inlined there.
        let push = body("N8pushByte(").or_else(|| body("N11strPushByte("));
        let push = push.unwrap_or_else(|| panic!("{target}: no pushByte\n{vir}"));
        let bytes = push.iter().filter(|l| l.contains(" as u8) = ")).count();
        assert_eq!(bytes, 2, "{target}: {push:#?}");
        // A number's word: the tag byte alone is stored only where the word reaches into word 2.
        let push = body("N7pushI64(").unwrap_or_else(|| panic!("{target}: no pushI64\n{vir}"));
        let tags = push.iter().filter(|l| l.contains("memset ")).count();
        let whole = push.iter().filter(|l| l.contains(".2 = ")).count();
        assert!(
            tags > 0 && whole == tags,
            "{target}: {tags} {whole} {push:#?}"
        );
    }
}
