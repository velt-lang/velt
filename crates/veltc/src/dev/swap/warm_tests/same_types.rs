//! The types a reload comes to against those of the check it starts from: lowering keeps what it
//! has only when each type keeps its number (`velt_vir` `lower/kept.rs`). A tool for programs
//! outside this repository, too.

use super::*;

/// Checks each of the program's own functions again, unedited, one at a time (at most
/// `VELT_WARM_EDITS`, spread over the program; 40), and prints the first type of each reload that
/// isn't the cold check's: `VELT_WARM_PROGRAM=<main.velt> cargo test -p veltc --lib
/// unedited_bodies_of_a_program -- --ignored --nocapture`.
#[test]
#[ignore = "a tool: needs VELT_WARM_PROGRAM"]
fn unedited_bodies_of_a_program_come_to_the_same_types() {
    let input = std::env::var_os("VELT_WARM_PROGRAM").expect("VELT_WARM_PROGRAM");
    let most: usize = (std::env::var("VELT_WARM_EDITS").ok())
        .and_then(|n| n.parse().ok())
        .unwrap_or(40);
    let different = differences(Path::new(&input), most);
    assert!(different.is_empty(), "{}", different.join("\n"));
}

/// What each reload of an unedited function of `input` has other than the cold check.
fn differences(input: &Path, most: usize) -> Vec<String> {
    let args = crate::cli::BuildArgs {
        input: Some(input.to_path_buf()),
        ..Default::default()
    };
    let opts = crate::commands::build_options(&args).unwrap_or_else(|e| panic!("{e}"));
    let cold_build = || {
        let mut sess = Session::new();
        sess.keep_check = true;
        sess.keep_lowering = true;
        sess.counted_seed = Some(velt_vir::CountedSeed::default());
        if let Err(e) = driver::compile_for_jit(&mut sess, &opts) {
            panic!("{e:?}\n{}", sess.render_diagnostics());
        }
        sess
    };
    let mut sess = cold_build();
    if sess.kept.is_none() {
        // A generator ran: the next build uses its code from the cache.
        sess = cold_build();
    }
    let kept = sess.kept.take().expect("the check is kept");
    let lowering = sess.kept_lowering.take().expect("the lowering is kept");
    let cold = lowering.hir();
    let names = kept.own_functions();
    // As a warm reload asks for it (`driver/warm.rs`).
    let warm_opts = velt_sema::CheckOptions {
        require_main: true,
        jit: true,
        ..Default::default()
    };
    let step = (names.len() / most.max(1)).max(1);
    let (mut out, mut same, mut refused) = (vec![], 0, 0);
    for name in names.iter().step_by(step) {
        match kept.reload_unchanged(std::slice::from_ref(name), warm_opts) {
            Err(why) => {
                refused += 1;
                eprintln!("{name}: refused: {why}");
            }
            Ok(warm) => match velt_vir::other_types(cold, &warm) {
                Some(why) => out.push(format!("{name}: {why}")),
                None => same += 1,
            },
        }
    }
    eprintln!(
        "{}: {} functions, {same} the same, {refused} refused, {} with other types",
        input.display(),
        names.len(),
        out.len()
    );
    out
}
