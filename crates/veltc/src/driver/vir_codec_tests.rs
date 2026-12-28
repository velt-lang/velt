//! `velt_vir::vir::codec` over real programs: what is written and read is the program, printed with every
//! field of it.

use std::path::{Path, PathBuf};

use super::*;

/// The goldens that run, in order.
fn goldens() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut all = vec![];
    for dir in [
        "m1",
        "m2",
        "m3",
        "m4",
        "lang",
        "std",
        "bugs",
        "async_dispatch",
    ] {
        let files = std::fs::read_dir(root.join(dir)).expect("the goldens");
        all.extend(files.map(|e| e.expect("a golden").path()));
    }
    all.retain(|p| p.extension().is_some_and(|e| e == "velt") && p.with_extension("out").exists());
    all.sort();
    all
}

/// The builds for a debugger below describe their variables on every system, whoever links there.
#[test]
fn an_object_for_a_debugger_has_its_debug_information_on_windows_too() {
    let of = |emit| BuildOptions {
        target: Some("x86_64-pc-windows-msvc".into()),
        debug_vars: true,
        emit,
        ..Default::default()
    };
    assert!(of(Emit::Obj).line_info(|| false));
    assert!(!of(Emit::Exe).line_info(|| false));
}

/// Some goldens, as `velt dev` builds them and as a build for a debugger; `VELT_CODEC_STEP=1`: all of them.
#[test]
fn a_program_comes_back_as_it_was_written() {
    let step = std::env::var("VELT_CODEC_STEP").ok();
    let step = step.and_then(|s| s.parse().ok()).unwrap_or(1200);
    let (mut programs, mut described, mut seeds) = (0, 0, 0);
    for input in goldens().into_iter().step_by(step) {
        for debug_vars in [false, true] {
            let opts = BuildOptions {
                input: input.clone(),
                debug_vars,
                emit: match debug_vars {
                    // Where MSVC's linker links, an executable has no debug information.
                    true => Emit::Obj,
                    false => Emit::Exe,
                },
                ..Default::default()
            };
            let mut sess = Session::new();
            // (What `velt dev` starts from.)
            sess.counted_seed = (!debug_vars).then(Default::default);
            sess.closures_before = (!debug_vars).then(Default::default);
            let program = match debug_vars {
                false => compile_for_jit(&mut sess, &opts),
                true => compile_to_vir(&mut sess, &opts),
            };
            // (Some need another build than this.)
            let Ok(program) = program else { continue };
            let bytes = velt_vir::vir::codec::encode(&program);
            let back = velt_vir::vir::codec::decode(&bytes).expect("whole");
            assert!(
                format!("{back:?}") == format!("{program:?}"),
                "{} comes back another",
                input.display()
            );
            if let (Some(seed), Some(closures)) = (&sess.counted_seed, &sess.closures) {
                let back = velt_vir::CountedSeed::read(&seed.written());
                assert!(back.as_ref() == Some(seed), "{}", input.display());
                let back = velt_sema::ClosureNames::read(&closures.written());
                assert!(back.as_ref() == Some(&**closures), "{}", input.display());
                seeds += 1;
            }
            programs += 1;
            described += usize::from(!program.debug_types.is_empty());
        }
    }
    println!("{programs} programs, {described} of them for a debugger, {seeds} with counted types");
    assert!(
        programs > 5 && described > 2 && seeds > 2,
        "{programs}, {described}, {seeds}"
    );
}
