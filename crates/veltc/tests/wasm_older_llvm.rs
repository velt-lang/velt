//! A WebAssembly program of several threads isn't given to an LLVM older than 19 (#8208): `velt` says which
//! it needs and which it found, not that the compiler has a bug. A program of one thread builds with it.
//! `llc` and `opt` here are scripts that say their version, as LLVM 18's do.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

mod no_window;
mod test_dir;

fn tool(dir: &Path, name: &str, version: &str) {
    let path = dir.join(name);
    let says = format!(
        "#!/bin/sh\necho 'LLVM (http://llvm.org/):\n  LLVM version {version}\n    wasm32 - WebAssembly 32-bit'\n"
    );
    std::fs::write(&path, says).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn threads_say_which_llvm_they_need() {
    let dir = test_dir::TestDir::new();
    let bin = dir.path().join("llvm 18");
    std::fs::create_dir(&bin).unwrap();
    tool(&bin, "llc", "18.1.3");
    tool(&bin, "opt", "18.1.3");
    std::fs::write(dir.path().join("a.velt"), "console.log(1);\n").unwrap();
    let said = |target: &str| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .current_dir(dir.path())
            .env("VELT_LLVM_BIN", &bin)
            .args(["build", "--release", "--target", target, "a.velt"])
            .output()
            .expect("run velt");
        assert!(!out.status.success());
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let threads = said("wasm32-unknown-unknown-threads");
    let want = format!(
        "a WebAssembly program of several threads needs LLVM 19 or newer, and `{}` is LLVM 18",
        bin.join("llc").display()
    );
    assert!(threads.contains(&want), "{threads}");
    assert!(!threads.contains("bug"), "{threads}");
    // It gets as far as the tools, which are no compiler here.
    let one = said("wasm32-unknown-unknown");
    assert!(!one.contains("LLVM 19"), "{one}");
}
