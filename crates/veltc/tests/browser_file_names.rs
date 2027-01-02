//! A module built for a browser holds no folder of the machine that built it (#7636), whatever way it is
//! built: on its own, for several threads, for a host package, with a package that `package.local.velt`
//! names or that was fetched. `built_file_names.rs` has programs and WASI modules, and runs them.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;
mod velt_cli;
#[allow(dead_code)]
mod wasm_tools;

const BROWSER: &str = "wasm32-unknown-unknown";

const LEVELS: &str = "export function nth(list: readonly number[], i: i64): number {
  return list[i];
}
";

const MAIN: &str = "import { nth } from \"levels\";

function main() {
  const at = Date.now() as i64;
  console.log(nth([1.0, 2.0], at), [3.0][at]);
}
";

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn manifest(name: &str, more: &str) -> String {
    format!("import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{more} }};\n")
}

/// The package `levels` in `dir`.
fn levels(dir: &Path) {
    write(&dir.join("package.velt"), &manifest("levels", ""));
    write(&dir.join("src/lib.velt"), LEVELS);
}

/// The package `app` in `dir`, with these dependencies.
fn app(dir: &Path, dependencies: &str) {
    let dependencies = format!(", dependencies: {{ {dependencies} }}");
    write(&dir.join("package.velt"), &manifest("app", &dependencies));
    write(&dir.join("src/main.velt"), MAIN);
}

fn output(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
}

fn git(dir: &Path, args: &[&str]) {
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    let mut git = no_window::command("git");
    git.arg("-C").arg(dir).args(who);
    let o = git.args(["-c", "commit.gpgsign=false"]).args(args).output();
    let o = o.expect("run git");
    assert!(o.status.success(), "git {args:?}: {}", output(&o));
}

/// How often `text` is in `module`.
fn times(module: &[u8], text: &str) -> usize {
    let at = |w: &&[u8]| *w == text.as_bytes();
    module.windows(text.len()).filter(at).count()
}

#[test]
fn a_module_for_a_browser_names_no_folder_of_the_machine() {
    if let Some(missing) = wasm_tools::missing_tools(BROWSER, "node") {
        eprintln!("note: {missing} not available; skipping {BROWSER}");
        return;
    }
    wasm_tools::build_runtime(&wasm_tools::root(), BROWSER);
    let test = test_dir::TestDir::new();
    let dir = test.path();
    levels(&dir.join("levels"));
    let page = format!(
        ", host: {{ target: \"{BROWSER}\", condition: \"web\", entry: \"./src/entry.mjs\" }}"
    );
    write(&dir.join("page/package.velt"), &manifest("page", &page));
    write(&dir.join("page/src/lib.velt"), "export const page = 1;\n");
    write(&dir.join("page/src/entry.mjs"), "export {};\n");
    let beside = "levels: { path: \"../levels\" }";
    app(
        &dir.join("app"),
        &format!("{beside}, page: {{ path: \"../page\" }}"),
    );
    // The package the app names isn't there: only the local file's is.
    levels(&dir.join("mine/levels"));
    app(&dir.join("local"), "levels: { path: \"../gone\" }");
    write(
        &dir.join("local/package.local.velt"),
        "import type { LocalPackage } from \"velt/package\";\nexport const local: LocalPackage = { dependencies: { levels: { path: \"../mine/levels\" } } };\n",
    );
    let source = dir.join("source");
    levels(&source);
    git(&source, &["init", "-q", "-b", "main"]);
    git(&source, &["add", "-A"]);
    git(&source, &["commit", "-q", "-m", "levels"]);
    let url = source.display().to_string().replace('\\', "/");
    let url = format!("file:///{}", url.trim_start_matches('/'));
    app(
        &dir.join("fetched"),
        &format!("levels: {{ git: \"{url}\", branch: \"main\" }}"),
    );

    let alone: &[&str] = &["--target", BROWSER];
    let builds: [(&str, &[&str], &str); 5] = [
        ("app", alone, "levels/src/lib.velt"),
        (
            "app",
            &["--target", BROWSER, "--threads"],
            "levels/src/lib.velt",
        ),
        ("app", &["--host", "page"], "levels/src/lib.velt"),
        ("local", alone, "levels/src/lib.velt"),
        ("fetched", alone, "levels-0.1.0/src/lib.velt"),
    ];
    // The name of the test's own directory, whatever way a path to it is written.
    let folder = dir.file_name().unwrap().to_str().unwrap();
    for (n, (package, flags, name)) in builds.into_iter().enumerate() {
        let to = dir.join(format!("out{n}"));
        std::fs::create_dir_all(&to).unwrap();
        // A `--host` build is a directory.
        let host = flags.contains(&"--host");
        let module = to.join("program.wasm");
        let mut velt = velt_cli::command();
        velt.args(["build", "--release"]).args(flags);
        velt.arg("-o").arg(if host { &to } else { &module });
        velt.current_dir(dir.join(package)).env("NO_COLOR", "1");
        velt.env("VELT_HOME", dir.join("home"));
        velt.env("VELT_REGISTRY", dir.join("registry"));
        let o = velt.output().expect("run velt");
        assert!(o.status.success(), "{package} {flags:?}: {}", output(&o));
        let module = std::fs::read(&module).unwrap();
        assert_eq!(times(&module, folder), 0, "{package} {flags:?}");
        assert_ne!(times(&module, name), 0, "{package} {flags:?}: no `{name}`");
        assert_ne!(times(&module, "src/main.velt"), 0, "{package} {flags:?}");
    }
}
