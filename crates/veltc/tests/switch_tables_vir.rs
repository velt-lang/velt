//! A release build gives the result of a switch whose arms only give constants from a table
//! (`velt_opt::switch_tables`), and keeps the switches a table would not fit.
//! `tests/golden/lang/switch_constant_results.velt` checks the output.

use std::path::Path;

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

/// The release VIR of each of the golden's functions, not inlined.
fn function(name: &str) -> String {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/lang/switch_constant_results.velt");
    let source = std::fs::read_to_string(golden).expect("the golden");
    let marked = source.replace("\nfunction ", "\n@noInline\nfunction ");
    let dir = tempfile::tempdir().expect("a directory");
    let input = dir.path().join("switches.velt");
    let import = "import { noInline } from \"velt/compiler\";\n";
    std::fs::write(&input, format!("{import}{marked}")).expect("the program");
    let opts = BuildOptions {
        input,
        release: true,
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    let vir = match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    };
    let start = vir
        .find(&format!(" internal _V{}{name}(", name.len()))
        .unwrap_or_else(|| panic!("no function `{name}`"));
    let body = &vir[start..];
    body[..body.find("\n}").expect("its end")].to_string()
}

#[test]
fn constants_come_from_a_table_and_other_switches_stay() {
    for (name, table) in [
        ("letter", true),
        ("weight", true),
        ("noted", true),
        ("sparse", false),
        ("mixed", false),
    ] {
        let vir = function(name);
        assert_eq!(!vir.contains("switch "), table, "{name}:\n{vir}");
        assert_eq!(vir.contains("ptradd static#"), table, "{name}:\n{vir}");
    }
}
