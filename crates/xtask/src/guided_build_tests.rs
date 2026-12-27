//! scripts/guided-build.py, which builds the release compiler guided by a profile: its list of
//! programs, and that whatever is wrong with the training or the profile ends it with an error. The
//! tools it runs (`rustc`, `cargo`, `llvm-profdata`, `velt`) are shell scripts here.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/guided-build.py")
}

/// Whether there is a Python 3; CI has one.
fn python() -> bool {
    let found =
        (Command::new("python3").arg("--version").output()).is_ok_and(|o| o.status.success());
    assert!(
        found || std::env::var_os("CI").is_none(),
        "no Python 3 on this runner for scripts/guided-build.py"
    );
    found
}

/// Every program is there, can be edited where the list says so, and none is trained on and measured.
#[test]
fn the_programs_of_the_guided_build_are_there() {
    if !python() {
        return;
    }
    let ran = Command::new("python3").arg(script()).arg("list").output();
    let ran = ran.unwrap();
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

const CRATES: &str = "velt_syntax velt_loader velt_sema velt_vir velt_opt velt_codegen_cl \
     velt_codegen_llvm velt_link velt_build_cache velt_lsp cranelift_codegen";

/// A directory with the tools, and what the script says when it runs with them.
struct Tools(PathBuf);

impl Tools {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("guided-build-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tools = Tools(root);
        let sysroot = tools.0.join("sysroot");
        tools.tool(
            "bin/rustc",
            &format!(
                "case $1 in --print) echo '{}' ;; *) echo 'host: x' ;; esac",
                sysroot.display()
            ),
        );
        tools.tool("bin/cargo", "exit 0");
        tools.counts(CRATES);
        std::fs::write(tools.profile(), "counts").unwrap();
        tools
    }

    fn tool(&self, path: &str, body: &str) {
        let file = self.0.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// `cargo` builds a `velt` that does `body`.
    fn builds(&self, body: &str) {
        self.tool(
            "bin/cargo",
            &format!(
                "mkdir -p \"$CARGO_TARGET_DIR/x/release\"\n\
                 printf '#!/bin/sh\\n{body}\\n' > \"$CARGO_TARGET_DIR/x/release/velt\"\n\
                 chmod +x \"$CARGO_TARGET_DIR/x/release/velt\""
            ),
        );
    }

    /// `llvm-profdata show --covered` names a function of each of `crates`.
    fn counts(&self, crates: &str) {
        self.tool(
            "sysroot/lib/rustlib/x/bin/llvm-profdata",
            &format!("for c in {crates}; do echo \"_RN$c\"; done"),
        );
    }

    fn profile(&self) -> PathBuf {
        self.0.join("velt.profdata")
    }

    fn run(&self, command: &str) -> (bool, String) {
        let path = format!(
            "{}:{}",
            self.0.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let ran = Command::new("python3")
            .arg(script())
            .arg(command)
            .arg(self.profile())
            .env("PATH", path)
            .env("CARGO_TARGET_DIR", self.0.join("target"))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stderr).into_owned();
        (ran.status.success(), said)
    }

    /// Writes what the profile is of, as `profile` does.
    fn of(&self, text: &str) {
        std::fs::write(self.0.join("velt.profdata.source"), text).unwrap();
    }

    /// The text that says what the present sources are.
    fn present(&self) -> String {
        let code = "import importlib.util as u,sys\n\
                    s=u.spec_from_file_location('g',sys.argv[1]); g=u.module_from_spec(s)\n\
                    s.loader.exec_module(g); sys.stdout.write(g.source())";
        let path = format!(
            "{}:{}",
            self.0.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let ran = Command::new("python3")
            .args(["-B", "-c", code])
            .arg(script())
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        String::from_utf8(ran.stdout).unwrap()
    }
}

impl Drop for Tools {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_profile_that_cannot_guide_the_build_ends_it() {
    if !python() {
        return;
    }
    let tools = Tools::new("build");
    let refused = |why: &str| {
        let (ok, said) = tools.run("build");
        assert!(!ok && said.contains(why), "{why}: {ok} {said}");
    };
    refused("is stale");
    tools.of("sources of another commit\n");
    refused("is stale");
    tools.of(&tools.present());
    tools.builds("exit 0");
    let (ok, said) = tools.run("build");
    assert!(ok, "{said}");
    // The guided compiler overflows its stack.
    tools.builds("exit 134");
    refused("a larger stack is needed");
    // What LLVM says of a function that isn't the one counted.
    tools.tool(
        "bin/cargo",
        "echo 'warning: f: function control flow change detected (hash mismatch)' >&2",
    );
    refused("doesn't fit the code");
    tools.counts(&CRATES.replace("velt_vir", ""));
    refused("counts nothing in velt_vir");
    std::fs::write(tools.profile(), "").unwrap();
    refused("no profile");
}

#[test]
fn a_training_command_that_fails_ends_the_guided_build() {
    if !python() {
        return;
    }
    let tools = Tools::new("train");
    tools.builds("case $1 in build) echo broken >&2; exit 3 ;; esac");
    let (ok, said) = tools.run("profile");
    assert!(
        !ok && said.contains("ended with 3") && said.contains("broken"),
        "{said}"
    );
    // The profile of an earlier run is not left for the next step to take.
    assert!(!tools.profile().exists());
    // A language server that ends at once.
    tools.builds("exit 0");
    let (ok, said) = tools.run("profile");
    assert!(!ok && said.contains("velt lsp"), "{said}");
}
