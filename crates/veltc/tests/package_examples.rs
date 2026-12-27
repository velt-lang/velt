//! The programs under `packages/*/examples` check: each is what its package's README shows, so an
//! error in one is an error in every program written like it (`packages/web/examples/notes.velt`
//! builds its app before `serve`, whose handler the workers copy, #5224).

use std::path::Path;
use std::process::Command;

#[test]
fn the_examples_of_the_packages_check() {
    let packages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages");
    let mut checked = 0;
    for package in std::fs::read_dir(&packages).expect("packages") {
        let package = package.unwrap().path();
        let Ok(examples) = std::fs::read_dir(package.join("examples")) else {
            continue;
        };
        for example in examples.map(|e| e.unwrap().path()) {
            if example.extension().is_none_or(|e| e != "velt") || example.ends_with("package.velt")
            {
                continue;
            }
            let out = Command::new(env!("CARGO_BIN_EXE_velt"))
                .current_dir(&package)
                .arg("check")
                .arg(&example)
                .output()
                .expect("velt check");
            let text = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{}:\n{text}", example.display());
            checked += 1;
        }
    }
    assert!(checked > 0, "no example under packages/*/examples");
}
