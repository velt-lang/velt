//! A check by units that read a function's body its unit left out (velt_syntax `ast/body.rs`) gives
//! nothing of its own: a released compiler checks the program again whole. A debug one stops at the
//! read, so the read is noted here by hand. One test: the note is the process's.

mod test_dir;

use std::path::Path;

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

/// The program's code, and whether std's unit served it.
fn compiled(input: &Path) -> (String, bool) {
    let opts = BuildOptions {
        input: input.to_path_buf(),
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => (program.to_string(), sess.stubbed),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

#[test]
fn a_check_that_read_a_left_out_body_is_made_again_whole() {
    let dir = test_dir::TestDir::new();
    let input = dir.path().join("main.velt");
    std::fs::write(
        &input,
        "const m = new Map([[\"a\", 1]]);\nconsole.log(m.get(\"a\"));\n",
    )
    .unwrap();
    // The only test of this process, before it starts a thread of its own.
    std::env::set_var("VELT_BUILD_CACHE", "off");
    std::env::set_var("VELT_UNITS", "2");
    std::env::set_var("VELT_UNITS_DISK", dir.path().join("units"));
    std::env::set_var("VELT_UNITS_MAKE", "1");
    // Makes the unit, which is this compiler's: its key has the executable.
    compiled(&input);
    std::env::remove_var("VELT_UNITS_MAKE");
    let (_, served) = compiled(&input);
    assert!(served, "std's unit serves it");
    velt_syntax::ast::note_left_out_read("a body is read".into());
    let (again, served) = compiled(&input);
    assert!(!served, "checked again without std's unit");
    assert_eq!(
        velt_syntax::ast::take_left_out_read(),
        None,
        "the note is taken"
    );
    std::env::set_var("VELT_UNITS", "off");
    assert_eq!(
        again,
        compiled(&input).0,
        "what a whole-program build gives"
    );
    // The next check starts from the unit again.
    std::env::set_var("VELT_UNITS", "2");
    assert!(compiled(&input).1);
}
